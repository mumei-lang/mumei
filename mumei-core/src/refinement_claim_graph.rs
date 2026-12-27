use crate::core_semantics::{classify_atom, CoreSemanticsAdmission};
use crate::kernel_statement_correspondence::{self, Correspondence};
use crate::parser::Atom;
use crate::proof_cert::{self, LeanAxiomAudit, LeanDualCheck, ProofCertificate};
use crate::source_hir_correspondence::check_atom_with_name;
use crate::transformation_edge::{chain_edge_spec, EdgeStatus, EvidenceReference, RelationKind};
use crate::verification::ModuleEnv;
use serde::Serialize;
use std::collections::BTreeMap;

pub const REFINEMENT_CLAIM_GRAPH_SCHEMA: &str = "mumei.refinement-claim-graph/v1";
pub const REFINEMENT_CLAIM_GRAPH_BOUNDARY: &str = "read-only claim-graph projection of disclosed per-layer evidence; it does not rerun or upgrade verification, establish semantic equivalence or compiler correctness, validate certificates, or promote Proof Certificates, Claim Book entries, Seal Grade, Trust Inventory or routing";
pub const REFINEMENT_CLAIM_GRAPH_PROOF_CERT_BOUNDARY: &str = "read-only claim-graph projection of disclosed per-layer evidence; it does not rerun verification or establish semantic equivalence or compiler correctness; pinned proof-certificate structure and freshness are checked only to project eligible kernel evidence, never to promote Proof Certificates, Claim Book entries, Seal Grade, Trust Inventory or routing";
pub const REFINEMENT_CLAIM_GRAPH_TRUSTED_BASE: &[&str] = &[
    "mumei parser, resolver and elaborator",
    "verifier SMT encoding of HIR obligations",
    "SMT solver",
    "LLVM code generation outside checked chain-coverage cells",
    "linker, loader, operating system and hardware",
];

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClaimPath {
    Verification,
    Execution,
}

