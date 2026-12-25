#!/usr/bin/env python3
"""Generate/check the mumei repo-local static option surface mapping."""

from __future__ import annotations

import argparse
import ast
import json
import re
import sys
from pathlib import Path

import check_mcp_tool_contract

ROOT = Path(__file__).resolve().parents[1]
CLAP_INVENTORY = ROOT / "inventory/mumei-clap-surfaces.json"
ANNOTATIONS = ROOT / "inventory/mumei-option-annotations.v1.json"
OUTPUT = ROOT / "inventory/mumei-option-surface-mapping.v1.json"
HUMAN_OUTPUT = ROOT / "docs/OPTION_SURFACE_MAPPING.md"
ENV_REGISTRY = ROOT / "src/env_registry.rs"
MANIFEST_RS = ROOT / "mumei-core/src/manifest.rs"
MCP_SERVER = ROOT / "mcp_server.py"

MAPPING_SCHEMA_VERSION = "mumei.option-surface-mapping/v1"
MAPPING_REVISION = "2026-12-20.3"
TAXONOMY_REVISION = "2026-12-20"
CAPABILITY_REVISION = "2026-12-20"


def load_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def snake(value: str) -> str:
    return value.replace("-", "_").replace(" ", "_")


def cli_canonical(command_path: str, leaf: str | None = None) -> str:
    parts = ["mumei", "cli"]
    if command_path:
        parts.extend(snake(part) for part in command_path.split())
    else:
        parts.append("root")
    if leaf is not None:
        parts.append(snake(leaf))
    return ".".join(parts)


def spellings_for_argument(arg: dict) -> tuple[str, list[str], list[str]]:
    if arg["kind"] == "positional":
        spelling = arg.get("value_name") or arg["id"].upper()
        return spelling, [spelling], []
    spellings: list[str] = []
    if arg.get("long"):
        spellings.append(f"--{arg['long']}")
    if arg.get("short"):
        spellings.append(f"-{arg['short']}")
    for alias in arg.get("long_aliases", []):
        spellings.append(f"--{alias}")
    for alias in arg.get("short_aliases", []):
        spellings.append(f"-{alias}")
    if not spellings:
        spellings.append(arg["id"])
    primary = spellings[0]
    aliases = spellings[1:]
    return primary, spellings, aliases


def default_row(
    *,
    surface_id: str,
    canonical_id: str,
    surface_kind: str,
    spelling: str,
    surface_spellings: list[str],
    source_kind: str,
    source_detail: str,
) -> dict:
    return {
        "surface_id": surface_id,
        "canonical_id": canonical_id,
        "surface_kind": surface_kind,
        "spelling": spelling,
        "surface_spellings": surface_spellings,
        "aliases": surface_spellings[1:],
        "lifecycle_state": "active",
        "stability_state": "stable",
        "inventory_state": "inventoried",
        "capabilities": [],
        "effect_facets": ["operational.general"],
        "evidence_identity_roles": ["operational_only"],
        "applicability": {
            "state": "conditionally_applicable",
            "condition": "static surface existence; verify --proof-cert emits runtime provenance via mumei.runtime-effective-configuration/v1",
            "applicable_capabilities": [],
            "not_applicable_capabilities": [],
        },
        "provenance_kinds": [],
        "secret_value_policy": "not_sensitive",
        "source": {"kind": source_kind, "detail": source_detail},
    }


