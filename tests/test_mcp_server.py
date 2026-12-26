"""Tests for the enhanced list_std_catalog() function in mcp_server.py."""
from __future__ import annotations

import json
import subprocess
from concurrent.futures import ThreadPoolExecutor
import sys
from pathlib import Path
from unittest.mock import patch

import pytest

# Add project root to path so we can import mcp_server
sys.path.insert(0, str(Path(__file__).parent.parent))


def test_format_data_flow_trace_section() -> None:
    from mcp_server import _format_semantic_feedback

    report = {
        "status": "failed",
        "atom": "withdraw_balance",
        "semantic_feedback": {
            "violated_constraints": [],
        },
        "data_flow_trace": {
            "initial_state": [
                {"name": "balance", "value": "100", "line": 5},
                {"name": "amount", "value": "150", "line": 5},
            ],
            "execution_path": [
                {
                    "line": 12,
                    "expression": "balance = balance - amount",
                    "mutations": [
                        {"name": "balance", "before": "100", "after": "-50"},
                    ],
                },
            ],
            "violation": {
                "line": 15,
                "contract_type": "ensures",
                "expression": "balance >= 0",
                "evaluated_as": "-50 >= 0 (FALSE)",
            },
        },
    }

    formatted = _format_semantic_feedback(json.dumps(report))

    assert "### Data Flow Trace" in formatted
    assert "- balance = 100 (line 5)" in formatted
    assert "- Line 12: balance = balance - amount" in formatted
    assert "balance: 100 → -50" in formatted
    assert "**Violation at line 15:**" in formatted
    assert "Evaluated as: -50 >= 0 (FALSE)" in formatted


def test_structured_feedback_from_report_helper() -> None:
    from mcp_server import _structured_feedback_from_report

    report = {
        "status": "failed",
        "failure_type": "postcondition_violated",
        "span": {"file": "input.mm", "line": 4},
        "suggestion": "When x = 0, result > 10 fails",
        "semantic_feedback": {
            "reconstruction_loss": {
                "violated_property": "result > 10",
                "counter_example": {"x": "0"},
                "loss_vector": [0.0],
            }
        },
    }

    payload = _structured_feedback_from_report(json.dumps(report))

    assert payload["status"] == "verification_failed"
    assert payload["error_type"] == "postcondition_violated"
    assert payload["location"] == {"file": "input.mm", "line": 4}
    assert payload["reconstruction_loss"]["violated_property"] == "result > 10"
    assert "When x = 0" in payload["feedback_instruction"]


def test_get_spec_guideline_returns_decidable_fragment_summary() -> None:
    from mcp_server import get_spec_guideline, get_spec_guidelines

    payload = json.loads(get_spec_guideline())
    direct_payload = get_spec_guidelines()

    assert "decidable_fragment" in payload
    assert "linear_arithmetic" in payload["decidable_fragment"]
    assert direct_payload["decidable_fragment"] == payload["decidable_fragment"]
    tags = {entry["tag"] for entry in payload["common_failure_patterns"]}
    assert "nonlinear_arithmetic" in tags
    assert "quantifier_alternation" in tags
    assert "nested_aliasing" in tags
    assert "regex_semantics" in tags
    assert payload["doc"] == "docs/SPEC_GUIDE.md"


def test_encoding_error_has_repair_action_not_counterexample() -> None:
    from mcp_server import _format_semantic_feedback, _structured_feedback_from_report

    reason = "Verification Error: unresolved name(s) in ensures: absent"
    report = {
        "status": "failed",
        "atom": "bad",
        "reason": reason,
        "raw_reason": reason,
        "outcome_class": "encoding_error",
        "failure_type": "encoding_error",
        "semantic_feedback": {"failure_type": "encoding_error"},
    }
    report_json = json.dumps(report)
    feedback = _format_semantic_feedback(report_json)
    machine_readable = json.loads(feedback.split("### Machine Readable\n```json\n")[1].split("\n```")[0])
    assert machine_readable["failure_type"] == "encoding_error"
    assert machine_readable["outcome_class"] == "encoding_error"
    assert machine_readable["raw_reason"] == reason
    assert machine_readable["actions"] == [{"action": "fix_encoding", "reason": reason}]
    assert "counter_example" not in machine_readable
    structured = _structured_feedback_from_report(report_json)
    assert structured["error_type"] == "encoding_error"
    assert structured["outcome_class"] == "encoding_error"
    assert structured["raw_reason"] == reason
    assert structured["reconstruction_loss"] is None


