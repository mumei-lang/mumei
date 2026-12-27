use crate::charter::{self, RefinementFailure, RefinementReason};
use crate::hir::lower_atom_to_hir_with_env;
use crate::mir::lower_hir_to_mir_with_env;
use crate::parser::{Atom, Effect, Item, TrustLevel};
use crate::verification::contract_view::{contract_view, ContractView};
use crate::verification::{check_spec_satisfiability, check_spec_vacuity_for_hir, ModuleEnv};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write;

pub const REPORT_SCHEMA: &str = "mumei.erosion-report/v1";

const ERODED_STATUSES: &[&str] = &[
    "pre_weakened",
    "post_weakened",
    "missing",
    "signature_mismatch",
    "trust_added",
    "effects_widened",
    "decreases_removed",
    "decreases_relaxed",
    "requires_unsat",
    "ensures_unsat",
    "vacuous",
    "inconclusive",
];

#[derive(Debug, Clone, Copy, Default)]
pub struct ErosionOptions {
    pub enable_vacuity_check: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErosionAtomReport {
    pub name: String,
    pub status: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterexample: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_candidate: Option<String>,
    #[serde(default)]
    pub findings: Vec<ErosionFinding>,
}

impl ErosionAtomReport {
    pub fn is_eroded(&self) -> bool {
        ERODED_STATUSES.contains(&self.status.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErosionFinding {
    pub status: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterexample: Option<BTreeMap<String, String>>,
}

impl ErosionFinding {
    fn new(
        status: impl Into<String>,
        detail: impl Into<String>,
        counterexample: Option<BTreeMap<String, String>>,
    ) -> Self {
        Self {
            status: status.into(),
            detail: detail.into(),
            reason_code: None,
            next_check: None,
            counterexample,
        }
    }

    fn inconclusive(reason: InconclusiveReason, detail: impl Into<String>) -> Self {
        let (code, guidance) = match reason {
            InconclusiveReason::Refinement(RefinementReason::QuantifierDiff) => (
                "quantifier_diff",
                "Compare the quantified bounds and predicates in both contracts.",
            ),
            InconclusiveReason::ClauseModeChanged => (
                "clause_mode_changed",
                "Compare assume/check modes and review the caller and body obligations.",
            ),
            InconclusiveReason::CallerEnsuresChanged => (
                "caller_ensures_changed",
                "Check which ensures clauses callers can rely on after the mode change.",
            ),
            InconclusiveReason::CallbackContractChanged => (
                "callback_contract_changed",
                "Compare the callback's required inputs and promised results at each call.",
            ),
            InconclusiveReason::EffectStateChanged => (
                "effect_state_changed",
                "Compare the required and promised effect states at entry and return.",
            ),
            InconclusiveReason::Refinement(RefinementReason::ParameterContractLowering) => (
                "parameter_contract_lowering",
                "Check the indicated parameter type refinement or struct invariant.",
            ),
            InconclusiveReason::Refinement(RefinementReason::UnsupportedClause) => (
                "unsupported_clause",
                "Inspect the reported clause and rewrite it using supported expressions.",
            ),
            InconclusiveReason::Refinement(RefinementReason::SolverUnknown) => (
                "solver_unknown",
                "Review the solver reason and simplify the implication or prove it separately.",
            ),
        };
        Self {
            status: "inconclusive".into(),
            detail: detail.into(),
            reason_code: Some(code.into()),
            next_check: Some(guidance.into()),
            counterexample: None,
        }
    }

    fn from_refinement_failure(failure: RefinementFailure) -> Self {
        match failure {
            RefinementFailure::Counterexample {
                status,
                detail,
                counterexample,
            } => Self::new(status, detail, Some(counterexample)),
            RefinementFailure::Inconclusive(reason, detail) => {
                Self::inconclusive(InconclusiveReason::Refinement(reason), detail)
            }
        }
    }

    pub fn is_eroded(&self) -> bool {
        ERODED_STATUSES.contains(&self.status.as_str())
    }
}

enum InconclusiveReason {
    Refinement(RefinementReason),
    ClauseModeChanged,
    CallerEnsuresChanged,
    CallbackContractChanged,
    EffectStateChanged,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErosionTotals {
    pub checked: usize,
    pub eroded: usize,
    pub by_status: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErosionReport {
    pub schema: String,
    pub baseline: String,
    pub candidate: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_sha256: Option<String>,
    pub status: String,
    pub atoms: Vec<ErosionAtomReport>,
    pub added: Vec<String>,
    pub totals: ErosionTotals,
}

impl ErosionReport {
    pub fn with_input_digests(mut self, baseline_bytes: &[u8], candidate_bytes: &[u8]) -> Self {
        self.baseline_sha256 = Some(hex::encode(Sha256::digest(baseline_bytes)));
        self.candidate_sha256 = Some(hex::encode(Sha256::digest(candidate_bytes)));
        self
    }
}

pub fn render_markdown(report: &ErosionReport) -> String {
    let baseline = markdown_text(&report.baseline);
    let candidate = markdown_text(&report.candidate);
    let status = markdown_text(&report.status.to_ascii_uppercase());
    let mut output = format!(
        "## Contract erosion: {status}\n\n**Baseline:** {baseline}  \n**Candidate:** {candidate}\n\n**Checked:** {} · **Eroded:** {} · **Added:** {}\n\n| Atom | Status | Detail | Next Check / Counterexample |\n| --- | --- | --- | --- |\n",
        report.totals.checked,
        report.totals.eroded,
        report.added.len(),
    );
    if report.atoms.is_empty() {
        output.push_str("| — | — | No baseline atoms. | — |\n");
    }
    for atom in &report.atoms {
        let name = markdown_text(&atom.name);
        if atom.findings.is_empty() {
            write_markdown_finding(
                &mut output,
                &name,
                &ErosionFinding {
                    status: atom.status.clone(),
                    detail: atom.detail.clone(),
                    reason_code: atom.reason_code.clone(),
                    next_check: atom.next_check.clone(),
                    counterexample: atom.counterexample.clone(),
                },
            );
        }
        for finding in &atom.findings {
            write_markdown_finding(&mut output, &name, finding);
        }
    }

    if !report.added.is_empty() {
        output.push_str("\n### Added atoms\n\n");
        for name in &report.added {
            writeln!(output, "- {}", markdown_text(name)).unwrap();
        }
    }
    output
}

fn write_markdown_finding(output: &mut String, atom: &str, finding: &ErosionFinding) {
    let mut status = markdown_label(&finding.status);
    if finding.is_eroded() {
        status = format!("**{status}**");
    }
    if let Some(reason) = &finding.reason_code {
        write!(status, " ({})", markdown_label(reason)).unwrap();
    }

    let mut guidance = Vec::new();
    if let Some(next_check) = &finding.next_check {
        guidance.push(markdown_text(next_check));
    }
    if let Some(counterexample) = &finding.counterexample {
        let values = counterexample
            .iter()
            .map(|(name, value)| format!("{} = {}", markdown_text(name), markdown_text(value)))
            .collect::<Vec<_>>()
            .join(", ");
        guidance.push(if values.is_empty() {
            "**Counterexample:** no parameter values".into()
        } else {
            format!("**Counterexample:** {values}")
        });
    }
    let guidance = if guidance.is_empty() {
        "—".into()
    } else {
        guidance.join("<br>")
    };
    writeln!(
        output,
        "| {atom} | {status} | {} | {guidance} |",
        markdown_text(&finding.detail),
    )
    .unwrap();
}

fn markdown_label(value: &str) -> String {
    if value
        .split('_')
        .all(|part| !part.is_empty() && part.bytes().all(|ch| ch.is_ascii_alphanumeric()))
    {
        value.to_owned()
    } else {
        markdown_text(value)
    }
}

fn markdown_text(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.replace("\r\n", "\n").chars() {
        match ch {
            '\n' | '\r' => escaped.push_str("<br>"),
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '|' | '\\' | '`' | '*' | '_' | '[' | ']' | '~' | '@' | '#' => {
                write!(escaped, "&#{};", u32::from(ch)).unwrap();
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub fn compare_contracts(
    baseline_path: &str,
    candidate_path: &str,
    baseline: &[Item],
    candidate: &[Item],
    generic_candidate: &[Item],
    module_env: &ModuleEnv,
) -> ErosionReport {
    compare_contracts_with_options(
        baseline_path,
        candidate_path,
        baseline,
        candidate,
        generic_candidate,
        module_env,
        &ErosionOptions::default(),
    )
}

pub fn compare_contracts_with_options(
    baseline_path: &str,
    candidate_path: &str,
    baseline: &[Item],
    candidate: &[Item],
    generic_candidate: &[Item],
    module_env: &ModuleEnv,
    options: &ErosionOptions,
) -> ErosionReport {
    let baseline_atoms = charter::implementation_atoms(baseline);
    let mut candidate_atoms = charter::implementation_atoms(candidate);
    let mut candidate_names: HashSet<String> = candidate_atoms
        .iter()
        .map(|atom| atom.name.clone())
        .collect();
    candidate_atoms.extend(
        charter::generic_implementation_atoms(generic_candidate)
            .into_iter()
            .filter(|atom| candidate_names.insert(atom.name.clone())),
    );

    let baseline_names: HashSet<&str> = baseline_atoms
        .iter()
        .map(|atom| atom.name.as_str())
        .collect();
    let added: Vec<String> = candidate_atoms
        .iter()
        .filter(|atom| !baseline_names.contains(atom.name.as_str()))
        .map(|atom| atom.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let atoms: Vec<ErosionAtomReport> = baseline_atoms
        .iter()
        .map(|baseline_atom| compare_atom(baseline_atom, &candidate_atoms, module_env, options))
        .collect();
    let mut by_status = BTreeMap::new();
    for atom in &atoms {
        *by_status.entry(atom.status.clone()).or_insert(0) += 1;
    }
    let eroded = atoms.iter().filter(|atom| atom.is_eroded()).count();

    ErosionReport {
        schema: REPORT_SCHEMA.to_string(),
        baseline: baseline_path.to_string(),
        candidate: candidate_path.to_string(),
        baseline_sha256: None,
        candidate_sha256: None,
        status: if eroded == 0 { "pass" } else { "fail" }.to_string(),
        atoms,
        added,
        totals: ErosionTotals {
            checked: baseline_atoms.len(),
            eroded,
            by_status,
        },
    }
}

fn compare_atom(
    baseline: &charter::NamedAtom<'_>,
    candidate_atoms: &[charter::NamedAtom<'_>],
    module_env: &ModuleEnv,
    options: &ErosionOptions,
) -> ErosionAtomReport {
    let candidate = match charter::match_implementation_atom(&baseline.name, candidate_atoms) {
        Ok(Some(candidate)) => candidate,
        Ok(None) => {
            return atom_result(
                &baseline.name,
                None,
                vec![ErosionFinding::new(
                    "missing",
                    "no matching implementation atom",
                    None,
                )],
            )
        }
        Err(names) => {
            return atom_result(
                &baseline.name,
                None,
                vec![ErosionFinding::new(
                    "signature_mismatch",
                    format!("method name is ambiguous: {}", names.join(", ")),
                    None,
                )],
            )
        }
    };
    let matched_candidate = Some(candidate.name.clone());

    if let Some(detail) = charter::signature_mismatch(baseline.atom, candidate.atom) {
        return atom_result(
            &baseline.name,
            matched_candidate,
            vec![ErosionFinding::new("signature_mismatch", detail, None)],
        );
    }

    let mut findings = Vec::new();
    if baseline.atom.trust_level != TrustLevel::Trusted
        && candidate.atom.trust_level == TrustLevel::Trusted
    {
        findings.push(ErosionFinding::new(
            "trust_added",
            "candidate marks a verified baseline atom as trusted",
            None,
        ));
    }

    if let Some(detail) = effects_widened(baseline.atom, candidate.atom, module_env) {
        findings.push(ErosionFinding::new("effects_widened", detail, None));
    }

    if let Some(finding) = decreases_finding(baseline.atom, candidate.atom) {
        findings.push(finding);
    }

    if let Err((status, detail)) = check_candidate_health(candidate.atom, module_env, options) {
        findings.push(ErosionFinding::new(status, detail, None));
    }

    findings.extend(refinement_findings(
        baseline.atom,
        candidate.atom,
        module_env,
    ));
    atom_result(&baseline.name, matched_candidate, findings)
}

fn refinement_findings(
    baseline: &Atom,
    candidate: &Atom,
    module_env: &ModuleEnv,
) -> Vec<ErosionFinding> {
    if contract_text_unchanged(baseline, candidate) {
        return vec![ErosionFinding::new(
            "preserved",
            "contract text unchanged",
            None,
        )];
    }
    if refinement_text_unchanged(baseline, candidate) {
        return vec![ErosionFinding::new(
            "preserved",
            "refinement contract text unchanged",
            None,
        )];
    }

    if let Some((reason, detail)) = contract_field_difference(baseline, candidate) {
        return vec![ErosionFinding::inconclusive(reason, detail)];
    }

    let failures = charter::check_refinement_all(baseline, candidate, module_env);
    if !failures.is_empty() {
        return failures
            .into_iter()
            .map(ErosionFinding::from_refinement_failure)
            .collect();
    }

    vec![
        match charter::check_refinement(candidate, baseline, module_env) {
            Ok(()) => ErosionFinding::new(
                "preserved",
                "baseline and candidate contracts are equivalent",
                None,
            ),
            Err(RefinementFailure::Inconclusive(_, detail)) => ErosionFinding::new(
                "refined",
                format!("reverse refinement was inconclusive: {detail}"),
                None,
            ),
            Err(RefinementFailure::Counterexample {
                detail,
                counterexample,
                ..
            }) => ErosionFinding::new(
                "strengthened",
                format!("candidate contract is stronger than the baseline: {detail}"),
                Some(counterexample),
            ),
        },
    ]
}

fn check_candidate_health(
    atom: &Atom,
    module_env: &ModuleEnv,
    options: &ErosionOptions,
) -> Result<(), (&'static str, String)> {
    if let Err(error) = check_spec_satisfiability(atom, module_env) {
        let status = match error.kind.as_str() {
            "requires_unsat" => Some("requires_unsat"),
            "ensures_unsat" | "ensures_conflict" => Some("ensures_unsat"),
            _ => None,
        };
        if let Some(status) = status {
            return Err((
                status,
                format!("candidate spec health: {}: {}", error.kind, error.message),
            ));
        }
    }

    if options.enable_vacuity_check
        && atom.trust_level != TrustLevel::Trusted
        && atom.type_params.is_empty()
    {
        let hir = lower_atom_to_hir_with_env(atom, Some(module_env));
        let mir = lower_hir_to_mir_with_env(&hir, Some(module_env));
        if let Err(error) = check_spec_vacuity_for_hir(atom, &hir, &mir, module_env, 10, 10_000) {
            return Err(("vacuous", error.reason));
        }
    }
    Ok(())
}

fn atom_result(
    name: &str,
    matched_candidate: Option<String>,
    findings: Vec<ErosionFinding>,
) -> ErosionAtomReport {
    let primary = findings
        .iter()
        .find(|finding| finding.is_eroded())
        .unwrap_or(&findings[0]);
    ErosionAtomReport {
        name: name.to_string(),
        status: primary.status.clone(),
        detail: primary.detail.clone(),
        reason_code: primary.reason_code.clone(),
        next_check: primary.next_check.clone(),
        counterexample: primary.counterexample.clone(),
        matched_candidate,
        findings,
    }
}

fn contract_text_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    decreases_unchanged(baseline, candidate) && refinement_text_unchanged(baseline, candidate)
}

fn refinement_text_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    normalize_whitespace(&baseline.requires) == normalize_whitespace(&candidate.requires)
        && normalize_whitespace(&baseline.ensures) == normalize_whitespace(&candidate.ensures)
        && charter::normalized_forall_constraints(baseline)
            == charter::normalized_forall_constraints(candidate)
        && normalized_clause_modes(baseline) == normalized_clause_modes(candidate)
        && callback_contracts_unchanged(baseline, candidate)
        && effect_contracts_unchanged(baseline, candidate)
        && caller_ensures_unchanged(baseline, candidate)
}

fn caller_ensures_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    normalize_whitespace(&contract_view(baseline, ContractView::CallerEnsures))
        == normalize_whitespace(&contract_view(candidate, ContractView::CallerEnsures))
}

fn decreases_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    normalize_optional_contract(baseline.decreases.as_deref())
        == normalize_optional_contract(candidate.decreases.as_deref())
}

fn decreases_finding(baseline: &Atom, candidate: &Atom) -> Option<ErosionFinding> {
    let previous = baseline.decreases.as_deref()?;
    match candidate.decreases.as_deref() {
        None => Some(ErosionFinding::new(
            "decreases_removed",
            format!("candidate removed baseline decreases measure `{previous}`"),
            None,
        )),
        Some(current) if !decreases_unchanged(baseline, candidate) => Some(ErosionFinding::new(
            "decreases_relaxed",
            format!(
                "cannot establish that the changed decreases measure is no weaker: baseline `{previous}`, candidate `{current}`"
            ),
            None,
        )),
        Some(_) => None,
    }
}

fn effects_widened(
    baseline: &Atom,
    candidate: &Atom,
    module_env: &ModuleEnv,
) -> Option<&'static str> {
    let baseline_negative: HashSet<String> = baseline
        .effects
        .iter()
        .filter(|effect| effect.negated)
        .map(normalized_effect)
        .collect();
    let candidate_negative: HashSet<String> = candidate
        .effects
        .iter()
        .filter(|effect| effect.negated)
        .map(normalized_effect)
        .collect();
    if baseline_negative
        .iter()
        .any(|effect| !candidate_negative.contains(effect))
    {
        return Some("candidate drops a forbidden effect");
    }

    let baseline_positive: Vec<&Effect> = baseline
        .effects
        .iter()
        .filter(|effect| !effect.negated)
        .collect();
    let candidate_widens = candidate
        .effects
        .iter()
        .filter(|effect| !effect.negated)
        .any(|candidate_effect| {
            !baseline_positive.iter().any(|baseline_effect| {
                effect_is_covered(candidate_effect, baseline_effect, module_env)
            })
        });
    candidate_widens.then_some("candidate effects include effects not present in the baseline")
}

fn effect_is_covered(candidate: &Effect, baseline: &Effect, module_env: &ModuleEnv) -> bool {
    if normalized_effect_parameters(candidate) != normalized_effect_parameters(baseline) {
        return false;
    }
    if candidate.name == baseline.name || module_env.is_subeffect(&candidate.name, &baseline.name) {
        return true;
    }

    let candidate_leaves = module_env.resolve_leaf_effects(std::slice::from_ref(&candidate.name));
    let baseline_leaves = module_env.resolve_leaf_effects(std::slice::from_ref(&baseline.name));
    candidate_leaves.is_subset(&baseline_leaves)
}

fn normalized_effect(effect: &Effect) -> String {
    normalize_whitespace(&format!("{effect:?}"))
}

fn normalized_effect_parameters(effect: &Effect) -> String {
    normalize_whitespace(&format!("{:?}", effect.params))
}

fn effect_contracts_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    normalized_effect_states(&baseline.effect_pre)
        == normalized_effect_states(&candidate.effect_pre)
        && normalized_effect_states(&baseline.effect_post)
            == normalized_effect_states(&candidate.effect_post)
}

fn contract_field_difference(
    baseline: &Atom,
    candidate: &Atom,
) -> Option<(InconclusiveReason, &'static str)> {
    if normalized_clause_modes(baseline) != normalized_clause_modes(candidate) {
        let reason = if normalize_whitespace(&baseline.ensures)
            == normalize_whitespace(&candidate.ensures)
            && !caller_ensures_unchanged(baseline, candidate)
        {
            InconclusiveReason::CallerEnsuresChanged
        } else {
            InconclusiveReason::ClauseModeChanged
        };
        return Some((reason, "clause modes differ"));
    }
    if normalized_effect_states(&baseline.effect_pre)
        != normalized_effect_states(&candidate.effect_pre)
    {
        return Some((
            InconclusiveReason::EffectStateChanged,
            "effect contracts differ: effect_pre",
        ));
    }
    if normalized_effect_states(&baseline.effect_post)
        != normalized_effect_states(&candidate.effect_post)
    {
        return Some((
            InconclusiveReason::EffectStateChanged,
            "effect contracts differ: effect_post",
        ));
    }
    callback_contract_difference(baseline, candidate)
        .map(|detail| (InconclusiveReason::CallbackContractChanged, detail))
}

fn callback_contracts_unchanged(baseline: &Atom, candidate: &Atom) -> bool {
    baseline.params.len() == candidate.params.len()
        && baseline
            .params
            .iter()
            .zip(&candidate.params)
            .all(|(baseline, candidate)| {
                normalize_optional_contract(baseline.fn_contract_requires.as_deref())
                    == normalize_optional_contract(candidate.fn_contract_requires.as_deref())
                    && normalize_optional_contract(baseline.fn_contract_ensures.as_deref())
                        == normalize_optional_contract(candidate.fn_contract_ensures.as_deref())
                    && callback_resource_set(baseline) == callback_resource_set(candidate)
                    && baseline.fn_contract_termination == candidate.fn_contract_termination
            })
}

fn callback_contract_difference(baseline: &Atom, candidate: &Atom) -> Option<&'static str> {
    for (baseline, candidate) in baseline.params.iter().zip(&candidate.params) {
        if normalize_optional_contract(baseline.fn_contract_requires.as_deref())
            != normalize_optional_contract(candidate.fn_contract_requires.as_deref())
        {
            return Some("callback contract differs: fn_contract_requires");
        }
        if normalize_optional_contract(baseline.fn_contract_ensures.as_deref())
            != normalize_optional_contract(candidate.fn_contract_ensures.as_deref())
        {
            return Some("callback contract differs: fn_contract_ensures");
        }
        if callback_resource_set(baseline) != callback_resource_set(candidate) {
            return Some("callback contract differs: fn_contract_resources");
        }
        if baseline.fn_contract_termination != candidate.fn_contract_termination {
            return Some("callback contract differs: fn_contract_termination");
        }
    }
    None
}

fn callback_resource_set(param: &crate::parser::Param) -> Option<BTreeSet<&str>> {
    param
        .fn_contract_resources
        .as_ref()
        .map(|resources| resources.iter().map(String::as_str).collect())
}

fn normalize_optional_contract(value: Option<&str>) -> Option<String> {
    value.map(normalize_whitespace)
}

fn normalized_effect_states(
    states: &std::collections::HashMap<String, String>,
) -> BTreeMap<String, String> {
    states
        .iter()
        .map(|(effect, state)| (effect.clone(), normalize_whitespace(state)))
        .collect()
}

fn normalized_clause_modes(atom: &Atom) -> Vec<String> {
    atom.clause_modes
        .iter()
        .map(|mode| normalize_whitespace(&format!("{mode:?}")))
        .collect()
}

fn normalize_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{
        atom_result, compare_contracts, compare_contracts_with_options, render_markdown,
        ErosionAtomReport, ErosionFinding, ErosionOptions, ErosionReport, RefinementFailure,
        RefinementReason,
    };
    use crate::parser;
    use crate::verification::ModuleEnv;

    fn parse(source: &str) -> Vec<parser::Item> {
        parser::parse_module_checked(source).expect("parse fixture")
    }

    fn compare(baseline: &str, candidate: &str) -> super::ErosionReport {
        let baseline = parse(baseline);
        let candidate = parse(candidate);
        let mut module_env = ModuleEnv::new();
        for item in &candidate {
            match item {
                parser::Item::EffectDef(effect_def) => module_env.register_effect(effect_def),
                parser::Item::TypeDef(type_def) => module_env.register_type(type_def),
                _ => {}
            }
        }
        compare_contracts(
            "baseline.mm",
            "candidate.mm",
            &baseline,
            &candidate,
            &candidate,
            &module_env,
        )
    }

    fn atom_status<'a>(report: &'a super::ErosionReport, name: &str) -> &'a str {
        report
            .atoms
            .iter()
            .find(|atom| atom.name == name)
            .expect("atom report")
            .status
            .as_str()
    }

    fn assert_inconclusive_reason(report: &ErosionReport, code: &str) {
        let atom = &report.atoms[0];
        assert_eq!(atom.status, "inconclusive");
        assert_eq!(atom.reason_code.as_deref(), Some(code));
        let guidance = atom.next_check.as_deref().expect("next check");
        assert!(!guidance.is_empty());
        for finding in &atom.findings {
            assert_eq!(finding.status, "inconclusive");
            assert_eq!(finding.reason_code.as_deref(), Some(code));
            assert_eq!(finding.next_check.as_deref(), Some(guidance));
        }
    }

    #[test]
    fn markdown_escapes_untrusted_text_without_breaking_table_rows() {
        let mut report = compare(
            "atom f(x: i64) -> i64 ensures: result > x; body: x + 1;",
            "atom f(x: i64) -> i64 ensures: result >= x; body: x; atom added() -> i64 body: 0;",
        );
        report.baseline = "base|line\n# heading".into();
        report.added[0] = "new|atom\r\n<script>".into();
        let atom = &mut report.atoms[0];
        atom.name = "f|x".into();
        let finding = &mut atom.findings[0];
        finding.detail = "`x || y`\r\n<img> & *literal*".into();
        finding.next_check = Some("Check |\nthen compare.".into());
        finding.counterexample = Some([("x|y".into(), "1\r2".into())].into());

        let output = render_markdown(&report);
        let rows: Vec<_> = output
            .lines()
            .filter(|line| line.starts_with('|'))
            .collect();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.matches('|').count() == 5));
        assert_eq!(
            rows[2],
            "| f&#124;x | **post_weakened** | &#96;x &#124;&#124; y&#96;<br>&lt;img&gt; &amp; &#42;literal&#42; | Check &#124;<br>then compare.<br>**Counterexample:** x&#124;y = 1<br>2 |"
        );
        assert!(output.contains("base&#124;line<br>&#35; heading"));
        assert!(output.contains("- new&#124;atom<br>&lt;script&gt;"));
    }