def cli_rows(clap_inventory: dict) -> list[dict]:
    rows = []
    for command in clap_inventory["commands"]:
        path = command["path"]
        command_canonical = cli_canonical(path)
        command_spelling = "mumei" if not path else f"mumei {path}"
        rows.append(
            default_row(
                surface_id=f"cli:{path or '<root>'}",
                canonical_id=command_canonical,
                surface_kind="cli_command",
                spelling=command_spelling,
                surface_spellings=[command_spelling],
                source_kind="clap_introspection",
                source_detail=f"command {path or '<root>'}",
            )
            | {
                "command_path": path,
                "provenance_kinds": ["explicit_cli"],
            }
        )
        for arg in command["arguments"]:
            canonical = cli_canonical(path, arg["id"])
            primary, spellings, _aliases = spellings_for_argument(arg)
            rows.append(
                default_row(
                    surface_id=f"cli:{path or '<root>'}:{arg['kind']}:{arg['id']}",
                    canonical_id=canonical,
                    surface_kind=f"cli_{arg['kind']}",
                    spelling=primary,
                    surface_spellings=spellings,
                    source_kind="clap_introspection",
                    source_detail=f"{path or '<root>'} {arg['id']}",
                )
                | {
                    "command_path": path,
                    "provenance_kinds": ["explicit_cli"],
                    "value_shape": {
                        "required": arg["required"],
                        "takes_value": arg["takes_value"],
                        "action": arg["action"],
                        "default_values": arg["default_values"],
                        "possible_values": arg["possible_values"],
                    },
                }
            )
    return rows


def _env_entry_blocks(text: str) -> list[str]:
    try:
        start = text.index("pub(crate) const ENV_VARS")
    except ValueError as exc:
        raise ValueError("env registry ENV_VARS declaration missing") from exc
    end = text.find("\n];", start)
    if end == -1:
        raise ValueError("env registry ENV_VARS array terminator missing")
    blocks = []
    index = start
    while True:
        match = re.search(r"EnvVar \{", text[index:end])
        if match is None:
            return blocks
        entry_start = index + match.end()
        depth = 1
        cursor = entry_start
        while cursor < len(text) and depth:
            if text[cursor] == "{":
                depth += 1
            elif text[cursor] == "}":
                depth -= 1
            cursor += 1
        if depth:
            raise ValueError("unterminated EnvVar entry in env registry")
        blocks.append(text[entry_start : cursor - 1])
        index = cursor


def _env_field(block: str, field: str) -> str:
    if field == "sensitive":
        pattern = r"\bsensitive:\s*(true|false)\b"
    else:
        pattern = rf"\b{field}:\s*\"((?:\\.|[^\"\\])*)\""
    match = re.search(pattern, block)
    if match is None:
        raise ValueError(f"env registry field missing or non-literal: {field}")
    return match.group(1)


def _unescape_rust_string(value: str) -> str:
    output = []
    index = 0
    simple_escapes = {
        "n": "\n",
        "r": "\r",
        "t": "\t",
        "\\": "\\",
        '"': '"',
        "0": "\0",
    }
    while index < len(value):
        char = value[index]
        if char != "\\":
            output.append(char)
            index += 1
            continue
        if index + 1 >= len(value):
            raise ValueError("unterminated Rust string escape in env registry")
        escaped = value[index + 1]
        if escaped in simple_escapes:
            output.append(simple_escapes[escaped])
            index += 2
            continue
        if escaped == "x":
            digits = value[index + 2 : index + 4]
            if len(digits) != 2 or not re.fullmatch(r"[0-9a-fA-F]{2}", digits):
                raise ValueError("malformed Rust byte escape in env registry")
            output.append(chr(int(digits, 16)))
            index += 4
            continue
        if escaped == "u":
            end = value.find("}", index + 3)
            if not value.startswith("{", index + 2) or end == -1:
                raise ValueError("malformed Rust unicode escape in env registry")
            digits = value[index + 3 : end]
            if not re.fullmatch(r"[0-9a-fA-F]{1,6}", digits):
                raise ValueError("malformed Rust unicode escape in env registry")
            codepoint = int(digits, 16)
            if codepoint > 0x10FFFF or 0xD800 <= codepoint <= 0xDFFF:
                raise ValueError("non-scalar Rust unicode escape in env registry")
            output.append(chr(codepoint))
            index = end + 1
            continue
        if escaped == "\n":
            index += 2
            while index < len(value) and value[index].isspace():
                index += 1
            continue
        raise ValueError(f"unsupported Rust string escape in env registry: \\{escaped}")
    return "".join(output)


