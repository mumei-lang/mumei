use super::*;
use serde_json::json;

fn digest(byte: u8) -> String {
    format!("{:064x}", byte)
}

fn object_descriptor() -> object_acceptance::ObjectAcceptanceDescriptor {
    object_acceptance::decode(include_bytes!(
        "../../../tests/fixtures/verification-evidence/native_object_acceptance_shape.json"
    ))
    .unwrap()
}

fn semantic_contract() -> semantic_contract::SemanticContract {
    semantic_contract::extract_pure_i64_contract(
        include_str!("../../../tests/fixtures/semantic_contract_clamp.mm"),
        "clamp.mm",
        None,
        false,
    )
    .unwrap()
}

fn valid_projected_edge() -> TransformationEdge {
    let descriptor = object_descriptor();
    project_object_acceptance_edge(
        &descriptor,
        &descriptor.object_translation.transformations[0],
    )
    .unwrap()
}

#[test]
fn object_acceptance_projection_uses_common_vocabulary_without_verdict_change() {
    let descriptor = object_descriptor();
    let projected = project_object_acceptance_edge(
        &descriptor,
        &descriptor.object_translation.transformations[0],
    )
    .unwrap();
    assert_eq!(projected.schema_version, SCHEMA_VERSION);
    assert_eq!(projected.relation_kind, RelationKind::Refinement);
    assert_eq!(projected.status, EdgeStatus::Checked);
    assert_eq!(projected.from.node, "llvm_ir");
    assert_eq!(projected.to.node, "object_code");
    assert_eq!(projected.to.sha256.as_deref(), Some(&digest(3)[..]));
    assert_eq!(
        projected.bounded_profile.as_deref(),
        Some(descriptor.scope.as_str())
    );
    assert_eq!(projected.consumer_recheck.state, RecheckState::Available);
    assert_eq!(projected.boundary, PROJECTION_BOUNDARY);
    assert!(!projected.excluded_behavior.is_empty());
}

#[test]
fn object_projection_fixture_is_the_exact_serialized_shape() {
    let descriptor = object_descriptor();
    let projected = project_object_acceptance_edge(
        &descriptor,
        &descriptor.object_translation.transformations[0],
    )
    .unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/transformation-edge/object_acceptance_edge.json"
    ))
    .unwrap();
    assert_eq!(serde_json::to_value(projected).unwrap(), fixture);
}

#[test]
fn semantic_contract_projection_preserves_unchecked_edges() {
    let contract = semantic_contract();
    let llvm_edge = contract
        .transformations
        .iter()
        .find(|edge| edge.to == "llvm_ir")
        .unwrap();
    let projected = project_semantic_contract_edge(&contract, llvm_edge).unwrap();
    assert_eq!(projected.relation_kind, RelationKind::Refinement);
    assert_eq!(projected.status, EdgeStatus::Unchecked);
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert_eq!(
        projected.backend.compiler_version.as_deref(),
        Some(contract.compiler_version)
    );
    let hir_edge = contract
        .transformations
        .iter()
        .find(|edge| edge.to == "hir")
        .unwrap();
    let projected_hir = project_semantic_contract_edge(&contract, hir_edge).unwrap();
    assert_eq!(projected_hir.status, EdgeStatus::Unchecked);
}

#[test]
fn whole_surface_projection_helpers_cover_object_and_semantic_edges() {
    let descriptor = object_descriptor();
    let object_edges = project_object_acceptance(&descriptor).unwrap_or_else(|error| {
        panic!(
            "object projection failed after fixture edge inspection: {error:?}; edges={:?}",
            descriptor.object_translation.transformations
        )
    });
    assert_eq!(
        object_edges.len(),
        descriptor.object_translation.transformations.len()
    );
    assert!(object_edges
        .iter()
        .all(|edge| edge.projection.surface == ProjectionSurface::NativeObjectAcceptance));

    let contract = semantic_contract();
    let semantic_edges = project_semantic_contract(&contract).unwrap();
    assert_eq!(semantic_edges.len(), contract.transformations.len());
    assert!(semantic_edges
        .iter()
        .all(|edge| edge.projection.surface == ProjectionSurface::SemanticContractSidecar));
}