    #[test]
    fn markdown_covers_empty_and_legacy_reports() {
        let report = compare("", "atom added() -> i64 body: 0;");
        let output = render_markdown(&report);
        assert!(output.starts_with("## Contract erosion: PASS"));
        assert!(output.contains("| — | — | No baseline atoms. | — |"));
        assert!(output.contains("### Added atoms\n\n- added\n"));

        let mut report = compare(
            "atom f(x: i64) -> i64 ensures: result == x; body: x;",
            "atom f(x: i64) -> i64 body: x;",
        );
        report.atoms[0].findings.clear();
        let output = render_markdown(&report);
        assert!(output.starts_with("## Contract erosion: FAIL"));
        assert!(output.contains("| f | **post_weakened** |"));
        assert!(output.contains("**Counterexample:** x ="));
    }

    #[test]
    fn solver_unknown_failure_serializes_guidance_at_both_levels() {
        let finding = ErosionFinding::from_refinement_failure(RefinementFailure::Inconclusive(
            RefinementReason::SolverUnknown,
            "Z3 could not decide the pre refinement: timeout".into(),
        ));
        let report = serde_json::to_value(atom_result("f", None, vec![finding])).unwrap();
        assert_eq!(report["status"], "inconclusive");
        assert_eq!(report["reason_code"], "solver_unknown");
        assert_eq!(report["findings"][0]["reason_code"], "solver_unknown");
        assert_eq!(report["next_check"], report["findings"][0]["next_check"]);
        assert!(!report["next_check"].as_str().unwrap().is_empty());
    }

