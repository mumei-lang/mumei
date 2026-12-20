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
fn finite_execution_mapping_requires_a_positive_witness_separate_from_events() {
    let fixture =
        include_bytes!("../../../tests/fixtures/transformation-edge/finite_execution_edge.json");
    let mut record = decode(fixture).unwrap();
    assert_eq!(
        serde_json::to_value(&record).unwrap(),
        serde_json::from_slice::<serde_json::Value>(fixture).unwrap()
    );
    let mapping = record.failure_mapping.as_mut().unwrap();
    assert_eq!(mapping.event_occurrences[0].evidence.entry, "abort_first");
    assert_eq!(mapping.success_witness.take().unwrap().entry, "normal");
    assert_eq!(
        record.validate(),
        Err(RepresentationError::InconsistentEdge)
    );
    record.status = EdgeStatus::Unchecked;
    assert_eq!(record.validate(), Ok(()));
    record.relation_kind = RelationKind::Equivalence;
    assert_eq!(
        record.validate(),
        Err(RepresentationError::InconsistentEdge)
    );
}

#[test]
fn failure_mapping_decode_rejects_absent_outcomes_and_unknown_classifications() {
    let bytes =
        include_bytes!("../../../tests/fixtures/transformation-edge/finite_execution_edge.json");
    let fixture: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    for outcome in [
        "trap",
        "kill",
        "exhaustion",
        "panic",
        "abort",
        "no_response",
    ] {
        let mut record = fixture.clone();
        let outcomes = record["failure_mapping"]["outcomes"]
            .as_object_mut()
            .unwrap();
        outcomes[outcome]["classification"] = json!("success");
        assert!(decode(&serde_json::to_vec(&record).unwrap()).is_err());
        record["failure_mapping"]["outcomes"]
            .as_object_mut()
            .unwrap()
            .remove(outcome);
        assert!(decode(&serde_json::to_vec(&record).unwrap()).is_err());
    }
    let mut record = fixture;
    record["failure_mapping"] = serde_json::Value::Null;
    assert!(decode(&serde_json::to_vec(&record).unwrap()).is_err());
}

#[test]
fn checked_finite_execution_needs_both_profile_and_input_domain() {
    let bytes =
        include_bytes!("../../../tests/fixtures/transformation-edge/finite_execution_edge.json");
    let fixture: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    for field in ["bounded_profile", "input_domain"] {
        let mut record = fixture.clone();
        record[field] = serde_json::Value::Null;
        assert_eq!(
            decode(&serde_json::to_vec(&record).unwrap()),
            Err(RepresentationError::InconsistentEdge)
        );
        record["status"] = json!("unchecked");
        assert!(decode(&serde_json::to_vec(&record).unwrap()).is_ok());
    }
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

    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "verified",
        "reason": "pinned scoped evidence",
        "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_source_to_llvm_user_body"},
        "profile": "llvm-profile",
        "domain": {"requires": "true"},
        "z3_version": "z3-test"
    }))
    .unwrap();
    let chain_available =
        project_chain_coverage_cell("llvm_tv", &cell, &chain_test_context()).unwrap();
    let chain_available_fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/transformation-edge/chain_coverage_available_edge.json"
    ))
    .unwrap();
    assert_eq!(
        serde_json::to_value(chain_available).unwrap(),
        chain_available_fixture
    );
}

#[test]
fn chain_available_fixture_roundtrips_through_closed_decode() {
    let bytes = include_bytes!(
        "../../../tests/fixtures/transformation-edge/chain_coverage_available_edge.json"
    );
    let decoded = decode(bytes).unwrap();
    assert_eq!(
        serde_json::to_value(decoded).unwrap(),
        serde_json::from_slice::<serde_json::Value>(bytes).unwrap()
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
        native_bundle_build_id: digest(1),
        source_closure_sha256: digest(2),
        source_inputs: BTreeMap::new(),
        matrix_row_key: "main".into(),
        bundle_profile: crate::native_bundle::PROFILE.to_owned(),
    }
}

