"""Checks for the browser playground and its optional local runner.

Tests that need a ``mumei`` binary skip without one, unless
``PLAYGROUND_REQUIRE_VERIFIER=1``. After a deliberate verifier-output change,
refresh the static snapshots with ``python3 tests/test_playground.py --refresh``.
"""

from __future__ import annotations

import http.client
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from html.parser import HTMLParser
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import playground_local_server as runner  # noqa: E402

PRESETS_PATH = ROOT / "docs" / "playground" / "presets.json"
INDEX_PATH = ROOT / "docs" / "playground" / "index.html"
EMBEDDED = re.compile(
    r'(<script id="presets-data" type="application/json">\n)(.*?)(\n</script>)', re.DOTALL
)

PRESETS = json.loads(PRESETS_PATH.read_text(encoding="utf-8"))
VARIANTS = [
    pytest.param(preset["id"], name, variant, id=f"{preset['id']}-{name}")
    for preset in PRESETS["presets"]
    for name, variant in preset["variants"].items()
]
EXPECTED = {
    ("withdraw", "refuted"): (1, "refuted"),
    ("safe_div", "refuted"): (1, "refuted"),
    ("clamp", "refuted"): (1, "refuted"),
    ("contradictory_spec", "refuted"): (1, "contradictory_spec"),
    ("bounded_counter", "refuted"): (1, "refuted"),
    ("semaphore", "refuted"): (1, "refuted"),
}


@pytest.fixture(scope="module")
def mumei() -> str:
    binary = runner.find_mumei()
    if binary is None:
        if os.environ.get("PLAYGROUND_REQUIRE_VERIFIER") == "1":
            pytest.fail("mumei binary not found")
        pytest.skip("mumei binary not built")
    return binary


def tutorial_block(path: Path, name: str) -> str:
    text = path.read_text(encoding="utf-8")
    match = re.search(
        rf"<!-- mumei-verify: {re.escape(name)} [^>]*-->\n```mumei\n(.*?)```", text, re.DOTALL
    )
    assert match, f"{name} is not a verified block in {path}"
    return match[1]


def test_presets_cover_both_beachheads():
    assert PRESETS["schema"] == "mumei.playground-presets/v1"
    ids = [preset["id"] for preset in PRESETS["presets"]]
    assert ids == [
        "withdraw",
        "safe_div",
        "clamp",
        "contradictory_spec",
        "bounded_counter",
        "semaphore",
    ]
    for preset in PRESETS["presets"]:
        assert set(preset) == {"id", "title", "summary", "variants"}
        assert list(preset["variants"]) == ["refuted", "repaired"]


@pytest.mark.parametrize(("preset_id", "name", "variant"), VARIANTS)
def test_preset_schema_and_source_freshness(preset_id, name, variant):
    assert set(variant) == {
        "label",
        "source_path",
        "source",
        "established",
        "not_established",
        "result",
    }
    path, _, block = variant["source_path"].partition("#")
    expected = tutorial_block(ROOT / path, block) if block else (ROOT / path).read_text("utf-8")
    assert variant["source"] == expected
    assert runner.validate_source(variant["source"]) is None
    result = variant["result"]
    assert set(result) == set(runner.undecided_result("unknown", ""))
    assert (result["exit_code"], result["outcome_class"]) == EXPECTED.get(
        (preset_id, name), (0, "passed")
    )
    assert result["not_established"]


@pytest.mark.parametrize(("preset_id", "name", "variant"), VARIANTS)
def test_preset_snapshot_matches_verifier(preset_id, name, variant, mumei):
    assert runner.run_verification(variant["source"], mumei) == variant["result"]


def test_weakening_candidates_are_flagged_in_snapshots():
    presets = {preset["id"]: preset for preset in PRESETS["presets"]}
    for preset_id in ("bounded_counter", "semaphore"):
        result = presets[preset_id]["variants"]["refuted"]["result"]
        candidates = [c for f in result["findings"] for c in f["repair_candidates"]]
        assert candidates and all(c["review_only"] and c["weakens_contract"] for c in candidates)
        assert "[review-only, weakens contract]" in result["transcript"]


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids: list[str] = []
        self.external: list[str] = []

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        if "id" in attributes:
            self.ids.append(attributes["id"])
        if tag in {"script", "img", "iframe", "link"}:
            self.external += [attributes[key] for key in ("src", "href") if key in attributes]