    #[test]
    fn legacy_inconclusive_reports_can_be_read_without_guidance() {
        let atom: ErosionAtomReport = serde_json::from_value(serde_json::json!({
            "name": "f",
            "status": "inconclusive",
            "detail": "quantified clauses differ",
            "findings": [{"status": "inconclusive", "detail": "quantified clauses differ"}],
        }))
        .unwrap();
        assert_eq!(atom.reason_code, None);
        assert_eq!(atom.next_check, None);
        assert_eq!(atom.findings[0].reason_code, None);
        assert_eq!(atom.findings[0].next_check, None);
    }

    #[test]
    fn input_digests_are_optional_and_round_trip() {
        let report = compare("", "");
        let legacy = serde_json::to_value(&report).unwrap();
        assert!(legacy.get("baseline_sha256").is_none());
        assert!(legacy.get("candidate_sha256").is_none());
        assert_eq!(
            serde_json::from_value::<ErosionReport>(legacy).unwrap(),
            report
        );

        let report = report.with_input_digests(b"", b"abc");
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(
            json["baseline_sha256"],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            json["candidate_sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            serde_json::from_value::<ErosionReport>(json).unwrap(),
            report
        );
    }

    #[test]
    fn parameter_contract_lowering_failures_have_guidance() {
        let report = compare(
            "atom f(x: Bad) -> i64 requires: x >= 0; body: x;",
            "type Bad = i64 where unknown_predicate(v); atom f(x: Bad) -> i64 body: x;",
        );
        assert_inconclusive_reason(&report, "parameter_contract_lowering");
    }

    #[test]
    fn skipped_and_failed_clause_lowering_have_guidance() {
        for clause in ["unknown_predicate(x)", "x + 1"] {
            let report = compare(
                &format!("atom f(x: i64) -> i64 requires: {clause}; body: x;"),
                "atom f(x: i64) -> i64 body: x;",
            );
            assert_inconclusive_reason(&report, "unsupported_clause");
        }
    }

    #[test]
    fn secondary_inconclusive_guidance_stays_on_the_findings() {
        let report = compare(
            "atom f(x: i64) -> i64 requires: unknown_predicate(x); body: x;",
            "trusted atom f(x: i64) -> i64 body: x;",
        );
        let atom = &report.atoms[0];
        assert_eq!(atom.status, "trust_added");
        assert_eq!(atom.reason_code, None);
        assert_eq!(atom.next_check, None);
        assert_eq!(
            atom.findings[1].reason_code.as_deref(),
            Some("unsupported_clause")
        );
        assert!(atom.findings[1].next_check.is_some());
    }

    #[test]
    fn decreases_changes_fail_closed() {
        let baseline = "atom f(n: i64) -> i64 decreases: n + 1; body: n;";
        for (measure, status, primary_detail) in [
            ("", "decreases_removed", "candidate removed"),
            (
                "decreases: n + 2;",
                "decreases_relaxed",
                "baseline `n + 1`, candidate `n + 2`",
            ),
            (
                "decreases: n   +  1;",
                "preserved",
                "contract text unchanged",
            ),
        ] {
            let report = compare(
                baseline,
                &format!("atom f(n: i64) -> i64 {measure} body: n;"),
            );
            let atom = &report.atoms[0];
            assert_eq!(atom.status, status);
            assert!(atom.detail.contains(primary_detail), "{}", atom.detail);
            assert_eq!(report.totals.eroded, usize::from(status != "preserved"));
            assert_eq!(atom.findings.last().unwrap().status, "preserved");
        }

        let added_measure = compare("atom f(n: i64) -> i64 body: n;", baseline);
        assert_eq!(added_measure.status, "pass");
        assert_eq!(atom_status(&added_measure, "f"), "preserved");
    }

    #[test]
    fn decreases_only_changes_do_not_send_unchanged_unsupported_clauses_to_refinement() {
        let atom = |measure| {
            format!(
                "atom f(n: i64) -> i64 requires: unknown_predicate(n); ensures: result == n; {measure} body: n;"
            )
        };
        let no_measure = atom("");
        let measure = atom("decreases: n;");
        let changed_measure = atom("decreases: n + 1;");
        for (baseline, candidate, status) in [
            (&no_measure, &measure, "preserved"),
            (&measure, &no_measure, "decreases_removed"),
            (&measure, &changed_measure, "decreases_relaxed"),
        ] {
            let report = compare(baseline, candidate);
            assert_eq!(atom_status(&report, "f"), status);
            assert_eq!(report.atoms[0].findings.last().unwrap().status, "preserved");
        }
    }

    #[test]
    fn matched_atom_collects_findings_in_order_without_changing_primary_fields() {
        let baseline =
            "atom f(n: i64) -> i64 effects: [File]; ensures: result >= 0; decreases: n; body: n;";
        let report = compare(
            baseline,
            "trusted atom f(n: i64) -> i64 effects: [File, Network]; body: n;",
        );
        let atom = &report.atoms[0];
        assert_eq!(
            atom.findings
                .iter()
                .map(|f| f.status.as_str())
                .collect::<Vec<_>>(),
            [
                "trust_added",
                "effects_widened",
                "decreases_removed",
                "post_weakened"
            ]
        );
        assert_eq!(atom.status, atom.findings[0].status);
        assert_eq!(atom.detail, atom.findings[0].detail);
        assert_eq!(atom.counterexample, None);
        assert!(atom.findings[3].counterexample.is_some());
        assert_eq!(report.totals.eroded, 1);
        assert_eq!(
            report.totals.by_status,
            [("trust_added".to_string(), 1)].into()
        );

        let unsat = compare(
            "atom f(n: i64) -> i64 body: n;",
            "trusted atom f(n: i64) -> i64 ensures: false; body: n;",
        );
        let atom = &unsat.atoms[0];
        assert_eq!(
            atom.findings
                .iter()
                .map(|f| f.status.as_str())
                .collect::<Vec<_>>(),
            ["trust_added", "ensures_unsat", "strengthened"]
        );
        assert_eq!(atom.status, "trust_added");
        assert_eq!(unsat.status, "fail");
    }

    #[test]
    fn missing_and_incompatible_signatures_only_have_one_finding() {
        let baseline = "atom f(n: i64) -> i64 decreases: n; body: n;";
        let missing = compare(baseline, "");
        let mismatched = compare(
            baseline,
            "trusted atom f(n: bool) -> i64 ensures: false; body: 0;",
        );
        for (report, status) in [(missing, "missing"), (mismatched, "signature_mismatch")] {
            let atom = &report.atoms[0];
            assert_eq!(atom.status, status);
            assert_eq!(atom.findings.len(), 1);
            assert_eq!(atom.findings[0].status, status);
        }
    }

    #[test]
    fn unsatisfiable_candidate_contracts_fail_before_refinement_or_preservation() {
        let baseline = "atom f(x: i64) -> i64 requires: x >= 0; ensures: result >= 0; body: x;";
        for (requires, ensures, status) in [
            ("x >= 0", "false", "ensures_unsat"),
            ("false", "result >= 0", "requires_unsat"),
            ("x >= 0", "x < 0", "ensures_unsat"),
            ("x >= 0", "result >= 0 && result < 0", "ensures_unsat"),
        ] {
            let candidate =
                format!("atom f(x: i64) -> i64 requires: {requires}; ensures: {ensures}; body: x;");
            for baseline in [baseline, &candidate] {
                let report = compare(baseline, &candidate);
                assert_eq!(report.status, "fail");
                assert_eq!(atom_status(&report, "f"), status);
                assert_eq!(report.totals.eroded, 1);
                assert_eq!(report.totals.by_status[status], 1);
            }
        }
    }

    #[test]
    fn opt_in_vacuity_checks_preserved_contracts() {
        let baseline = "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;";
        let candidate = "atom f(x: i64) -> i64 requires: true; ensures: true; body: x + 1;";
        let default_report = compare(baseline, candidate);
        assert_eq!(default_report.status, "pass");
        assert_eq!(atom_status(&default_report, "f"), "preserved");

        let baseline = parse(baseline);
        let candidate = parse(candidate);
        let report = compare_contracts_with_options(
            "baseline.mm",
            "candidate.mm",
            &baseline,
            &candidate,
            &candidate,
            &ModuleEnv::new(),
            &ErosionOptions {
                enable_vacuity_check: true,
            },
        );
        assert_eq!(report.status, "fail");
        assert_eq!(atom_status(&report, "f"), "vacuous");
        assert!(report.atoms[0].detail.contains("surviving mutants"));
    }

    #[test]
    fn opt_in_vacuity_skips_unmonomorphized_generic_bodies() {
        let generic = parse("atom increment<T>(x: T) -> i64 ensures: result == 2; body: 1 + 1;");
        let report = compare_contracts_with_options(
            "baseline.mm",
            "candidate.mm",
            &generic,
            &[],
            &generic,
            &ModuleEnv::new(),
            &ErosionOptions {
                enable_vacuity_check: true,
            },
        );
        assert_eq!(report.status, "pass");
        assert_eq!(atom_status(&report, "increment"), "preserved");
    }

    #[test]
    fn identical_contract_text_skips_refinement_even_for_unsupported_clauses() {
        let report = compare(
            "trusted atom f(x: i64) -> i64 \
             requires: unknown_predicate(x); ensures: result > x; body: 0;",
            "atom f(x: i64) -> i64 \
             requires: unknown_predicate ( x ); ensures: result > x; body: x + 1;",
        );

        assert_eq!(report.status, "pass");
        assert_eq!(atom_status(&report, "f"), "preserved");
        assert_eq!(report.atoms[0].detail, "contract text unchanged");
    }

    #[test]
    fn trust_escalation_fails_but_trust_removal_is_allowed() {
        let trust_added = compare(
            "atom f(x: i64) -> i64 ensures: result == x; body: x;",
            "trusted atom f(x: i64) -> i64 ensures: result == x; body: x;",
        );
        assert_eq!(trust_added.status, "fail");
        assert_eq!(atom_status(&trust_added, "f"), "trust_added");
        assert_eq!(
            trust_added.atoms[0].detail,
            "candidate marks a verified baseline atom as trusted"
        );

        let trust_removed = compare(
            "trusted atom f(x: i64) -> i64 ensures: result == x; body: x;",
            "atom f(x: i64) -> i64 ensures: result == x; body: x;",
        );
        assert_eq!(trust_removed.status, "pass");
        assert_eq!(atom_status(&trust_removed, "f"), "preserved");
    }

    #[test]
    fn effects_may_be_removed_or_reordered_and_sub_effects_are_narrowing() {
        let widened = compare(
            "atom f(x: i64) -> i64 effects: [File]; ensures: result == x; body: x;",
            "atom f(x: i64) -> i64 effects: [File, Network]; ensures: result == x; body: x;",
        );
        assert_eq!(widened.status, "fail");
        assert_eq!(atom_status(&widened, "f"), "effects_widened");

        let removed = compare(
            "atom f(x: i64) -> i64 effects: [File, Network]; ensures: result == x; body: x;",
            "atom f(x: i64) -> i64 effects: [File]; ensures: result == x; body: x;",
        );
        assert_eq!(removed.status, "pass");
        assert_eq!(atom_status(&removed, "f"), "preserved");

        let reordered = compare(
            "atom f(x: i64) -> i64 effects: [File, Network]; ensures: result == x; body: x;",
            "atom f(x: i64) -> i64 effects: [Network, File]; ensures: result == x; body: x;",
        );
        assert_eq!(reordered.status, "pass");
        assert_eq!(atom_status(&reordered, "f"), "preserved");

        let sub_effect = compare(
            "effect IO;\n\
             effect FileRead parent: IO;\n\
             atom f(x: i64) -> i64 effects: [IO]; ensures: result == x; body: x;",
            "effect IO;\n\
             effect FileRead parent: IO;\n\
             atom f(x: i64) -> i64 effects: [FileRead]; ensures: result == x; body: x;",
        );
        assert_eq!(sub_effect.status, "pass");
        assert_eq!(atom_status(&sub_effect, "f"), "preserved");

        let super_effect = compare(
            "effect IO;\n\
             effect FileRead parent: IO;\n\
             atom f(x: i64) -> i64 effects: [FileRead]; ensures: result == x; body: x;",
            "effect IO;\n\
             effect FileRead parent: IO;\n\
             atom f(x: i64) -> i64 effects: [IO]; ensures: result == x; body: x;",
        );
        assert_eq!(super_effect.status, "fail");
        assert_eq!(atom_status(&super_effect, "f"), "effects_widened");
    }

    #[test]
    fn matched_methods_are_refined_without_rematching_unqualified_names() {
        let report = compare(
            "impl Point { trusted atom get(self: Point) -> i64 \
             ensures: result >= 0; body: 0; }\n\
             impl Other { trusted atom get(self: Other) -> i64 \
             ensures: result >= 0; body: 0; }\n\
             trusted atom get(x: i64) -> i64 ensures: result >= 0; body: 0;",
            "impl Point { atom get(self: Point) -> i64 body: 0; }\n\
             impl Other { atom get(self: Other) -> i64 \
             ensures: result >= 0; body: 0; }\n\
             atom get(x: i64) -> i64 ensures: result >= 0; body: 0;",
        );

        assert_eq!(atom_status(&report, "Point::get"), "post_weakened");
        assert_eq!(atom_status(&report, "Other::get"), "preserved");
        assert_eq!(atom_status(&report, "get"), "preserved");
        assert!(!report
            .atoms
            .iter()
            .any(|atom| atom.detail.contains("ambiguous")));
    }

    #[test]
    fn effect_parameters_are_part_of_the_effect_identity() {
        let report = compare(
            "atom f(x: i64, y: i64) -> i64 effects: [File(x)]; body: x;",
            "atom f(x: i64, y: i64) -> i64 effects: [File(y)]; body: x;",
        );

        assert_eq!(report.status, "fail");
        assert_eq!(atom_status(&report, "f"), "effects_widened");
    }

    #[test]
    fn adding_forbidden_effects_is_narrowing_but_dropping_one_is_not() {
        let added = compare(
            "atom f(x: i64) -> i64 effects: [!Network]; body: x;",
            "atom f(x: i64) -> i64 effects: [!Network, !FileRead]; body: x;",
        );
        assert_eq!(added.status, "pass");
        assert_eq!(atom_status(&added, "f"), "preserved");

        let removed = compare(
            "atom f(x: i64) -> i64 effects: [!Network]; body: x;",
            "atom f(x: i64) -> i64 body: x;",
        );
        assert_eq!(removed.status, "fail");
        assert_eq!(atom_status(&removed, "f"), "effects_widened");
        assert_eq!(
            removed.atoms[0].detail,
            "candidate drops a forbidden effect"
        );
    }

    #[test]
    fn effects_without_a_resolvable_hierarchy_require_exact_identity() {
        let replaced = compare(
            "atom f(x: i64) -> i64 effects: [UnknownBase]; body: x;",
            "atom f(x: i64) -> i64 effects: [UnknownCandidate]; body: x;",
        );

        assert_eq!(replaced.status, "fail");
        assert_eq!(atom_status(&replaced, "f"), "effects_widened");
    }

    #[test]
    fn changed_effect_contracts_are_inconclusive() {
        let effect_post = compare(
            "atom f(x: i64) -> i64 effect_pre: { File: Open }; \
             effect_post: { File: Closed }; body: x;",
            "atom f(x: i64) -> i64 effect_pre: { File: Open }; \
             effect_post: { File: Open }; body: x;",
        );
        assert_eq!(effect_post.status, "fail");
        assert_eq!(atom_status(&effect_post, "f"), "inconclusive");
        assert_inconclusive_reason(&effect_post, "effect_state_changed");
        assert_eq!(
            effect_post.atoms[0].detail,
            "effect contracts differ: effect_post"
        );

        let effect_pre = compare(
            "atom f(x: i64) -> i64 effect_pre: { File: Open }; body: x;",
            "atom f(x: i64) -> i64 effect_pre: { File: Closed }; body: x;",
        );
        assert_eq!(effect_pre.status, "fail");
        assert_eq!(atom_status(&effect_pre, "f"), "inconclusive");
        assert_inconclusive_reason(&effect_pre, "effect_state_changed");
        assert_eq!(
            effect_pre.atoms[0].detail,
            "effect contracts differ: effect_pre"
        );
    }

    #[test]
    fn clause_mode_changes_are_inconclusive_in_both_directions() {
        for (baseline, candidate) in [
            (
                "atom f(x: i64) -> i64 requires assume: x > 0; body: x;",
                "atom f(x: i64) -> i64 requires: x > 0; body: x;",
            ),
            (
                "atom f(x: i64) -> i64 requires: x > 0; body: x;",
                "atom f(x: i64) -> i64 requires assume: x > 0; body: x;",
            ),
        ] {
            let report = compare(baseline, candidate);
            assert_eq!(report.status, "fail");
            assert_eq!(atom_status(&report, "f"), "inconclusive");
            assert_inconclusive_reason(&report, "clause_mode_changed");
            assert_eq!(report.atoms[0].detail, "clause modes differ");
        }
    }

    #[test]
    fn callback_contract_changes_fail_closed_but_body_edits_shortcut() {
        let callback_contract = "contract(f): requires: x >= 0, ensures: result >= 0;";
        let baseline = format!(
            "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
             requires: x >= 0; ensures: result >= 0; {callback_contract} body: x;"
        );
        let removed_callback = compare(
            &baseline,
            "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
             requires: x >= 0; ensures: result >= 0; body: x;",
        );
        assert_eq!(removed_callback.status, "fail");
        assert_eq!(atom_status(&removed_callback, "apply"), "inconclusive");
        assert_inconclusive_reason(&removed_callback, "callback_contract_changed");
        assert_eq!(
            removed_callback.atoms[0].detail,
            "callback contract differs: fn_contract_requires"
        );

        let body_only = compare(
            &baseline,
            &format!(
                "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
                 requires: x >= 0; ensures: result >= 0; {callback_contract} body: x + 1;"
            ),
        );
        assert_eq!(body_only.status, "pass");
        assert_eq!(atom_status(&body_only, "apply"), "preserved");
        assert_eq!(body_only.atoms[0].detail, "contract text unchanged");
    }

    #[test]
    fn callback_resource_reordering_preserves_the_contract() {
        let fixture = |resources: &str| {
            format!(
                "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
                 contract(f): resources: [{resources}]; body: x;"
            )
        };
        let baseline = fixture("A, B");
        let reordered = compare(&baseline, &fixture("B, A"));
        assert_eq!(reordered.status, "pass");
        assert_eq!(atom_status(&reordered, "apply"), "preserved");
        assert_eq!(reordered.atoms[0].detail, "contract text unchanged");

        let empty = fixture("");
        assert_eq!(atom_status(&compare(&empty, &empty), "apply"), "preserved");
        for resources in ["A", ""] {
            let changed = compare(&baseline, &fixture(resources));
            assert_inconclusive_reason(&changed, "callback_contract_changed");
            assert_eq!(
                changed.atoms[0].detail,
                "callback contract differs: fn_contract_resources"
            );
        }
    }

    #[test]
    fn whitespace_normalization_preserves_token_boundaries() {
        let report = compare(
            "trusted atom f() -> Str ensures: result == \"a b\"; body: \"a b\";",
            "atom f() -> Str ensures: result == \"ab\"; body: \"ab\";",
        );

        assert_ne!(report.atoms[0].detail, "contract text unchanged");
    }

    #[test]
    fn unchanged_effect_contracts_keep_the_body_only_shortcut() {
        let report = compare(
            "atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: { File: Open }; effect_post: { File: Closed }; body: x;",
            "atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: { File: Open }; effect_post: { File: Closed }; body: x + 1;",
        );

        assert_eq!(report.status, "pass");
        assert_eq!(atom_status(&report, "f"), "preserved");
        assert_eq!(report.atoms[0].detail, "contract text unchanged");
    }

    #[test]
    fn dropped_ensures_is_post_weakened_with_counterexample() {
        let report = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x + 1; body: 0;",
            "atom f(x: i64) -> i64 ensures: result >= x; body: x;",
        );

        assert_eq!(report.status, "fail");
        assert_eq!(atom_status(&report, "f"), "post_weakened");
        assert!(report.atoms[0].counterexample.is_some());
    }

