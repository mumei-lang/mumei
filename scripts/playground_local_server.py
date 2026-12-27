#!/usr/bin/env python3
"""Optional local runner for the browser playground in ``docs/playground/``.

Runs ``mumei verify --json`` on a submitted ``.mm`` source inside a throwaway
directory, with a wall-clock timeout, memory/CPU/file-size limits and request
size limits. It listens on 127.0.0.1 only and needs nothing beyond the Python
standard library. POSIX only (Linux, macOS).

    python3 scripts/playground_local_server.py
    # then open http://127.0.0.1:8765/
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
PLAYGROUND_DIR = REPO_ROOT / "docs" / "playground"

HOST = "127.0.0.1"
DEFAULT_PORT = 8765
DEFAULT_TIMEOUT_SECONDS = 20
DEFAULT_MEMORY_MB = 2048
# mumei reserves a 256 MiB worker stack on top of LLVM and Z3; runs fail
# intermittently at 448 MiB of address space, so leave headroom above that.
MIN_MEMORY_MB = 768
MAX_REQUEST_BYTES = 64 * 1024
MAX_SOURCE_BYTES = 16 * 1024
MAX_OUTPUT_BYTES = 512 * 1024
MAX_FILE_BYTES = 8 * 1024 * 1024
MAX_CONCURRENT_RUNS = 2
SOURCE_NAME = "playground.mm"
EXTRA_ORIGINS = ("https://mumei-lang.github.io",)
STATIC_FILES = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/index.html": ("index.html", "text/html; charset=utf-8"),
    "/presets.json": ("presets.json", "application/json; charset=utf-8"),
}
CHILD_ENV_ALLOWLIST = ("PATH", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "MUMEI_STD_PATH")
OUTCOME_CLASSES = frozenset(
    {
        "passed",
        "refuted",
        "contradictory_spec",
        "vacuous",
        "timeout",
        "resource_limit",
        "unsupported_fragment",
        "encoding_error",
        "unknown",
    }
)
# Mirrors mumei-core's lexer: line comments, strings and numbers. A number ends
# where its digits do, so `1import` still contains the keyword.
SKIPPED_TOKENS = re.compile(
    r'//[^\n]*|"(?:\\.|[^"\\])*"?|[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?', re.DOTALL
)
ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;]*m")
# Per-item lines the CLI prints only for solver-checked, caller-trusted results.
SOLVER_VERIFIED = re.compile(r"^\s*(?:⚖️\s+'[^']+': verified ✅|✅ Laws verified)", re.MULTILINE)

LIMITER = """
import os, resource, sys
memory, cpu, size = (int(value) for value in sys.argv[1:4])
for kind, limit in ((resource.RLIMIT_AS, memory), (resource.RLIMIT_CPU, cpu),
                    (resource.RLIMIT_FSIZE, size), (resource.RLIMIT_CORE, 0)):
    try:
        resource.setrlimit(kind, (limit, limit))
    except (ValueError, OSError):
        # macOS rejects RLIMIT_AS; every other failure stays fatal.
        if sys.platform != "darwin" or kind != resource.RLIMIT_AS:
            raise