#[test]
fn native_semantic_contract_method_strings_do_not_become_checked_edges() {
    let mut contract = semantic_contract();
    contract.emit_native_object_transformations();
    contract.emit_native_hir_llvm_transformation();
    let edges = project_semantic_contract(&contract).unwrap();
    assert_eq!(edges.len(), 9);
    let method_only_edges: Vec<_> = edges
        .iter()
        .filter(|edge| {
            edge.projection
                .legacy
                .validation
                .as_deref()
                .is_some_and(|validation| validation.starts_with("checked_"))
        })
        .collect();
    assert_eq!(method_only_edges.len(), 4);
    for edge in method_only_edges {
        assert_eq!(edge.status, EdgeStatus::Unchecked);
        assert_eq!(edge.bounded_profile.as_deref(), Some(contract.profile));
        assert!(!edge.excluded_behavior.is_empty());
    }
    assert!(!edges.iter().any(|edge| edge.status == EdgeStatus::Checked));
}

#[test]
fn semantic_and_chain_projection_fixtures_are_exact_serialized_shapes() {
    let contract = semantic_contract();
    let llvm_edge = contract
        .transformations
        .iter()
        .find(|edge| edge.to == "llvm_ir")
        .unwrap();
    let semantic_projected = project_semantic_contract_edge(&contract, llvm_edge).unwrap();
    let semantic_fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/transformation-edge/semantic_contract_edge.json"
    ))
    .unwrap();
    assert_eq!(
        serde_json::to_value(semantic_projected).unwrap(),
        semantic_fixture
    );

    let cell: ChainCoverageCell = serde_json::from_value(chain_outside_profile_cell()).unwrap();
    let chain_projected =
        project_chain_coverage_cell("machine_lift", &cell, &chain_test_context()).unwrap();
    let chain_fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/transformation-edge/chain_coverage_unsupported_edge.json"
    ))
    .unwrap();
    assert_eq!(
        serde_json::to_value(chain_projected).unwrap(),
        chain_fixture
    );
}

fn chain_outside_profile_cell() -> serde_json::Value {
    json!({
        "status": "not_applicable",
        "reason": "outside_profile: cyclic_control_flow",
        "evidence": null,
        "profile": "machine-tv-test-profile",
        "domain": "lifted_instruction_observables_only",
        "z3_version": null
    })
}

fn chain_test_context() -> ChainCoverageContext {
    ChainCoverageContext {
        matrix_schema_version: "mumei.chain-coverage/v1".into(),
        llvm_version: "LLVM 17".into(),
        target_triple: "x86_64-pc-linux-gnu".into(),
    }
}

#[test]
fn chain_coverage_projection_maps_outside_profile_to_unsupported() {
    let cell: ChainCoverageCell = serde_json::from_value(chain_outside_profile_cell()).unwrap();
    let projected =
        project_chain_coverage_cell("machine_lift", &cell, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    assert!(projected
        .excluded_behavior
        .iter()
        .any(|reason| reason.contains("outside_profile")));
}

#[test]
fn chain_coverage_projection_maps_unknown_status_and_rejects_unknown_cell_names() {
    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "unknown",
        "reason": "solver returned unknown",
        "evidence": null,
        "profile": "machine-tv-test-profile",
        "domain": null,
        "z3_version": null
    }))
    .unwrap();
    let context = ChainCoverageContext {
        matrix_schema_version: "mumei.chain-coverage/v1".into(),
        llvm_version: "LLVM 17".into(),
        target_triple: "x86_64-pc-linux-gnu".into(),
    };
    let projected = project_chain_coverage_cell("machine_lift", &cell, &context).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unchecked);
    assert_eq!(
        project_chain_coverage_cell("made_up_cell", &cell, &context),
        Err(ProjectionError::UnsupportedVocabulary)
    );
}

#[test]
fn chain_source_cell_is_not_projected_as_a_transformation_edge() {
    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "verified",
        "reason": "producer certificate records verified / unsat; not replayed",
        "evidence": {"kind": "proof-cert.json", "sha256": digest(9), "entry": "main"},
        "profile": "source-profile",
        "domain": {"requires": "true"},
        "z3_version": null
    }))
    .unwrap();
    assert_eq!(
        project_chain_coverage_cell("source", &cell, &chain_test_context()),
        Err(ProjectionError::NonTransformationCell)
    );
}