#[test]
fn chain_coverage_projection_maps_outside_profile_to_unsupported() {
    let cell: ChainCoverageCell = serde_json::from_value(chain_outside_profile_cell()).unwrap();
    let projected =
        project_chain_coverage_cell("machine_lift", &cell, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    assert!(projected.failure_mapping.is_none());
    assert!(projected
        .excluded_behavior
        .iter()
        .any(|reason| reason.contains("outside_profile")));
}

#[test]
fn chain_coverage_classifies_a_reported_division_trap_without_claiming_an_occurrence() {
    let mut raw = chain_outside_profile_cell();
    raw["reason"] = json!("division_trap");
    for evidence in [
        serde_json::Value::Null,
        json!({"kind": "object_acceptance", "sha256": digest(3), "entry": "__mumei_user_main"}),
    ] {
        raw["evidence"] = evidence;
        let cell: ChainCoverageCell = serde_json::from_value(raw.clone()).unwrap();
        let projected =
            project_chain_coverage_cell("machine_lift", &cell, &chain_test_context()).unwrap();
        assert_eq!(projected.status, EdgeStatus::Unsupported);
        assert!(projected.failure_mapping.is_none());
    }
    raw["evidence"] =
        json!({"kind": "machine_tv", "sha256": digest(3), "entry": "__mumei_user_main"});
    let cell: ChainCoverageCell = serde_json::from_value(raw).unwrap();
    let projected =
        project_chain_coverage_cell("machine_lift", &cell, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    let summary = crate::claimbook::TransformationCellSummary::from_chain_edge(
        "main",
        "machine_lift",
        projected.clone(),
    );
    let summary = serde_json::to_value(summary).unwrap();
    assert_eq!(summary["status"], "unsupported");
    assert_eq!(summary["failure_mapping"], json!(projected.failure_mapping));
    let mapping = projected.failure_mapping.unwrap();
    assert_eq!(
        mapping.outcomes.trap.classification,
        FailureClassification::ModelUnsupported
    );
    assert!(mapping.success_witness.is_none());
    assert!(mapping.event_occurrences.is_empty());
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
    let context = chain_test_context();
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
        "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_source_to_llvm_user_body"},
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
            "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_source_to_llvm_user_body"},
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
fn chain_coverage_llvm_recheck_linkage_is_available_and_schema_versioned() {
    let cell: ChainCoverageCell = serde_json::from_value(json!({
        "status": "verified",
        "reason": "pinned scoped evidence",
        "evidence": {"kind": "llvm_tv", "sha256": digest(8), "entry": "main_source_to_llvm_user_body"},
        "profile": "llvm-profile",
        "domain": {"requires": "true"},
        "z3_version": "z3-test"
    }))
    .unwrap();
    let projected = project_chain_coverage_cell("llvm_tv", &cell, &chain_test_context()).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Available);
    let procedure = projected.consumer_recheck.procedure.as_deref().unwrap();
    assert!(procedure.contains(CHAIN_CELL_RECHECK_LINKAGE_SCHEMA));
    assert!(procedure.contains("recheck-evidence"));
    assert!(procedure.contains("not proof"));
    let linkage = projected.consumer_recheck.linkage.as_ref().unwrap();
    assert_eq!(linkage.schema_version, CHAIN_CELL_RECHECK_LINKAGE_SCHEMA);
    assert_eq!(linkage.matrix_row_key, "main");
    assert_eq!(linkage.matrix_cell, "llvm_tv");
    assert_eq!(linkage.pinned_evidence, projected.evidence.clone().unwrap());
    assert_eq!(linkage.native_bundle_build_id, digest(1));
    assert_eq!(linkage.source_closure_sha256, digest(2));
    assert!(linkage.source_inputs.is_empty());
    assert_eq!(
        linkage.procedure_kind,
        ChainCellRecheckProcedureKind::NativeConsumerEvidenceReplay
    );
    assert!(linkage.command.contains("recheck-evidence"));
    assert!(linkage.comparison.contains("main_source_to_llvm_user_body"));
    assert!(!projected
        .consumer_recheck
        .reason
        .contains("matrix-wide correctness is established"));
}

