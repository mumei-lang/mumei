"""Measure detection in fixed synthetic adapters, not in the production verifier."""

from __future__ import annotations

import argparse
import io
import json
import sys
from pathlib import Path

DEFAULT_FIXTURES = (
    Path(__file__).resolve().parents[1]
    / "tests/fixtures/verifier_fault_campaign/campaign_fixtures.json"
)
OUTCOMES = ("detected", "undetected", "omitted", "incomplete")


def lower_term(control, fault):
    operator = {"sum": "+", "difference": "-"}[control["operator"]]
    left, right = control["operands"]
    if fault == "replace_operator":
        operator = "+"
    if fault == "reverse_operands":
        left, right = right, left
    return [operator, left, right]


def classify_result(control, fault):
    labels = {"holds": "passed", "counterexample": "failed", "no_answer": "unresolved"}
    if fault == "counterexample_label":
        labels["counterexample"] = "unresolved"
    if fault == "unresolved_label":
        labels["no_answer"] = "failed"
    return labels[control["observation"]]


def match_dependencies(control, fault):
    dimensions = ("source_revision", "profile")
    ignored = {"ignore_revision": "source_revision", "ignore_profile": "profile"}
    return all(
        control["stored"][key] == control["requested"][key]
        for key in dimensions
        if key != ignored.get(fault)
    )


def roundtrip_certificate(control, fault):
    buffer = io.StringIO()
    record = {"fixture_id": control["fixture_id"], "label": control["label"]}
    if fault == "drop_label":
        del record["label"]
    json.dump(record, buffer)
    buffer.seek(0)
    decoded = json.load(buffer)
    if fault == "rewrite_fixture_id":
        decoded["fixture_id"] = "different-synthetic-id"
    return decoded


def classify_escalation(control, fault):
    labels = {"finished": "not_needed", "pending": "retry", "outside_fragment": "unavailable"}
    if fault == "pending_label":
        labels["pending"] = "unavailable"
    if fault == "outside_fragment_label":
        labels["outside_fragment"] = "not_needed"
    return labels[control["observation"]]


ADAPTERS = {
    "hir_to_smt": (lower_term, {"replace_operator", "reverse_operands"}),
    "result_classification": (classify_result, {"counterexample_label", "unresolved_label"}),
    "cache_dependency": (match_dependencies, {"ignore_revision", "ignore_profile"}),
    "certificate_io": (roundtrip_certificate, {"drop_label", "rewrite_fixture_id"}),
    "escalation_classification": (
        classify_escalation,
        {"pending_label", "outside_fragment_label"},
    ),
}


def mismatches(adapter, controls, fault=None):
    mismatched = []
    for index, control in enumerate(controls):
        expected = control["expected"]
        observed = adapter(control, fault)
        if type(observed) is not type(expected) or observed != expected:
            mismatched.append(index)
    return mismatched


def check_baseline(adapter, controls):
    if not isinstance(controls, list) or len(controls) < 2:
        return {"passed": False, "error": "baseline requires at least two controls"}
    try:
        expected = [control["expected"] for control in controls]
        if all(value == expected[0] for value in expected):
            return {"passed": False, "error": "baseline requires distinct expected results"}
        differences = mismatches(adapter, controls)
    except Exception as exc:
        # Keep adapter exception messages out of the report.
        return {"passed": False, "error": f"baseline evaluation failed ({type(exc).__name__})"}
    result = {
        "passed": not differences,
        "control_count": len(controls),
        "mismatched_controls": differences,
    }
    if differences:
        result["error"] = "clean adapter disagreed with fixture expectations"
    return result


