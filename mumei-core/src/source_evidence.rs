//! Fresh, bounded C03 source queries; not transferable proof acceptance.

use crate::semantic_contract::{
    self, SemanticContract, PURE_I64_PROFILE, SEMANTIC_CONTRACT_VERSION,
};
use crate::verification_evidence::{
    Adapter, Correspondence, Evidence, Identity, Provenance, Scope, Semantics, Subject, Tool,
    SCHEMA_VERSION,
};
use sha2::{Digest, Sha256};
use z3::{Config, Context, SatResult, Solver};

pub const PRODUCER_PROFILE: &str = "mumei.pure-i64-source-evidence/v1";
pub const MAX_TIMEOUT_MS: u32 = 10_000;
pub const MAX_RESOURCE_LIMIT: u32 = 1_000_000;
pub const SOURCE_LABEL: &str = "source.mm";

#[derive(Debug, Clone)]
pub struct Options {
    pub timeout_ms: u32,
    pub resource_limit: u32,
    /// Declared production timestamp stamped on the emitted record
    /// (`None` keeps the record byte-identical — emission is opt-in).
    pub produced_at: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout_ms: MAX_TIMEOUT_MS,
            resource_limit: MAX_RESOURCE_LIMIT,
            produced_at: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    EstablishedWithinProfile(Box<Evidence>),
    Refuted,
    Inconclusive,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecheckOutcome {
    Consistent,
    Refuted,
    Inconclusive,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AcceptOutcome {
    Accepted,
    Rejected,
    Inconclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SourceEvidenceError {
    #[error("invalid bounded source-query budget")]
    InvalidBudget,
    #[error("source outside the bounded pure-i64 profile with explicit contracts and literal true precondition")]
    UnsupportedSource,
    #[error("cannot construct source evidence representation")]
    InvalidRepresentation,
    #[error("invalid saved source evidence representation")]
    InvalidSavedEvidence,
    #[error("saved source evidence differs from the fresh same-profile result")]
    InconsistentSavedEvidence,
}

/// Recompute from caller-supplied source and budgets, never from saved metadata.
/// Consistency is not producer authentication, historical replay or proof acceptance.
pub fn recheck(
    source: &str,
    saved: &[u8],
    options: Options,
) -> Result<RecheckOutcome, SourceEvidenceError> {
    let mut saved = crate::verification_evidence::decode(saved)
        .map_err(|_| SourceEvidenceError::InvalidSavedEvidence)?;
    let saved_classification = saved.edge_classification.take();
    saved.external_witnesses = None;
    match verify(source, options)? {
        Outcome::EstablishedWithinProfile(mut fresh) => {
            let fresh_classification = fresh.edge_classification.take();
            fresh.external_witnesses = None;
            let classification_matches = saved_classification.is_none_or(|saved| {
                fresh_classification.is_some_and(|fresh| {
                    saved.taxonomy == fresh.taxonomy
                        && [
                            (saved.subject_identity, fresh.subject_identity),
                            (saved.specification_identity, fresh.specification_identity),
                            (saved.correspondence, fresh.correspondence),
                            (saved.verdict, fresh.verdict),
                        ]
                        .into_iter()
                        .all(|(saved, fresh)| saved.is_none() || saved == fresh)
                })
            });
            if *fresh == saved && classification_matches {
                Ok(RecheckOutcome::Consistent)
            } else {
                Err(SourceEvidenceError::InconsistentSavedEvidence)
            }
        }
        Outcome::Refuted => Ok(RecheckOutcome::Refuted),
        Outcome::Inconclusive => Ok(RecheckOutcome::Inconclusive),
    }
}

/// Same bounded evaluation as `recheck`, reported in the acceptance
/// vocabulary: `Accepted` only when the representation gate passes and the
/// fresh same-profile query agrees with the saved fields, including any
/// supplied edge classification. External witness metadata is not evaluated.
/// Acceptance here is representation plus fresh same-profile consistency — not producer
/// authenticity, historical execution, freshness, independent model
/// correspondence or artifact/grade assurance.
pub fn accept(
    source: &str,
    saved: &[u8],
    options: Options,
) -> Result<AcceptOutcome, SourceEvidenceError> {
    Ok(match recheck(source, saved, options)? {
        RecheckOutcome::Consistent => AcceptOutcome::Accepted,
        RecheckOutcome::Refuted => AcceptOutcome::Rejected,
        RecheckOutcome::Inconclusive => AcceptOutcome::Inconclusive,
    })
}

/// Check one C03 atom over all its signed-i64 inputs. Only fresh unsat yields a
/// record; false/unknown/unsupported queries cannot emit an established record.
/// No filesystem, project configuration, cache, environment policy or tools are read.
pub fn verify(source: &str, options: Options) -> Result<Outcome, SourceEvidenceError> {
    if !(1..=MAX_TIMEOUT_MS).contains(&options.timeout_ms)
        || !(1..=MAX_RESOURCE_LIMIT).contains(&options.resource_limit)
    {
        return Err(SourceEvidenceError::InvalidBudget);
    }
    if source.len() > crate::verification_evidence::MAX_INPUT_BYTES {
        return Err(SourceEvidenceError::UnsupportedSource);
    }
    let mut config = Config::new();
    config.set_timeout_msec(u64::from(options.timeout_ms));
    config.set_param_value("rlimit", &options.resource_limit.to_string());
    let context = Context::new(&config);
    // The existing encoder bounds tokens, nesting and parameters before this
    // producer extracts identities; do not parse unbounded input first.
    let obligation = semantic_contract::encode_pure_i64_obligation(source, &context)
        .map_err(|_| SourceEvidenceError::UnsupportedSource)?;
    let contract = semantic_contract::extract_pure_i64_contract(source, SOURCE_LABEL, None, false)
        .map_err(|_| SourceEvidenceError::UnsupportedSource)?;
    if contract.specification.requires.trim() != "true" || !explicit_contract_clauses(source)? {
        return Err(SourceEvidenceError::UnsupportedSource);
    }
    let solver = Solver::new(&context);
    solver.assert(&obligation);
    finish(solver.check(), &contract, options)
}

fn explicit_contract_clauses(source: &str) -> Result<bool, SourceEvidenceError> {
    use crate::parser::{lexer::Lexer, token::Token};
    // The bounded C03 encoder has already validated the AST. Inspect tokens,
    // not raw text: parser defaults and comments cannot stand in for clauses.
    let tokens = Lexer::new(source)
        .tokenize_checked()
        .map_err(|_| SourceEvidenceError::UnsupportedSource)?;
    let (mut parens, mut brackets, mut braces) = (0usize, 0usize, 0usize);
    let (mut requires, mut ensures, mut body) = (0, 0, 0);
    for tokens in tokens.windows(3) {
        let token = &tokens[0].token;
        if parens == 0 && brackets == 0 && braces <= 1 && tokens[1].token == Token::Colon {
            let count = match token {
                Token::Requires => Some(&mut requires),
                Token::Ensures => Some(&mut ensures),
                Token::Body => Some(&mut body),
                _ => None,
            };
            if let Some(count) = count {
                if tokens[2].token == Token::Semicolon {
                    return Ok(false);
                }
                *count += 1;
            }
        }
        match token {
            Token::LParen => parens += 1,
            Token::RParen => parens = parens.saturating_sub(1),
            Token::LBracket => brackets += 1,
            Token::RBracket => brackets = brackets.saturating_sub(1),
            Token::LBrace => braces += 1,
            Token::RBrace => braces = braces.saturating_sub(1),
            _ => (),
        }
    }
    Ok((requires, ensures, body) == (1, 1, 1))
}

fn finish(
    result: SatResult,
    contract: &SemanticContract,
    options: Options,
) -> Result<Outcome, SourceEvidenceError> {
    match result {
        SatResult::Sat => Ok(Outcome::Refuted),
        SatResult::Unknown => Ok(Outcome::Inconclusive),
        SatResult::Unsat => Ok(Outcome::EstablishedWithinProfile(Box::new(record(
            contract, options,
        )?))),
    }
}

fn record(contract: &SemanticContract, options: Options) -> Result<Evidence, SourceEvidenceError> {
    let version = crate::verification::linked_z3_version();
    let version = format!("{}.{}.{}.{}", version.0, version.1, version.2, version.3);
    let settings = serde_json::to_vec(&serde_json::json!({
        "producer_profile": PRODUCER_PROFILE,
        "semantic_contract_version": SEMANTIC_CONTRACT_VERSION,
        "semantic_profile": PURE_I64_PROFILE,
        "query": "restricted_c03_bitvector_postcondition_counterexample",
        "precondition": "literal_true_only",
        "contract_clauses": "one_explicit_nonempty_requires_ensures_and_body",
        "timeout_ms": options.timeout_ms,
        "resource_limit": options.resource_limit,
        "compiler_version": env!("CARGO_PKG_VERSION"),
        "z3_version": version,
    }))
    .map_err(|_| SourceEvidenceError::InvalidRepresentation)?;
    let strings = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect();
    let evidence = Evidence {
        schema_version: SCHEMA_VERSION.into(),
        subject: Subject { id: SOURCE_LABEL.into(), kind: "mumei_source".into(), sha256: contract.source_sha256.clone() },
        specification: Identity { id: "source.postcondition".into(), sha256: contract.specification_sha256.clone() },
        obligation_id: format!("source_postcondition:{}", contract.specification_sha256),
        semantics: Semantics { profile: PURE_I64_PROFILE.into(), integer_model: "wrapping_i64".into(), target_triple: None },
        method: "deductive_proof".into(), execution: "completed".into(), result: "established".into(),
        scope: Scope { kind: "unbounded".into(), bounds: Vec::new() },
        correspondence: Correspondence {
            relation: "exact_model".into(), status: "assumed".into(),
            notes: strings(&["restricted_c03_source_encoding_and_parser_normalization_are_trusted_not_independently_proved"]),
        },
        assumptions: strings(&[
            "all_parameters_are_representable_signed_64_bit_integers",
            "literal_true_precondition_prevents_vacuous_acceptance",
            "restricted_c03_parser_bitvector_encoder_and_linked_z3_are_trusted",
            "sha256_collision_resistance",
        ]),
        exclusions: strings(&[
            "producer_and_report_authenticity_and_historical_freshness",
            "parser_encoder_and_solver_correctness",
            "arithmetic_calls_imports_heap_effects_and_concurrency",
            "llvm_correspondence_optimizer_object_linker_runtime_and_abi",
            "os_exit_status_and_final_executable_semantics",
            "proof_acceptance_claim_book_seal_grades_and_lean_kernel_checks",
        ]),
        provenance: Provenance {
            adapter: Adapter { id: "mumei.source-evidence".into(), version: env!("CARGO_PKG_VERSION").into(), protocol_version: PRODUCER_PROFILE.into() },
            tool: Tool { name: "Z3".into(), version },
            configuration_fingerprint: hex::encode(Sha256::digest(settings)),
            translator_version: None, bridge_lemma_hash: None,
        },
        artifact_paths: Vec::new(),
        produced_at: options.produced_at.clone(),
        edge_classification: Some(crate::verification_evidence::EdgeClassification {
            taxonomy: "mumei-demo.evidence-edges/v0".into(),
            subject_identity: Some("content_identity".into()),
            specification_identity: Some("content_identity".into()),
            // The descriptor already states this relation is assumed, not proved;
            // the classification only makes the same honesty machine-readable.
            correspondence: Some("assumed_correspondence".into()),
            verdict: Some("producer_declared".into()),
        }),
        external_witnesses: None,
    };
    evidence
        .validate()
        .map_err(|_| SourceEvidenceError::InvalidRepresentation)?;
    Ok(evidence)
}

#[cfg(test)]
mod tests;