fn chain_cell_with_evidence(kind: &str, entry: &str, profile: &str) -> ChainCoverageCell {
    serde_json::from_value(json!({
        "status": "verified",
        "reason": "pinned scoped evidence",
        "evidence": {"kind": kind, "sha256": digest(8), "entry": entry},
        "profile": profile,
        "domain": {"requires": "true"},
        "z3_version": "z3-test"
    }))
    .unwrap()
}

#[test]
fn chain_coverage_evidence_entries_must_match_row_key_without_rekeying() {
    let wrong_llvm = chain_cell_with_evidence("llvm_tv", "main_obligation", "llvm-profile");
    assert_eq!(
        project_chain_coverage_cell("llvm_tv", &wrong_llvm, &chain_test_context()),
        Err(ProjectionError::InconsistentInput)
    );

    let wrong_machine = chain_cell_with_evidence("machine_tv", "main", "machine-profile");
    assert_eq!(
        project_chain_coverage_cell("machine_lift", &wrong_machine, &chain_test_context()),
        Err(ProjectionError::InconsistentInput)
    );

    let mut context = chain_test_context();
    context.matrix_row_key = "helper".into();
    let helper_llvm =
        chain_cell_with_evidence("llvm_tv", "helper_source_to_llvm_user_body", "llvm-profile");
    let projected = project_chain_coverage_cell("llvm_tv", &helper_llvm, &context).unwrap();
    assert_eq!(projected.status, EdgeStatus::Checked);
    assert_eq!(
        projected
            .consumer_recheck
            .linkage
            .as_ref()
            .unwrap()
            .matrix_row_key,
        "helper"
    );
}

