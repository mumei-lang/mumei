use super::trust_inventory::markdown_cell;
use super::{
    dependency_state_for_claim, CertificateIntegrity, Claim, ClaimBook, ClaimDiscrimination,
    ClaimObservation, Freshness, LimitingPremise, SealGrade, TransformationCellSummary,
    TrustedBase,
};
use crate::parser::{Atom, TrustLevel};
use crate::proof_cert::{
    status, AtomCertificate, EvidenceGenerationMetadata, EVIDENCE_GENERATION_SCHEMA,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

pub const SCHEMA: &str = "mumei.assurance-matrix/v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SourceEvidence {
    pub(super) trusted: bool,
    result: Option<String>,
    pub(super) solver_result: Option<String>,
    profile: Option<EvidenceGenerationMetadata>,
}

impl SourceEvidence {
    pub(super) fn new(atom: &Atom, entry: Option<&AtomCertificate>, result: Option<&str>) -> Self {
        Self {
            trusted: atom.trust_level == TrustLevel::Trusted
                || result == Some(status::CERTIFICATE_TRUSTED),
            result: result.map(str::to_owned),
            solver_result: entry.map(|entry| entry.z3_check_result.clone()),
            profile: entry.and_then(|entry| {
                entry
                    .evidence_generation
                    .as_ref()
                    .filter(|profile| {
                        profile.schema == EVIDENCE_GENERATION_SCHEMA
                            && profile.semantic_model.integer_encoding == entry.encoding
                    })
                    .cloned()
            }),
        }
    }
}

macro_rules! states {
    ($($variant:ident => $key:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
        pub enum State {
            $(#[serde(rename = $key)] $variant),+
        }

        impl State {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
        }
    };
}

states! {
    DeductivelyEstablished => "deductively_established",
    Bounded => "bounded",
    Heuristic => "heuristic",
    Observational => "observational",
    Assumed => "assumed",
    IdentityOnly => "identity_only",
    Inconsistent => "inconsistent",
    Unknown => "unknown",
    Unsupported => "unsupported",
    Stale => "stale",
    Unchecked => "unchecked",
}

#[derive(Serialize)]
pub struct AssuranceMatrix {
    pub(super) schema: &'static str,
    pub(super) by_state: BTreeMap<State, usize>,
    pub(super) rows: Vec<Row>,
    pub(super) trusted_base: TrustedBase,
}

#[derive(Serialize)]
pub(super) struct Row {
    pub(super) subject: String,
    pub(super) claim: String,
    pub(super) state: State,
    pub(super) detail: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) semantic_profile: Option<EvidenceGenerationMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) correspondence: Option<TransformationCellSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) assumed_clauses: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) limiting_premises: Vec<LimitingPremise>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) observation: Option<ClaimObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) negative_controls: Option<ClaimDiscrimination>,
}

impl Row {
    fn new(subject: &str, claim: &str, state: State, detail: &'static str) -> Self {
        Self {
            subject: subject.into(),
            claim: claim.into(),
            state,
            detail,
            semantic_profile: None,
            correspondence: None,
            assumed_clauses: Vec::new(),
            limiting_premises: Vec::new(),
            observation: None,
            negative_controls: None,
        }
    }
}

fn source_obligation(book: &ClaimBook, claim: &Claim) -> Row {
    let rec = &book.recomputation;
    let evidence = rec.matrix_source.get(&claim.atom);
    let dep = dependency_state_for_claim(claim, &rec.dependency_freshness);
    let (state, detail) = if claim.freshness == Freshness::Drifted || dep == "stale" {
        (
            State::Stale,
            "source, dependencies, translator, or certificate integrity no longer match",
        )
    } else if rec.unsupported_semantics.contains(&claim.atom) {
        (State::Unsupported, "source semantic profile is unsupported")
    } else if evidence.is_some_and(|e| e.trusted) {
        (
            State::Assumed,
            "trusted declaration; body correctness is not checked",
        )
    } else if claim.freshness != Freshness::Fresh
        || book.certificate_integrity != CertificateIntegrity::Match
    {
        (State::Unchecked, "no matching current certificate")
    } else if rec.unsatisfiable_specs.contains(&claim.atom) {
        (
            State::Inconsistent,
            "certificate records an unsatisfiable specification",
        )
    } else if evidence.is_some_and(|evidence| {
        matches!(
            evidence.solver_result.as_deref(),
            Some(status::Z3_UNKNOWN | status::Z3_TIMEOUT | status::Z3_RESOURCE_LIMIT)
        )
    }) {
        (State::Unknown, "inconclusive solver result")
    } else if evidence.and_then(|evidence| evidence.solver_result.as_deref())
        == Some(status::Z3_SAT)
    {
        (
            State::Inconsistent,
            "recorded solver model conflicts with an obligation; not a runtime reproduction",
        )
    } else if !matches!(dep, "fresh" | "not_applicable") || !claim.effective_grade_complete {
        (State::Unchecked, "dependency closure is incomplete")
    } else if let Some(evidence) = evidence {
        match (evidence.result.as_deref(), evidence.solver_result.as_deref()) {
            (Some(status::CERTIFICATE_PROVEN), Some(status::Z3_UNSAT))
                if evidence.profile.is_some() && claim.effective_grade >= SealGrade::G4 =>
            {
                (State::DeductivelyEstablished, "current recorded solver discharge for the source contract only; not independent revalidation")
            }
            _ => (State::Unchecked, "no supported, profile-bound discharge projected"),
        }
    } else {
        (
            State::Unchecked,
            "source and certificate were not evaluated",
        )
    };
    let mut row = Row::new(
        &claim.atom,
        "source_to_solver_or_kernel_obligation",
        state,
        detail,
    );
    if state == State::DeductivelyEstablished {
        row.semantic_profile = evidence.and_then(|e| e.profile.clone());
    }
    row
}