def test_get_structured_feedback_returns_cli_payload() -> None:
    from mcp_server import get_structured_feedback

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        output_path = Path(args[args.index("--output") + 1])
        output_path.write_text(
            json.dumps(
                {
                    "status": "verification_failed",
                    "error_type": "postcondition_violated",
                    "outcome_class": "refuted",
                    "raw_reason": "Postcondition violated.",
                    "location": {"file": "input.mm", "line": 2},
                    "reconstruction_loss": None,
                    "feedback_instruction": "Fix the body to satisfy `ensures`.",
                }
            ),
            encoding="utf-8",
        )
        return subprocess.CompletedProcess(args, 1, "", "verification failed")

    with patch("mcp_server.subprocess.run", side_effect=fake_run):
        payload = json.loads(get_structured_feedback("atom bad() -> i64 { body: { 0 } }"))

    assert payload["status"] == "verification_failed"
    assert payload["error_type"] == "postcondition_violated"
    assert payload["outcome_class"] == "refuted"
    assert payload["raw_reason"] == "Postcondition violated."
    assert "ensures" in payload["feedback_instruction"]


def test_validate_logic_includes_structured_feedback_once() -> None:
    from mcp_server import validate_logic

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        report_dir = Path(args[args.index("--report-dir") + 1])
        report_dir.mkdir(parents=True, exist_ok=True)
        (report_dir / "report.json").write_text(
            json.dumps(
                {
                    "status": "failed",
                    "failure_type": "postcondition_violated",
                    "structured_feedback": {
                        "status": "verification_failed",
                        "error_type": "postcondition_violated",
                        "location": {"file": "input.mm", "line": 2},
                        "reconstruction_loss": None,
                        "feedback_instruction": "Fix `ensures`.",
                    },
                }
            ),
            encoding="utf-8",
        )
        return subprocess.CompletedProcess(args, 1, "", "verification failed")

    with patch("mcp_server.get_allowed_effects", return_value='{"unrestricted": true}'):
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            raw = validate_logic("atom bad() -> i64 { body: { 0 } }")

    assert raw.count("### Structured Feedback") == 1
    assert '"error_type": "postcondition_violated"' in raw


def test_validate_logic_prefers_whole_file_feedback_over_last_atom_report() -> None:
    from mcp_server import validate_logic

    feedback = {
        "structured_feedback": [
            {"status": "verification_failed", "outcome_class": "contradictory_spec"},
            {"status": "verification_passed", "outcome_class": "passed"},
        ],
        "summary": {"verified": 1, "failed": 1},
    }

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        report_dir = Path(args[args.index("--report-dir") + 1])
        (report_dir / "report.json").write_text(
            json.dumps({"atom": "good", "status": "success", "outcome_class": "passed"}),
            encoding="utf-8",
        )
        output_path = Path(args[args.index("--output") + 1])
        output_path.write_text(json.dumps(feedback), encoding="utf-8")
        return subprocess.CompletedProcess(args, 1, "", "")

    with patch("mcp_server.get_allowed_effects", return_value='{"unrestricted": true}'):
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            response = validate_logic(
                "atom bad(x: i64) -> i64 requires: x > 0 && x < 0; ensures: true; body: x; "
                "atom good() -> i64 ensures: result == 0; body: 0;"
            )

    assert response.startswith("Verification failed:")
    assert "all_constraints_satisfied" not in response
    assert response.count("### Structured Feedback") == 1
    assert json.loads(response.split("### Structured Feedback\n```json\n")[1].split("\n```")[0]) == feedback


@pytest.mark.parametrize("with_atom_report", [False, True])
def test_validate_logic_forwards_solver_reason(with_atom_report: bool) -> None:
    from mcp_server import validate_logic

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        if with_atom_report:
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "report.json").write_text(
                json.dumps({"atom": "hard", "status": "failed", "failure_type": "postcondition_violated"}),
                encoding="utf-8",
            )
        output_path = Path(args[args.index("--output") + 1])
        output_path.write_text(
            json.dumps({"status": "verification_failed", "outcome_class": "timeout", "raw_reason": "canceled"}),
            encoding="utf-8",
        )
        return subprocess.CompletedProcess(args, 3, "", "")

    with patch("mcp_server.get_allowed_effects", return_value='{"unrestricted": true}'):
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            response = validate_logic("atom hard() -> i64 { body: { 0 } }")

    assert response.startswith("Verification inconclusive:")
    assert response.count("### Structured Feedback") == 1
    assert '"outcome_class": "timeout"' in response
    assert '"raw_reason": "canceled"' in response


def test_validate_logic_preserves_inconclusive_trait_law_diagnostic() -> None:
    from mcp_server import validate_logic

    diagnostic = "impl Cubic for i64: Z3 returned unknown for law 'fermat'"

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        output_path = Path(args[args.index("--output") + 1])
        output_path.write_text(
            json.dumps({"status": "verification_failed", "outcome_class": "timeout", "raw_reason": "canceled"}),
            encoding="utf-8",
        )
        return subprocess.CompletedProcess(args, 3, "", diagnostic)

    with patch("mcp_server.get_allowed_effects", return_value='{"unrestricted": true}'):
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            response = validate_logic("trait Cubic { law fermat: true; }")

    assert response.startswith("Verification inconclusive:")
    assert '"raw_reason": "canceled"' in response
    assert f"### Error Details\n```\n{diagnostic}" in response