#[test]
fn outside_profile_cell_status_stays_unsupported_even_when_recheck_is_available() {
    let llvm = chain_cell_with_evidence("llvm_tv", "main_source_to_llvm_user_body", "llvm-profile");
    let mut outside = ChainCoverageCell {
        status: ChainCoverageLegacyStatus::NotApplicable,
        reason: "outside_profile: consumer-visible exclusion".to_owned(),
        evidence: llvm.evidence.clone(),
        profile: llvm.profile.clone(),
        domain: llvm.domain.clone(),
        z3_version: llvm.z3_version.clone(),
    };
    let projected =
        project_chain_coverage_cell("llvm_tv", &outside, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    assert_eq!(projected.consumer_recheck.state, RecheckState::Available);
    assert!(projected.consumer_recheck.linkage.is_some());

    outside.evidence = None;
    let projected =
        project_chain_coverage_cell("llvm_tv", &outside, &chain_test_context()).unwrap();
    assert_eq!(projected.status, EdgeStatus::Unsupported);
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
}

#[test]
fn single_writable_loan_profile_has_no_unique_existing_replay_path() {
    let llvm = chain_cell_with_evidence("llvm_tv", "main_source_to_llvm_user_body", "llvm-profile");
    let mut context = chain_test_context();
    context.bundle_profile = crate::semantic_contract::SINGLE_WRITABLE_LOAN_PROFILE.to_owned();
    let projected = project_chain_coverage_cell("llvm_tv", &llvm, &context).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert!(projected
        .consumer_recheck
        .reason
        .contains("no unique existing CLI replay path"));
    assert!(projected.consumer_recheck.linkage.is_none());

    let machine = chain_cell_with_evidence("machine_tv", "__mumei_user_main", "machine-profile");
    let projected = project_chain_coverage_cell("machine_lift", &machine, &context).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert!(projected.consumer_recheck.linkage.is_none());

    let object = chain_cell_with_evidence(
        "object_acceptance",
        "__mumei_user_main",
        "object-acceptance-profile",
    );
    for cell_name in ["machine_lift", "native_acceptance"] {
        let projected = project_chain_coverage_cell(cell_name, &object, &context).unwrap();
        assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
        assert!(projected.consumer_recheck.linkage.is_none());
    }
}

#[test]
fn chain_recheck_linkage_preserves_source_closure_member_pins_without_rekeying() {
    let llvm = chain_cell_with_evidence("llvm_tv", "main_source_to_llvm_user_body", "llvm-profile");
    let mut context = chain_test_context();
    context
        .source_inputs
        .insert("helpers.mm".to_owned(), digest(3));
    context
        .source_inputs
        .insert("lib/helpers.mm".to_owned(), digest(5));
    context
        .source_inputs
        .insert(" helpers .mm".to_owned(), digest(4));
    let projected = project_chain_coverage_cell("llvm_tv", &llvm, &context).unwrap();
    let linkage = projected.consumer_recheck.linkage.as_ref().unwrap();
    assert_eq!(linkage.source_closure_sha256, digest(2));
    assert_eq!(
        linkage.source_inputs.get("helpers.mm").map(String::as_str),
        Some(digest(3).as_str())
    );
    assert_eq!(
        linkage
            .source_inputs
            .get("lib/helpers.mm")
            .map(String::as_str),
        Some(digest(5).as_str())
    );
    assert_eq!(
        linkage
            .source_inputs
            .get(" helpers .mm")
            .map(String::as_str),
        Some(digest(4).as_str())
    );

    let mut invalid_context = chain_test_context();
    invalid_context
        .source_inputs
        .insert("../escape.mm".to_owned(), digest(6));
    assert_eq!(
        project_chain_coverage_cell("llvm_tv", &llvm, &invalid_context),
        Err(ProjectionError::InconsistentInput)
    );
}

#[test]
fn chain_recheck_availability_is_limited_to_existing_cli_replay_surfaces() {
    let hir = chain_cell_with_evidence(crate::native_bundle::RECORD_FILE, "main", "hir-profile");
    let projected = project_chain_coverage_cell("hir_mir", &hir, &chain_test_context()).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert!(projected.consumer_recheck.reason.contains("compiler-local"));

    let machine = chain_cell_with_evidence("machine_tv", "__mumei_user_main", "machine-profile");
    let projected =
        project_chain_coverage_cell("machine_lift", &machine, &chain_test_context()).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Available);
    let linkage = projected.consumer_recheck.linkage.as_ref().unwrap();
    assert_eq!(
        linkage.procedure_kind,
        ChainCellRecheckProcedureKind::MachineTvFreshReplay
    );
    assert_eq!(
        linkage.command,
        "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json"
    );
    assert!(linkage.comparison.contains("__mumei_user_main"));

    let object =
        chain_cell_with_evidence("object_acceptance", "__mumei_user_main", "object-profile");
    let projected =
        project_chain_coverage_cell("machine_lift", &object, &chain_test_context()).unwrap();
    let object_linkage = projected.consumer_recheck.linkage.as_ref().unwrap();
    assert_eq!(
        object_linkage.procedure_kind,
        ChainCellRecheckProcedureKind::ObjectAcceptanceReplay
    );
    assert_eq!(
        object_linkage.command,
        "mumei native-bundle recheck-object-acceptance <bundle-dir> <source.mm> <pinned-object-acceptance.json> --expected-build-id <trusted-native-bundle-build-id> --json"
    );

    let independent = chain_cell_with_evidence(
        "independent_semantics",
        "__mumei_user_main",
        "required_fail_closed",
    );
    let projected =
        project_chain_coverage_cell("independent_semantics", &independent, &chain_test_context())
            .unwrap();
    let linkage = projected.consumer_recheck.linkage.as_ref().unwrap();
    assert_eq!(
        linkage.procedure_kind,
        ChainCellRecheckProcedureKind::IndependentSemanticsFreshReplay
    );
    assert_eq!(
        linkage.command,
        "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json --independent-semantics required"
    );
    for (profile, cli_mode) in [
        ("advisory", "advisory"),
        ("opt_in_advisory", "advisory"),
        ("required", "required"),
        ("opt_in_required", "required"),
    ] {
        let independent =
            chain_cell_with_evidence("independent_semantics", "__mumei_user_main", profile);
        let projected = project_chain_coverage_cell(
            "independent_semantics",
            &independent,
            &chain_test_context(),
        )
        .unwrap();
        assert!(projected
            .consumer_recheck
            .linkage
            .as_ref()
            .unwrap()
            .command
            .ends_with(&format!("--independent-semantics {cli_mode}")));
    }

    let no_mode =
        chain_cell_with_evidence("independent_semantics", "__mumei_user_main", "disabled");
    let projected =
        project_chain_coverage_cell("independent_semantics", &no_mode, &chain_test_context())
            .unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert!(projected
        .consumer_recheck
        .reason
        .contains("advisory/required"));
}