fn transformation(cell: &TransformationCellSummary) -> Row {
    let (state, detail) = match (cell.status.as_str(), cell.relation_kind.as_deref()) {
        ("checked", Some("identity")) => (State::IdentityOnly, "fingerprint or byte identity only"),
        ("checked", Some("observation")) => (
            State::Observational,
            "recorded observation within the disclosed scope",
        ),
        ("checked", Some("equivalence" | "refinement" | "conservative_approximation"))
            if cell
                .bounded_profile
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty())
                && cell
                    .input_domain
                    .as_ref()
                    .is_some_and(|s| !s.trim().is_empty())
                && cell.evidence.is_some() =>
        {
            (
                State::Bounded,
                "recorded correspondence within this cell's profile and input domain only",
            )
        }
        ("assumed", _) => (
            State::Assumed,
            "correspondence rests on disclosed assumptions",
        ),
        ("unsupported", _) => (
            State::Unsupported,
            "correspondence is outside the supported profile",
        ),
        ("inconsistent", _) => (
            State::Inconsistent,
            "recorded negative correspondence evidence",
        ),
        ("unchecked", _) if cell.recorded_machine_unknown => {
            (State::Unknown, "recorded Machine TV check was inconclusive")
        }
        _ => (
            State::Unchecked,
            "no supported scoped correspondence evidence",
        ),
    };
    let mut row = Row::new(&cell.row_key, &cell.cell, state, detail);
    row.correspondence = Some(cell.clone());
    row
}