def test_forge_blade_includes_structured_feedback_once() -> None:
    from mcp_server import forge_blade

    def fake_run(args: list[str], **kwargs) -> subprocess.CompletedProcess:
        output_base = Path(args[args.index("-o") + 1])
        report_dir = output_base.parent
        report_dir.mkdir(parents=True, exist_ok=True)
        (report_dir / "report.json").write_text(
            json.dumps(
                {
                    "status": "success",
                    "structured_feedback": {
                        "status": "verification_passed",
                        "error_type": None,
                        "location": None,
                        "reconstruction_loss": None,
                        "feedback_instruction": "Verification passed; no fix is required.",
                    },
                }
            ),
            encoding="utf-8",
        )
        return subprocess.CompletedProcess(args, 0, "", "")

    with patch("mcp_server.get_allowed_effects", return_value='{"unrestricted": true}'):
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            raw = forge_blade("atom ok() -> i64 { body: { 0 } }")

    assert raw.count("### Structured Feedback") == 1
    assert '"status": "verification_passed"' in raw


def _get_catalog() -> dict:
    """Call list_std_catalog() and parse the JSON result."""
    # Import inline to avoid MCP server startup side effects
    from mcp_server import list_std_catalog
    raw = list_std_catalog()
    return json.loads(raw)


class TestListStdCatalog:
    """Tests for the enhanced list_std_catalog() function."""

    def test_discovers_all_std_modules(self) -> None:
        """All .mm files under std/ are discovered."""
        catalog = _get_catalog()
        assert "modules" in catalog
        modules = catalog["modules"]
        assert len(modules) > 0

        # Verify known modules exist
        paths = {m["path"] for m in modules}
        assert "std/contracts.mm" in paths
        assert "std/prelude.mm" in paths

    def test_contracts_has_expected_types(self) -> None:
        """std/contracts.mm has the expected refinement types."""
        catalog = _get_catalog()
        contracts = next(
            m for m in catalog["modules"] if m["path"] == "std/contracts.mm"
        )
        type_names = [t.split("=")[0].strip() for t in contracts["types"]]
        assert "type Port" in type_names
        assert "type NonNegative" in type_names

    def test_contracts_has_expected_atoms(self) -> None:
        """std/contracts.mm has atoms with requires/ensures fields."""
        catalog = _get_catalog()
        contracts = next(
            m for m in catalog["modules"] if m["path"] == "std/contracts.mm"
        )
        atoms = contracts["atoms"]
        assert len(atoms) > 0

        # Each atom should be a dict with signature, requires, ensures
        for atom in atoms:
            assert "signature" in atom
            assert "requires" in atom
            assert "ensures" in atom
            assert "effects" in atom

        # Check a specific atom
        clamp = next(
            (a for a in atoms if "clamp" in a["signature"]), None
        )
        assert clamp is not None
        assert clamp["requires"] != ""
        assert clamp["ensures"] != ""

    def test_effects_mm_has_all_effect_forms(self) -> None:
        """std/effects.mm captures non-parameterized, parameterized, and composite effects."""
        catalog = _get_catalog()
        effects_mod = next(
            (m for m in catalog["modules"] if m["path"] == "std/effects.mm"),
            None,
        )
        assert effects_mod is not None, "std/effects.mm not found in catalog"

        effect_names = [e.split("(")[0].split(" includes")[0].strip() for e in effects_mod["effects"]]

        # Non-parameterized effects
        assert "effect FileRead" in effect_names
        assert "effect FileWrite" in effect_names
        assert "effect Network" in effect_names
        assert "effect Log" in effect_names
        assert "effect Console" in effect_names

        # Parameterized effects
        assert "effect HttpGet" in effect_names
        assert "effect HttpPost" in effect_names

        # Composite effects
        composite = [e for e in effects_mod["effects"] if "includes:" in e]
        assert len(composite) >= 3, f"Expected >=3 composite effects, got {composite}"

    def test_http_server_stateful_effect_has_transitions(self) -> None:
        """std/http_server.mm stateful effect includes all transition definitions."""
        catalog = _get_catalog()
        http_mod = next(
            (m for m in catalog["modules"] if m["path"] == "std/http_server.mm"),
            None,
        )
        assert http_mod is not None, "std/http_server.mm not found in catalog"
        assert len(http_mod["effects"]) >= 1

        # The HttpServer effect should be a single joined string
        http_server_effect = http_mod["effects"][0]
        assert "effect HttpServer" in http_server_effect
        assert "states:" in http_server_effect
        assert "initial: Init" in http_server_effect

        # All 5 transitions must be present
        assert "transition bind: Init -> Bound" in http_server_effect
        assert "transition listen: Bound -> Listening" in http_server_effect
        assert "transition accept: Listening -> Responding" in http_server_effect
        assert "transition respond: Responding -> Listening" in http_server_effect
        assert "transition close: Listening -> Init" in http_server_effect

    def test_http_secure_has_effects(self) -> None:
        """std/http_secure.mm has effect definitions."""
        catalog = _get_catalog()
        modules_by_path = {m["path"]: m for m in catalog["modules"]}

        # Find http_secure module if it exists
        http_mod = modules_by_path.get("std/http_secure.mm")
        if http_mod is None:
            pytest.skip("std/http_secure.mm not found")

        # Should have effects list
        assert "effects" in http_mod

    def test_module_has_description(self) -> None:
        """Modules with leading comments have a description field."""
        catalog = _get_catalog()
        contracts = next(
            m for m in catalog["modules"] if m["path"] == "std/contracts.mm"
        )
        assert "description" in contracts
        # contracts.mm has a leading comment block
        assert contracts["description"] != ""

    def test_module_entry_has_all_fields(self) -> None:
        """Each module entry has the expected fields."""
        catalog = _get_catalog()
        for module in catalog["modules"]:
            assert "path" in module
            assert "import" in module
            assert "description" in module
            assert "types" in module
            assert "atoms" in module
            assert "structs" in module
            assert "effects" in module