#[test]
fn bounded_aggregate_machine_replay_remains_unavailable_without_cli_support() {
    let mut context = chain_test_context();
    context.bundle_profile = crate::native_bundle::MODULE_PROFILE_V31.to_owned();
    let llvm = chain_cell_with_evidence("llvm_tv", "main_source_to_llvm_user_body", "llvm-profile");
    let projected = project_chain_coverage_cell("llvm_tv", &llvm, &context).unwrap();
    assert_eq!(projected.consumer_recheck.state, RecheckState::Available);
    assert!(projected
        .consumer_recheck
        .linkage
        .as_ref()
        .unwrap()
        .command
        .contains("--enable-bounded-aggregates"));

    let machine = chain_cell_with_evidence("machine_tv", "__mumei_user_main", "machine-profile");
    let projected = project_chain_coverage_cell("machine_lift", &machine, &context).unwrap();
    assert_eq!(projected.status, EdgeStatus::Checked);
    assert_eq!(projected.consumer_recheck.state, RecheckState::Unavailable);
    assert!(projected
        .consumer_recheck
        .reason
        .contains("bounded-aggregate"));
}

#[test]
fn chain_recheck_linkage_must_match_pinned_evidence_in_closed_validation() {
    let llvm = chain_cell_with_evidence("llvm_tv", "main_source_to_llvm_user_body", "llvm-profile");
    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    let bytes = serde_json::to_vec_pretty(&projected).unwrap();
    assert_eq!(decode(&bytes).unwrap(), projected);

    projected
        .consumer_recheck
        .linkage
        .as_mut()
        .unwrap()
        .pinned_evidence
        .sha256 = digest(7);
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.consumer_recheck.linkage = None;
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.edge_id = "chain_coverage_matrix:source_atom->llvm_ir:machine_lift".to_owned();
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.consumer_recheck.linkage.as_mut().unwrap().command =
        "mumei native-bundle recheck-machine-tv <bundle-dir>".to_owned();
    assert_eq!(projected.validate(), Err(RepresentationError::InvalidValue));

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.consumer_recheck.procedure = Some("inspect the pinned artifact manually".to_owned());
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected
        .consumer_recheck
        .linkage
        .as_mut()
        .unwrap()
        .comparison = "trust the producer output".to_owned();
    assert_eq!(projected.validate(), Err(RepresentationError::InvalidValue));

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected
        .consumer_recheck
        .linkage
        .as_mut()
        .unwrap()
        .procedure_kind = ChainCellRecheckProcedureKind::MachineTvFreshReplay;
    projected.consumer_recheck.linkage.as_mut().unwrap().command =
        "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json".to_owned();
    assert_eq!(projected.validate(), Err(RepresentationError::InvalidValue));

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected
        .consumer_recheck
        .linkage
        .as_mut()
        .unwrap()
        .pinned_evidence
        .kind = "machine_tv".to_owned();
    assert_eq!(projected.validate(), Err(RepresentationError::InvalidValue));

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.to.node = "machine_code".to_owned();
    projected.edge_id = "chain_coverage_matrix:source_atom->machine_code:llvm_tv".to_owned();
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );

    let mut projected =
        project_chain_coverage_cell("llvm_tv", &llvm, &chain_test_context()).unwrap();
    projected.relation_kind = RelationKind::Identity;
    assert_eq!(
        projected.validate(),
        Err(RepresentationError::InconsistentEdge)
    );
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
