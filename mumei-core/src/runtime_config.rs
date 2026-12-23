use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::OnceLock;

pub const RUNTIME_SCHEMA: &str = "mumei.runtime-effective-configuration/v1";
pub const RUNTIME_POLICY_SCHEMA: &str = "mumei.runtime-consumer-policy/v1";
pub const TAXONOMY_SCHEMA: &str = "mumei.option-taxonomy/v1";
pub const TAXONOMY_REVISION: &str = "2026-12-20";
pub const MAPPING_SCHEMA: &str = "mumei.option-surface-mapping/v1";
pub const MAPPING_REVISION: &str = "2026-12-20.1";
pub const PRODUCER_SCHEMA_REVISION: &str = "2026-12-20";

const TAXONOMY_JSON: &str = include_str!("../../conformance/option-taxonomy.v1.json");
const CAPABILITY_JSON: &str = include_str!("../../conformance/capability-contract.v1.json");
const MAPPING_JSON: &str = include_str!("../../inventory/mumei-option-surface-mapping.v1.json");

fn taxonomy_document() -> &'static Value {
    static DOCUMENT: OnceLock<Value> = OnceLock::new();
    DOCUMENT.get_or_init(|| serde_json::from_str(TAXONOMY_JSON).expect("embedded taxonomy JSON"))
}

fn capability_document() -> &'static Value {
    static DOCUMENT: OnceLock<Value> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| serde_json::from_str(CAPABILITY_JSON).expect("embedded capability JSON"))
}

fn mapping_document() -> &'static Value {
    static DOCUMENT: OnceLock<Value> = OnceLock::new();
    DOCUMENT.get_or_init(|| serde_json::from_str(MAPPING_JSON).expect("embedded mapping JSON"))
}