class _FakeRunningProcess:
    def __init__(self) -> None:
        self.terminated = False

    def poll(self) -> int | None:
        return 0 if self.terminated else None

    def terminate(self) -> None:
        self.terminated = True


class _FakeCompletedProcess:
    returncode = 0

    def communicate(self, timeout: float | None = None) -> tuple[str, str]:
        return "", ""

    def poll(self) -> int:
        return self.returncode


class TestOrchestrationWorkerPool:
    def test_cancel_task_terminates_bound_process(self) -> None:
        from mcp_server import Z3WorkerPool

        pool = Z3WorkerPool(max_workers=1, timeout_ms=100, memory_limit_mb=64)
        worker = pool.acquire_worker()
        process = _FakeRunningProcess()
        worker.process = process
        pool.bind_task("task-1", worker.worker_id)

        assert pool.cancel_task("task-1") is True
        assert process.terminated is True

        pool.release_worker(worker.worker_id)


class TestOrchestrationCacheIsolation:
    def test_fingerprint_changes_with_solver_features(self) -> None:
        from mcp_server import _compute_mcp_solver_config_fingerprint

        base = _compute_mcp_solver_config_fingerprint(30000, 1024)

        assert base != _compute_mcp_solver_config_fingerprint(10000, 1024)
        assert base != _compute_mcp_solver_config_fingerprint(30000, 2048)
        assert base != _compute_mcp_solver_config_fingerprint(
            30000,
            1024,
            has_string_constraints=True,
        )
        assert base != _compute_mcp_solver_config_fingerprint(
            30000,
            1024,
            has_array_forall=True,
        )

    def test_detects_source_features_for_cache_keys(self) -> None:
        from mcp_server import _detect_mcp_solver_features

        source = "atom f(s: Str, arr: [i64]) forall(i, 0, n, arr[i] > 0);"

        assert _detect_mcp_solver_features(source) == {
            "has_string_constraints": True,
            "has_array_forall": True,
        }


