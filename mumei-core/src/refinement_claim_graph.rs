use crate::core_semantics::{classify_atom, CoreSemanticsAdmission};
use crate::parser::Atom;
use crate::source_hir_correspondence::check_atom_with_name;
use crate::transformation_edge::{chain_edge_spec, EdgeStatus, EvidenceReference, RelationKind};
use crate::verification::ModuleEnv;
use serde::Serialize;
use std::collections::BTreeMap;

pub const REFINEMENT_CLAIM_GRAPH_SCHEMA: &str = "mumei.refinement-claim-graph/v1";
pub const REFINEMENT_CLAIM_GRAPH_BOUNDARY: &str = "read-only claim-graph projection of disclosed per-layer evidence; it does not rerun or upgrade verification, establish semantic equivalence or compiler correctness, validate certificates, or promote Proof Certificates, Claim Book entries, Seal Grade, Trust Inventory or routing";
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
    pub atoms: Vec<ClaimGraphAtom>,
    pub summary: ClaimGraphSummary,
}

impl RefinementClaimGraphReport {
    pub fn new(
        file: &str,
        chain_coverage: Option<ChainCoverageInput>,
        atoms: Vec<ClaimGraphAtom>,
    ) -> Self {
        let total_atoms = atoms.len();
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
            boundary: REFINEMENT_CLAIM_GRAPH_BOUNDARY,
            trusted_base: REFINEMENT_CLAIM_GRAPH_TRUSTED_BASE
                .iter()
                .map(|entry| (*entry).to_owned())
                .collect(),
            chain_coverage,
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
                    "definedness obligation divisor_nonzero is discharged by the verifier's division-safety check"
                        .to_owned(),
                ),
                "i64_arithmetic_no_overflow" => assumptions.push(
                    "definedness obligation i64_arithmetic_no_overflow holds only when verification ran with --check-i64-overflow; otherwise 64-bit wrapping runtime arithmetic is not preserved"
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
    edges.push(ClaimEdge {
        edge_id: edge_id(&display_name, "solver_obligation", "kernel_obligation"),
        path: ClaimPath::Verification,
        from: "solver_obligation".to_owned(),
        to: "kernel_obligation".to_owned(),
        relation_kind: RelationKind::Equivalence,
        status: EdgeStatus::Unchecked,
        source: ClaimEdgeSource::IndependentKernel,
        reason: "claim graph v1 consumes no independent kernel recheck evidence".to_owned(),
        bounded_profile: None,
        input_domain: None,
        evidence: None,
        excluded_behavior: Vec::new(),
        assumptions: Vec::new(),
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
                "definedness obligation divisor_nonzero is discharged by the verifier's division-safety check".to_owned(),
                "definedness obligation signed_division_no_overflow (i64::MIN / -1) is not discharged by the Int verifier encoding, even with --check-i64-overflow; it remains an assumption".to_owned()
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