def test_static_page_is_self_contained():
    html = INDEX_PATH.read_text(encoding="utf-8")
    page = Page()
    page.feed(html)
    assert len(page.ids) == len(set(page.ids))
    assert page.external == []
    assert set(re.findall(r'\$\("([a-z-]+)"\)', html)) <= set(page.ids)
    assert not re.search(r"innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(", html)
    assert "Content-Security-Policy" in html
    for wording in ("Static snapshot", "Live local result", "What is NOT established"):
        assert wording in html
    embedded = EMBEDDED.search(html)
    assert embedded and json.loads(embedded[2]) == PRESETS


@pytest.mark.skipif(shutil.which("node") is None, reason="node is not installed")
def test_url_hash_codec_round_trip():
    codec = re.search(
        r'<script id="codec">\n(.*?)</script>', INDEX_PATH.read_text("utf-8"), re.DOTALL
    )[1]
    samples = [
        PRESETS["presets"][0]["variants"]["refuted"]["source"],
        "// 日本語 ✓ <script>\"'#%&+/=?\natom a() -> i64\n",
        "",
    ]
    program = codec + """
const samples = JSON.parse(process.argv[1]);
const out = {
  encoded: samples.map((s) => PlaygroundCodec.encodeSource(s)),
  decoded: samples.map((s) => PlaygroundCodec.parseHash("#code=" + PlaygroundCodec.encodeSource(s)).source),
  bad: ["#code=***", "#code=_w", "#code=" + "A".repeat(30000), "#nonsense"]
    .map((h) => PlaygroundCodec.parseHash(h)),
  big: PlaygroundCodec.encodeSource("x".repeat(16385)),
  empty: PlaygroundCodec.parseHash(""),
  shared: ["file:///tmp/index.html", "http://127.0.0.1:8765/?port=9#code=YQ",
           "http://localhost:8000/docs/playground/#code=YQ", "https://example.org/p/#code=YQ"]
    .map((u) => PlaygroundCodec.shareUrl(u.includes("#") ? u : u + "#code=YQ")),
};
console.log(JSON.stringify(out));
"""
    out = json.loads(
        subprocess.check_output(["node", "-e", program, json.dumps(samples)], text=True)
    )
    assert out["decoded"] == samples
    assert all(re.fullmatch(r"[A-Za-z0-9_-]*", value) for value in out["encoded"])
    assert out["bad"] == [{"invalid": True}] * 4
    assert out["big"] is None
    assert out["empty"] == {}
    public = "https://mumei-lang.github.io/mumei/docs/playground/#code=YQ"
    assert out["shared"] == [public] * 3 + ["https://example.org/p/#code=YQ"]


@pytest.mark.parametrize(
    "source",
    [
        None,
        7,
        "",
        "  \n",
        "a\0b",
        "\ud800",
        "x" * (runner.MAX_SOURCE_BYTES + 1),
        'import "/etc/hosts";',
        'import// c\n"x";',
        '1import "x";',
        'é import "x" as y;',
        '²import "x";',
        '1.5e+3import "x";',
        '"a // b" import "x";',
        '"\\"" import "x";',
        '// c\r\nimport "x";',
        'x / import "x";',
    ],
)
def test_validate_source_rejects(source):
    assert runner.validate_source(source)


@pytest.mark.parametrize(
    "source",
    [
        "atom important(imported: i64) -> i64",
        "atom prepare_import(x: i64) -> i64",
        "atom a() -> i64 // import data first",
        'atom a() -> i64 requires: "import \\" import" == "";',
    ],
)
def test_validate_source_accepts_non_keyword_import(source):
    assert runner.validate_source(source) is None


def fake_mumei(tmp_path: Path, body: str) -> str:
    script = tmp_path / "mumei"
    script.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    script.chmod(0o755)
    return str(script)


@contextmanager
def serving(mumei_path: str, **options):
    server = runner.PlaygroundServer(
        0,
        mumei_path,
        options.get("timeout", 5),
        options.get("memory_mb", 1024),
        options.get("allow_null_origin", False),
    )
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server
    finally:
        server.shutdown()
        server.server_close()


def request(server, method, path, body=None, headers=None, host=None):
    port = server.server_address[1]
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    connection.putrequest(method, path, skip_host=True)
    connection.putheader("Host", host or f"127.0.0.1:{port}")
    headers = dict(headers or {})
    if body is not None:
        headers.setdefault("Content-Type", "application/json")
        headers.setdefault("Content-Length", str(len(body)))
    for key, value in headers.items():
        connection.putheader(key, value)
    connection.endheaders()
    if body is not None:
        connection.send(body)
    response = connection.getresponse()
    data = response.read()
    connection.close()
    return response.status, dict(response.getheaders()), data