class TestArchitecturalRefactoringTools:
    def test_analyze_contract_conflicts_normalizes_cross_spec_report(self) -> None:
        from mcp_server import analyze_contract_conflicts

        def fake_run(args: list[str], **_kwargs) -> subprocess.CompletedProcess:
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "cross_spec.json").write_text(
                json.dumps(
                    {
                        "contract_consistency": [
                            {
                                "caller_atom": "caller",
                                "callee_atom": "callee",
                                "is_consistent": False,
                                "violations": [
                                    "Caller contract provides x >= 0 but callee requires x >= 10"
                                ],
                                "warnings": [],
                            }
                        ],
                        "global_invariant_conflicts": [
                            {
                                "left_invariant": "result >= 0",
                                "right_invariant": "result < 0",
                                "message": "global invariant conflict",
                            }
                        ],
                        "circular_dependencies": [],
                        "dependency_graph": [
                            {
                                "atom_name": "caller",
                                "dependencies": ["callee"],
                                "dependents": [],
                            }
                        ],
                        "agent_artifact_mapping": [
                            {
                                "cross_spec_field": "contract_consistency[]",
                                "agent_field": "missing_constraints[]",
                                "contradiction_type": "spec_vs_code",
                                "description": "contract mismatch",
                            }
                        ],
                        "summary": {"inconsistent_calls": 1},
                    }
                ),
                encoding="utf-8",
            )
            return subprocess.CompletedProcess(args, 0, "", "")

        source = """atom caller(x: i64)
requires: x >= 0;
ensures: x >= 0;
body: callee(x);

atom callee(x: i64)
requires: x >= 10;
ensures: result >= 0;
body: x;
"""
        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            payload = json.loads(analyze_contract_conflicts(source))

        assert payload["conflicts"][0]["caller_atom"] == "caller"
        assert payload["conflicts"][0]["callee_requires"] == "x >= 10"
        assert payload["contract_consistency"][0]["caller_atom"] == "caller"
        assert payload["global_invariant_conflicts"][0]["message"] == (
            "global invariant conflict"
        )
        assert payload["agent_artifact_mapping"][0]["agent_field"] == "missing_constraints[]"
        assert payload["artifact_set"]["mumei_agent"] == [
            "missing_constraints[]",
            "divergences[]",
            "drift_issues[]",
        ]
        assert payload["summary"]["inconsistent_calls"] == 1

    def test_propose_interface_refactoring_returns_relax_requires(self) -> None:
        from mcp_server import propose_interface_refactoring

        analysis = {
            "conflicts": [
                {
                    "caller_atom": "caller",
                    "callee_atom": "callee",
                    "caller_ensures": "x >= 0",
                    "violations": [
                        "Caller contract provides x >= 0 but callee requires x >= 10"
                    ],
                }
            ],
            "circular_dependencies": [],
            "dependency_graph": [],
            "summary": {"inconsistent_calls": 1},
        }

        with patch("mcp_server.analyze_contract_conflicts", return_value=json.dumps(analysis)):
            payload = json.loads(propose_interface_refactoring("atom caller() body: 0;"))

        assert payload["proposals"][0]["refactoring_type"] == "relax_requires"
        assert payload["proposals"][0]["changes"] == {
            "atom": "callee",
            "requires": "x >= 0",
        }

    def test_analyze_contract_conflicts_handles_invalid_cross_spec(self) -> None:
        from mcp_server import analyze_contract_conflicts

        def fake_run(args: list[str], **_kwargs) -> subprocess.CompletedProcess:
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "cross_spec.json").write_text("not json", encoding="utf-8")
            return subprocess.CompletedProcess(args, 0, "", "")

        with patch("mcp_server.subprocess.run", side_effect=fake_run):
            payload = json.loads(analyze_contract_conflicts("atom caller() body: 0;"))

        assert payload["success"] is False
        assert "invalid cross_spec.json" in payload["error"]

    def test_propose_interface_refactoring_handles_invalid_analysis(self) -> None:
        from mcp_server import propose_interface_refactoring

        with patch("mcp_server.analyze_contract_conflicts", return_value="not json"):
            payload = json.loads(propose_interface_refactoring("atom caller() body: 0;"))

        assert payload["proposals"] == []
        assert "invalid analysis payload" in payload["error"]