os.execv(sys.argv[4], sys.argv[4:])
"""


def _has_import(source: str) -> bool:
    """Whether the lexer would see an ``import`` keyword, which reads files."""
    position = 0
    while position < len(source):
        skipped = SKIPPED_TOKENS.match(source, position)
        if skipped:
            position = skipped.end()
            continue
        end = position + 1
        if source[position].isalpha() or source[position] == "_":
            while end < len(source) and (source[end].isalnum() or source[end] == "_"):
                end += 1
            if source[position:end] == "import":
                return True
        position = end
    return False


def validate_source(source: object) -> str | None:
    """Return why ``source`` is not acceptable, or ``None`` when it is."""
    if not isinstance(source, str) or not source.strip():
        return "`source` must be a non-empty string"
    if "\0" in source:
        return "`source` must not contain NUL characters"
    try:
        size = len(source.encode("utf-8"))
    except UnicodeEncodeError:
        return "`source` must be valid Unicode"
    if size > MAX_SOURCE_BYTES:
        return f"`source` is larger than {MAX_SOURCE_BYTES} bytes"
    if _has_import(source):
        return "`import` is not allowed in the playground runner; use the CLI instead"
    return None


def find_mumei(explicit: str | None = None) -> str | None:
    """Explicit path, else the newest build in this checkout, else ``PATH``."""
    if explicit:
        path = Path(explicit).resolve()
        return str(path) if path.is_file() and os.access(path, os.X_OK) else None
    builds = [
        path
        for path in (REPO_ROOT / "target" / name / "mumei" for name in ("release", "debug"))
        if path.is_file()
    ]
    if builds:
        return str(max(builds, key=lambda path: path.stat().st_mtime))
    return shutil.which("mumei")


def _run_bounded(
    mumei: str,
    arguments: list[str],
    source: str,
    timeout: float,
    memory_mb: int,
    merge_stderr: bool,
) -> tuple[int | None, str]:
    """Run one verifier process in its own temporary directory.

    Returns ``(exit_code, output)``; ``exit_code`` is ``None`` on timeout.
    """
    with tempfile.TemporaryDirectory(prefix="mumei-playground-") as workdir:
        Path(workdir, SOURCE_NAME).write_text(source, encoding="utf-8")
        env = {name: os.environ[name] for name in CHILD_ENV_ALLOWLIST if name in os.environ}
        env["HOME"] = workdir
        env["NO_COLOR"] = "1"
        command = [
            sys.executable,
            "-I",
            "-c",
            LIMITER,
            str(memory_mb * 1024 * 1024),
            str(int(timeout) + 1),
            str(MAX_FILE_BYTES),
            mumei,
            *arguments,
        ]
        output_path = Path(workdir, "playground.out")
        with output_path.open("wb") as output:
            process = subprocess.Popen(
                command,
                cwd=workdir,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=output if merge_stderr else subprocess.DEVNULL,
                start_new_session=True,
            )
            try:
                exit_code: int | None = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                exit_code = None
            finally:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
                process.wait()
        with output_path.open("rb") as output:
            text = output.read(MAX_OUTPUT_BYTES).decode("utf-8", errors="replace")
    return exit_code, text


def _json_documents(text: str) -> list[dict]:
    decoder = json.JSONDecoder()
    documents = []
    position = 0
    while True:
        start = text.find("{", position)
        if start < 0:
            return documents
        try:
            document, position = decoder.raw_decode(text, start)
        except ValueError:
            return []
        documents.append(document)


def _clean_transcript(text: str) -> str:
    # These two lines point at files in the deleted temporary directory.
    skipped = ("Cross-spec report written to", "artifacts: report directory")
    lines = [
        line.rstrip()
        for line in ANSI_ESCAPE.sub("", text).splitlines()
        if not any(marker in line for marker in skipped)
    ]
    return "\n".join(lines).strip("\n")


def _atom_at_line(source: str, line: object) -> str | None:
    if not isinstance(line, int):
        return None
    head = "\n".join(source.split("\n")[:line])
    names = re.findall(r"\batom\s+([A-Za-z_][A-Za-z0-9_:]*)", head)
    return names[-1] if names else None


def _findings(source: str, documents: list[dict]) -> list[dict]:
    # `--emit structured-feedback` prints every atom's feedback before the report.
    feedback = documents[0] if documents else {}
    if len(documents) == 1:
        feedback = feedback.get("structured_feedback") or {}
    entries = feedback
    if isinstance(feedback, dict):
        entries = feedback.get("structured_feedback", [feedback])
    findings = []
    for entry in entries:
        triage = entry.get("failure_triage")
        if not triage and entry.get("status") != "verification_failed":
            continue
        triage = triage or {}
        line = (entry.get("location") or {}).get("line")
        findings.append(
            {
                "atom": _atom_at_line(source, line),
                "outcome_class": entry.get("outcome_class", "unknown"),
                "failure_type": entry.get("error_type"),
                "failed_clause": entry.get("failed_clause"),
                "category": triage.get("category"),
                "requires_human_review": bool(triage.get("requires_human_review")),
                "weakening_warning": bool(triage.get("weakening_warning")),
                "repair_candidates": [
                    {
                        "clause": candidate.get("clause"),
                        "kind": candidate.get("kind"),
                        "validation": candidate.get("validation"),
                        "review_only": bool(candidate.get("review_only")),
                        "weakens_contract": bool(candidate.get("weakens_contract")),
                    }
                    for candidate in triage.get("repair_candidates", [])
                ],
            }
        )
    return findings


def _counterexamples(transcript: str) -> list[dict]:
    found: list[dict] = []
    for line in transcript.splitlines():
        match = re.match(r"\s*counterexample inputs for '([^']+)': (.*)", line)
        if match:
            found.append({"atom": match[1], "inputs": match[2], "fidelity": None})
            continue
        match = re.match(r"\s*counterexample fidelity: (.*)", line)
        if match and found:
            found[-1]["fidelity"] = match[1]
    return found


def _first_match(pattern: str, text: str) -> str | None:
    match = re.search(pattern, text, re.MULTILINE)
    return match[1] if match else None


def undecided_result(outcome_class: str, message: str, transcript: str = "") -> dict:
    return {
        "outcome_class": outcome_class,
        "exit_code": None,
        "message": message,
        "scope_profile": [],
        "counterexamples": [],
        "findings": [],
        "established_scope": None,
        "not_established": None,
        "run_boundaries": None,
        "transcript": transcript,
    }


def project(
    source: str,
    transcript_exit: int,
    transcript: str,
    json_exit: int,
    json_output: str,
) -> dict:
    """Project one verifier run onto the fields the playground displays.

    The vocabulary follows ``assurance_rendering/v1`` (outcome class, scope,
    established / not established); it is not a rendering of an Assurance Matrix.
    Anything inconsistent is reported as undecided, never as success.
    """
    transcript = _clean_transcript(transcript)
    documents = _json_documents(json_output)
    if not documents or transcript_exit != json_exit:
        return undecided_result(
            "unknown",
            "The verifier did not produce a consistent result (it may have hit a resource limit).",
            transcript,
        )
    report = documents[-1]
    outcome = report.get("outcome_class")
    message = None
    if outcome not in OUTCOME_CLASSES or (outcome == "passed") != (json_exit == 0):
        outcome = "unknown"
    elif outcome == "passed" and not SOLVER_VERIFIED.search(transcript):
        outcome = "unknown"
        message = (
            "Nothing was verified by Z3 (no atoms, or only trusted/unverified ones), "
            "so nothing is established."
        )
    scopes = re.findall(r"\[(scope: [^\]]*)\]", transcript)
    return {
        "outcome_class": outcome,
        "exit_code": json_exit,
        "message": message,
        "scope_profile": list(dict.fromkeys(scopes)),
        "counterexamples": _counterexamples(transcript),
        "findings": _findings(source, documents),
        "established_scope": _first_match(r"^\s*scope: (.*)$", transcript),
        "not_established": _first_match(r"^\s*not established: (.*)$", transcript),
        "run_boundaries": _first_match(r"^\s*boundaries in this run: (.*)$", transcript),
        "transcript": transcript,
    }


def run_verification(
    source: str,
    mumei: str,
    timeout: float = DEFAULT_TIMEOUT_SECONDS,
    memory_mb: int = DEFAULT_MEMORY_MB,
) -> dict:
    """Verify ``source`` twice: scoped human output, then ``--json``."""
    runs = []
    for arguments, merge_stderr in (
        (["verify", SOURCE_NAME], True),
        (["verify", SOURCE_NAME, "--json", "--emit", "structured-feedback"], False),
    ):
        exit_code, output = _run_bounded(
            mumei, arguments, source, timeout, memory_mb, merge_stderr
        )
        if exit_code is None:
            return undecided_result(
                "timeout",
                f"Verification exceeded the runner's {timeout:g}s limit; nothing is established.",
            )
        runs.append((exit_code, output))
    return project(source, *runs[0], *runs[1])


class PlaygroundServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(
        self,
        port: int,
        mumei: str,
        timeout: float,
        memory_mb: int,
        allow_null_origin: bool = False,
    ):
        super().__init__((HOST, port), PlaygroundHandler)
        self.mumei = mumei
        self.verify_timeout = timeout
        self.memory_mb = memory_mb
        self.run_slots = threading.BoundedSemaphore(MAX_CONCURRENT_RUNS)
        bound = self.server_address[1]
        self.allowed_hosts = {f"{HOST}:{bound}", f"localhost:{bound}"}
        self.allowed_origins = {f"http://{host}" for host in self.allowed_hosts}
        self.allowed_origins.update(EXTRA_ORIGINS)
        # "null" is sent by file:// pages, but also by any site's sandboxed iframe.
        if allow_null_origin:
            self.allowed_origins.add("null")


class PlaygroundHandler(BaseHTTPRequestHandler):
    server: PlaygroundServer
    timeout = 10
    server_version = "mumei-playground"
    sys_version = ""

    def log_message(self, format: str, *args: object) -> None:
        # Request lines only reach the log through log_request below.
        pass

    def log_request(self, code: object = "-", size: object = "-") -> None:
        path = self.path.split("?", 1)[0] if getattr(self, "path", None) else "-"
        routes = (*STATIC_FILES, "/api/health", "/api/verify")
        known = path if path in routes else "(other)"
        print(f"{self.command} {known!r} {int(code)}", file=sys.stderr)

    def _send(self, status: int, body: bytes, content_type: str) -> None:
        self.send_response(status)
        origin = self.headers.get("Origin")
        if origin in self.server.allowed_origins:
            self.send_header("Access-Control-Allow-Origin", origin)
            self.send_header("Vary", "Origin")
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        self.wfile.write(body)

    def _send_json(self, status: int, payload: dict) -> None:
        self._send(status, json.dumps(payload).encode("utf-8"), "application/json")

    def _refused(self) -> bool:
        """Reject DNS-rebinding hosts and foreign browser origins."""
        origin = self.headers.get("Origin")
        if self.headers.get("Host") not in self.server.allowed_hosts:
            self._send_json(403, {"error": "unexpected Host header"})
            return True
        if origin is not None and origin not in self.server.allowed_origins:
            self._send_json(403, {"error": "origin not allowed"})
            return True
        return False

    def do_OPTIONS(self) -> None:
        if self._refused():
            return
        self.send_response(204)
        origin = self.headers.get("Origin")
        if origin:
            self.send_header("Access-Control-Allow-Origin", origin)
            self.send_header("Vary", "Origin")
        self.send_header("Access-Control-Allow-Methods", "GET, POST")
        self.send_header("Access-Control-Allow-Headers", "Content-Type")
        self.send_header("Access-Control-Allow-Private-Network", "true")
        self.end_headers()

    def do_GET(self) -> None:
        if self._refused():
            return
        path = self.path.split("?", 1)[0]
        if path == "/api/health":
            self._send_json(200, {"service": "mumei-playground-runner"})
        elif path in STATIC_FILES:
            name, content_type = STATIC_FILES[path]
            self._send(200, (PLAYGROUND_DIR / name).read_bytes(), content_type)
        else:
            self._send_json(404, {"error": "not found"})

    def do_POST(self) -> None:
        if self._refused():
            return
        if self.path != "/api/verify":
            self._send_json(404, {"error": "not found"})
            return
        content_type = self.headers.get("Content-Type", "").split(";")[0].strip().lower()
        if content_type != "application/json":
            self._send_json(415, {"error": "Content-Type must be application/json"})
            return
        length = self.headers.get("Content-Length", "")
        if self.headers.get("Transfer-Encoding") or not re.fullmatch(r"[0-9]{1,9}", length):
            self._send_json(411, {"error": "a Content-Length is required"})
            return
        if int(length) > MAX_REQUEST_BYTES:
            self._send_json(413, {"error": f"request is larger than {MAX_REQUEST_BYTES} bytes"})
            return
        try:
            payload = json.loads(self.rfile.read(int(length)).decode("utf-8"))
        except (ValueError, RecursionError):
            self._send_json(400, {"error": "request body must be UTF-8 JSON"})
            return
        if not isinstance(payload, dict) or set(payload) != {"source"}:
            self._send_json(400, {"error": 'expected exactly {"source": "..."}'})
            return
        problem = validate_source(payload["source"])
        if problem:
            self._send_json(400, {"error": problem})
            return
        if not self.server.run_slots.acquire(blocking=False):
            self._send_json(429, {"error": "the runner is busy; retry shortly"})
            return
        try:
            result = run_verification(
                payload["source"],
                self.server.mumei,
                self.server.verify_timeout,
                self.server.memory_mb,
            )
        except OSError:
            self._send_json(500, {"error": "the runner could not start the verifier"})
            return
        finally:
            self.server.run_slots.release()
        self._send_json(200, result)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--mumei", help="path to the mumei binary")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT_SECONDS,
                        help="seconds per verifier process (default: %(default)s)")
    parser.add_argument("--memory-mb", type=int, default=DEFAULT_MEMORY_MB,
                        help="address-space limit per verifier process (default: %(default)s)")
    parser.add_argument("--allow-null-origin", action="store_true",
                        help="accept `Origin: null` (file:// pages, and any sandboxed iframe)")
    args = parser.parse_args(argv)
    if os.name != "posix":
        print("The playground runner needs Linux or macOS to bound memory.", file=sys.stderr)
        return 1
    if not 0 < args.timeout <= 120 or args.memory_mb < MIN_MEMORY_MB:
        parser.error(
            f"--timeout must be in (0, 120] and --memory-mb at least {MIN_MEMORY_MB}"
        )
    mumei = find_mumei(args.mumei)
    if mumei is None:
        print("mumei binary not found; build it or pass --mumei.", file=sys.stderr)
        return 1
    with PlaygroundServer(
        args.port, mumei, args.timeout, args.memory_mb, args.allow_null_origin
    ) as server:
        print(f"Using {mumei}")
        print(f"Playground: http://{HOST}:{server.server_address[1]}/  (Ctrl+C to stop)")
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