def post(server, source, **kwargs):
    return request(
        server, "POST", "/api/verify", json.dumps({"source": source}).encode(), **kwargs
    )


def test_server_binds_loopback_only_and_serves_fixed_files(tmp_path):
    with serving(fake_mumei(tmp_path, "")) as server:
        assert server.server_address[0] == "127.0.0.1"
        assert request(server, "GET", "/")[2] == INDEX_PATH.read_bytes()
        assert request(server, "GET", "/presets.json")[2] == PRESETS_PATH.read_bytes()
        for path in ("/../../Cargo.toml", "/%2e%2e/Cargo.toml", "/index.html/..", "//etc/hosts"):
            assert request(server, "GET", path)[0] == 404, path
        assert b"mumei-playground-runner" in request(server, "GET", "/api/health")[2]
    with pytest.raises(SystemExit):
        runner.main(["--host", "0.0.0.0"])


def test_server_checks_host_and_origin(tmp_path):
    with serving(fake_mumei(tmp_path, "")) as server:
        port = server.server_address[1]
        assert request(server, "GET", "/api/health", host="attacker.example")[0] == 403
        assert post(server, "x", headers={"Origin": "https://attacker.example"})[0] == 403
        assert post(server, "x", host=f"attacker.example:{port}")[0] == 403
        for origin in (f"http://localhost:{port}", "https://mumei-lang.github.io"):
            status, headers, _ = request(
                server, "OPTIONS", "/api/verify", headers={"Origin": origin}
            )
            assert status == 204
            assert headers["Access-Control-Allow-Origin"] == origin


@pytest.mark.parametrize("allowed", [False, True])
def test_null_origin_is_opt_in(tmp_path, allowed):
    with serving(fake_mumei(tmp_path, ""), allow_null_origin=allowed) as server:
        headers = {"Origin": "null"}
        preflight = request(server, "OPTIONS", "/api/verify", headers=headers)
        assert preflight[0] == (204 if allowed else 403)
        assert ("Access-Control-Allow-Origin" in preflight[1]) is allowed
        assert post(server, "x", headers=headers)[0] == (200 if allowed else 403)


def test_server_validates_requests(tmp_path):
    with serving(fake_mumei(tmp_path, "raise SystemExit(9)")) as server:
        def status(body, **headers):
            return request(server, "POST", "/api/verify", body, headers)[0]

        assert status(b'{"source":"x"}', **{"Content-Type": "text/plain"}) == 415
        assert status(b"{", **{"Content-Length": "abc"}) == 411
        assert status(b"", **{"Transfer-Encoding": "chunked"}) == 411
        assert status(None) == 415
        assert status(b"", **{"Content-Length": str(runner.MAX_REQUEST_BYTES + 1)}) == 413
        assert status(b"not json") == 400
        assert status(b"[]") == 400
        assert status(b'{"source":"x","args":["--output","/tmp/x"]}') == 400
        assert post(server, 'import "/etc/hosts";')[0] == 400
        assert request(server, "POST", "/api/other", b"{}")[0] == 404


def test_server_limits_concurrent_runs(tmp_path):
    with serving(fake_mumei(tmp_path, "")) as server:
        for _ in range(runner.MAX_CONCURRENT_RUNS):
            server.run_slots.acquire()
        assert post(server, "x")[0] == 429


def test_runner_times_out_and_does_not_log_source(tmp_path, capfd):
    sentinel = "FAKE_SENTINEL_VALUE_1234"
    mumei_path = fake_mumei(tmp_path, "import time\ntime.sleep(30)")
    with serving(mumei_path, timeout=1) as server:
        started = time.monotonic()
        status, _, body = post(server, sentinel)
        assert time.monotonic() - started < 15
        request(server, "GET", f"/{sentinel}?q={sentinel}")
    assert status == 200
    assert json.loads(body)["outcome_class"] == "timeout"
    captured = capfd.readouterr()
    assert sentinel not in captured.out + captured.err