class TestVerifyWithOrchestration:
    @patch.dict(
        "os.environ",
        {
            "MUMEI_HARNESS_CONTRACT": "contracts/harness.json",
            "MUMEI_INTENT_PROMPT_HASH": "sha256:prompt",
            "MUMEI_SPEC_TRACEABILITY_SCORE": "0.97",
            "MUMEI_SEMANTIC_DRIFT_DETECTED": "false",
            "MUMEI_MANUAL_REVIEW_REQUIRED": "true",
            "MUMEI_ARTIFACT_PATHS": "reports/a.json,out/b.json",
            "MUMEI_BUDGET_POLICY_FINGERPRINT": "sha256:budget",
        },
    )
    def test_invocation_writes_certificate_and_env_metadata(self) -> None:
        from mcp_server import verify_with_orchestration

        popen_calls = []

        def fake_popen(args: list[str], **kwargs) -> _FakeCompletedProcess:
            popen_calls.append((args, kwargs))
            output_path = Path(args[args.index("--output") + 1])
            output_path.write_text(
                json.dumps(
                    {
                        "atoms": [],
                        "harness_contract": kwargs["env"]["MUMEI_HARNESS_CONTRACT"],
                        "intent_fidelity": json.loads(
                            args[args.index("--intent-fidelity") + 1]
                        ),
                        "artifact_paths": ["reports/a.json", "out/b.json"],
                        "budget_policy_fingerprint": kwargs["env"][
                            "MUMEI_BUDGET_POLICY_FINGERPRINT"
                        ],
                    }
                ),
                encoding="utf-8",
            )
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "report.json").write_text(
                json.dumps({"status": "ok"}),
                encoding="utf-8",
            )
            return _FakeCompletedProcess()

        with patch("mcp_server.subprocess.Popen", side_effect=fake_popen):
            raw = verify_with_orchestration(
                "atom f() ensures: result == 0; body: 0;",
                timeout_ms=1234,
                enable_cache=False,
            )

        payload = json.loads(raw)
        args, kwargs = popen_calls[0]
        env = kwargs["env"]

        assert payload["status"] == "passed"
        assert payload["proof_certificate"] == {
            "atoms": [],
            "harness_contract": "contracts/harness.json",
            "intent_fidelity": {
                "natural_language_prompt_hash": "sha256:prompt",
                "spec_traceability_score": 0.97,
                "semantic_drift_detected": False,
                "manual_review_required": True,
            },
            "artifact_paths": ["reports/a.json", "out/b.json"],
            "budget_policy_fingerprint": "sha256:budget",
        }
        assert "--proof-cert" in args
        assert args[args.index("--harness-contract") + 1] == "contracts/harness.json"
        assert json.loads(args[args.index("--intent-fidelity") + 1]) == {
            "natural_language_prompt_hash": "sha256:prompt",
            "spec_traceability_score": 0.97,
            "semantic_drift_detected": False,
            "manual_review_required": True,
        }
        assert args[args.index("--artifact-paths") + 1] == "reports/a.json,out/b.json"
        assert (
            args[args.index("--budget-policy-fingerprint") + 1]
            == "sha256:budget"
        )
        assert env["MUMEI_TASK_ID"] == payload["task_id"]
        assert env["MUMEI_SOLVER_CACHE_KEY"] == payload["cache_key"]
        assert env["MUMEI_VERIFICATION_TIMEOUT_MS"] == "1234"
        assert env["MUMEI_ORCHESTRATION_ACTIVE"] == "1"
        assert env["MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS"] == "1234"
        assert env["MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS"] == "1234"
        assert int(env["MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB"]) > 0
        assert env["MUMEI_ORCHESTRATION_CACHE_POLICY"] == "disabled"
        assert env["MUMEI_ORCHESTRATION_TASK_ID_SOURCE"] == "generated"
        assert env["MUMEI_HARNESS_CONTRACT"] == "contracts/harness.json"
        assert env["MUMEI_INTENT_PROMPT_HASH"] == "sha256:prompt"
        assert env["MUMEI_SPEC_TRACEABILITY_SCORE"] == "0.97"
        assert env["MUMEI_SEMANTIC_DRIFT_DETECTED"] == "false"
        assert env["MUMEI_MANUAL_REVIEW_REQUIRED"] == "true"
        assert env["MUMEI_ARTIFACT_PATHS"] == "reports/a.json,out/b.json"
        assert env["MUMEI_BUDGET_POLICY_FINGERPRINT"] == "sha256:budget"

    def test_orchestration_handoff_cache_outcome_and_task_id_source(self) -> None:
        from mcp_server import verify_with_orchestration, _task_registry

        popen_envs: list[dict[str, str]] = []

        def fake_popen(args: list[str], **kwargs) -> _FakeCompletedProcess:
            popen_envs.append(dict(kwargs["env"]))
            output_path = Path(args[args.index("--output") + 1])
            output_path.write_text(json.dumps({"atoms": []}), encoding="utf-8")
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "report.json").write_text(
                json.dumps({"status": "ok"}), encoding="utf-8"
            )
            return _FakeCompletedProcess()

        _task_registry._tasks.clear()
        _task_registry._cache.clear()

        code = "atom f_handoff() ensures: result == 7; body: 7;"
        with patch("mcp_server.subprocess.Popen", side_effect=fake_popen):
            miss_payload = json.loads(
                verify_with_orchestration(
                    code,
                    timeout_ms=2222,
                    enable_cache=True,
                )
            )
            hit_payload = json.loads(
                verify_with_orchestration(
                    code,
                    timeout_ms=2222,
                    enable_cache=True,
                )
            )
            pending_task_id = _task_registry.register_task(
                _task_registry.get_task(miss_payload["task_id"]).source_hash,
                miss_payload["cache_key"],
            )
            resumed_payload = json.loads(
                verify_with_orchestration(
                    code,
                    timeout_ms=2222,
                    enable_cache=False,
                    task_id=pending_task_id,
                )
            )

        assert miss_payload["status"] == "passed"
        assert hit_payload["cache_hit"] is True
        assert resumed_payload["status"] == "passed"
        # Cache hit must not spawn a child verification process.
        assert len(popen_envs) == 2
        assert popen_envs[0]["MUMEI_ORCHESTRATION_ACTIVE"] == "1"
        assert popen_envs[0]["MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS"] == "2222"
        assert popen_envs[0]["MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS"] == "2222"
        assert popen_envs[0]["MUMEI_ORCHESTRATION_CACHE_POLICY"] == "miss"
        assert popen_envs[0]["MUMEI_ORCHESTRATION_TASK_ID_SOURCE"] == "generated"
        assert popen_envs[1]["MUMEI_ORCHESTRATION_CACHE_POLICY"] == "disabled"
        assert popen_envs[1]["MUMEI_ORCHESTRATION_TASK_ID_SOURCE"] == "caller_supplied"

    def test_parallel_requests_keep_task_ids_and_cache_keys_isolated(self) -> None:
        from mcp_server import verify_with_orchestration, _task_registry

        def fake_popen(args: list[str], **kwargs) -> _FakeCompletedProcess:
            output_path = Path(args[args.index("--output") + 1])
            output_path.write_text(json.dumps({"atoms": []}), encoding="utf-8")
            report_dir = Path(args[args.index("--report-dir") + 1])
            (report_dir / "report.json").write_text(
                json.dumps({"status": "ok", "task": kwargs["env"]["MUMEI_TASK_ID"]}),
                encoding="utf-8",
            )
            return _FakeCompletedProcess()

        _task_registry._tasks.clear()
        _task_registry._cache.clear()

        with patch("mcp_server.subprocess.Popen", side_effect=fake_popen):
            with ThreadPoolExecutor(max_workers=8) as executor:
                payloads = list(
                    executor.map(
                        lambda index: json.loads(
                            verify_with_orchestration(
                                f"atom f{index}() ensures: result == {index}; body: {index};",
                                timeout_ms=1000,
                                enable_cache=True,
                            )
                        ),
                        range(100),
                    )
                )

        task_ids = {payload["task_id"] for payload in payloads}
        cache_keys = {payload["cache_key"] for payload in payloads}

        assert len(payloads) == 100
        assert len(task_ids) == 100
        assert len(cache_keys) == 100
        assert all(payload["status"] == "passed" for payload in payloads)
        assert all(
            payload["report"]["task"] == payload["task_id"] for payload in payloads
        )

    def test_timeout_returns_structured_cancellation(self) -> None:
        from mcp_server import verify_with_orchestration, _task_registry

        class TimeoutProcess(_FakeCompletedProcess):
            returncode = None

            def __init__(self) -> None:
                self.terminated = False
                self.killed = False

            def communicate(self, timeout: float | None = None) -> tuple[str, str]:
                if not self.terminated:
                    raise subprocess.TimeoutExpired("mumei", timeout)
                return "", "terminated"

            def terminate(self) -> None:
                self.terminated = True

            def kill(self) -> None:
                self.killed = True

            def poll(self) -> int | None:
                return None if not self.terminated else -15

        _task_registry._tasks.clear()
        _task_registry._cache.clear()

        with patch("mcp_server.subprocess.Popen", return_value=TimeoutProcess()):
            payload = json.loads(
                verify_with_orchestration(
                    "atom stuck() ensures: result == 0; body: 0;",
                    timeout_ms=1,
                    enable_cache=False,
                )
            )

        assert payload["status"] == "cancelled"
        assert payload["cancel_reason"] == "timeout after 1ms"
        assert payload["task_id"] in _task_registry._tasks
        assert _task_registry._tasks[payload["task_id"]].status == "cancelled"


