import json
from pathlib import Path

import jsonschema
import pytest


SCHEMA = json.loads(
    (Path(__file__).resolve().parents[1] / "schema/trust-approvals.schema.json")
    .read_text(encoding="utf-8")
)


def approval_document():
    return {
        "schema": "mumei.trust-approvals/v1",
        "approvals": [{
            "module": "std/example.mm",
            "kind": "assumed_clause",
            "atom": "example",
            "detail": "requires: x > 0",
            "reason": "Reviewed external invariant",
            "approver": "Maintainer",
            "revisit_trigger": "When the invariant is proved",
        }],
    }


def test_trust_approvals_schema_accepts_empty_and_populated_documents():
    jsonschema.Draft202012Validator.check_schema(SCHEMA)
    jsonschema.validate(approval_document(), SCHEMA)
    jsonschema.validate({"schema": "mumei.trust-approvals/v1", "approvals": []}, SCHEMA)


@pytest.mark.parametrize("field", ["reason", "approver", "revisit_trigger"])
@pytest.mark.parametrize("value", [None, "", " \t\n ", "\u0085\u202f"])
def test_trust_approvals_schema_rejects_missing_or_blank_metadata(field, value):
    document = approval_document()
    if value is None:
        del document["approvals"][0][field]
    else:
        document["approvals"][0][field] = value
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(document, SCHEMA)


def test_trust_approvals_schema_accepts_rust_non_whitespace():
    document = approval_document()
    document["approvals"][0]["reason"] = "\u001c"
    jsonschema.validate(document, SCHEMA)