def env_rows() -> list[dict]:
    text = ENV_REGISTRY.read_text(encoding="utf-8")
    entries = _env_entry_blocks(text)
    rows = []
    for block in entries:
        sensitive = _env_field(block, "sensitive")
        name = _env_field(block, "name")
        category = _env_field(block, "category")
        default = _unescape_rust_string(_env_field(block, "default"))
        description = _unescape_rust_string(_env_field(block, "description"))
        rows.append(
            default_row(
                surface_id=f"env:{name}",
                canonical_id=f"mumei.env.{name}",
                surface_kind="environment_variable",
                spelling=name,
                surface_spellings=[name],
                source_kind="env_registry",
                source_detail="src/env_registry.rs",
            )
            | {
                "provenance_kinds": ["environment"],
                "secret_value_policy": "redacted"
                if sensitive == "true"
                else "not_sensitive",
                "env_registry": {
                    "category": category,
                    "default": default,
                    "sensitive": sensitive == "true",
                    "description": description,
                },
            }
        )
    return rows


def _struct_blocks(text: str) -> dict[str, str]:
    blocks = {}
    for match in re.finditer(r"pub struct (\w+) \{", text):
        name = match.group(1)
        start = match.end()
        depth = 1
        index = start
        while index < len(text) and depth:
            if text[index] == "{":
                depth += 1
            elif text[index] == "}":
                depth -= 1
            index += 1
        blocks[name] = text[start : index - 1]
    return blocks


def _fields(block: str) -> list[str]:
    return re.findall(r"pub (\w+):", block)


def config_key_rows() -> list[dict]:
    text = MANIFEST_RS.read_text(encoding="utf-8")
    blocks = _struct_blocks(text)
    specs = {
        "package": ("Package", ""),
        "build": ("BuildConfig", "build"),
        "proof": ("ProofConfig", "proof"),
        "verify": ("VerifyConfig", "verify"),
        "effects": ("EffectsConfig", "effects"),
        "registry": ("RegistryConfig", "registry"),
        "charter": ("CharterConfig", "charter"),
    }
    keys = []
    for prefix, (struct, base) in specs.items():
        if struct not in blocks:
            raise ValueError(f"manifest struct missing: {struct}")
        for field in _fields(blocks[struct]):
            keys.append(f"{base or prefix}.{field}")
    dependency_keys = ["dependencies"] + [
        f"dependencies.*.{field}"
        for field in _fields(blocks.get("DependencyDetail", ""))
    ]
    keys.extend(dependency_keys)
    rows = []
    for key in keys:
        rows.append(
            default_row(
                surface_id=f"config:{key}",
                canonical_id=f"mumei.config.{key.replace('.*.', '.dynamic.')}",
                surface_kind="config_key",
                spelling=key,
                surface_spellings=[key],
                source_kind="manifest_parser_surface",
                source_detail="mumei-core/src/manifest.rs",
            )
            | {"provenance_kinds": ["config_file"]}
        )
    return rows


def split_parameters(signature: str) -> list[dict[str, str | None]]:
    if not signature.strip():
        return []
    try:
        module = ast.parse(f"def __mumei_tool({signature}):\n    pass")
    except SyntaxError as exc:
        raise ValueError(
            f"MCP tool signature is not parseable Python: {signature}"
        ) from exc
    function = module.body[0]
    if not isinstance(function, ast.FunctionDef):
        raise TypeError("MCP tool signature did not parse as a function")

    parameters = []

    def add_parameter(arg: ast.arg, default: ast.expr | None) -> None:
        parameters.append(
            {
                "name": arg.arg,
                "annotation": ast.unparse(arg.annotation) if arg.annotation else "",
                "default": ast.unparse(default) if default is not None else None,
            }
        )

    positional = function.args.posonlyargs + function.args.args
    positional_defaults = [None] * (len(positional) - len(function.args.defaults))
    positional_defaults.extend(function.args.defaults)
    for arg, default in zip(positional, positional_defaults, strict=True):
        add_parameter(arg, default)
    if function.args.vararg:
        add_parameter(function.args.vararg, None)
    for arg, default in zip(
        function.args.kwonlyargs, function.args.kw_defaults, strict=True
    ):
        add_parameter(arg, default)
    if function.args.kwarg:
        add_parameter(function.args.kwarg, None)
    return parameters