#[test]
fn chain_coverage_projection_rejects_malformed_evidence_identity() {
    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "verified",
        "reason": "pinned evidence",
        "evidence": {"kind": "llvm_tv", "sha256": "not-a-digest", "entry": "main"},
        "profile": "llvm-profile",
        "domain": {"requires": "true"},
        "z3_version": null
    }))
    .unwrap();
    assert_eq!(
        project_chain_coverage_cell("llvm_tv", &cell, &chain_test_context()),
        Err(ProjectionError::InconsistentInput)
    );
}

#[test]
fn chain_coverage_verified_evidence_backed_cell_projects_checked_scoped() {
    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "verified",
        "reason": "pinned scoped evidence",
        "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_obligation"},
        "profile": "llvm-profile",
        "domain": {"requires": "true"},
        "z3_version": "z3-test"
    }))
    .unwrap();
    let projected = project_chain_coverage_cell("llvm_tv", &cell, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Checked);
    assert_eq!(projected.relation_kind, RelationKind::Equivalence);
    assert_eq!(projected.bounded_profile.as_deref(), Some("llvm-profile"));
    assert!(projected.evidence.is_some());
    assert!(projected
        .assumptions
        .iter()
        .any(|assumption| assumption == "matrix_producer_authenticity_unverified"));
    assert!(projected
        .assumptions
        .iter()
        .any(|assumption| assumption == "pinned_evidence_producer_authenticity_unverified"));
}

#[test]
fn chain_coverage_verified_cells_require_scoped_pinned_evidence() {
    for (field, value) in [
        ("evidence", json!(null)),
        ("profile", json!(null)),
        ("domain", json!(null)),
    ] {
        let mut cell = json!({
            "status": "verified",
            "reason": "pinned scoped evidence",
            "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_obligation"},
            "profile": "llvm-profile",
            "domain": {"requires": "true"},
            "z3_version": null
        });
        cell[field] = value;
        let cell: ChainCoverageCell = serde_json::from_value(cell).unwrap();
        assert_eq!(
            project_chain_coverage_cell("llvm_tv", &cell, &chain_test_context()),
            Err(ProjectionError::InconsistentInput),
            "{field}"
        );
    }
}

#[test]
fn unknown_legacy_validation_is_rejected_instead_of_mapped_to_checked() {
    for validation in ["probably_checked", "checked_unlisted_future_method"] {
        let mut descriptor = object_descriptor();
        let mut edge = descriptor.object_translation.transformations[0].clone();
        edge.validation = validation.into();
        descriptor.object_translation.transformations[0] = edge.clone();
        assert_eq!(
            project_object_acceptance_edge(&descriptor, &edge),
            Err(ProjectionError::UnsupportedVocabulary)
        );
    }
}

#[test]
fn unsupported_legacy_validation_projects_as_unsupported_never_checked() {
    let descriptor = object_descriptor();
    let mut edge = descriptor.object_translation.transformations[0].clone();
    edge.validation = "unsupported_outside_profile".into();
    edge.relation = "llc_instruction_selection_register_allocation".into();
    let mut descriptor = descriptor.clone();
    descriptor.object_translation.transformations[0] = edge.clone();
    let projected = project_object_acceptance_edge(&descriptor, &edge).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    assert_ne!(projected.status, EdgeStatus::Checked);
}

#[test]
fn object_checked_method_with_unchecked_result_remains_unchecked() {
    let mut descriptor = object_descriptor();
    let mut edge = descriptor.object_translation.transformations[0].clone();
    edge.result = Some("unchecked_not_translation_validated".into());
    descriptor.object_translation.transformations[0] = edge.clone();
    let projected = project_object_acceptance_edge(&descriptor, &edge).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unchecked);
    assert_eq!(
        projected.projection.legacy.validation.as_deref(),
        Some("checked_llvm_ir_object_model_correspondence")
    );
}

#[test]
fn explicitly_inconsistent_legacy_validation_projects_as_inconsistent() {
    let mut descriptor = object_descriptor();
    let mut edge = descriptor.object_translation.transformations[0].clone();
    edge.validation = "checked_llvm_ir_object_model_correspondence_inconsistent".into();
    descriptor.object_translation.transformations[0] = edge.clone();
    let projected = project_object_acceptance_edge(&descriptor, &edge).unwrap();
    assert_eq!(projected.status, EdgeStatus::Inconsistent);
}