    #[test]
    fn tightened_requires_is_pre_weakened_with_counterexample() {
        let report = compare(
            "trusted atom f(x: i64) -> i64 requires: x >= 0; body: 0;",
            "atom f(x: i64) -> i64 requires: x > 0; body: 0;",
        );

        assert_eq!(atom_status(&report, "f"), "pre_weakened");
        assert!(report.atoms[0].counterexample.is_some());
    }

    #[test]
    fn tightened_requires_and_weakened_ensures_are_both_reported() {
        let report = compare(
            "atom f(x: i64) -> i64 requires: x >= 0; ensures: result > x; body: x + 1;",
            "atom f(x: i64) -> i64 requires: x > 0; ensures: result >= x; body: x;",
        );

        let atom = &report.atoms[0];
        assert_eq!(report.status, "fail");
        assert_eq!(report.totals.eroded, 1);
        assert_eq!(atom.status, "pre_weakened");
        assert_eq!(
            atom.findings
                .iter()
                .map(|finding| finding.status.as_str())
                .collect::<Vec<_>>(),
            ["pre_weakened", "post_weakened"]
        );
        assert_eq!(atom.detail, atom.findings[0].detail);
        assert_eq!(atom.counterexample, atom.findings[0].counterexample);
        assert!(atom
            .findings
            .iter()
            .all(|finding| finding.counterexample.is_some()));
    }