def mcp_rows() -> list[dict]:
    tools = check_mcp_tool_contract.extract_tools(
        MCP_SERVER.read_text(encoding="utf-8")
    )
    rows = []
    for tool in sorted(tools):
        rows.append(
            default_row(
                surface_id=f"mcp:{tool}",
                canonical_id=f"mumei.mcp.{tool}",
                surface_kind="mcp_tool",
                spelling=tool,
                surface_spellings=[tool],
                source_kind="mcp_ast_signature",
                source_detail="mcp_server.py",
            )
            | {"provenance_kinds": ["explicit_mcp"]}
        )
        for parameter in split_parameters(tools[tool]):
            name = parameter["name"]
            annotation = parameter["annotation"]
            default = parameter["default"]
            rows.append(
                default_row(
                    surface_id=f"mcp:{tool}:parameter:{name}",
                    canonical_id=f"mumei.mcp.{tool}.{name}",
                    surface_kind="mcp_parameter",
                    spelling=name,
                    surface_spellings=[name],
                    source_kind="mcp_ast_signature",
                    source_detail=f"{tool} signature",
                )
                | {
                    "provenance_kinds": ["explicit_mcp"],
                    "value_shape": {"annotation": annotation, "default": default},
                }
            )
    return rows


def apply_annotations(rows: list[dict], annotations: dict) -> list[dict]:
    by_id = {row["canonical_id"]: row for row in rows}
    unknown = sorted(set(annotations["annotations"]) - set(by_id))
    if unknown:
        raise ValueError(
            f"annotation targets missing from generated inventory: {unknown}"
        )
    for canonical_id, annotation in annotations["annotations"].items():
        row = by_id[canonical_id]
        for key, value in annotation.items():
            if key == "applicability":
                row[key] = row[key] | value
            else:
                row[key] = value
    return rows


def verify_profile_expansions() -> dict[str, list[str]]:
    text = (ROOT / "src/commands/verify.rs").read_text(encoding="utf-8")
    expansions = {}
    for profile in ["Strict", "Audit"]:
        match = re.search(
            rf"Self::{profile} => &\[(.*?)\]",
            text,
            flags=re.DOTALL,
        )
        if match is None:
            raise ValueError(f"verify profile enabled_flags block missing: {profile}")
        flags = re.findall(r'"--([a-z0-9-]+)"', match.group(1))
        if not flags:
            raise ValueError(f"verify profile enabled_flags empty: {profile}")
        expansions[profile.lower()] = [
            f"mumei.cli.verify.{snake(flag)}" for flag in flags
        ]
    return expansions


def build_mapping() -> dict:
    clap_inventory = load_json(CLAP_INVENTORY)
    annotations = load_json(ANNOTATIONS)
    rows = cli_rows(clap_inventory) + env_rows() + config_key_rows() + mcp_rows()
    rows = apply_annotations(rows, annotations)
    expansions = verify_profile_expansions()
    expanded_ids = {expanded for ids in expansions.values() for expanded in ids}
    for row in rows:
        if row["canonical_id"] == "mumei.cli.verify.profile":
            row["profile_expansions"] = expansions
        if (
            row["canonical_id"] in expanded_ids
            and "profile_expansion" not in row["provenance_kinds"]
        ):
            row["provenance_kinds"].append("profile_expansion")
    return {
        "schema_version": MAPPING_SCHEMA_VERSION,
        "mapping_revision": MAPPING_REVISION,
        "producer_repo": "mumei-lang/mumei",
        "taxonomy_ref": {
            "schema_version": "mumei.option-taxonomy/v1",
            "taxonomy_revision": TAXONOMY_REVISION,
            "path": "conformance/option-taxonomy.v1.json",
        },
        "capability_contract_ref": {
            "schema_version": "mumei.capability-contract/v1",
            "contract_revision": CAPABILITY_REVISION,
            "path": "conformance/capability-contract.v1.json",
        },
        "generated_by": "scripts/generate_option_surface_mapping.py",
        "canonical_id_compatibility": compatibility_projection(rows),
        "generation_inputs": [
            {
                "kind": "clap_introspection",
                "path": "inventory/mumei-clap-surfaces.json",
            },
            {"kind": "env_registry", "path": "src/env_registry.rs"},
            {"kind": "mcp_ast_signature", "path": "mcp_server.py"},
            {"kind": "manifest_parser_surface", "path": "mumei-core/src/manifest.rs"},
            {"kind": "verify_profile_source", "path": "src/commands/verify.rs"},
            {
                "kind": "curated_annotations",
                "path": "inventory/mumei-option-annotations.v1.json",
            },
        ],
        "surfaces": rows,
    }