def probe(domain, case, controls, baseline):
    adapter, supported = ADAPTERS[domain]
    result = {
        "fault_id": case["fault_id"],
        "domain": domain,
        "description": case["description"],
        "details": {},
    }
    if not baseline["passed"]:
        outcome, reason_key, reason = "incomplete", "error", "clean baseline did not pass"
    elif "omitted_reason" in case:
        outcome, reason_key, reason = "omitted", "omitted_reason", case["omitted_reason"]
    elif case["fault_id"] not in supported:
        outcome, reason_key, reason = "incomplete", "error", "unknown synthetic fault"
    else:
        try:
            differences = mismatches(adapter, controls, case["fault_id"])
        except Exception as exc:
            outcome, reason_key = "incomplete", "error"
            reason = f"fault evaluation failed ({type(exc).__name__})"
        else:
            result["details"]["mismatched_controls"] = differences
            if differences:
                outcome, reason_key, reason = "detected", None, "fault changed a control result"
            else:
                outcome, reason_key = "undetected", "undetected_reason"
                reason = "fault did not change any control result"
    if reason_key:
        result["details"][reason_key] = reason
    return dict(result, outcome=outcome, reason=reason)


def read_domain(fixtures, domain):
    if not isinstance(fixtures, dict) or not isinstance(fixtures.get(domain), dict):
        raise ValueError(f"missing fixture domain: {domain}")
    fixture = fixtures[domain]
    faults = fixture.get("faults")
    if not isinstance(faults, list) or not faults:
        raise ValueError(f"no fixture faults for domain: {domain}")
    seen = set()
    for case in faults:
        if not isinstance(case, dict):
            raise ValueError(f"invalid fault entry for domain: {domain}")
        required = ("fault_id", "description")
        if "omitted_reason" in case:
            required += ("omitted_reason",)
        for key in required:
            if not isinstance(case.get(key), str) or not case[key].strip():
                raise ValueError(f"missing or invalid {key} for domain: {domain}")
        if case["fault_id"] in seen:
            raise ValueError(f"duplicate fault ID for domain: {domain}")
        seen.add(case["fault_id"])
    return fixture.get("controls"), faults


def counts(results):
    totals = dict.fromkeys(OUTCOMES, 0)
    for result in results:
        totals[result["outcome"]] += 1
    return dict(totals, total=len(results))


def run_campaign(fixtures, domains):
    domains = set(domains)
    if not domains or domains.difference(ADAPTERS):
        raise ValueError("expected a non-empty selection of known campaign domains")
    # Always follow catalogue order so equivalent domain selections produce identical reports.
    selected = [domain for domain in ADAPTERS if domain in domains]
    baseline, per_domain, results = {}, {}, []
    for domain in selected:
        controls, faults = read_domain(fixtures, domain)
        baseline[domain] = check_baseline(ADAPTERS[domain][0], controls)
        probes = [probe(domain, case, controls, baseline[domain]) for case in faults]
        per_domain[domain] = counts(probes)
        results.extend(probes)
    return {
        "schema_version": "1.0",
        "repo": "mumei",
        "domains": selected,
        "baseline": baseline,
        "summary": {"overall": counts(results), "per_domain": per_domain},
        "results": results,
    }


def unique_json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate fixture key")
        result[key] = value
    return result


def reject_nonfinite_json(_constant):
    raise ValueError("non-finite fixture value")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path, default=DEFAULT_FIXTURES)
    parser.add_argument("--output", type=Path, help="Write JSON to this path instead of stdout.")
    parser.add_argument("--domains", nargs="+", choices=tuple(ADAPTERS), default=tuple(ADAPTERS))
    parser.add_argument("--fail-on-undetected", action="store_true")
    parser.add_argument("--fail-on-incomplete", action="store_true")
    args = parser.parse_args(argv)

    try:
        fixtures = json.loads(
            args.fixtures.read_text(encoding="utf-8"),
            object_pairs_hook=unique_json_object,
            parse_constant=reject_nonfinite_json,
        )
    except (OSError, ValueError):
        parser.error("could not read fixtures as UTF-8 JSON")
    try:
        report = run_campaign(fixtures, args.domains)
    except ValueError as exc:
        parser.error(str(exc))
    rendered = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.output:
        try:
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_text(rendered, encoding="utf-8")
        except OSError:
            parser.error("could not write campaign report")
    else:
        sys.stdout.write(rendered)

    summary = report["summary"]["overall"]
    return int(
        (args.fail_on_undetected and summary["undetected"] > 0)
        or (args.fail_on_incomplete and summary["incomplete"] > 0)
    )


if __name__ == "__main__":
    raise SystemExit(main())