fn taxonomy_ids(key: &str) -> BTreeSet<String> {
    taxonomy_document()
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn facet_ids() -> BTreeSet<String> {
    taxonomy_document()
        .get("effect_facets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            row.get("facet_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

fn surface_rows() -> BTreeMap<String, Value> {
    mapping_document()
        .get("surfaces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            row.get("canonical_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .map(|id| (id, row.clone()))
        })
        .collect()
}

fn lane_bindings() -> BTreeMap<String, String> {
    capability_document()
        .get("lane_bindings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let lane = row
                .get("execution_lane_instance_id")
                .and_then(Value::as_str)?;
            let capability = row.get("capability_id").and_then(Value::as_str)?;
            Some((lane.to_owned(), capability.to_owned()))
        })
        .collect()
}

pub fn taxonomy_reference() -> Value {
    json!({
        "schema_version": TAXONOMY_SCHEMA,
        "taxonomy_revision": TAXONOMY_REVISION,
    })
}

pub fn static_mapping_reference() -> Value {
    json!({
        "schema_version": MAPPING_SCHEMA,
        "mapping_revision": MAPPING_REVISION,
    })
}

pub fn tagged_absent() -> Value {
    json!({ "kind": "absent" })
}

pub fn tagged_bool(value: bool) -> Value {
    json!({ "kind": "boolean", "value": value })
}

pub fn tagged_integer(value: u64) -> Value {
    json!({ "kind": "integer", "value": value })
}

pub fn tagged_string(value: &str) -> Value {
    json!({ "kind": "string", "value": value })
}

fn is_valid_tagged_value(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    if object.len() > 2 {
        return false;
    }
    match object.get("kind").and_then(Value::as_str) {
        Some("absent") => object.len() == 1,
        Some("boolean") => object.len() == 2 && object.get("value").is_some_and(Value::is_boolean),
        Some("integer") => object.get("value").and_then(Value::as_u64).is_some(),
        Some("string") => object.len() == 2 && object.get("value").is_some_and(Value::is_string),
        _ => false,
    }
}

fn tagged_inner_value(value: &Value) -> Option<&Value> {
    value.as_object()?.get("value")
}

fn exact_keys(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}

fn machine_detail_text(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
}

fn machine_detail(value: &Value) -> bool {
    value.as_str().is_some_and(machine_detail_text)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeValidationIssue {
    pub code: &'static str,
    pub atom_index: Option<usize>,
}

impl RuntimeValidationIssue {
    fn new(code: &'static str) -> Self {
        Self {
            code,
            atom_index: None,
        }
    }

    fn atom(code: &'static str, atom_index: usize) -> Self {
        Self {
            code,
            atom_index: Some(atom_index),
        }
    }

    pub fn as_json(&self) -> Value {
        let mut value = json!({ "code": self.code });
        if let Some(atom_index) = self.atom_index {
            value["atom_index"] = json!(atom_index);
        }
        value
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeValidation {
    Absent,
    Valid,
    Invalid(Vec<RuntimeValidationIssue>),
}

impl RuntimeValidation {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Absent => "runtime_provenance_not_established",
            Self::Valid => "valid",
            Self::Invalid(_) => "invalid",
        }
    }

    pub fn issues(&self) -> &[RuntimeValidationIssue] {
        match self {
            Self::Invalid(issues) => issues,
            _ => &[],
        }
    }
}

fn push_unless(condition: bool, issues: &mut Vec<RuntimeValidationIssue>, code: &'static str) {
    if !condition {
        issues.push(RuntimeValidationIssue::new(code));
    }
}

fn validate_surface_inputs(
    runtime: &Map<String, Value>,
    rows: &BTreeMap<String, Value>,
    provenance: &BTreeSet<String>,
    resolution: &BTreeSet<String>,
    applicability: &BTreeSet<String>,
    secret_policies: &BTreeSet<String>,
    issues: &mut Vec<RuntimeValidationIssue>,
) {
    let allowed_surface_kinds: HashSet<&str> = [
        "cli_option",
        "config_key",
        "environment_variable",
        "mcp_parameter",
    ]
    .into_iter()
    .collect();
    let allowed_capture_points: HashSet<&str> = [
        "argv_pre_profile",
        "manifest_parse",
        "process_start",
        "mcp_tool_input",
        "pre_internal_propagation",
        "post_resolution",
    ]
    .into_iter()
    .collect();
    let Some(inputs) = runtime.get("surface_inputs").and_then(Value::as_array) else {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
        return;
    };
    let mut seen = HashSet::new();
    for input in inputs {
        if !exact_keys(
            input,
            &[
                "canonical_id",
                "surface_kind",
                "spelling",
                "value",
                "provenance_kind",
                "capture_point",
                "resolution_state",
                "applicability_state",
                "secret_value_policy",
                "source_detail",
            ],
        ) {
            issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
            continue;
        }
        let canonical_id = input
            .get("canonical_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(row) = rows.get(canonical_id) else {
            issues.push(RuntimeValidationIssue::new("unknown_canonical_id"));
            continue;
        };
        if row
            .get("lifecycle_state")
            .and_then(Value::as_str)
            .is_some_and(|state| state != "active")
        {
            issues.push(RuntimeValidationIssue::new("unsupported_lifecycle_state"));
        }
        let capture_point = input
            .get("capture_point")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !seen.insert((canonical_id.to_owned(), capture_point.to_owned())) {
            issues.push(RuntimeValidationIssue::new("duplicate_surface_input"));
        }
        push_unless(
            input
                .get("surface_kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| allowed_surface_kinds.contains(kind))
                && input.get("surface_kind") == row.get("surface_kind"),
            issues,
            "malformed_runtime_object",
        );
        push_unless(
            input.get("spelling") == row.get("spelling"),
            issues,
            "malformed_runtime_object",
        );
        push_unless(
            input.get("value").is_some_and(is_valid_tagged_value),
            issues,
            "malformed_runtime_object",
        );
        push_unless(
            input
                .get("provenance_kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| provenance.contains(kind)),
            issues,
            "unknown_provenance_kind",
        );
        push_unless(
            input
                .get("capture_point")
                .and_then(Value::as_str)
                .is_some_and(|point| allowed_capture_points.contains(point)),
            issues,
            "malformed_runtime_object",
        );
        push_unless(
            input
                .get("resolution_state")
                .and_then(Value::as_str)
                .is_some_and(|state| resolution.contains(state)),
            issues,
            "unknown_resolution_state",
        );
        push_unless(
            input
                .get("applicability_state")
                .and_then(Value::as_str)
                .is_some_and(|state| applicability.contains(state)),
            issues,
            "unknown_applicability_state",
        );
        push_unless(
            input
                .get("secret_value_policy")
                .and_then(Value::as_str)
                .is_some_and(|state| secret_policies.contains(state)),
            issues,
            "unknown_secret_value_policy",
        );
        push_unless(
            input.get("source_detail").is_some_and(machine_detail),
            issues,
            "free_form_producer_text",
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_effective_settings(
    runtime: &Map<String, Value>,
    facets: &BTreeSet<String>,
    rows: &BTreeMap<String, Value>,
    provenance: &BTreeSet<String>,
    resolution: &BTreeSet<String>,
    applicability: &BTreeSet<String>,
    execution_states: &BTreeSet<&str>,
    issues: &mut Vec<RuntimeValidationIssue>,
) {
    let Some(settings) = runtime.get("effective_settings").and_then(Value::as_array) else {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
        return;
    };
    for setting in settings {
        if !exact_keys(
            setting,
            &[
                "facet_id",
                "value",
                "input_refs",
                "resolution_state",
                "provenance_kind",
                "applicability_state",
                "execution_state",
                "detail",
            ],
        ) {
            issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
            continue;
        }
        push_unless(
            setting
                .get("facet_id")
                .and_then(Value::as_str)
                .is_some_and(|facet| facets.contains(facet)),
            issues,
            "unknown_effect_facet",
        );
        push_unless(
            setting.get("value").is_some_and(is_valid_tagged_value),
            issues,
            "malformed_runtime_object",
        );
        let refs_valid = setting
            .get("input_refs")
            .and_then(Value::as_array)
            .is_some_and(|refs| {
                refs.iter()
                    .all(|reference| reference.as_str().is_some_and(|id| rows.contains_key(id)))
            });
        push_unless(refs_valid, issues, "unknown_canonical_id");
        push_unless(
            setting
                .get("resolution_state")
                .and_then(Value::as_str)
                .is_some_and(|state| resolution.contains(state)),
            issues,
            "unknown_resolution_state",
        );
        push_unless(
            setting
                .get("provenance_kind")
                .and_then(Value::as_str)
                .is_some_and(|state| provenance.contains(state)),
            issues,
            "unknown_provenance_kind",
        );
        push_unless(
            setting
                .get("applicability_state")
                .and_then(Value::as_str)
                .is_some_and(|state| applicability.contains(state)),
            issues,
            "unknown_applicability_state",
        );
        push_unless(
            setting
                .get("execution_state")
                .and_then(Value::as_str)
                .is_some_and(|state| execution_states.contains(state)),
            issues,
            "unknown_execution_state",
        );
        push_unless(
            setting.get("detail").is_some_and(machine_detail),
            issues,
            "free_form_producer_text",
        );
    }
}

fn validate_lanes(
    runtime: &Map<String, Value>,
    lanes: &BTreeMap<String, String>,
    applicability: &BTreeSet<String>,
    execution_states: &BTreeSet<&str>,
    issues: &mut Vec<RuntimeValidationIssue>,
) {
    let Some(rows) = runtime.get("lanes").and_then(Value::as_array) else {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
        return;
    };
    for lane in rows {
        if !exact_keys(
            lane,
            &[
                "execution_lane_instance_id",
                "capability_id",
                "execution_state",
                "applicability_state",
                "detail",
            ],
        ) {
            issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
            continue;
        }
        let lane_id = lane
            .get("execution_lane_instance_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let capability = lane
            .get("capability_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if lanes.get(lane_id) != Some(&capability.to_owned()) {
            issues.push(RuntimeValidationIssue::new("unknown_lane_binding"));
        }
        push_unless(
            lane.get("execution_state")
                .and_then(Value::as_str)
                .is_some_and(|state| execution_states.contains(state)),
            issues,
            "unknown_execution_state",
        );
        push_unless(
            lane.get("applicability_state")
                .and_then(Value::as_str)
                .is_some_and(|state| applicability.contains(state)),
            issues,
            "unknown_applicability_state",
        );
        push_unless(
            lane.get("detail").is_some_and(machine_detail),
            issues,
            "free_form_producer_text",
        );
    }
}

fn validate_cache_lane(
    value: Option<&Value>,
    applicability: &BTreeSet<String>,
    execution_states: &BTreeSet<&str>,
) -> bool {
    let Some(value) = value else {
        return false;
    };
    if !exact_keys(
        value,
        &[
            "applicability_state",
            "execution_state",
            "outcome",
            "detail",
        ],
    ) {
        return false;
    }
    let outcome_valid = matches!(
        value.get("outcome").and_then(Value::as_str),
        Some(
            "hit" | "miss" | "reused" | "disabled" | "not_executed" | "not_applicable" | "unknown"
        )
    );
    outcome_valid
        && value
            .get("applicability_state")
            .and_then(Value::as_str)
            .is_some_and(|state| applicability.contains(state))
        && value
            .get("execution_state")
            .and_then(Value::as_str)
            .is_some_and(|state| execution_states.contains(state))
        && value.get("detail").is_some_and(machine_detail)
}

fn validate_atom_semantic_dimension(
    value: Option<&Value>,
    facets: &BTreeSet<String>,
    rows: &BTreeMap<String, Value>,
    provenance: &BTreeSet<String>,
    resolution: &BTreeSet<String>,
) -> bool {
    let Some(value) = value else {
        return false;
    };
    if !exact_keys(
        value,
        &[
            "facet_id",
            "value",
            "input_refs",
            "resolution_state",
            "provenance_kind",
            "crosscheck",
        ],
    ) {
        return false;
    }
    let refs_valid = value
        .get("input_refs")
        .and_then(Value::as_array)
        .is_some_and(|refs| {
            refs.iter()
                .all(|reference| reference.as_str().is_some_and(|id| rows.contains_key(id)))
        });
    value
        .get("facet_id")
        .and_then(Value::as_str)
        .is_some_and(|facet| facets.contains(facet))
        && value.get("value").is_some_and(is_valid_tagged_value)
        && refs_valid
        && value
            .get("resolution_state")
            .and_then(Value::as_str)
            .is_some_and(|state| resolution.contains(state))
        && value
            .get("provenance_kind")
            .and_then(Value::as_str)
            .is_some_and(|state| provenance.contains(state))
        && matches!(
            value.get("crosscheck").and_then(Value::as_str),
            Some("consistent" | "contradictory" | "not_evaluated")
        )
}

#[allow(clippy::too_many_arguments)]
fn validate_atoms(
    runtime: &Map<String, Value>,
    cert_atom_count: usize,
    facets: &BTreeSet<String>,
    rows: &BTreeMap<String, Value>,
    provenance: &BTreeSet<String>,
    resolution: &BTreeSet<String>,
    applicability: &BTreeSet<String>,
    execution_states: &BTreeSet<&str>,
    issues: &mut Vec<RuntimeValidationIssue>,
) {
    let Some(atoms) = runtime.get("atoms").and_then(Value::as_array) else {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
        return;
    };
    let mut seen = HashSet::new();
    for atom in atoms {
        let atom_index = atom.get("atom_index").and_then(Value::as_u64);
        let Some(atom_index) = atom_index else {
            issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
            continue;
        };
        let atom_index = atom_index as usize;
        if atom_index >= cert_atom_count {
            issues.push(RuntimeValidationIssue::atom(
                "atom_index_out_of_range",
                atom_index,
            ));
        }
        if !seen.insert(atom_index) {
            issues.push(RuntimeValidationIssue::atom(
                "duplicate_atom_index",
                atom_index,
            ));
        }
        if !exact_keys(
            atom,
            &[
                "atom_index",
                "semantic_model",
                "solver_timeout",
                "solver_execution",
                "cache_reuse",
                "property_based_test",
                "assurance_checks",
            ],
        ) {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
            continue;
        }
        let semantic = atom.get("semantic_model").and_then(Value::as_object);
        let semantic_valid = semantic.is_some_and(|semantic| {
            exact_keys(
                &Value::Object(semantic.clone()),
                &["integer_encoding", "f64_model"],
            ) && validate_atom_semantic_dimension(
                semantic.get("integer_encoding"),
                facets,
                rows,
                provenance,
                resolution,
            ) && validate_atom_semantic_dimension(
                semantic.get("f64_model"),
                facets,
                rows,
                provenance,
                resolution,
            )
        });
        if !semantic_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        }
        let timeout_valid = atom
            .get("solver_timeout")
            .and_then(Value::as_object)
            .is_some_and(|timeout| {
                exact_keys(
                    &Value::Object(timeout.clone()),
                    &[
                        "base_ms",
                        "multiplier",
                        "multiplier_reasons",
                        "effective_ms",
                        "resolution_state",
                    ],
                ) && timeout.get("base_ms").and_then(Value::as_u64).is_some()
                    && matches!(
                        timeout.get("multiplier").and_then(Value::as_u64),
                        Some(1..=3)
                    )
                    && timeout
                        .get("multiplier_reasons")
                        .and_then(Value::as_array)
                        .is_some_and(|reasons| {
                            reasons.iter().all(|reason| {
                                matches!(
                                    reason.as_str(),
                                    Some("string_constraints" | "array_forall")
                                )
                            })
                        })
                    && timeout
                        .get("effective_ms")
                        .and_then(Value::as_u64)
                        .zip(timeout.get("base_ms").and_then(Value::as_u64))
                        .zip(timeout.get("multiplier").and_then(Value::as_u64))
                        .is_some_and(|((effective, base), multiplier)| {
                            effective == base * multiplier
                        })
                    && timeout
                        .get("resolution_state")
                        .and_then(Value::as_str)
                        .is_some_and(|state| resolution.contains(state))
            });
        if !timeout_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        }
        let execution_valid = atom
            .get("solver_execution")
            .and_then(Value::as_object)
            .is_some_and(|execution| {
                exact_keys(
                    &Value::Object(execution.clone()),
                    &[
                        "execution_state",
                        "fresh_solver_invocation",
                        "reuse_kind",
                        "detail",
                    ],
                ) && execution
                    .get("execution_state")
                    .and_then(Value::as_str)
                    .is_some_and(|state| execution_states.contains(state))
                    && execution
                        .get("fresh_solver_invocation")
                        .is_some_and(Value::is_boolean)
                    && matches!(
                        execution.get("reuse_kind").and_then(Value::as_str),
                        Some("none" | "project_cache" | "proof_store" | "import" | "unknown")
                    )
                    && execution.get("detail").is_some_and(machine_detail)
            });
        if !execution_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        } else if let Some(execution) = atom.get("solver_execution") {
            let fresh = execution
                .get("fresh_solver_invocation")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let reuse_kind = execution
                .get("reuse_kind")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if fresh && reuse_kind != "none" {
                issues.push(RuntimeValidationIssue::atom(
                    "reuse_marked_fresh",
                    atom_index,
                ));
            }
        }
        let cache_valid = atom
            .get("cache_reuse")
            .and_then(Value::as_object)
            .is_some_and(|cache| {
                exact_keys(
                    &Value::Object(cache.clone()),
                    &[
                        "project_cache",
                        "proof_store",
                        "query_cache",
                        "import_reuse",
                    ],
                ) && validate_cache_lane(
                    cache.get("project_cache"),
                    applicability,
                    execution_states,
                ) && validate_cache_lane(cache.get("proof_store"), applicability, execution_states)
                    && validate_cache_lane(
                        cache.get("query_cache"),
                        applicability,
                        execution_states,
                    )
                    && validate_cache_lane(
                        cache.get("import_reuse"),
                        applicability,
                        execution_states,
                    )
            });
        if !cache_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        }
        let property_valid = atom
            .get("property_based_test")
            .and_then(Value::as_object)
            .is_some_and(|property| {
                exact_keys(
                    &Value::Object(property.clone()),
                    &[
                        "configured",
                        "count",
                        "seed",
                        "max_shrink_steps",
                        "execution_state",
                    ],
                ) && property.get("configured").is_some_and(Value::is_boolean)
                    && property.get("count").is_some_and(is_valid_tagged_value)
                    && property.get("seed").is_some_and(is_valid_tagged_value)
                    && property
                        .get("max_shrink_steps")
                        .is_some_and(is_valid_tagged_value)
                    && property
                        .get("execution_state")
                        .and_then(Value::as_str)
                        .is_some_and(|state| execution_states.contains(state))
            });
        if !property_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        }
        let assurance_valid = atom
            .get("assurance_checks")
            .and_then(Value::as_object)
            .is_some_and(|checks| {
                exact_keys(
                    &Value::Object(checks.clone()),
                    &[
                        "vacuity_check",
                        "fixed_width_overflow_check",
                        "loop_detection",
                    ],
                ) && checks
                    .get("vacuity_check")
                    .is_some_and(is_valid_tagged_value)
                    && checks
                        .get("fixed_width_overflow_check")
                        .is_some_and(is_valid_tagged_value)
                    && checks
                        .get("loop_detection")
                        .is_some_and(is_valid_tagged_value)
            });
        if !assurance_valid {
            issues.push(RuntimeValidationIssue::atom(
                "malformed_runtime_object",
                atom_index,
            ));
        }
    }
    for atom_index in 0..cert_atom_count {
        if !seen.contains(&atom_index) {
            issues.push(RuntimeValidationIssue::atom(
                "missing_atom_runtime",
                atom_index,
            ));
        }
    }
}

fn validate_semantic_crosscheck(
    runtime: &Map<String, Value>,
    cert: &crate::proof_cert::ProofCertificate,
    issues: &mut Vec<RuntimeValidationIssue>,
) {
    let Some(crosscheck) = runtime
        .get("semantic_crosscheck")
        .and_then(Value::as_object)
    else {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
        return;
    };
    if !exact_keys(&Value::Object(crosscheck.clone()), &["state", "checks"])
        || !matches!(
            crosscheck.get("state").and_then(Value::as_str),
            Some("consistent" | "contradictory" | "not_evaluated")
        )
        || crosscheck.get("checks").and_then(Value::as_array).is_none()
    {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
    }

    let Some(atoms) = runtime.get("atoms").and_then(Value::as_array) else {
        return;
    };
    for runtime_atom in atoms {
        let Some(atom_index) = runtime_atom
            .get("atom_index")
            .and_then(Value::as_u64)
            .map(|index| index as usize)
        else {
            continue;
        };
        let Some(cert_atom) = cert.atoms.get(atom_index) else {
            continue;
        };
        let Some(evidence) = cert_atom.evidence_generation.as_ref() else {
            continue;
        };
        let Some(semantic) = runtime_atom.get("semantic_model") else {
            continue;
        };
        let integer = semantic
            .get("integer_encoding")
            .and_then(|dimension| dimension.get("value"))
            .and_then(tagged_inner_value)
            .and_then(Value::as_str);
        if integer != Some(evidence.semantic_model.integer_encoding.as_str()) {
            issues.push(RuntimeValidationIssue::atom(
                "semantic_contradiction_integer_encoding",
                atom_index,
            ));
        }
        let f64_model = semantic
            .get("f64_model")
            .and_then(|dimension| dimension.get("value"))
            .and_then(tagged_inner_value)
            .and_then(Value::as_str);
        if f64_model != Some(evidence.semantic_model.f64_model.as_str()) {
            issues.push(RuntimeValidationIssue::atom(
                "semantic_contradiction_f64_model",
                atom_index,
            ));
        }
        let fixed_width = runtime_atom
            .get("assurance_checks")
            .and_then(|checks| checks.get("fixed_width_overflow_check"))
            .and_then(tagged_inner_value)
            .and_then(Value::as_bool);
        if fixed_width != Some(evidence.additional_checks.fixed_width_overflow_check) {
            issues.push(RuntimeValidationIssue::atom(
                "semantic_contradiction_fixed_width_overflow",
                atom_index,
            ));
        }
        let vacuity = runtime_atom
            .get("assurance_checks")
            .and_then(|checks| checks.get("vacuity_check"))
            .and_then(tagged_inner_value)
            .and_then(Value::as_bool);
        if vacuity != Some(evidence.assurance_checks.vacuity_check) {
            issues.push(RuntimeValidationIssue::atom(
                "semantic_contradiction_vacuity_check",
                atom_index,
            ));
        }
    }
}

pub fn validate_runtime_effective_configuration(
    cert: &crate::proof_cert::ProofCertificate,
) -> RuntimeValidation {
    let Some(runtime) = cert.runtime_effective_configuration.as_ref() else {
        return RuntimeValidation::Absent;
    };
    let mut issues = Vec::new();
    let Some(runtime_object) = runtime.as_object() else {
        return RuntimeValidation::Invalid(vec![RuntimeValidationIssue::new(
            "malformed_runtime_object",
        )]);
    };
    if !exact_keys(
        runtime,
        &[
            "schema",
            "taxonomy",
            "static_mapping",
            "producer",
            "lane_binding",
            "surface_inputs",
            "effective_settings",
            "lanes",
            "atoms",
            "coverage",
            "semantic_crosscheck",
        ],
    ) {
        issues.push(RuntimeValidationIssue::new("malformed_runtime_object"));
    }
    if runtime.get("schema").and_then(Value::as_str) != Some(RUNTIME_SCHEMA) {
        issues.push(RuntimeValidationIssue::new("unsupported_runtime_schema"));
    }
    if runtime.get("taxonomy") != Some(&taxonomy_reference())
        || runtime.get("static_mapping") != Some(&static_mapping_reference())
    {
        issues.push(RuntimeValidationIssue::new(
            "unsupported_runtime_artifact_revision",
        ));
    }
    let producer_valid = runtime
        .get("producer")
        .and_then(Value::as_object)
        .is_some_and(|producer| {
            exact_keys(
                &Value::Object(producer.clone()),
                &["name", "version", "producer_schema_revision"],
            ) && producer.get("name").and_then(Value::as_str) == Some("mumei")
                && producer
                    .get("version")
                    .and_then(Value::as_str)
                    .is_some_and(|version| !version.is_empty())
                && producer
                    .get("producer_schema_revision")
                    .and_then(Value::as_str)
                    == Some(PRODUCER_SCHEMA_REVISION)
        });
    push_unless(
        producer_valid,
        &mut issues,
        "unsupported_runtime_producer_revision",
    );
    let lanes = lane_bindings();
    let lane_valid = runtime
        .get("lane_binding")
        .and_then(Value::as_object)
        .is_some_and(|binding| {
            (exact_keys(
                &Value::Object(binding.clone()),
                &["capability_id", "execution_lane_instance_id"],
            ) || exact_keys(
                &Value::Object(binding.clone()),
                &[
                    "capability_id",
                    "execution_lane_instance_id",
                    "invocation_surface",
                ],
            )) && binding
                .get("execution_lane_instance_id")
                .and_then(Value::as_str)
                .and_then(|lane| lanes.get(lane))
                .is_some_and(|expected| {
                    Some(expected.as_str()) == binding.get("capability_id").and_then(Value::as_str)
                })
                && binding
                    .get("invocation_surface")
                    .map(|surface| surface.as_str().is_some_and(machine_detail_text))
                    .unwrap_or(true)
        });
    push_unless(lane_valid, &mut issues, "unknown_lane_binding");

    let rows = surface_rows();
    let facets = facet_ids();
    let provenance = taxonomy_ids("provenance_kinds");
    let resolution = taxonomy_ids("resolution_states");
    let applicability = taxonomy_ids("applicability_states");
    let secret_policies = taxonomy_ids("secret_value_policies");
    let execution_states: BTreeSet<&str> = [
        "resolved",
        "not_evaluated",
        "not_applicable",
        "feature_not_executed",
    ]
    .into_iter()
    .collect();

    validate_surface_inputs(
        runtime_object,
        &rows,
        &provenance,
        &resolution,
        &applicability,
        &secret_policies,
        &mut issues,
    );
    validate_effective_settings(
        runtime_object,
        &facets,
        &rows,
        &provenance,
        &resolution,
        &applicability,
        &execution_states,
        &mut issues,
    );
    validate_lanes(
        runtime_object,
        &lanes,
        &applicability,
        &execution_states,
        &mut issues,
    );
    validate_atoms(
        runtime_object,
        cert.atoms.len(),
        &facets,
        &rows,
        &provenance,
        &resolution,
        &applicability,
        &execution_states,
        &mut issues,
    );

    let coverage_valid = runtime
        .get("coverage")
        .and_then(Value::as_object)
        .is_some_and(|coverage| {
            exact_keys(
                &Value::Object(coverage.clone()),
                &[
                    "complete_for_slice",
                    "unmapped_evidence_affecting_surfaces",
                    "notes",
                ],
            ) && coverage
                .get("complete_for_slice")
                .is_some_and(Value::is_boolean)
                && coverage
                    .get("unmapped_evidence_affecting_surfaces")
                    .and_then(Value::as_array)
                    .is_some()
                && coverage
                    .get("notes")
                    .and_then(Value::as_array)
                    .is_some_and(|notes| notes.iter().all(machine_detail))
        });
    push_unless(coverage_valid, &mut issues, "malformed_runtime_object");
    if runtime
        .get("coverage")
        .and_then(|coverage| coverage.get("unmapped_evidence_affecting_surfaces"))
        .and_then(Value::as_array)
        .is_some_and(|unmapped| !unmapped.is_empty())
    {
        issues.push(RuntimeValidationIssue::new(
            "unmapped_evidence_affecting_surface",
        ));
    }
    if runtime
        .get("coverage")
        .and_then(|coverage| coverage.get("complete_for_slice"))
        .and_then(Value::as_bool)
        != Some(true)
    {
        issues.push(RuntimeValidationIssue::new("incomplete_runtime_coverage"));
    }

    validate_semantic_crosscheck(runtime_object, cert, &mut issues);

    if issues.is_empty() {
        RuntimeValidation::Valid
    } else {
        RuntimeValidation::Invalid(issues)
    }
}

fn contains_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(values) => values.iter().any(contains_null),
        Value::Object(fields) => fields.values().any(contains_null),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePolicyFailure {
    pub requirement_index: usize,
    pub code: &'static str,
    pub atom_index: Option<usize>,
}

impl RuntimePolicyFailure {
    pub fn as_json(&self) -> Value {
        let mut value = json!({
            "requirement_index": self.requirement_index,
            "code": self.code,
        });
        if let Some(atom_index) = self.atom_index {
            value["atom_index"] = json!(atom_index);
        }
        value
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimePolicyEvaluation {
    InvalidPolicy,
    NotEstablished,
    Accepted,
    Rejected(Vec<RuntimePolicyFailure>),
}

impl RuntimePolicyEvaluation {
    pub fn status(&self) -> &'static str {
        match self {
            Self::InvalidPolicy => "invalid",
            Self::NotEstablished => "not_established",
            Self::Accepted => "accepted",
            Self::Rejected(_) => "rejected",
        }
    }

    pub fn failures(&self) -> &[RuntimePolicyFailure] {
        match self {
            Self::Rejected(failures) => failures,
            _ => &[],
        }
    }

    pub fn failure(&self) -> bool {
        !matches!(self, Self::Accepted)
    }
}

fn tagged_matches(tagged: &Value, expected: &Value) -> bool {
    tagged_inner_value(tagged) == Some(expected)
}

fn validate_policy_shape(policy: &Value) -> bool {
    if !exact_keys(policy, &["schema", "requirements"])
        || policy.get("schema").and_then(Value::as_str) != Some(RUNTIME_POLICY_SCHEMA)
        || contains_null(policy)
    {
        return false;
    }
    let Some(requirements) = policy.get("requirements").and_then(Value::as_array) else {
        return false;
    };
    requirements.len() <= 64
        && requirements.iter().all(|requirement| {
            let Some(object) = requirement.as_object() else {
                return false;
            };
            match object.get("kind").and_then(Value::as_str) {
                Some("surface_value") => {
                    let keys_ok = exact_keys(
                        requirement,
                        &["kind", "canonical_id", "value", "provenance_any_of"],
                    ) || exact_keys(requirement, &["kind", "canonical_id", "value"]);
                    let canonical_ok = requirement
                        .get("canonical_id")
                        .and_then(Value::as_str)
                        .is_some();
                    let value_ok = requirement
                        .get("value")
                        .is_some_and(|v| v.is_boolean() || v.as_u64().is_some() || v.is_string());
                    let provenance_ok = match requirement.get("provenance_any_of") {
                        None => true,
                        Some(Value::Array(items)) if !items.is_empty() => {
                            let allowed = taxonomy_ids("provenance_kinds");
                            items.iter().all(|item| {
                                item.as_str().is_some_and(|kind| allowed.contains(kind))
                            })
                        }
                        Some(_) => false,
                    };
                    keys_ok && canonical_ok && value_ok && provenance_ok
                }
                Some("atom_execution") => {
                    exact_keys(
                        requirement,
                        &[
                            "kind",
                            "atom_index",
                            "fresh_solver_invocation",
                            "execution_state",
                        ],
                    ) && requirement
                        .get("atom_index")
                        .and_then(Value::as_u64)
                        .is_some()
                        && requirement
                            .get("fresh_solver_invocation")
                            .is_some_and(Value::is_boolean)
                        && matches!(
                            requirement.get("execution_state").and_then(Value::as_str),
                            Some(
                                "resolved"
                                    | "not_evaluated"
                                    | "not_applicable"
                                    | "feature_not_executed"
                            )
                        )
                }
                Some("atom_timeout") => {
                    exact_keys(
                        requirement,
                        &[
                            "kind",
                            "atom_index",
                            "base_ms",
                            "multiplier",
                            "effective_ms",
                        ],
                    ) && requirement
                        .get("atom_index")
                        .and_then(Value::as_u64)
                        .is_some()
                        && requirement.get("base_ms").and_then(Value::as_u64).is_some()
                        && matches!(
                            requirement.get("multiplier").and_then(Value::as_u64),
                            Some(1..=3)
                        )
                        && requirement
                            .get("effective_ms")
                            .and_then(Value::as_u64)
                            .is_some()
                }
                _ => false,
            }
        })
}

pub fn evaluate_runtime_policy(
    policy_bytes: &[u8],
    runtime: Option<&Value>,
) -> RuntimePolicyEvaluation {
    let Ok(policy) = serde_json::from_slice::<Value>(policy_bytes) else {
        return RuntimePolicyEvaluation::InvalidPolicy;
    };
    if !validate_policy_shape(&policy) {
        return RuntimePolicyEvaluation::InvalidPolicy;
    }
    let Some(runtime) = runtime else {
        return RuntimePolicyEvaluation::NotEstablished;
    };
    let rows = surface_rows();
    let mut failures = Vec::new();
    for (index, requirement) in policy
        .get("requirements")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        match requirement.get("kind").and_then(Value::as_str) {
            Some("surface_value") => {
                let canonical_id = requirement
                    .get("canonical_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !rows.contains_key(canonical_id) {
                    failures.push(RuntimePolicyFailure {
                        requirement_index: index,
                        code: "unknown_canonical_id",
                        atom_index: None,
                    });
                    continue;
                }
                let Some(inputs) = runtime.get("surface_inputs").and_then(Value::as_array) else {
                    failures.push(RuntimePolicyFailure {
                        requirement_index: index,
                        code: "runtime_fact_not_established",
                        atom_index: None,
                    });
                    continue;
                };
                let expected = requirement.get("value").unwrap_or(&Value::Null);
                let provenance_any_of = requirement
                    .get("provenance_any_of")
                    .and_then(Value::as_array);
                let matched = inputs.iter().any(|input| {
                    input.get("canonical_id").and_then(Value::as_str) == Some(canonical_id)
                        && input
                            .get("value")
                            .is_some_and(|tagged| tagged_matches(tagged, expected))
                        && provenance_any_of.is_none_or(|allowed| {
                            allowed.iter().any(|allowed_kind| {
                                input.get("provenance_kind") == Some(allowed_kind)
                            })
                        })
                });
                if !matched {
                    failures.push(RuntimePolicyFailure {
                        requirement_index: index,
                        code: "surface_value_mismatch",
                        atom_index: None,
                    });
                }
            }
            Some("atom_execution") => {
                let atom_index = requirement
                    .get("atom_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(usize::MAX as u64) as usize;
                let atom = runtime
                    .get("atoms")
                    .and_then(Value::as_array)
                    .and_then(|atoms| {
                        atoms.iter().find(|atom| {
                            atom.get("atom_index").and_then(Value::as_u64)
                                == Some(atom_index as u64)
                        })
                    });
                let matched = atom.is_some_and(|atom| {
                    atom.get("solver_execution").is_some_and(|execution| {
                        execution.get("fresh_solver_invocation")
                            == requirement.get("fresh_solver_invocation")
                            && execution.get("execution_state")
                                == requirement.get("execution_state")
                    })
                });
                if !matched {
                    failures.push(RuntimePolicyFailure {
                        requirement_index: index,
                        code: "atom_execution_mismatch",
                        atom_index: Some(atom_index),
                    });
                }
            }
            Some("atom_timeout") => {
                let atom_index = requirement
                    .get("atom_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(usize::MAX as u64) as usize;
                let atom = runtime
                    .get("atoms")
                    .and_then(Value::as_array)
                    .and_then(|atoms| {
                        atoms.iter().find(|atom| {
                            atom.get("atom_index").and_then(Value::as_u64)
                                == Some(atom_index as u64)
                        })
                    });
                let matched = atom.is_some_and(|atom| {
                    atom.get("solver_timeout").is_some_and(|timeout| {
                        timeout.get("resolution_state").and_then(Value::as_str) == Some("resolved")
                            && timeout.get("base_ms") == requirement.get("base_ms")
                            && timeout.get("multiplier") == requirement.get("multiplier")
                            && timeout.get("effective_ms") == requirement.get("effective_ms")
                    })
                });
                if !matched {
                    failures.push(RuntimePolicyFailure {
                        requirement_index: index,
                        code: "atom_timeout_mismatch",
                        atom_index: Some(atom_index),
                    });
                }
            }
            _ => return RuntimePolicyEvaluation::InvalidPolicy,
        }
    }
    if failures.is_empty() {
        RuntimePolicyEvaluation::Accepted
    } else {
        RuntimePolicyEvaluation::Rejected(failures)
    }
}