def test_assurance_matrix_returns_cli_projection_verbatim(tmp_path, monkeypatch) -> None:
    import mcp_server

    monkeypatch.setattr(mcp_server, "REPO_ROOT", tmp_path)
    monkeypatch.setattr(mcp_server, "_resolve_mumei_invocation", lambda: ["mumei"])
    (tmp_path / "example.mm").touch()
    matrix = {
        "schema": "mumei.assurance-matrix/v1",
        "rows": [
            {"subject": "atom", "claim": state, "state": state, "detail": "fixture"}
            for state in ("unknown", "stale", "unsupported", "unchecked")
        ],
        "by_state": {state: 1 for state in ("unknown", "stale", "unsupported", "unchecked")},
        "trusted_base": {},
    }

    def claims(args, **kwargs):
        assert args[:5] == ["mumei", "claims", "example.mm", "--format", "json"]
        assert kwargs["cwd"] == tmp_path
        (Path(args[-1]) / "claimbook.json").write_text(json.dumps({"assurance_matrix": matrix}))
        return subprocess.CompletedProcess(args, 0)

    monkeypatch.setattr(mcp_server.subprocess, "run", claims)
    assert json.loads(mcp_server.get_assurance_matrix("example.mm")) == {"assurance_matrix": matrix}
    assert "error" in json.loads(mcp_server.get_assurance_matrix("../example.mm"))

    matrix["schema"] = "future/v2"
    assert "error" in json.loads(mcp_server.get_assurance_matrix("example.mm"))
    matrix["schema"] = "mumei.assurance-matrix/v1"
    matrix["by_state"]["unknown"] = 0
    assert "error" in json.loads(mcp_server.get_assurance_matrix("example.mm"))
    del matrix["by_state"]["stale"]
    assert "error" in json.loads(mcp_server.get_assurance_matrix("example.mm"))


def test_assurance_matrix_does_not_echo_cli_error_or_external_path(tmp_path, monkeypatch) -> None:
    import mcp_server

    root = tmp_path / "checkout"
    root.mkdir()
    (root / "example.mm").touch()
    external = tmp_path / "external.mm"
    external.touch()
    (root / "link.mm").symlink_to(external)
    monkeypatch.setattr(mcp_server, "REPO_ROOT", root)
    monkeypatch.setattr(mcp_server, "_resolve_mumei_invocation", lambda: ["mumei"])
    calls = []

    def failure(args, **kwargs):
        calls.append(args)
        return subprocess.CompletedProcess(
            args, 1, stdout=b"fake-secret-sentinel", stderr=b"fake-secret-sentinel"
        )

    monkeypatch.setattr(mcp_server.subprocess, "run", failure)
    assert "error" in json.loads(mcp_server.get_assurance_matrix("link.mm"))
    assert "error" in json.loads(mcp_server.get_assurance_matrix(str(external)))
    assert not calls
    assert json.loads(mcp_server.get_assurance_matrix("example.mm")) == {
        "error": "Claim Book projection failed"
    }
    assert len(calls) == 1