impl ClaimPath {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verification => "verification",
            Self::Execution => "execution",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClaimEdgeSource {
    SourceHirCorrespondence,
    VerifierEncoding,
    IndependentKernel,
    ChainCoverageMatrix,
    NativeRuntimeObservation,
    NotSupplied,
}

impl ClaimEdgeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SourceHirCorrespondence => "source_hir_correspondence",
            Self::VerifierEncoding => "verifier_encoding",
            Self::IndependentKernel => "independent_kernel",
            Self::ChainCoverageMatrix => "chain_coverage_matrix",
            Self::NativeRuntimeObservation => "native_runtime_observation",
            Self::NotSupplied => "not_supplied",
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ClaimEdge {
    pub edge_id: String,
    pub path: ClaimPath,
    pub from: String,
    pub to: String,
    pub relation_kind: RelationKind,
    pub status: EdgeStatus,
    pub source: ClaimEdgeSource,
    pub reason: String,
    pub bounded_profile: Option<String>,
    pub input_domain: Option<String>,
    pub evidence: Option<EvidenceReference>,
    pub excluded_behavior: Vec<String>,
    pub assumptions: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ClaimPathSummary {
    pub verification: EdgeStatus,
    pub execution: EdgeStatus,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ClaimGraphAtom {
    pub name: String,
    pub core_semantics: CoreSemanticsAdmission,
    pub edges: Vec<ClaimEdge>,
    pub weakest: ClaimPathSummary,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChainCellInput {
    pub cell: String,
    pub status: String,
    pub detail: String,
    pub evidence: Option<EvidenceReference>,
    pub bounded_profile: Option<String>,
    pub input_domain: Option<String>,
    pub assumptions: Vec<String>,
    pub excluded_behavior: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChainCoverageInput {
    pub path: String,
    pub sha256: String,
}

pub type PinnedInput = ChainCoverageInput;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RuntimeObservationInput {
    pub record_path: String,
    pub build_id: String,
    pub descriptor_path: String,
    pub descriptor_sha256: String,
    pub object_sha256: String,
    pub symbol: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelEvidenceProjection {
    pub status: EdgeStatus,
    pub reason: String,
    pub bounded_profile: Option<String>,
    pub evidence: Option<EvidenceReference>,
    pub assumptions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeObservationProjection {
    pub status: EdgeStatus,
    pub reason: String,
    pub bounded_profile: Option<String>,
    pub input_domain: Option<String>,
    pub evidence: Option<EvidenceReference>,
    pub excluded_behavior: Vec<String>,
    pub assumptions: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ClaimGraphSummary {
    pub total_atoms: usize,
    pub edges_by_status: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RefinementClaimGraphReport {
    pub schema: &'static str,
    pub version: String,
    pub file: String,
    pub boundary: &'static str,
    pub trusted_base: Vec<String>,
    pub chain_coverage: Option<ChainCoverageInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof_cert: Option<PinnedInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_observation: Option<RuntimeObservationInput>,
    pub atoms: Vec<ClaimGraphAtom>,
    pub summary: ClaimGraphSummary,
}

impl RefinementClaimGraphReport {
    pub fn new(
        file: &str,
        chain_coverage: Option<ChainCoverageInput>,
        proof_cert: Option<PinnedInput>,
        atoms: Vec<ClaimGraphAtom>,
    ) -> Self {
        Self::new_with_runtime_observation(file, chain_coverage, proof_cert, None, atoms)
    }

    pub fn new_with_runtime_observation(
        file: &str,
        chain_coverage: Option<ChainCoverageInput>,
        proof_cert: Option<PinnedInput>,
        runtime_observation: Option<RuntimeObservationInput>,
        atoms: Vec<ClaimGraphAtom>,
    ) -> Self {
        let total_atoms = atoms.len();
        let boundary = if proof_cert.is_some() {
            REFINEMENT_CLAIM_GRAPH_PROOF_CERT_BOUNDARY
        } else {
            REFINEMENT_CLAIM_GRAPH_BOUNDARY
        };
        let mut edges_by_status = [
            EdgeStatus::Checked,
            EdgeStatus::Assumed,
            EdgeStatus::Unchecked,
            EdgeStatus::Unsupported,
            EdgeStatus::Inconsistent,
        ]
        .into_iter()
        .map(|status| (status.as_str().to_owned(), 0))
        .collect::<BTreeMap<_, _>>();
        for edge in atoms.iter().flat_map(|atom| &atom.edges) {
            *edges_by_status
                .get_mut(edge.status.as_str())
                .expect("all edge statuses are initialized") += 1;
        }

        Self {
            schema: REFINEMENT_CLAIM_GRAPH_SCHEMA,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            file: file.to_owned(),
            boundary,
            trusted_base: REFINEMENT_CLAIM_GRAPH_TRUSTED_BASE
                .iter()
                .map(|entry| (*entry).to_owned())
                .collect(),
            chain_coverage,
            proof_cert,
            runtime_observation,
            atoms,
            summary: ClaimGraphSummary {
                total_atoms,
                edges_by_status,
            },
        }
    }
}

pub fn build_atom(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
    chain_row: Option<&[ChainCellInput]>,
) -> ClaimGraphAtom {
    build_atom_with_kernel_evidence(atom, module_env, display_name, chain_row, None)
}

pub fn build_atom_with_kernel_evidence(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
    chain_row: Option<&[ChainCellInput]>,
    kernel_evidence: Option<&KernelEvidenceProjection>,
) -> ClaimGraphAtom {
    build_atom_with_runtime_observation(
        atom,
        module_env,
        display_name,
        chain_row,
        kernel_evidence,
        None,
    )
}

pub fn build_atom_with_runtime_observation(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
    chain_row: Option<&[ChainCellInput]>,
    kernel_evidence: Option<&KernelEvidenceProjection>,
    runtime_observation: Option<&RuntimeObservationProjection>,
) -> ClaimGraphAtom {
    let source_hir =
        check_atom_with_name(atom, module_env, display_name.clone()).transformation_edge;
    let core_semantics = classify_atom(atom, module_env);
    let mut edges = Vec::with_capacity(9);

    edges.push(ClaimEdge {
        edge_id: edge_id(&display_name, &source_hir.from.node, &source_hir.to.node),
        path: ClaimPath::Verification,
        from: source_hir.from.node.clone(),
        to: source_hir.to.node.clone(),
        relation_kind: source_hir.relation_kind,
        status: source_hir.status,
        source: ClaimEdgeSource::SourceHirCorrespondence,
        reason: source_hir
            .projection
            .legacy
            .reason
            .clone()
            .unwrap_or_else(|| {
                "source-HIR correspondence did not disclose a legacy reason".to_owned()
            }),
        bounded_profile: source_hir.bounded_profile.clone(),
        input_domain: source_hir.input_domain.clone(),
        evidence: source_hir.evidence.clone(),
        excluded_behavior: source_hir.excluded_behavior.clone(),
        assumptions: source_hir.assumptions.clone(),
    });

    let (solver_status, solver_reason, solver_assumptions) = if core_semantics.in_subset {
        let mut assumptions = vec![
            "verifier SMT encoding of HIR is trusted without an independent encoding-soundness proof"
                .to_owned(),
        ];
        for obligation in &core_semantics.definedness_obligations {
            match obligation.as_str() {
                "divisor_nonzero" => assumptions.push(
                    "definedness obligation divisor_nonzero is checked by the verifier's division-safety check only when verification runs and passes; this graph does not establish that it did"
                        .to_owned(),
                ),
                "i64_arithmetic_no_overflow" => assumptions.push(
                    "definedness obligation i64_arithmetic_no_overflow is checked only for body arithmetic and only when verification runs with --check-i64-overflow; contract-clause arithmetic is interpreted over unbounded Int and is not checked; otherwise 64-bit wrapping runtime arithmetic is not preserved"
                        .to_owned(),
                ),
                "signed_division_no_overflow" => assumptions.push(
                    "definedness obligation signed_division_no_overflow (i64::MIN / -1) is checked only for body division and only when verification runs with --check-i64-overflow; contract-clause division is interpreted over unbounded Int and is not checked; this graph does not establish that verification ran with --check-i64-overflow"
                        .to_owned(),
                ),
                _ => {}
            }
        }
        (
            EdgeStatus::Assumed,
            format!(
                "{} admits this source fragment; verifier encoding soundness is not independently established",
                core_semantics.version
            ),
            assumptions,
        )
    } else {
        (
            EdgeStatus::Unsupported,
            format!(
                "outside {}: {}",
                core_semantics.version,
                core_semantics.exclusions.join(", ")
            ),
            Vec::new(),
        )
    };
    edges.push(ClaimEdge {
        edge_id: edge_id(&display_name, "hir", "solver_obligation"),
        path: ClaimPath::Verification,
        from: "hir".to_owned(),
        to: "solver_obligation".to_owned(),
        relation_kind: RelationKind::Refinement,
        status: solver_status,
        source: ClaimEdgeSource::VerifierEncoding,
        reason: solver_reason,
        bounded_profile: Some(core_semantics.version.to_owned()),
        input_domain: None,
        evidence: None,
        excluded_behavior: Vec::new(),
        assumptions: solver_assumptions,
    });
    let kernel_evidence = kernel_evidence
        .cloned()
        .unwrap_or_else(|| KernelEvidenceProjection {
            status: EdgeStatus::Unchecked,
            reason: "claim graph v1 consumes no independent kernel recheck evidence".to_owned(),
            bounded_profile: None,
            evidence: None,
            assumptions: Vec::new(),
        });
    edges.push(ClaimEdge {
        edge_id: edge_id(&display_name, "solver_obligation", "kernel_obligation"),
        path: ClaimPath::Verification,
        from: "solver_obligation".to_owned(),
        to: "kernel_obligation".to_owned(),
        relation_kind: RelationKind::Equivalence,
        status: kernel_evidence.status,
        source: ClaimEdgeSource::IndependentKernel,
        reason: kernel_evidence.reason,
        bounded_profile: kernel_evidence.bounded_profile,
        input_domain: None,
        evidence: kernel_evidence.evidence,
        excluded_behavior: Vec::new(),
        assumptions: kernel_evidence.assumptions,
    });

    for cell_name in [
        "hir_mir",
        "llvm_tv",
        "native_acceptance",
        "machine_lift",
        "independent_semantics",
    ] {
        edges.push(chain_cell_edge(&display_name, cell_name, chain_row));
    }
    edges.push(match runtime_observation {
        Some(runtime_observation) => ClaimEdge {
            edge_id: edge_id(&display_name, "object_code", "runtime_observation"),
            path: ClaimPath::Execution,
            from: "object_code".to_owned(),
            to: "runtime_observation".to_owned(),
            relation_kind: RelationKind::Observation,
            status: runtime_observation.status,
            source: ClaimEdgeSource::NativeRuntimeObservation,
            reason: runtime_observation.reason.clone(),
            bounded_profile: runtime_observation.bounded_profile.clone(),
            input_domain: runtime_observation.input_domain.clone(),
            evidence: runtime_observation.evidence.clone(),
            excluded_behavior: runtime_observation.excluded_behavior.clone(),
            assumptions: runtime_observation.assumptions.clone(),
        },
        None => ClaimEdge {
            edge_id: edge_id(&display_name, "object_code", "runtime_observation"),
            path: ClaimPath::Execution,
            from: "object_code".to_owned(),
            to: "runtime_observation".to_owned(),
            relation_kind: RelationKind::Observation,
            status: EdgeStatus::Unchecked,
            source: ClaimEdgeSource::NotSupplied,
            reason: "claim graph v1 consumes no runtime observation evidence; loader, OS and hardware remain in the trusted base".to_owned(),
            bounded_profile: None,
            input_domain: None,
            evidence: None,
            excluded_behavior: Vec::new(),
            assumptions: Vec::new(),
        },
    });

    let weakest = ClaimPathSummary {
        verification: weakest_status(&edges, ClaimPath::Verification),
        execution: weakest_status(&edges, ClaimPath::Execution),
    };
    ClaimGraphAtom {
        name: display_name,
        core_semantics,
        edges,
        weakest,
    }
}

pub fn proof_cert_kernel_evidence(
    cert: &ProofCertificate,
    pinned: &PinnedInput,
    display_name: &str,
    current_atoms: &[&Atom],
    module_env: &ModuleEnv,
) -> KernelEvidenceProjection {
    let checks = proof_cert::verify_certificate_in_env(cert, current_atoms, true, Some(module_env));
    let certificate_status = checks
        .iter()
        .find(|check| check.name == display_name)
        .map(|check| check.status.as_str())
        .unwrap_or(proof_cert::status::CERTIFICATE_MISSING);
    if certificate_status != proof_cert::status::CERTIFICATE_PROVEN {
        return unchecked_kernel_evidence(format!(
            "proof certificate freshness status: {certificate_status}"
        ));
    }

    let Some(atom_certificate) = cert.atoms.iter().find(|atom| atom.name == display_name) else {
        return unchecked_kernel_evidence(format!(
            "proof certificate freshness status: {}",
            proof_cert::status::CERTIFICATE_MISSING
        ));
    };
    if atom_certificate.status != proof_cert::status::VERIFIED {
        return unchecked_kernel_evidence(format!(
            "proof certificate atom status is not verified: {}",
            atom_certificate.status
        ));
    }

    if atom_certificate.z3_check_result == proof_cert::status::Z3_UNSAT {
        return match proof_cert::lean_dual_check_status(atom_certificate) {
            LeanDualCheck::Passed => {
                let theorem = atom_certificate
                    .lean_dual_check
                    .as_ref()
                    .map(|metadata| metadata.theorem_name.as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(display_name);
                let projection = assumed_kernel_evidence(
                    atom_certificate,
                    pinned,
                    display_name,
                    format!(
                        "Lean kernel recheck passed for theorem {theorem}; translator correspondence remains trusted"
                    ),
                );
                current_atoms
                    .iter()
                    .copied()
                    .find(|atom| atom.name == display_name)
                    .map(|atom| {
                        project_kernel_statement(
                            atom,
                            atom_certificate,
                            atom_certificate.lean_dual_check.as_ref(),
                            display_name,
                            projection.clone(),
                        )
                    })
                    .unwrap_or(projection)
            }
            status => unchecked_kernel_evidence(format!(
                "Lean dual check status: {}",
                dual_check_status_name(status)
            )),
        };
    }

    if atom_certificate.z3_check_result == proof_cert::status::Z3_LEAN_VERIFIED {
        if !proof_cert::lean_certificate_metadata_is_current(atom_certificate) {
            return unchecked_kernel_evidence("Lean certificate metadata is stale".to_owned());
        }
        match proof_cert::lean_axiom_audit(atom_certificate) {
            LeanAxiomAudit::Passed { .. } => {
                let metadata = atom_certificate
                    .lean_result_metadata
                    .as_ref()
                    .or(atom_certificate.lean_metadata.as_ref());
                let theorem = metadata
                    .map(|metadata| metadata.theorem_name.as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(display_name);
                let projection = assumed_kernel_evidence(
                    atom_certificate,
                    pinned,
                    display_name,
                    format!(
                        "obligation discharged by the Lean kernel after solver unknown for theorem {theorem}"
                    ),
                );
                return current_atoms
                    .iter()
                    .copied()
                    .find(|atom| atom.name == display_name)
                    .map(|atom| {
                        project_kernel_statement(
                            atom,
                            atom_certificate,
                            metadata,
                            display_name,
                            projection.clone(),
                        )
                    })
                    .unwrap_or(projection);
            }
            LeanAxiomAudit::Rejected { .. } => {
                return unchecked_kernel_evidence("Lean axiom audit: rejected".to_owned())
            }
            LeanAxiomAudit::Error => {
                return unchecked_kernel_evidence("Lean axiom audit: error".to_owned())
            }
            LeanAxiomAudit::Unaudited => {
                return unchecked_kernel_evidence("Lean axiom audit: absent".to_owned())
            }
        }
    }

    unchecked_kernel_evidence(format!(
        "proof certificate evidence is not eligible for kernel projection: {}",
        atom_certificate.z3_check_result
    ))
}

fn project_kernel_statement(
    atom: &Atom,
    atom_certificate: &proof_cert::AtomCertificate,
    metadata: Option<&proof_cert::LeanResultMetadata>,
    display_name: &str,
    fallback: KernelEvidenceProjection,
) -> KernelEvidenceProjection {
    let Some(metadata) = metadata else {
        return fallback;
    };
    let Some(statement) = metadata.kernel_statement.as_deref() else {
        return fallback;
    };
    match kernel_statement_correspondence::compare(atom, atom_certificate, metadata) {
        Correspondence::Match => KernelEvidenceProjection {
            status: EdgeStatus::Checked,
            reason: "kernel theorem statement structurally corresponds to the canonical obligation within mumei.kernel-statement-correspondence.int-scalar/v1".to_owned(),
            bounded_profile: Some(kernel_statement_correspondence::PROFILE.to_owned()),
            evidence: Some(EvidenceReference {
                kind: "kernel_statement".to_owned(),
                sha256: proof_cert::compute_sha256(statement),
                entry: display_name.to_owned(),
            }),
            assumptions: vec![
                "Lean kernel and audited axioms are trusted".to_owned(),
                "the certificate's kernel_statement is the statement of the theorem the Lean kernel checked (bridge exporter fidelity; the generated .lean source is not re-read)".to_owned(),
                "correspondence is structural over Lean Int and the verifier's unbounded Int encoding for +, -, *, comparisons and Boolean connectives; it does not establish 64-bit runtime semantics".to_owned(),
                "the HIR-to-solver encoding is a separate edge and remains assumed".to_owned(),
            ],
        },
        Correspondence::Mismatch(detail) => unchecked_kernel_evidence(format!(
            "kernel statement does not structurally correspond to the canonical obligation: {detail}"
        )),
        Correspondence::NotApplicable => fallback,
    }
}

fn assumed_kernel_evidence(
    atom_certificate: &proof_cert::AtomCertificate,
    pinned: &PinnedInput,
    display_name: &str,
    reason: String,
) -> KernelEvidenceProjection {
    KernelEvidenceProjection {
        status: EdgeStatus::Assumed,
        reason,
        bounded_profile: Some(format!(
            "lean translator {}/{}",
            atom_certificate.translator_version, atom_certificate.bridge_lemma_hash
        )),
        evidence: Some(EvidenceReference {
            kind: "proof_cert".to_owned(),
            sha256: pinned.sha256.clone(),
            entry: display_name.to_owned(),
        }),
        assumptions: vec![
            "Lean translator correspondence between the solver obligation and the Lean theorem is trusted (see mumei-lean translator-profile-boundary audit)".to_owned(),
            "Lean kernel and allowed axioms (axiom audit passed)".to_owned(),
        ],
    }
}

fn unchecked_kernel_evidence(reason: String) -> KernelEvidenceProjection {
    KernelEvidenceProjection {
        status: EdgeStatus::Unchecked,
        reason,
        bounded_profile: None,
        evidence: None,
        assumptions: Vec::new(),
    }
}

fn dual_check_status_name(status: LeanDualCheck) -> &'static str {
    match status {
        LeanDualCheck::Absent => "absent",
        LeanDualCheck::Passed => "passed",
        LeanDualCheck::Stale => "stale",
        LeanDualCheck::AxiomRejected => "axiom_rejected",
        LeanDualCheck::NotVerified => "not_verified",
    }
}

fn chain_cell_edge(
    atom_name: &str,
    cell_name: &str,
    chain_row: Option<&[ChainCellInput]>,
) -> ClaimEdge {
    let (from, to, relation_kind) =
        chain_edge_spec(cell_name).expect("claim graph uses supported chain-coverage cells");
    let (
        status,
        source,
        reason,
        bounded_profile,
        input_domain,
        evidence,
        assumptions,
        excluded_behavior,
    ) = match chain_row {
        None => (
            EdgeStatus::Unchecked,
            ClaimEdgeSource::NotSupplied,
            "no chain coverage matrix supplied".to_owned(),
            None,
            None,
            None,
            Vec::new(),
            Vec::new(),
        ),
        Some(cells) => match cells.iter().find(|cell| cell.cell == cell_name) {
            Some(cell) => (
                parse_status(&cell.status),
                ClaimEdgeSource::ChainCoverageMatrix,
                cell.detail.clone(),
                cell.bounded_profile.clone(),
                cell.input_domain.clone(),
                cell.evidence.clone(),
                cell.assumptions.clone(),
                cell.excluded_behavior.clone(),
            ),
            None => (
                EdgeStatus::Unchecked,
                ClaimEdgeSource::ChainCoverageMatrix,
                "chain coverage matrix has no row for this atom".to_owned(),
                None,
                None,
                None,
                Vec::new(),
                Vec::new(),
            ),
        },
    };
    ClaimEdge {
        edge_id: edge_id(atom_name, from, to),
        path: ClaimPath::Execution,
        from: from.to_owned(),
        to: to.to_owned(),
        relation_kind,
        status,
        source,
        reason,
        bounded_profile,
        input_domain,
        evidence,
        excluded_behavior,
        assumptions,
    }
}

fn parse_status(status: &str) -> EdgeStatus {
    match status {
        "checked" => EdgeStatus::Checked,
        "assumed" => EdgeStatus::Assumed,
        "unchecked" => EdgeStatus::Unchecked,
        "unsupported" => EdgeStatus::Unsupported,
        "inconsistent" => EdgeStatus::Inconsistent,
        _ => EdgeStatus::Unchecked,
    }
}

fn weakest_status(edges: &[ClaimEdge], path: ClaimPath) -> EdgeStatus {
    edges
        .iter()
        .filter(|edge| edge.path == path)
        .map(|edge| edge.status)
        .max_by_key(|status| match status {
            EdgeStatus::Checked => 0,
            EdgeStatus::Assumed => 1,
            EdgeStatus::Unchecked => 2,
            EdgeStatus::Unsupported => 3,
            EdgeStatus::Inconsistent => 4,
        })
        .unwrap_or(EdgeStatus::Checked)
}

fn edge_id(atom_name: &str, from: &str, to: &str) -> String {
    format!("{atom_name}:{from}->{to}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_module_checked, Item};
    use crate::proof_cert::{self, LeanResultMetadata};
    use std::collections::HashMap;

    fn parse_fixture(source: &str) -> (Atom, ModuleEnv) {
        let items = parse_module_checked(source).expect("parse fixture");
        let mut module_env = ModuleEnv::new();
        let mut atom = None;
        for item in items {
            match item {
                Item::TypeDef(refined) => {
                    module_env.types.insert(refined.name.clone(), refined);
                }
                Item::Atom(parsed) => {
                    if atom.is_none() {
                        atom = Some(parsed.clone());
                    }
                    module_env.atoms.insert(parsed.name.clone(), parsed);
                }
                _ => {}
            }
        }
        (atom.expect("atom fixture"), module_env)
    }

    fn scalar_fixture() -> (Atom, ModuleEnv) {
        parse_fixture("atom inc(x: i64) -> i64 requires: x > 0; ensures: result > x; body: x + 1;")
    }

    fn edge_with_cell<'a>(graph: &'a ClaimGraphAtom, cell: &str) -> &'a ClaimEdge {
        graph
            .edges
            .iter()
            .find(|edge| edge.edge_id.contains(cell))
            .expect("chain edge present")
    }

    fn certificate(atom: &Atom, env: &ModuleEnv, z3_result: &str) -> ProofCertificate {
        let results = HashMap::from([(
            atom.name.clone(),
            (
                z3_result.to_owned(),
                proof_cert::status::VERIFIED.to_owned(),
            ),
        )]);
        proof_cert::generate_certificate("claim-graph.mm", &[atom], &results, env, None, None, None)
    }

    fn current_lean_metadata(theorem_name: &str) -> LeanResultMetadata {
        LeanResultMetadata {
            status: proof_cert::status::LEAN_STATUS_VERIFIED.to_owned(),
            theorem_name: theorem_name.to_owned(),
            translator_version: crate::verification::LEAN_TRANSLATOR_VERSION.to_owned(),
            bridge_lemma_hash: crate::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned(),
            kernel_axioms: Some(vec!["propext".to_owned()]),
            axiom_audit: Some("passed".to_owned()),
            ..LeanResultMetadata::default()
        }
    }

    fn pinned_cert() -> PinnedInput {
        PinnedInput {
            path: "proof.json".to_owned(),
            sha256: "a".repeat(64),
        }
    }

    const CLAMP_SOURCE: &str = "atom clamp_inc(x: i64, y: i64) -> i64 requires: x >= 0 && y != 3; ensures: result >= x || result == 0 - y; body: { if x > y { x + y * 2 } else { x - y - 1 } };";
    const CLAMP_KERNEL_STATEMENT: &str = "def clampIncResult (x y : Int) : Int :=\n  if x > y then x + y * 2 else x - y - 1\n\ntheorem clamp_inc_correct (x y : Int) (result : Int) (h_body : result = clampIncResult x y) :\n    (x ≥ 0 ∧ y ≠ 3) → (result ≥ x ∨ result = 0 - y)";

    fn kernel_statement_projection(
        atom: &Atom,
        env: &ModuleEnv,
        statement: Option<&str>,
        theorem_name: &str,
        lean_verified: bool,
    ) -> KernelEvidenceProjection {
        let z3_result = if lean_verified {
            proof_cert::status::Z3_LEAN_VERIFIED
        } else {
            proof_cert::status::Z3_UNSAT
        };
        let mut cert = certificate(atom, env, z3_result);
        let mut metadata = current_lean_metadata(theorem_name);
        metadata.kernel_statement = statement.map(str::to_owned);
        if lean_verified {
            cert.atoms[0].translator_version =
                crate::verification::LEAN_TRANSLATOR_VERSION.to_owned();
            cert.atoms[0].bridge_lemma_hash =
                crate::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned();
            cert.atoms[0].lean_result_metadata = Some(metadata);
        } else {
            cert.atoms[0].lean_dual_check = Some(metadata);
        }
        proof_cert::refresh_certificate_integrity(&mut cert);
        proof_cert_kernel_evidence(&cert, &pinned_cert(), &atom.name, &[atom], env)
    }

    #[test]
    fn admitted_scalar_atom_has_fixed_claim_edges_and_weakest_statuses() {
        let (atom, env) = scalar_fixture();
        let graph = build_atom(&atom, &env, "inc".to_owned(), None);
        assert!(graph.core_semantics.in_subset);
        assert_eq!(graph.edges.len(), 9);
        assert_eq!(graph.edges[0].status, EdgeStatus::Checked);
        assert_eq!(graph.edges[1].status, EdgeStatus::Assumed);
        assert_eq!(graph.edges[2].status, EdgeStatus::Unchecked);
        assert_eq!(graph.weakest.verification, EdgeStatus::Unchecked);
        assert_eq!(graph.weakest.execution, EdgeStatus::Unchecked);
        for edge in &graph.edges[3..8] {
            assert_eq!(edge.status, EdgeStatus::Unchecked);
            assert_eq!(edge.source, ClaimEdgeSource::NotSupplied);
        }
        assert_eq!(graph.edges[8].source, ClaimEdgeSource::NotSupplied);
    }

    #[test]
    fn bitvector_atom_marks_solver_encoding_unsupported() {
        let (atom, env) = parse_fixture(
            "atom f(x: i64) -> i64 semantics: bitvec; requires: true; ensures: true; body: x;",
        );
        let graph = build_atom(&atom, &env, "f".to_owned(), None);
        assert!(!graph.core_semantics.in_subset);
        assert_eq!(graph.edges[1].status, EdgeStatus::Unsupported);
        assert_eq!(graph.weakest.verification, EdgeStatus::Unsupported);
    }

    #[test]
    fn in_subset_division_projects_definedness_assumptions() {
        let (atom, env) = parse_fixture(
            "atom f(x: i64, y: i64) -> i64 requires: y != 0; ensures: true; body: x / y;",
        );
        let graph = build_atom(&atom, &env, "f".to_owned(), None);

        assert_eq!(
            graph.core_semantics.version,
            "mumei.core-source-semantics/v2"
        );
        assert!(graph.core_semantics.in_subset);
        assert_eq!(graph.edges[1].status, EdgeStatus::Assumed);
        assert_eq!(
            graph.edges[1].assumptions,
            vec![
                "verifier SMT encoding of HIR is trusted without an independent encoding-soundness proof".to_owned(),
                "definedness obligation divisor_nonzero is checked by the verifier's division-safety check only when verification runs and passes; this graph does not establish that it did".to_owned(),
                "definedness obligation signed_division_no_overflow (i64::MIN / -1) is checked only for body division and only when verification runs with --check-i64-overflow; contract-clause division is interpreted over unbounded Int and is not checked; this graph does not establish that verification ran with --check-i64-overflow".to_owned()
            ]
        );
    }

    #[test]
    fn body_arithmetic_assumption_discloses_check_scope() {
        let (atom, env) =
            parse_fixture("atom f(x: i64) -> i64 requires: true; ensures: true; body: x + 1;");
        let graph = build_atom(&atom, &env, "f".to_owned(), None);

        assert_eq!(
            graph.edges[1].assumptions,
            vec![
                "verifier SMT encoding of HIR is trusted without an independent encoding-soundness proof".to_owned(),
                "definedness obligation i64_arithmetic_no_overflow is checked only for body arithmetic and only when verification runs with --check-i64-overflow; contract-clause arithmetic is interpreted over unbounded Int and is not checked; otherwise 64-bit wrapping runtime arithmetic is not preserved".to_owned()
            ]
        );
    }

    #[test]
    fn in_subset_without_definedness_obligations_keeps_only_encoding_assumption() {
        let (atom, env) =
            parse_fixture("atom f(x: i64) -> i64 requires: true; ensures: true; body: x;");
        let graph = build_atom(&atom, &env, "f".to_owned(), None);

        assert!(graph.core_semantics.definedness_obligations.is_empty());
        assert_eq!(graph.edges[1].status, EdgeStatus::Assumed);
        assert_eq!(
            graph.edges[1].assumptions,
            vec![
                "verifier SMT encoding of HIR is trusted without an independent encoding-soundness proof"
                    .to_owned()
            ]
        );
    }

    #[test]
    fn supplied_matrix_without_atom_row_fails_closed() {
        let (atom, env) = scalar_fixture();
        let graph = build_atom(&atom, &env, "inc".to_owned(), Some(&[]));
        for edge in &graph.edges[3..8] {
            assert_eq!(edge.source, ClaimEdgeSource::ChainCoverageMatrix);
            assert_eq!(
                edge.reason,
                "chain coverage matrix has no row for this atom"
            );
        }
    }

    #[test]
    fn checked_matrix_cell_copies_its_disclosed_scope_and_evidence() {
        let (atom, env) = scalar_fixture();
        let evidence = EvidenceReference {
            kind: "machine_tv".to_owned(),
            sha256: "a".repeat(64),
            entry: "inc".to_owned(),
        };
        let cells = [ChainCellInput {
            cell: "hir_mir".to_owned(),
            status: "checked".to_owned(),
            detail: "checked for this row".to_owned(),
            evidence: Some(evidence.clone()),
            bounded_profile: Some("mumei.native-profile/v1".to_owned()),
            input_domain: Some("inputs satisfying x > 0".to_owned()),
            assumptions: vec!["matrix producer authenticity is unverified".to_owned()],
            excluded_behavior: vec!["overflow".to_owned()],
        }];
        let graph = build_atom(&atom, &env, "inc".to_owned(), Some(&cells));
        let edge = edge_with_cell(&graph, "hir->mir");
        assert_eq!(edge.status, EdgeStatus::Checked);
        assert_eq!(edge.source, ClaimEdgeSource::ChainCoverageMatrix);
        assert_eq!(edge.reason, "checked for this row");
        assert_eq!(
            edge.bounded_profile.as_deref(),
            Some("mumei.native-profile/v1")
        );
        assert_eq!(
            edge.input_domain.as_deref(),
            Some("inputs satisfying x > 0")
        );
        assert_eq!(edge.evidence, Some(evidence));
        assert_eq!(
            edge.assumptions,
            ["matrix producer authenticity is unverified"]
        );
        assert_eq!(edge.excluded_behavior, ["overflow"]);
    }

    #[test]
    fn fresh_dual_checked_certificate_projects_assumed_kernel_evidence() {
        let (atom, env) = scalar_fixture();
        let mut cert = certificate(&atom, &env, proof_cert::status::Z3_UNSAT);
        cert.atoms[0].lean_dual_check = Some(current_lean_metadata("inc_recheck"));
        proof_cert::refresh_certificate_integrity(&mut cert);

        let evidence = proof_cert_kernel_evidence(&cert, &pinned_cert(), "inc", &[&atom], &env);
        assert_eq!(evidence.status, EdgeStatus::Assumed);
        assert_eq!(
            evidence.reason,
            "Lean kernel recheck passed for theorem inc_recheck; translator correspondence remains trusted"
        );
        let expected_profile = format!(
            "lean translator {}/{}",
            crate::verification::LEAN_TRANSLATOR_VERSION,
            crate::verification::LEAN_BRIDGE_LEMMA_HASH
        );
        assert_eq!(
            evidence.bounded_profile.as_deref(),
            Some(expected_profile.as_str())
        );
        assert_eq!(
            evidence.evidence,
            Some(EvidenceReference {
                kind: "proof_cert".to_owned(),
                sha256: "a".repeat(64),
                entry: "inc".to_owned(),
            })
        );
        assert_eq!(
            evidence.assumptions,
            [
                "Lean translator correspondence between the solver obligation and the Lean theorem is trusted (see mumei-lean translator-profile-boundary audit)",
                "Lean kernel and allowed axioms (axiom audit passed)"
            ]
        );
    }

    #[test]
    fn kernel_statement_correspondence_matches_clamp_inc_on_both_f3_paths() {
        let (atom, env) = parse_fixture(CLAMP_SOURCE);
        for lean_verified in [false, true] {
            let evidence = kernel_statement_projection(
                &atom,
                &env,
                Some(CLAMP_KERNEL_STATEMENT),
                "clamp_inc_correct",
                lean_verified,
            );
            assert_eq!(evidence.status, EdgeStatus::Checked);
            assert_eq!(
                evidence.bounded_profile.as_deref(),
                Some(kernel_statement_correspondence::PROFILE)
            );
            assert_eq!(
                evidence.reason,
                "kernel theorem statement structurally corresponds to the canonical obligation within mumei.kernel-statement-correspondence.int-scalar/v1"
            );
            assert_eq!(
                evidence.evidence,
                Some(EvidenceReference {
                    kind: "kernel_statement".to_owned(),
                    sha256: proof_cert::compute_sha256(CLAMP_KERNEL_STATEMENT),
                    entry: "clamp_inc".to_owned(),
                })
            );
            assert_eq!(
                evidence.assumptions,
                [
                    "Lean kernel and audited axioms are trusted",
                    "the certificate's kernel_statement is the statement of the theorem the Lean kernel checked (bridge exporter fidelity; the generated .lean source is not re-read)",
                    "correspondence is structural over Lean Int and the verifier's unbounded Int encoding for +, -, *, comparisons and Boolean connectives; it does not establish 64-bit runtime semantics",
                    "the HIR-to-solver encoding is a separate edge and remains assumed",
                ]
            );
        }
    }

    #[test]
    fn kernel_statement_correspondence_accepts_keyword_binder_mapping() {
        let source = "atom keyword_bind(fun: i64) -> i64 requires: true; ensures: fun >= fun; body: { fun };";
        let (atom, env) = parse_fixture(source);
        let cert = certificate(&atom, &env, proof_cert::status::Z3_UNSAT);
        assert_eq!(
            cert.atoms[0].binder_mapping.get("fun").map(String::as_str),
            Some("fun_binder")
        );
        let statement = "theorem keyword_bind_correct (fun_binder result : Int) :\n    (True) → (fun_binder ≥ fun_binder)";
        let evidence = kernel_statement_projection(
            &atom,
            &env,
            Some(statement),
            "keyword_bind_correct",
            false,
        );
        assert_eq!(evidence.status, EdgeStatus::Checked);
    }

    #[test]
    fn kernel_statement_correspondence_accepts_zero_parameter_atoms() {
        let source = "atom seven() -> i64 requires: true; ensures: result == 7; body: { 3 + 4 };";
        let (atom, env) = parse_fixture(source);
        let statement = "def sevenResult : Int :=\n  3 + 4\n\ntheorem seven_correct (result : Int) (h_body : result = sevenResult) :\n    (True) → (result = 7)";
        let evidence =
            kernel_statement_projection(&atom, &env, Some(statement), "seven_correct", false);
        assert_eq!(evidence.status, EdgeStatus::Checked);

        let wrong_body = statement.replace("3 + 4", "3 + 5");
        let evidence =
            kernel_statement_projection(&atom, &env, Some(&wrong_body), "seven_correct", false);
        assert_eq!(evidence.status, EdgeStatus::Unchecked);

        let source = "atom seven_contract() -> i64 requires: true; ensures: true; body: { 3 + 4 };";
        let (atom, env) = parse_fixture(source);
        let statement = "theorem seven_contract_correct :\n    (True) → (True)";
        let evidence = kernel_statement_projection(
            &atom,
            &env,
            Some(statement),
            "seven_contract_correct",
            false,
        );
        assert_eq!(evidence.status, EdgeStatus::Checked);
    }

    #[test]
    fn kernel_statement_correspondence_mismatches_fail_closed() {
        let (atom, env) = parse_fixture(CLAMP_SOURCE);
        let without_body = "theorem clamp_inc_correct (x y : Int) (result : Int) :\n    (x ≥ 0 ∧ y ≠ 3) → (result ≥ x ∨ result = 0 - y)";
        let mismatches = [
            (
                CLAMP_KERNEL_STATEMENT.replace("x + y * 2", "y + x * 2"),
                "clamp_inc_correct",
            ),
            (
                CLAMP_KERNEL_STATEMENT.replace("result ≥ x", "result > x"),
                "clamp_inc_correct",
            ),
            (without_body.to_owned(), "clamp_inc_correct"),
            (
                CLAMP_KERNEL_STATEMENT
                    .replace("theorem clamp_inc_correct", "theorem wrong_theorem"),
                "clamp_inc_correct",
            ),
            (
                CLAMP_KERNEL_STATEMENT.replace("clampIncResult x y", "clampIncResult y x"),
                "clamp_inc_correct",
            ),
            (
                CLAMP_KERNEL_STATEMENT.replace(
                    "theorem clamp_inc_correct (x y : Int)",
                    "theorem clamp_inc_correct (x y z : Int)",
                ),
                "clamp_inc_correct",
            ),
            (
                format!("{CLAMP_KERNEL_STATEMENT}\ntrailing"),
                "clamp_inc_correct",
            ),
        ];
        for (statement, theorem_name) in mismatches {
            let evidence =
                kernel_statement_projection(&atom, &env, Some(&statement), theorem_name, false);
            assert_eq!(evidence.status, EdgeStatus::Unchecked, "{statement}");
            assert!(
                evidence.reason.starts_with(
                    "kernel statement does not structurally correspond to the canonical obligation: "
                ),
                "{}",
                evidence.reason
            );
        }
    }

    #[test]
    fn kernel_statement_correspondence_normalizes_not_ite_and_chains() {
        let cases = [
            (
                "atom f(x: i64) -> i64 requires: !(x > 0); ensures: true; body: x;",
                "theorem f_correct (x : Int) :\n    (¬ (x > 0)) → (True)",
                "f_correct",
            ),
            (
                "atom f(x: i64) -> i64 requires: if x > 0 { false } else { true }; ensures: true; body: x;",
                "theorem f_correct (x : Int) :\n    (¬ (x > 0)) → (True)",
                "f_correct",
            ),
            (
                "atom f(x: i64) -> i64 requires: 0 <= x < 10; ensures: true; body: x;",
                "theorem f_correct (x : Int) :\n    (0 ≤ x ∧ x < 10) → (True)",
                "f_correct",
            ),
            (
                "atom f(x: i64) -> i64 requires: x - 2 != 0; ensures: true; body: x;",
                "theorem f_correct (x : Int) :\n    (x - 2 ≠ 0) → (True)",
                "f_correct",
            ),
            (
                "atom f(x: i64) -> i64 requires: true; ensures: result == x - -1; body: x - -1;",
                "def fResult (x : Int) : Int :=\n  x - -1\n\ntheorem f_correct (x : Int) (result : Int) (h_body : result = fResult x) :\n    (True) → (result = x - -1)",
                "f_correct",
            ),
        ];
        for (source, statement, theorem) in cases {
            let (atom, env) = parse_fixture(source);
            let evidence =
                kernel_statement_projection(&atom, &env, Some(statement), theorem, false);
            assert_eq!(evidence.status, EdgeStatus::Checked, "{source}");
        }
    }

    #[test]
    fn kernel_statement_correspondence_not_applicable_preserves_f3_projection() {
        for source in [
            "atom f(x: i64, y: i64) -> i64 requires: y != 0; ensures: true; body: x / y;",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { -x };",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { -(x) };",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { if -x > 0 { x } else { 0 } };",
            "atom f(x: i64) -> i64 requires: -x > 0; ensures: true; body: x;",
            "atom f(x: i64) -> i64 requires: true; ensures: result > -x; body: x;",
            "atom f(x: i64) -> i64 requires: result > 0; ensures: true; body: x;",
            "atom f(x: i64) -> i64 requires: 1 - 2 != 0; ensures: true; body: x;",
            "atom f(x: i64, y: i64) -> i64 requires: true; ensures: true; body: { if 0 - 1 > 0 { x } else { y } };",
        ] {
            let (atom, env) = parse_fixture(source);
            let baseline =
                kernel_statement_projection(&atom, &env, None, "f_correct", false);
            assert_eq!(baseline.status, EdgeStatus::Assumed, "{source}");
            let with_statement = kernel_statement_projection(
                &atom,
                &env,
                Some("not a theorem"),
                "f_correct",
                false,
            );
            assert_eq!(with_statement, baseline, "{source}");
        }

        let source =
            "atom f(x: i64) -> i64 semantics: bitvec; requires: true; ensures: true; body: x;";
        let (atom, env) = parse_fixture(source);
        let mut cert = certificate(&atom, &env, proof_cert::status::Z3_UNSAT);
        cert.atoms[0].encoding = proof_cert::ProofEncoding::Bv64;
        cert.atoms[0].lean_dual_check = Some(current_lean_metadata("f_correct"));
        proof_cert::refresh_certificate_integrity(&mut cert);
        let baseline = proof_cert_kernel_evidence(&cert, &pinned_cert(), "f", &[&atom], &env);
        cert.atoms[0]
            .lean_dual_check
            .as_mut()
            .unwrap()
            .kernel_statement = Some("not a theorem".to_owned());
        proof_cert::refresh_certificate_integrity(&mut cert);
        let with_statement = proof_cert_kernel_evidence(&cert, &pinned_cert(), "f", &[&atom], &env);
        assert_eq!(with_statement, baseline);
    }

    #[test]
    fn current_lean_verified_certificate_projects_assumed_kernel_evidence() {
        let (atom, env) = scalar_fixture();
        let mut cert = certificate(&atom, &env, proof_cert::status::Z3_LEAN_VERIFIED);
        cert.atoms[0].translator_version = crate::verification::LEAN_TRANSLATOR_VERSION.to_owned();
        cert.atoms[0].bridge_lemma_hash = crate::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned();
        cert.atoms[0].lean_result_metadata = Some(current_lean_metadata("inc_lean"));
        proof_cert::refresh_certificate_integrity(&mut cert);

        let evidence = proof_cert_kernel_evidence(&cert, &pinned_cert(), "inc", &[&atom], &env);
        assert_eq!(evidence.status, EdgeStatus::Assumed);
        assert!(evidence
            .reason
            .contains("obligation discharged by the Lean kernel after solver unknown"));
        assert!(evidence.reason.contains("inc_lean"));
    }

    #[test]
    fn stale_lean_translator_keeps_kernel_edge_unchecked() {
        let (atom, env) = scalar_fixture();
        let mut cert = certificate(&atom, &env, proof_cert::status::Z3_LEAN_VERIFIED);
        cert.atoms[0].translator_version = "stale-translator".to_owned();
        cert.atoms[0].bridge_lemma_hash = crate::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned();
        cert.atoms[0].lean_result_metadata = Some(current_lean_metadata("inc_lean"));
        proof_cert::refresh_certificate_integrity(&mut cert);

        let evidence = proof_cert_kernel_evidence(&cert, &pinned_cert(), "inc", &[&atom], &env);
        assert_eq!(evidence.status, EdgeStatus::Unchecked);
        assert!(evidence.reason.contains("stale_translator"));
    }

    #[test]
    fn absent_dual_check_keeps_kernel_edge_unchecked() {
        let (atom, env) = scalar_fixture();
        let cert = certificate(&atom, &env, proof_cert::status::Z3_UNSAT);

        let evidence = proof_cert_kernel_evidence(&cert, &pinned_cert(), "inc", &[&atom], &env);
        assert_eq!(evidence.status, EdgeStatus::Unchecked);
        assert_eq!(evidence.reason, "Lean dual check status: absent");
    }

    #[test]
    fn unknown_matrix_status_is_unchecked() {
        let (atom, env) = scalar_fixture();
        let cells = [ChainCellInput {
            cell: "hir_mir".to_owned(),
            status: "verified".to_owned(),
            detail: "unrecognized state".to_owned(),
            evidence: None,
            bounded_profile: None,
            input_domain: None,
            assumptions: Vec::new(),
            excluded_behavior: Vec::new(),
        }];
        let graph = build_atom(&atom, &env, "inc".to_owned(), Some(&cells));
        assert_eq!(
            edge_with_cell(&graph, "hir->mir").status,
            EdgeStatus::Unchecked
        );
    }

    #[test]
    fn claim_graph_atom_is_deterministic() {
        let (atom, env) = scalar_fixture();
        let first = build_atom(&atom, &env, "inc".to_owned(), None);
        let second = build_atom(&atom, &env, "inc".to_owned(), None);
        assert_eq!(first, second);
    }
}