#[test]
fn projection_requires_edge_to_belong_to_source_surface() {
    let descriptor = object_descriptor();
    let mut foreign = descriptor.object_translation.transformations[0].clone();
    foreign.relation = "llc_instruction_selection_register_allocation".into();
    foreign.validation = "unchecked_not_translation_validated".into();
    assert_eq!(
        project_object_acceptance_edge(&descriptor, &foreign),
        Err(ProjectionError::InconsistentInput)
    );
}

#[test]
fn projected_edge_roundtrips_through_closed_decode() {
    let edge = valid_projected_edge();
    let bytes = serde_json::to_vec_pretty(&edge).unwrap();
    assert_eq!(decode(&bytes).unwrap(), edge);
}

#[test]
fn decode_rejects_duplicate_json_object_keys() {
    let edge = valid_projected_edge();
    let text = String::from_utf8(serde_json::to_vec_pretty(&edge).unwrap()).unwrap();
    let marker = "\"schema_version\": \"mumei.transformation-edge/v1\"";
    let duplicated = text.replacen(
        &format!("{marker},"),
        &format!("{marker},\n  \"schema_version\": \"mumei.transformation-edge/v1\","),
        1,
    );
    assert_ne!(duplicated, text);
    assert_eq!(
        decode(duplicated.as_bytes()),
        Err(RepresentationError::InvalidShape)
    );

    let nested_marker = "\"node\": \"llvm_ir\"";
    let nested_duplicated = text.replacen(
        &format!("{nested_marker},"),
        &format!("{nested_marker},\n    \"node\": \"llvm_ir\","),
        1,
    );
    assert_ne!(nested_duplicated, text);
    assert_eq!(
        decode(nested_duplicated.as_bytes()),
        Err(RepresentationError::InvalidShape)
    );
}

#[test]
fn decode_requires_explicit_nullable_fields() {
    let descriptor = object_descriptor();
    let projected = project_object_acceptance_edge(
        &descriptor,
        &descriptor.object_translation.transformations[0],
    )
    .unwrap();
    let mut value = serde_json::to_value(projected).unwrap();
    value.as_object_mut().unwrap().remove("bounded_profile");
    assert_eq!(
        decode(serde_json::to_string(&value).unwrap().as_bytes()),
        Err(RepresentationError::InvalidShape)
    );

    let mut value = serde_json::to_value(
        project_object_acceptance_edge(
            &descriptor,
            &descriptor.object_translation.transformations[0],
        )
        .unwrap(),
    )
    .unwrap();
    value["from"].as_object_mut().unwrap().remove("sha256");
    assert_eq!(
        decode(serde_json::to_string(&value).unwrap().as_bytes()),
        Err(RepresentationError::InvalidShape)
    );

    let mut value = serde_json::to_value(valid_projected_edge()).unwrap();
    value.as_object_mut().unwrap().remove("evidence");
    assert_eq!(
        decode(serde_json::to_string(&value).unwrap().as_bytes()),
        Err(RepresentationError::InvalidShape)
    );
}

#[test]
fn decode_rejects_unknown_fields_overclaim_fields_and_bad_vocabulary() {
    let mut value = serde_json::to_value(valid_projected_edge()).unwrap();
    value["all_machine_code_verified"] = json!(true);
    assert!(decode(&serde_json::to_vec(&value).unwrap()).is_err());

    let mut value = serde_json::to_value(valid_projected_edge()).unwrap();
    value["status"] = json!("verified");
    assert!(decode(&serde_json::to_vec(&value).unwrap()).is_err());

    let mut value = serde_json::to_value(valid_projected_edge()).unwrap();
    value["relation_kind"] = json!("equivalent_enough");
    assert!(decode(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[test]
fn unsupported_status_requires_an_explicit_boundary_reason() {
    let mut edge = valid_projected_edge();
    edge.status = EdgeStatus::Unsupported;
    assert_eq!(edge.validate(), Err(RepresentationError::InconsistentEdge));
}

#[test]
fn consumer_recheck_availability_is_explicit_and_consistent() {
    let mut edge = valid_projected_edge();
    edge.consumer_recheck.state = RecheckState::Unavailable;
    assert_eq!(edge.validate(), Err(RepresentationError::InconsistentEdge));
    edge.consumer_recheck.procedure = None;
    edge.consumer_recheck.state = RecheckState::Available;
    assert_eq!(edge.validate(), Err(RepresentationError::InconsistentEdge));
}