class TestMcpHarnessMetadata:
    @patch.dict(
        "os.environ",
        {
            "MUMEI_HARNESS_CONTRACT": "contracts/harness.json",
            "MUMEI_INTENT_PROMPT_HASH": "sha256:prompt",
            "MUMEI_SPEC_TRACEABILITY_SCORE": "0.97",
            "MUMEI_SEMANTIC_DRIFT_DETECTED": "false",
            "MUMEI_MANUAL_REVIEW_REQUIRED": "true",
            "MUMEI_ARTIFACT_PATHS": "reports/a.json,out/b.json",
            "MUMEI_BUDGET_POLICY_FINGERPRINT": "sha256:budget",
        },
    )
    def test_get_proof_certificate_attaches_env_metadata(self) -> None:
        import mcp_server

        root_dir = Path(mcp_server.__file__).parent
        cert_path = root_dir / "std" / "certs" / "unit_harness.proof.json"
        cert_path.parent.mkdir(parents=True, exist_ok=True)
        cert_path.write_text(json.dumps({"atoms": []}), encoding="utf-8")
        try:
            payload = json.loads(mcp_server.get_proof_certificate("std/unit_harness.mm"))
        finally:
            cert_path.unlink(missing_ok=True)

        assert payload["certificate"]["harness_contract"] == "contracts/harness.json"
        assert payload["certificate"]["intent_fidelity"] == {
            "natural_language_prompt_hash": "sha256:prompt",
            "spec_traceability_score": 0.97,
            "semantic_drift_detected": False,
            "manual_review_required": True,
        }
        assert payload["certificate"]["artifact_paths"] == [
            "reports/a.json",
            "out/b.json",
        ]
        assert payload["certificate"]["budget_policy_fingerprint"] == "sha256:budget"

    @patch.dict(
        "os.environ",
        {
            "MUMEI_HARNESS_CONTRACT": "contracts/harness.json",
            "MUMEI_INTENT_PROMPT_HASH": "sha256:prompt",
            "MUMEI_SPEC_TRACEABILITY_SCORE": "0.97",
            "MUMEI_SEMANTIC_DRIFT_DETECTED": "false",
            "MUMEI_MANUAL_REVIEW_REQUIRED": "true",
            "MUMEI_ARTIFACT_PATHS": "reports/a.json,out/b.json",
            "MUMEI_BUDGET_POLICY_FINGERPRINT": "sha256:budget",
        },
    )
    def test_generate_doc_returns_harness_metadata(self) -> None:
        from mcp_server import generate_doc

        class FakeRunResult:
            returncode = 0
            stdout = json.dumps([{"name": "input", "atoms": []}])
            stderr = ""

        with patch("mcp_server._resolve_mumei_invocation", return_value=["mumei"]):
            with patch("mcp_server.subprocess.run", return_value=FakeRunResult()):
                payload = json.loads(
                    generate_doc(
                        "atom f() ensures: result == 0; body: 0;",
                        format="json",
                    )
                )

        assert payload["format"] == "json"
        assert payload["harness_contract"] == "contracts/harness.json"
        assert payload["intent_fidelity"] == {
            "natural_language_prompt_hash": "sha256:prompt",
            "spec_traceability_score": 0.97,
            "semantic_drift_detected": False,
            "manual_review_required": True,
        }
        assert payload["artifact_paths"] == ["reports/a.json", "out/b.json"]
        assert payload["budget_policy_fingerprint"] == "sha256:budget"


class TestOrchestrationResumeValidation:
    """Tests for orchestration task resume safeguards."""

    def test_missing_resume_task_returns_error(self) -> None:
        """Unknown task IDs are rejected instead of starting unrelated work."""
        from mcp_server import _resume_task_validation_error

        error = _resume_task_validation_error("missing-task", None, "source-a", "cache-a")

        assert error is not None
        assert error["status"] == "error"
        assert error["task_id"] == "missing-task"
        assert error["error"] == "task_id not found"

    def test_mismatched_resume_task_returns_error(self) -> None:
        """Task IDs cannot be resumed with a different source or solver config."""
        from mcp_server import VerificationTask, _resume_task_validation_error

        task = VerificationTask(
            task_id="task-1",
            source_hash="source-a",
            cache_key="cache-a",
        )
        error = _resume_task_validation_error("task-1", task, "source-b", "cache-b")

        assert error is not None
        assert error["status"] == "error"
        assert error["task_id"] == "task-1"
        assert error["expected_source_hash"] == "source-a"
        assert error["requested_source_hash"] == "source-b"
        assert error["expected_cache_key"] == "cache-a"
        assert error["requested_cache_key"] == "cache-b"

    def test_matching_resume_task_has_no_error(self) -> None:
        """Matching source and solver cache keys are safe to resume."""
        from mcp_server import VerificationTask, _resume_task_validation_error

        task = VerificationTask(
            task_id="task-1",
            source_hash="source-a",
            cache_key="cache-a",
        )

        assert _resume_task_validation_error("task-1", task, "source-a", "cache-a") is None