pub fn project(book: &ClaimBook) -> AssuranceMatrix {
    let mut rows = Vec::new();
    let input = Path::new(&book.input);
    let cwd = std::env::current_dir().ok();
    let module = cwd
        .as_ref()
        .and_then(|cwd| input.strip_prefix(cwd).ok())
        .unwrap_or(input);
    for claim in &book.claims {
        rows.push(source_obligation(book, claim));
        let mut boundary = Row::new(
            &claim.atom,
            "trust_boundary",
            State::Unchecked,
            "no trust inventory supplied",
        );
        if !claim.assumed_clauses.is_empty()
            || !claim.limiting_premises.is_empty()
            || book
                .recomputation
                .matrix_source
                .get(&claim.atom)
                .is_some_and(|e| e.trusted)
            || book.trust_inventory.as_ref().is_some_and(|inventory| {
                let is_subject = |atom: &super::trust_inventory::InventoryAtom| {
                    Path::new(&atom.module) == module && atom.atom == claim.atom
                };
                inventory.entries.iter().any(|entry| {
                    is_subject(&entry.owner) || entry.dependent_atoms.iter().any(is_subject)
                })
            })
        {
            boundary.state = State::Assumed;
            boundary.detail = "see assumed clauses, limiting premises, trusted base and inventory in the Claim Book";
        } else if book.trust_inventory.is_some() {
            boundary.detail =
                "no atom-specific assumption reported; the trusted toolchain remains a boundary";
        }
        boundary.assumed_clauses = claim.assumed_clauses.clone();
        boundary.limiting_premises = claim.limiting_premises.clone();
        rows.push(boundary);
        rows.push(match claim.observation.as_ref() {
            Some(observation) => {
                let (state, detail) = if observation.supporting == 0
                    && observation.contradicting == 0
                    && observation.neutral == 0
                {
                    (State::Unchecked, "no runtime samples linked")
                } else {
                    (
                        State::Observational,
                        "tested samples only; no executable correspondence established",
                    )
                };
                let mut row = Row::new(&claim.atom, "runtime_observation", state, detail);
                row.observation = Some(observation.clone());
                row
            }
            None => Row::new(
                &claim.atom,
                "runtime_observation",
                State::Unchecked,
                "no runtime samples linked",
            ),
        });
        if let Some(controls) = &claim.discrimination {
            let (state, detail) = if controls.tested == 0
                || matches!(
                    controls.status.as_str(),
                    "not_checked" | "not_run" | "unchecked"
                ) {
                (State::Unchecked, "no mutations tested")
            } else {
                (
                    State::Heuristic,
                    "tested mutations only; not contract proof",
                )
            };
            let mut row = Row::new(&claim.atom, "negative_controls", state, detail);
            row.negative_controls = Some(controls.clone());
            rows.push(row);
        }
    }
    for orphan in &book.orphaned_entries {
        rows.push(Row::new(
            &orphan.atom,
            "source_to_solver_or_kernel_obligation",
            State::Stale,
            "certificate entry has no current source target",
        ));
    }
    let cells = &book.recomputation.transformation_cells;
    rows.extend(cells.iter().map(transformation));
    for (layer, claim) in [
        ("llvm_ir", "solver_or_source_to_generated_ir"),
        ("object", "generated_ir_to_object"),
        ("executable", "object_to_native_executable"),
    ] {
        if !cells
            .iter()
            .any(|cell| super::transformation_cell_layer(&cell.cell) == Some(layer))
        {
            rows.push(Row::new(
                "module",
                claim,
                State::Unchecked,
                "no linked correspondence at this stage",
            ));
        }
    }
    rows.push(Row::new(
        "module",
        "native_executable_to_runtime_observation",
        State::Unchecked,
        "runtime observations do not establish artifact correspondence",
    ));
    if let Some(external) = &book.external_check {
        let (state, detail) = match external {
            super::ExternalCheckProjection::FreshnessOnly { .. } => (
                State::IdentityOnly,
                "input hashes match; external completion is self-reported and not rechecked",
            ),
            super::ExternalCheckProjection::Stale { .. } => {
                (State::Stale, "external check input hashes changed")
            }
        };
        rows.push(Row::new("module", "external_check", state, detail));
    }
    let mut by_state: BTreeMap<_, _> = State::ALL.iter().map(|&state| (state, 0)).collect();
    for row in &rows {
        *by_state
            .get_mut(&row.state)
            .expect("all matrix states are initialized") += 1;
    }
    AssuranceMatrix {
        schema: SCHEMA,
        by_state,
        rows,
        trusted_base: book.trusted_base.clone(),
    }
}

impl AssuranceMatrix {
    pub fn counts(&self) -> String {
        self.by_state
            .iter()
            .map(|(state, count)| format!("{}={count}", state.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn append_markdown(&self, markdown: &mut String) {
        use std::fmt::Write;
        let _ = writeln!(
            markdown,
            "## Assurance Matrix\n\nSchema: `{}`\n",
            self.schema
        );
        let _ = writeln!(markdown, "{}\n", self.counts());
        markdown.push_str("| Subject | Claim | State | Scope |\n|---|---|---|---|\n");
        for row in &self.rows {
            let mut scope = row.detail.to_owned();
            if let Some(profile) = &row.semantic_profile {
                let _ = write!(
                    scope,
                    " ({}; integer encoding: {}; f64 model: {}; fixed-width overflow check: {}; vacuity check: {}; execution envelope: {})",
                    profile.schema,
                    profile.semantic_model.integer_encoding.as_str(),
                    profile.semantic_model.f64_model.as_str(),
                    profile.additional_checks.fixed_width_overflow_check,
                    profile.assurance_checks.vacuity_check,
                    profile.execution_envelope.status,
                );
            }
            if let Some(cell) = &row.correspondence {
                if let (Some(from), Some(to)) = (&cell.from, &cell.to) {
                    let _ = write!(scope, "; {from} → {to}");
                }
                for (label, value) in [
                    ("profile", cell.bounded_profile.as_deref()),
                    ("input domain", cell.input_domain.as_deref()),
                    ("consumer recheck", cell.consumer_recheck_reason.as_deref()),
                ] {
                    if let Some(value) = value {
                        let _ = write!(scope, "; {label}: {value}");
                    }
                }
                for (label, values) in [
                    ("exclusions", &cell.excluded_behavior),
                    ("assumptions", &cell.assumptions),
                ] {
                    if !values.is_empty() {
                        let _ = write!(scope, "; {label}: {}", values.join(", "));
                    }
                }
            }
            let _ = writeln!(
                markdown,
                "| {} | {} | `{}` | {} |",
                markdown_cell(&row.subject),
                markdown_cell(&row.claim),
                row.state.as_str(),
                markdown_cell(&scope),
            );
        }
        markdown.push('\n');
    }
}