@pytest.mark.skipif(sys.platform != "linux", reason="RLIMIT_AS is enforced on Linux")
def test_runner_bounds_memory_and_child_environment(tmp_path, monkeypatch):
    monkeypatch.setenv("FAKE_PLAYGROUND_TOKEN", "FAKE_SENTINEL_VALUE_1234")
    body = (
        "import os\nprint('token', os.environ.get('FAKE_PLAYGROUND_TOKEN'))\n"
        "print('home', os.environ['HOME'] == os.getcwd())\n"
        "bytearray(2 * 1024 ** 3)\nprint('allocated')\n"
    )
    result = runner.run_verification("x", fake_mumei(tmp_path, body), timeout=20, memory_mb=512)
    assert result["outcome_class"] == "unknown"
    assert "token None" in result["transcript"]
    assert "home True" in result["transcript"]
    assert "MemoryError" in result["transcript"]
    assert "allocated" not in result["transcript"].splitlines()


@pytest.mark.parametrize(
    ("exit_code", "outcome"), [(1, "passed"), (0, "refuted"), (0, "proven_forever")]
)
def test_projection_fails_closed(exit_code, outcome):
    report = json.dumps({"outcome_class": outcome})
    assert runner.project("x", exit_code, "", exit_code, report)["outcome_class"] == "unknown"


@pytest.mark.parametrize("level", ["trusted", "unverified"])
def test_runs_without_z3_verification_are_not_passed(mumei, level):
    atom = "atom t(x: i64) -> i64\n    requires: true;\n    ensures: result == x;\n    body: x;\n"
    result = runner.run_verification(f"{level} {atom}", mumei)
    assert (result["outcome_class"], result["exit_code"]) == ("unknown", 0)
    assert "Nothing was verified by Z3" in result["message"]
    mixed = runner.run_verification(f"{level} {atom}" + atom.replace("atom t", "atom v"), mumei)
    assert mixed["outcome_class"] == "passed"
    assert mixed["run_boundaries"]


def test_live_runner_reports_every_atom_and_boundaries(mumei):
    failing = "atom {}(x: i64) -> i64\n    requires: true;\n    ensures: result > x;\n    body: x;\n"
    with serving(mumei, timeout=30, memory_mb=2048) as server:
        both = json.loads(post(server, failing.format("a") + failing.format("b"))[2])
        assert [finding["atom"] for finding in both["findings"]] == ["a", "b"]
        assert [c["atom"] for c in both["counterexamples"]] == ["a", "b"]
        trusted = json.loads(post(server, "trusted " + failing.format("t"))[2])
        assert trusted["run_boundaries"] == "1 trusted"
        empty = json.loads(post(server, "// nothing here\n")[2])
        assert empty["outcome_class"] == "unknown"
        garbage = json.loads(post(server, "hello world\n")[2])
        assert (garbage["outcome_class"], garbage["exit_code"]) == ("encoding_error", 4)


def test_memory_floor_is_enforced(capsys):
    with pytest.raises(SystemExit):
        runner.main(["--memory-mb", str(runner.MIN_MEMORY_MB - 1)])
    assert f"at least {runner.MIN_MEMORY_MB}" in capsys.readouterr().err


@pytest.mark.parametrize(("preset_id", "name", "variant"), VARIANTS)
def test_verifier_runs_at_the_memory_floor(preset_id, name, variant, mumei):
    result = runner.run_verification(
        variant["source"], mumei, memory_mb=runner.MIN_MEMORY_MB
    )
    assert result == variant["result"]


def refresh() -> None:
    binary = runner.find_mumei()
    if binary is None:
        raise SystemExit("mumei binary not found; build it first")
    for preset in PRESETS["presets"]:
        for variant in preset["variants"].values():
            path, _, block = variant["source_path"].partition("#")
            variant["source"] = (
                tutorial_block(ROOT / path, block) if block else (ROOT / path).read_text("utf-8")
            )
            variant["result"] = runner.run_verification(variant["source"], binary)
    text = json.dumps(PRESETS, indent=2, ensure_ascii=False)
    PRESETS_PATH.write_text(text + "\n", encoding="utf-8")
    safe = text.replace("</", "<\\/")
    html = INDEX_PATH.read_text(encoding="utf-8")
    INDEX_PATH.write_text(
        EMBEDDED.sub(lambda match: match[1] + safe + match[3], html), encoding="utf-8"
    )


if __name__ == "__main__":
    if sys.argv[1:] != ["--refresh"]:
        raise SystemExit("usage: python3 tests/test_playground.py --refresh")
    refresh()