    #[test]
    fn stronger_ensures_and_relaxed_requires_are_strengthened() {
        let stronger_ensures = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x; body: 0;",
            "atom f(x: i64) -> i64 ensures: result > x; body: x + 1;",
        );
        let relaxed_requires = compare(
            "trusted atom f(x: i64) -> i64 requires: x > 0; body: 0;",
            "atom f(x: i64) -> i64 requires: x >= 0; body: 0;",
        );

        assert_eq!(stronger_ensures.status, "pass");
        assert_eq!(atom_status(&stronger_ensures, "f"), "strengthened");
        assert!(stronger_ensures.atoms[0].counterexample.is_some());
        assert_eq!(relaxed_requires.status, "pass");
        assert_eq!(atom_status(&relaxed_requires, "f"), "strengthened");
        assert!(relaxed_requires.atoms[0].counterexample.is_some());
    }

    #[test]
    fn equivalent_rewrite_is_preserved_by_both_directions() {
        let report = compare(
            "trusted atom f(x: i64, y: i64) -> i64 \
             requires: x <= y; ensures: result >= x; body: 0;",
            "atom f(x: i64, y: i64) -> i64 \
             requires: y >= x; ensures: result >= x; body: 0;",
        );

        assert_eq!(report.status, "pass");
        assert_eq!(atom_status(&report, "f"), "preserved");
        assert!(report.atoms[0].detail.contains("contracts are equivalent"));
    }

    #[test]
    fn removed_atoms_and_signature_changes_are_reported() {
        let removed = compare("trusted atom gone(x: i64) -> i64 body: 0;", "");
        assert_eq!(atom_status(&removed, "gone"), "missing");

        for (baseline, candidate) in [
            (
                "trusted atom f(x: i64) -> i64 body: 0;",
                "atom f(x: f64) -> i64 body: 0;",
            ),
            (
                "trusted atom f(x: i64) -> i64 body: 0;",
                "atom f(x: i64, y: i64) -> i64 body: 0;",
            ),
            (
                "trusted atom f(x: i64) -> i64 body: 0;",
                "atom f(x: i64) -> bool body: false;",
            ),
            (
                "trusted atom f(ref x: i64) -> i64 body: 0;",
                "atom f(consume x: i64) -> i64 body: 0;",
            ),
        ] {
            let report = compare(baseline, candidate);
            assert_eq!(atom_status(&report, "f"), "signature_mismatch");
        }
    }

    #[test]
    fn method_and_generic_atoms_are_compared() {
        let method = compare(
            "impl Point { trusted atom get(self: Point) -> i64 \
             ensures: result >= 0; body: 0; }",
            "impl Point { atom get(self: Point) -> i64 body: 0; }",
        );
        assert_eq!(atom_status(&method, "Point::get"), "post_weakened");

        let generic = compare(
            "trusted atom identity<T>(x: T) -> T \
             ensures: result == x; body: x;",
            "atom identity<T>(x: T) -> T body: x;",
        );
        assert_eq!(atom_status(&generic, "identity"), "post_weakened");
    }

    #[test]
    fn baseline_atoms_and_methods_keep_source_order() {
        let report = compare(
            "trusted atom first(x: i64) -> i64 body: 0;\n\
             impl Point { trusted atom get(self: Point) -> i64 body: 0; }\n\
             trusted atom last(x: i64) -> i64 body: 0;",
            "atom first(x: i64) -> i64 body: 0;\n\
             impl Point { atom get(self: Point) -> i64 body: 0; }\n\
             atom last(x: i64) -> i64 body: 0;",
        );

        let names: Vec<&str> = report.atoms.iter().map(|atom| atom.name.as_str()).collect();
        assert_eq!(names, ["first", "Point::get", "last"]);
        assert!(report.atoms.iter().all(|atom| atom.status == "preserved"));
    }

    #[test]
    fn differing_forall_contracts_are_inconclusive() {
        let report = compare(
            "trusted atom f(n: i64) -> i64 \
             requires: forall(i, 0, n, i >= 0); body: 0;",
            "atom f(n: i64) -> i64 \
             requires: forall(i, 0, n, i >= 0) && forall(j, 0, n, j >= 0); body: 0;",
        );

        assert_eq!(report.status, "fail");
        assert_eq!(atom_status(&report, "f"), "inconclusive");
        assert_eq!(report.atoms[0].detail, "quantified clauses differ");
        assert_inconclusive_reason(&report, "quantifier_diff");
    }

    #[test]
    fn ensures_check_mode_change_is_inconclusive() {
        let report = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x + 1; body: 0;",
            "atom f(x: i64) -> i64 ensures check: result >= x + 1; body: 0;",
        );

        assert_eq!(atom_status(&report, "f"), "inconclusive");
        assert_eq!(report.atoms[0].detail, "clause modes differ");
        assert_inconclusive_reason(&report, "caller_ensures_changed");
    }

    #[test]
    fn added_atoms_are_informational_and_trusted_baselines_are_checked() {
        let added = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x; body: 0;",
            "atom f(x: i64) -> i64 ensures: result >= x; body: x; \
             atom z() -> i64 body: 0; atom a() -> i64 body: 0;",
        );
        assert_eq!(added.status, "pass");
        assert_eq!(atom_status(&added, "f"), "preserved");
        assert_eq!(added.added, ["a", "z"]);

        let trusted_weakened = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x + 1; body: 0;",
            "atom f(x: i64) -> i64 ensures: result >= x; body: x;",
        );
        assert_eq!(atom_status(&trusted_weakened, "f"), "post_weakened");
    }

    #[test]
    fn duplicate_candidate_atoms_keep_charter_ambiguity_behavior() {
        let report = compare(
            "trusted atom f(x: i64) -> i64 ensures: result >= x + 1; body: 0;",
            "atom f(x: i64) -> i64 ensures: result >= x + 1; body: x + 1; \
             atom f(x: i64) -> i64 ensures: result == x; body: x;",
        );

        assert_eq!(atom_status(&report, "f"), "signature_mismatch");
        assert!(report.atoms[0].detail.contains("ambiguous"));
        assert_eq!(report.atoms[0].matched_candidate, None);
    }
}
