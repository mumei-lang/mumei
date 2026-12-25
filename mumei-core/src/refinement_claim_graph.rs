use crate::core_semantics::{classify_atom, CoreSemanticsAdmission};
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
    NotSupplied,
}

impl ClaimEdgeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SourceHirCorrespondence => "source_hir_correspondence",
            Self::VerifierEncoding => "verifier_encoding",
            Self::IndependentKernel => "independent_kernel",
            Self::ChainCoverageMatrix => "chain_coverage_matrix",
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelEvidenceProjection {
    pub status: EdgeStatus,
    pub reason: String,
    pub bounded_profile: Option<String>,
    pub evidence: Option<EvidenceReference>,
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
                    "definedness obligation signed_division_no_overflow (i64::MIN / -1) is not discharged by the Int verifier encoding, even with --check-i64-overflow; it remains an assumption"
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
    edges.push(ClaimEdge {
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
                assumed_kernel_evidence(
                    atom_certificate,
                    pinned,
                    display_name,
                    format!(
                        "Lean kernel recheck passed for theorem {theorem}; translator correspondence remains trusted"
                    ),
                )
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
                let theorem = atom_certificate
                    .lean_result_metadata
                    .as_ref()
                    .or(atom_certificate.lean_metadata.as_ref())
                    .map(|metadata| metadata.theorem_name.as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(display_name);
                return assumed_kernel_evidence(
                    atom_certificate,
                    pinned,
                    display_name,
                    format!(
                        "obligation discharged by the Lean kernel after solver unknown for theorem {theorem}"
                    ),
                );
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
                "definedness obligation signed_division_no_overflow (i64::MIN / -1) is not discharged by the Int verifier encoding, even with --check-i64-overflow; it remains an assumption".to_owned()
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