def render_human(mapping: dict) -> str:
    counts: dict[str, int] = {}
    for row in mapping["surfaces"]:
        counts[row["surface_kind"]] = counts.get(row["surface_kind"], 0) + 1
    assurance = [
        row
        for row in mapping["surfaces"]
        if any(
            role not in {"none", "operational_only"}
            for role in row["evidence_identity_roles"]
        )
    ]
    lines = [
        "<!-- Generated by `python3 scripts/generate_option_surface_mapping.py --write`; do not edit by hand. -->",
        "",
        "# Mumei static option surface mapping",
        "",
        "Machine-readable source: [`inventory/mumei-option-surface-mapping.v1.json`](../inventory/mumei-option-surface-mapping.v1.json).",
        "This is static producer-local mapping, not runtime effective configuration evidence.",
        "",
        "## Surface counts",
        "",
        "| Surface kind | Count |",
        "|---|---:|",
    ]
    for kind in sorted(counts):
        lines.append(f"| `{kind}` | {counts[kind]} |")
    lines.extend(
        [
            "",
            "## Assurance-relevant mappings",
            "",
            "| Canonical ID | Surface | Facets | Conditional applicability |",
            "|---|---|---|---|",
        ]
    )
    for row in assurance:
        condition = row["applicability"].get("condition", "").replace("|", "\\|")
        lines.append(
            f"| `{row['canonical_id']}` | `{row['spelling']}` | "
            f"{', '.join(f'`{facet}`' for facet in row['effect_facets'])} | {condition} |"
        )
    lines.append("")
    return "\n".join(lines)


def compatibility_projection(rows: list[dict]) -> dict:
    aliases = []
    for row in rows:
        if row["aliases"]:
            aliases.append(
                {
                    "canonical_id": row["canonical_id"],
                    "canonical_spelling": row["spelling"],
                    "alias_spellings": row["aliases"],
                }
            )
    return {
        "aliases": sorted(aliases, key=lambda item: item["canonical_id"]),
        "deprecated_ids": [],
        "withdrawn_ids": [],
    }


def write_or_check(path: Path, content: str, write: bool) -> bool:
    if write:
        path.write_text(content, encoding="utf-8")
        return True
    return path.exists() and path.read_text(encoding="utf-8") == content


def main() -> int:
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write", action="store_true")
    mode.add_argument("--check", action="store_true")
    args = parser.parse_args()
    write = args.write or not args.check
    try:
        mapping = build_mapping()
    except (OSError, ValueError, json.JSONDecodeError) as exc:
        print(f"option surface mapping generation failed: {exc}", file=sys.stderr)
        return 1
    rendered = json.dumps(mapping, indent=2, ensure_ascii=False) + "\n"
    human = render_human(mapping)
    ok = write_or_check(OUTPUT, rendered, write) and write_or_check(
        HUMAN_OUTPUT, human, write
    )
    if write:
        print(f"generated option surface mapping ({len(mapping['surfaces'])} surfaces)")
        return 0
    if not ok:
        print(
            "option surface mapping is stale; regenerate with "
            "python3 scripts/generate_option_surface_mapping.py --write",
            file=sys.stderr,
        )
        return 1
    print(f"option surface mapping is current ({len(mapping['surfaces'])} surfaces)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
