use crate::parser::{
    lexer::Lexer, parse_body_expr_checked, parse_expression_checked, parse_module_checked,
    token::Token, Atom, Expr, Item, Op, Stmt, TrustLevel,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const PROFILE: &str = "mumei.pure-i64-comparison-bitvector/v1";
pub const P2_PROFILE: &str = "mumei.pure-i64-arithmetic-bitvector/v1";
pub const MANIFEST_SCHEMA: &str = "mumei.semantic-correspondence-manifest/v1";
pub const CONTRACT_SCHEMA: &str = "mumei.external-correspondence-contract/v1";
pub const VALIDATION_METHOD: &str = "independent-structural-reencoding/v1";
pub const CANONICALIZATION: &str = "smtlib2-structural-ast/v1";
pub const SOLVER_LOGIC: &str = "QF_BV";
pub const SOURCE_MEMBER: &str = "source.mm";
pub const CONTRACT_MEMBER: &str = "semantic-contract.json";
pub const SOLVER_INPUT_MEMBER: &str = "solver-input.smt2";
pub const MANIFEST_MEMBER: &str = "correspondence-manifest.json";
pub const MAX_SOURCE_BYTES: usize = 65_536;
pub const MAX_SOLVER_INPUT_BYTES: usize = 65_536;
pub const MAX_CONTRACT_BYTES: usize = 1_048_576;
pub const MAX_MANIFEST_BYTES: usize = 65_536;
pub const MAX_PARAMETERS: usize = 16;
const MAX_ENCODE_DEPTH: usize = 48;
pub const MAX_SOURCE_TOKENS: usize = 512;
const MAX_LEXICAL_NESTING_DEPTH: usize = 48;
const MAX_PREFIX_OPERATOR_RUN: usize = 48;
const MAX_EMITTED_NODES: usize = 4_096;
const P2_SPECIFICATION_PROFILE: &str = "mumei.pure-i64-arithmetic/v1";
const P2_SPECIFICATION_IDENTITY: &str =
    "mumei.pure-i64-arithmetic-specification-identity-json-sha256/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrespondenceExportError {
    UnsupportedSource,
    Encoding,
}

#[derive(Debug, Clone)]
pub struct CorrespondenceBundle {
    pub manifest: Vec<u8>,
    pub source: Vec<u8>,
    pub semantic_contract: Vec<u8>,
    pub solver_input: Vec<u8>,
}

#[derive(Serialize)]
struct SizedDigest {
    sha256: String,
    size_bytes: usize,
}

#[derive(Serialize)]
struct ExporterIdentity {
    tool: &'static str,
    version: &'static str,
    configuration_fingerprint: String,
}

#[derive(Serialize)]
struct CorrespondenceManifest {
    schema_version: &'static str,
    source_profile: &'static str,
    validation_method: &'static str,
    atom: String,
    obligation_id: String,
    source: SizedDigest,
    semantic_contract: SizedDigest,
    solver_input: SizedDigest,
    integer_model: &'static str,
    solver_logic: &'static str,
    canonicalization: &'static str,
    exporter: ExporterIdentity,
}

#[derive(Serialize)]
struct ExternalBinder {
    name: String,
    #[serde(rename = "type")]
    type_name: &'static str,
}

#[derive(Serialize)]
struct ExternalSpecification {
    binders: Vec<ExternalBinder>,
    return_type: &'static str,
    requires: String,
    ensures: String,
}

#[derive(Serialize)]
struct ExternalNumericSemantics {
    source_integer: &'static str,
    solver_integer: &'static str,
    comparisons: &'static str,
    arithmetic: &'static str,
    division: &'static str,
    shifts: &'static str,
    bitwise: &'static str,
    conversions: &'static str,
}

#[derive(Serialize)]
struct ExternalTransformation {
    from: &'static str,
    to: &'static str,
    relation: &'static str,
    output_identity: String,
    validation: &'static str,
}

#[derive(Serialize)]
struct ExternalDigestAlgorithms {
    canonical_json: &'static str,
    specification_identity: &'static str,
    implementation_identity: &'static str,
}

#[derive(Serialize)]
struct ExternalCorrespondenceContract {
    schema_version: &'static str,
    profile: &'static str,
    atom: String,
    source_sha256: String,
    specification_sha256: String,
    implementation_sha256: String,
    obligation_id: String,
    specification: ExternalSpecification,
    numeric_semantics: ExternalNumericSemantics,
    transformation: ExternalTransformation,
    digest_algorithms: ExternalDigestAlgorithms,
    assumptions: Vec<&'static str>,
    exclusions: Vec<&'static str>,
}

pub fn export_source(source: &str) -> Result<CorrespondenceBundle, CorrespondenceExportError> {
    match export_source_v1(source) {
        Err(CorrespondenceExportError::UnsupportedSource) => export_source_p2(source),
        result => result,
    }
}

pub(crate) fn export_source_v1(
    source: &str,
) -> Result<CorrespondenceBundle, CorrespondenceExportError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    if !lexical_surface_within_bounds(source) {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    if !strict_module_surface_shape(source) {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let mut items =
        parse_module_checked(source).map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    if items.len() != 1 {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let Some(Item::Atom(atom)) = items.pop() else {
        return Err(CorrespondenceExportError::UnsupportedSource);
    };
    validate_atom_surface(&atom)?;

    let source_sha256 = digest(source.as_bytes());
    let specification_identity_bytes =
        specification_identity_bytes(&atom).map_err(|_| CorrespondenceExportError::Encoding)?;
    let specification_sha256 = digest(&specification_identity_bytes);
    let implementation_sha256 = digest(atom.body_expr.as_bytes());
    let obligation_id = format!("{}:postcondition:{}", atom.name, specification_sha256);
    let solver_input = encode_solver_input(&atom)?;
    let solver_input_sha256 = digest(solver_input.as_bytes());

    let external_contract = ExternalCorrespondenceContract {
        schema_version: CONTRACT_SCHEMA,
        profile: PROFILE,
        atom: atom.name.clone(),
        source_sha256,
        specification_sha256,
        implementation_sha256,
        obligation_id: obligation_id.clone(),
        specification: ExternalSpecification {
            binders: atom
                .params
                .iter()
                .map(|param| ExternalBinder {
                    name: param.name.clone(),
                    type_name: "i64",
                })
                .collect(),
            return_type: "i64",
            requires: atom.requires.clone(),
            ensures: atom.ensures.clone(),
        },
        numeric_semantics: ExternalNumericSemantics {
            source_integer: "signed_i64",
            solver_integer: "bitvector_64",
            comparisons: "signed_bitvector_64",
            arithmetic: "not_in_profile",
            division: "not_in_profile",
            shifts: "not_in_profile",
            bitwise: "not_in_profile",
            conversions: "not_in_profile",
        },
        transformation: ExternalTransformation {
            from: "specification",
            to: "canonical_smt_counterexample_input",
            relation: "literal_true_requires_and_negated_postcondition_after_result_substitution",
            output_identity: solver_input_sha256.clone(),
            validation: "not_executed_by_exporter",
        },
        digest_algorithms: ExternalDigestAlgorithms {
            canonical_json: "json-utf8-compact-sorted-object-keys/v1",
            specification_identity: "mumei.pure-i64-specification-identity-json-sha256/v1",
            implementation_identity: "mumei.body-expression-utf8-sha256/v1",
        },
        assumptions: vec![
            "inputs_range_over_all_signed_bitvector_64_values",
            "validator_implementation_and_runtime_remain_host_trusted_computing_base",
        ],
        exclusions: vec![
            "exporter_does_not_validate_semantic_correspondence",
            "no_solver_or_proof_artifact_executed_by_exporter",
            "no_evidence_acceptance_or_proof_authority",
            "no_full_mumei_language_semantics",
            "no_llvm_ir_object_machine_or_abi_correspondence",
            "no_producer_authenticity_or_freshness",
        ],
    };
    let mut semantic_contract_bytes =
        serde_json::to_vec(&external_contract).map_err(|_| CorrespondenceExportError::Encoding)?;
    semantic_contract_bytes.push(b'\n');
    if semantic_contract_bytes.len() > MAX_CONTRACT_BYTES {
        return Err(CorrespondenceExportError::Encoding);
    }
    let source_bytes = source.as_bytes().to_vec();
    let manifest = CorrespondenceManifest {
        schema_version: MANIFEST_SCHEMA,
        source_profile: PROFILE,
        validation_method: VALIDATION_METHOD,
        atom: atom.name.clone(),
        obligation_id,
        source: sized_digest(&source_bytes),
        semantic_contract: sized_digest(&semantic_contract_bytes),
        solver_input: SizedDigest {
            sha256: solver_input_sha256,
            size_bytes: solver_input.len(),
        },
        integer_model: "wrapping_i64",
        solver_logic: SOLVER_LOGIC,
        canonicalization: CANONICALIZATION,
        exporter: ExporterIdentity {
            tool: "mumei",
            version: env!("CARGO_PKG_VERSION"),
            configuration_fingerprint: configuration_fingerprint()?,
        },
    };
    let mut manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|_| CorrespondenceExportError::Encoding)?;
    manifest_bytes.push(b'\n');
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(CorrespondenceExportError::Encoding);
    }
    Ok(CorrespondenceBundle {
        manifest: manifest_bytes,
        source: source_bytes,
        semantic_contract: semantic_contract_bytes,
        solver_input: solver_input.into_bytes(),
    })
}

fn export_source_p2(source: &str) -> Result<CorrespondenceBundle, CorrespondenceExportError> {
    if source.len() > MAX_SOURCE_BYTES
        || !lexical_surface_within_bounds(source)
        || !strict_module_surface_shape(source)
        || !unary_minus_uses_integer_literals(source)
    {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let mut items =
        parse_module_checked(source).map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    if items.len() != 1 {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let Some(Item::Atom(atom)) = items.pop() else {
        return Err(CorrespondenceExportError::UnsupportedSource);
    };
    validate_atom_surface(&atom)?;

    let source_sha256 = digest(source.as_bytes());
    let specification_identity_bytes =
        p2_specification_identity_bytes(&atom).map_err(|_| CorrespondenceExportError::Encoding)?;
    let specification_sha256 = digest(&specification_identity_bytes);
    let implementation_sha256 = digest(atom.body_expr.as_bytes());
    let obligation_id = format!("{}:postcondition:{}", atom.name, specification_sha256);
    let solver_input = encode_solver_input_p2(&atom)?;
    let solver_input_sha256 = digest(solver_input.as_bytes());

    let external_contract = ExternalCorrespondenceContract {
        schema_version: CONTRACT_SCHEMA,
        profile: P2_PROFILE,
        atom: atom.name.clone(),
        source_sha256,
        specification_sha256,
        implementation_sha256,
        obligation_id: obligation_id.clone(),
        specification: ExternalSpecification {
            binders: atom
                .params
                .iter()
                .map(|param| ExternalBinder {
                    name: param.name.clone(),
                    type_name: "i64",
                })
                .collect(),
            return_type: "i64",
            requires: atom.requires.clone(),
            ensures: atom.ensures.clone(),
        },
        numeric_semantics: ExternalNumericSemantics {
            source_integer: "signed_i64",
            solver_integer: "bitvector_64",
            comparisons: "signed_bitvector_64",
            arithmetic: "wrapping_bitvector_64",
            division: "signed_truncating_bitvector_64_definedness_obligation",
            shifts: "not_in_profile",
            bitwise: "not_in_profile",
            conversions: "not_in_profile",
        },
        transformation: ExternalTransformation {
            from: "specification",
            to: "canonical_smt_counterexample_input",
            relation:
                "requires_and_negated_definedness_and_postcondition_after_result_substitution",
            output_identity: solver_input_sha256.clone(),
            validation: "not_executed_by_exporter",
        },
        digest_algorithms: ExternalDigestAlgorithms {
            canonical_json: "json-utf8-compact-sorted-object-keys/v1",
            specification_identity: P2_SPECIFICATION_IDENTITY,
            implementation_identity: "mumei.body-expression-utf8-sha256/v1",
        },
        assumptions: vec![
            "inputs_range_over_all_signed_bitvector_64_values",
            "validator_implementation_and_runtime_remain_host_trusted_computing_base",
            "requires_clause_is_a_trusted_caller_precondition",
        ],
        exclusions: vec![
            "exporter_does_not_validate_semantic_correspondence",
            "no_solver_or_proof_artifact_executed_by_exporter",
            "no_evidence_acceptance_or_proof_authority",
            "no_full_mumei_language_semantics",
            "no_llvm_ir_object_machine_or_abi_correspondence",
            "no_producer_authenticity_or_freshness",
        ],
    };
    let mut semantic_contract_bytes =
        serde_json::to_vec(&external_contract).map_err(|_| CorrespondenceExportError::Encoding)?;
    semantic_contract_bytes.push(b'\n');
    if semantic_contract_bytes.len() > MAX_CONTRACT_BYTES {
        return Err(CorrespondenceExportError::Encoding);
    }
    let source_bytes = source.as_bytes().to_vec();
    let manifest = CorrespondenceManifest {
        schema_version: MANIFEST_SCHEMA,
        source_profile: P2_PROFILE,
        validation_method: VALIDATION_METHOD,
        atom: atom.name.clone(),
        obligation_id,
        source: sized_digest(&source_bytes),
        semantic_contract: sized_digest(&semantic_contract_bytes),
        solver_input: SizedDigest {
            sha256: solver_input_sha256,
            size_bytes: solver_input.len(),
        },
        integer_model: "wrapping_i64",
        solver_logic: SOLVER_LOGIC,
        canonicalization: CANONICALIZATION,
        exporter: ExporterIdentity {
            tool: "mumei",
            version: env!("CARGO_PKG_VERSION"),
            configuration_fingerprint: p2_configuration_fingerprint()?,
        },
    };
    let mut manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|_| CorrespondenceExportError::Encoding)?;
    manifest_bytes.push(b'\n');
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(CorrespondenceExportError::Encoding);
    }
    Ok(CorrespondenceBundle {
        manifest: manifest_bytes,
        source: source_bytes,
        semantic_contract: semantic_contract_bytes,
        solver_input: solver_input.into_bytes(),
    })
}

fn validate_atom_surface(atom: &Atom) -> Result<(), CorrespondenceExportError> {
    if !is_plain_identifier(&atom.name)
        || !atom.type_params.is_empty()
        || !atom.where_bounds.is_empty()
        || atom.trace_id.is_some()
        || !atom.clause_labels.is_empty()
        || !atom.clause_modes.is_empty()
        || !atom.covers.is_empty()
        || !atom.forall_constraints.is_empty()
        || !atom.consumed_params.is_empty()
        || !atom.resources.is_empty()
        || atom.is_async
        || atom.trust_level != TrustLevel::Verified
        || atom.max_unroll.is_some()
        || atom.str_bound.is_some()
        || atom.invariant.is_some()
        || !atom.effects.is_empty()
        || atom.return_type.as_deref() != Some("i64")
        || atom.decreases.is_some()
        || !atom.effect_pre.is_empty()
        || !atom.effect_post.is_empty()
        || atom.params.len() > MAX_PARAMETERS
        || atom
            .spec_metadata
            .keys()
            .any(|key| !Atom::is_clause_provenance_key(key))
    {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let mut names = std::collections::BTreeSet::new();
    for param in &atom.params {
        if param.name == "result"
            || !is_plain_identifier(&param.name)
            || !names.insert(param.name.as_str())
            || param.type_name.as_deref() != Some("i64")
            || param.consume
            || param.is_ref
            || param.is_ref_mut
            || param.fn_contract_requires.is_some()
            || param.fn_contract_ensures.is_some()
        {
            return Err(CorrespondenceExportError::UnsupportedSource);
        }
    }
    Ok(())
}

fn is_plain_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_alphanumeric() || c == '_') {
        return false;
    }
    let Ok(tokens) = Lexer::new(name).tokenize_checked() else {
        return false;
    };
    matches!(
        tokens.as_slice(),
        [first, eof]
            if matches!(&first.token, Token::Ident(ident) if ident == name)
                && matches!(&eof.token, Token::Eof)
    )
}

fn strict_module_surface_shape(source: &str) -> bool {
    let Ok(tokens) = Lexer::new(source).tokenize_checked() else {
        return false;
    };
    let token_at = |index: usize| tokens.get(index).map(|token| &token.token);
    let ident_at = |index: usize| match token_at(index) {
        Some(Token::Ident(name)) => Some(name.as_str()),
        _ => None,
    };
    let mut index = 0usize;
    if !matches!(token_at(index), Some(Token::Atom)) {
        return false;
    }
    index += 1;
    if ident_at(index).is_none() {
        return false;
    }
    index += 1;
    if !matches!(token_at(index), Some(Token::LParen)) {
        return false;
    }
    index += 1;
    let mut parameters = 0usize;
    if matches!(token_at(index), Some(Token::RParen)) {
        index += 1;
    } else {
        loop {
            if ident_at(index).is_none()
                || !matches!(token_at(index + 1), Some(Token::Colon))
                || ident_at(index + 2) != Some("i64")
            {
                return false;
            }
            parameters += 1;
            if parameters > MAX_PARAMETERS {
                return false;
            }
            index += 3;
            if matches!(token_at(index), Some(Token::Comma)) {
                index += 1;
                if matches!(token_at(index), Some(Token::RParen)) {
                    index += 1;
                    break;
                }
                continue;
            }
            if matches!(token_at(index), Some(Token::RParen)) {
                index += 1;
                break;
            }
            return false;
        }
    }
    if !matches!(token_at(index), Some(Token::Arrow)) || ident_at(index + 1) != Some("i64") {
        return false;
    }
    index += 2;

    let mut seen_requires = false;
    let mut seen_ensures = false;
    for _ in 0..2 {
        match token_at(index) {
            Some(Token::Requires) if !seen_requires => {
                seen_requires = true;
            }
            Some(Token::Ensures) if !seen_ensures => {
                seen_ensures = true;
            }
            _ => return false,
        }
        index += 1;
        if !matches!(token_at(index), Some(Token::Colon)) {
            return false;
        }
        index += 1;

        let start = index;
        let mut parens = 0usize;
        loop {
            match token_at(index) {
                Some(Token::Semicolon) if parens == 0 => {
                    if index == start {
                        return false;
                    }
                    index += 1;
                    break;
                }
                Some(Token::Semicolon) => return false,
                Some(Token::LParen) => {
                    parens += 1;
                    index += 1;
                }
                Some(Token::RParen) => {
                    if parens == 0 {
                        return false;
                    }
                    parens -= 1;
                    index += 1;
                }
                Some(
                    Token::Comma
                    | Token::Colon
                    | Token::If
                    | Token::Else
                    | Token::LBrace
                    | Token::RBrace,
                )
                | Some(Token::Eof)
                | None => return false,
                Some(_) => index += 1,
            }
        }
    }

    if !matches!(token_at(index), Some(Token::Body))
        || !matches!(token_at(index + 1), Some(Token::Colon))
    {
        return false;
    }
    index += 2;
    let start = index;
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BodyDelimiter {
        Paren,
        Brace,
    }
    let mut delimiters: Vec<BodyDelimiter> = Vec::new();
    loop {
        match token_at(index) {
            Some(Token::LParen) => {
                delimiters.push(BodyDelimiter::Paren);
                index += 1;
            }
            Some(Token::RParen) => {
                if delimiters.pop() != Some(BodyDelimiter::Paren) {
                    return false;
                }
                index += 1;
            }
            Some(Token::LBrace) => {
                delimiters.push(BodyDelimiter::Brace);
                index += 1;
            }
            Some(Token::RBrace) => {
                if delimiters.pop() != Some(BodyDelimiter::Brace) {
                    return false;
                }
                index += 1;
            }
            Some(Token::Semicolon) if delimiters.is_empty() => {
                return index > start && matches!(token_at(index + 1), Some(Token::Eof));
            }
            Some(Token::Semicolon) if delimiters.last() == Some(&BodyDelimiter::Paren) => {
                return false;
            }
            Some(Token::Comma | Token::Colon) | Some(Token::Eof) | None => return false,
            Some(_) => index += 1,
        }
    }
}

fn lexical_surface_within_bounds(source: &str) -> bool {
    let Ok(tokens) = Lexer::new(source).tokenize_checked() else {
        return false;
    };
    if tokens.len() > MAX_SOURCE_TOKENS {
        return false;
    }
    for (index, window) in tokens.windows(2).enumerate() {
        let previous = index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .map(|token| &token.token);
        if matches!(window[0].token, Token::Minus)
            && matches!(window[1].token, Token::IntLit(_))
            && is_unary_minus_position(previous)
            && (window[0].line != window[1].line || window[1].col != window[0].col + 1)
        {
            return false;
        }
    }
    let mut depth = 0usize;
    let mut prefix_run = 0usize;
    for token in tokens.iter().map(|token| &token.token) {
        if !matches!(
            token,
            Token::Atom
                | Token::Requires
                | Token::Ensures
                | Token::Body
                | Token::If
                | Token::Else
                | Token::True
                | Token::False
                | Token::IntLit(_)
                | Token::Ident(_)
                | Token::Eq
                | Token::Neq
                | Token::Gt
                | Token::Lt
                | Token::Ge
                | Token::Le
                | Token::And
                | Token::Or
                | Token::FatArrow
                | Token::Plus
                | Token::Minus
                | Token::Star
                | Token::Slash
                | Token::Percent
                | Token::Arrow
                | Token::Comma
                | Token::Colon
                | Token::Semicolon
                | Token::Bang
                | Token::LParen
                | Token::RParen
                | Token::LBrace
                | Token::RBrace
                | Token::Eof
        ) {
            return false;
        }
        match token {
            Token::LParen | Token::LBracket | Token::LBrace => {
                depth += 1;
                if depth > MAX_LEXICAL_NESTING_DEPTH {
                    return false;
                }
            }
            Token::RParen | Token::RBracket | Token::RBrace => {
                depth = depth.saturating_sub(1);
            }
            Token::Bang | Token::Minus => {
                prefix_run += 1;
                if prefix_run > MAX_PREFIX_OPERATOR_RUN {
                    return false;
                }
            }
            Token::Eof => {}
            _ => prefix_run = 0,
        }
        if !matches!(token, Token::Bang | Token::Minus) {
            prefix_run = 0;
        }
    }
    true
}

fn is_unary_minus_position(previous: Option<&Token>) -> bool {
    !matches!(
        previous,
        Some(
            Token::Ident(_)
                | Token::IntLit(_)
                | Token::FloatLit(_)
                | Token::True
                | Token::False
                | Token::RParen
                | Token::RBrace
                | Token::RBracket
        )
    )
}

pub(crate) fn unary_minus_uses_integer_literals(source: &str) -> bool {
    let Ok(tokens) = Lexer::new(source).tokenize_checked() else {
        return false;
    };
    for (index, token) in tokens.iter().enumerate() {
        if !matches!(token.token, Token::Minus) {
            continue;
        }
        let previous = index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .map(|token| &token.token);
        if is_unary_minus_position(previous)
            && !matches!(
                tokens.get(index + 1).map(|token| &token.token),
                Some(Token::IntLit(_))
            )
        {
            return false;
        }
    }
    true
}

fn encode_solver_input(atom: &Atom) -> Result<String, CorrespondenceExportError> {
    let requires = parse_expression_checked(&atom.requires)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    if atom.requires.trim() != "true" || !is_boolean_literal(&requires, "true") {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    if ensures_surface_contains_conditional(&atom.ensures) {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let body_stmt = parse_body_expr_checked(&atom.body_expr)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    let body = single_statement_expr(&body_stmt)?;
    reject_result_reference(body)?;
    let mut body_validator = Encoder::new(atom, body);
    body_validator.int_expr(body, 0)?;
    let mut encoder = Encoder::new(atom, body);
    let ensures = parse_expression_checked(&atom.ensures)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    let ensures_smt = encoder.bool_expr(&ensures, 0, false)?;
    let mut output = String::from("(set-logic QF_BV)\n");
    for index in 0..atom.params.len() {
        output.push_str(&format!("(declare-fun input_{index} () (_ BitVec 64))\n"));
    }
    output.push_str("(assert (and true (not ");
    output.push_str(&ensures_smt);
    output.push_str(")))\n(check-sat)\n");
    if output.len() > MAX_SOLVER_INPUT_BYTES {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    Ok(output)
}

fn encode_solver_input_p2(atom: &Atom) -> Result<String, CorrespondenceExportError> {
    let requires = parse_expression_checked(&atom.requires)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    reject_result_reference(&requires)?;
    if is_boolean_literal_with_parentheses(&requires, "false") {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    if ensures_surface_contains_conditional(&atom.ensures) {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    let body_stmt = parse_body_expr_checked(&atom.body_expr)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    let body = single_statement_expr(&body_stmt)?;
    reject_result_reference(body)?;

    let mut body_validator = Encoder::new_p2(atom, body, true);
    body_validator.int_expr(body, 0)?;
    let definedness = body_validator.definedness_obligations.clone();
    let mut encoder = Encoder::new_p2(atom, body, false);
    let requires_smt = encoder.bool_expr(&requires, 0, false)?;
    let ensures = parse_expression_checked(&atom.ensures)
        .map_err(|_| CorrespondenceExportError::UnsupportedSource)?;
    let ensures_smt = encoder.bool_expr(&ensures, 0, false)?;
    let conclusion = if definedness.is_empty() {
        ensures_smt
    } else {
        format!("(and {} {ensures_smt})", definedness.join(" "))
    };

    let mut output = String::from("(set-logic QF_BV)\n");
    for index in 0..atom.params.len() {
        output.push_str(&format!("(declare-fun input_{index} () (_ BitVec 64))\n"));
    }
    output.push_str("(assert (and ");
    output.push_str(&requires_smt);
    output.push_str(" (not ");
    output.push_str(&conclusion);
    output.push_str(")))\n(check-sat)\n");
    if output.len() > MAX_SOLVER_INPUT_BYTES {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    Ok(output)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IntegerExpressionContext {
    V1,
    Body,
    Condition,
}

struct Encoder<'a> {
    atom: &'a Atom,
    body: &'a Expr,
    emitted_nodes: usize,
    p2: bool,
    collect_definedness: bool,
    definedness_obligations: Vec<String>,
    path_conditions: Vec<String>,
}

impl<'a> Encoder<'a> {
    fn new(atom: &'a Atom, body: &'a Expr) -> Self {
        Self {
            atom,
            body,
            emitted_nodes: 0,
            p2: false,
            collect_definedness: false,
            definedness_obligations: Vec::new(),
            path_conditions: Vec::new(),
        }
    }

    fn new_p2(atom: &'a Atom, body: &'a Expr, collect_definedness: bool) -> Self {
        Self {
            atom,
            body,
            emitted_nodes: 0,
            p2: true,
            collect_definedness,
            definedness_obligations: Vec::new(),
            path_conditions: Vec::new(),
        }
    }

    fn enter_node(&mut self, depth: usize) -> Result<(), CorrespondenceExportError> {
        self.emitted_nodes += 1;
        if depth > MAX_ENCODE_DEPTH || self.emitted_nodes > MAX_EMITTED_NODES {
            return Err(CorrespondenceExportError::UnsupportedSource);
        }
        Ok(())
    }

    fn parameter_index(&self, name: &str) -> Option<usize> {
        self.atom.params.iter().position(|param| param.name == name)
    }

    fn int_expr(&mut self, expr: &Expr, depth: usize) -> Result<String, CorrespondenceExportError> {
        let context = if self.p2 {
            IntegerExpressionContext::Body
        } else {
            IntegerExpressionContext::V1
        };
        self.int_expr_in_context(expr, depth, context)
    }

    fn int_expr_in_context(
        &mut self,
        expr: &Expr,
        depth: usize,
        context: IntegerExpressionContext,
    ) -> Result<String, CorrespondenceExportError> {
        self.enter_node(depth)?;
        match expr {
            Expr::Number(value) => Ok(bitvec_literal(*value)),
            Expr::Variable(name) => {
                let Some(index) = self.parameter_index(name) else {
                    return Err(CorrespondenceExportError::UnsupportedSource);
                };
                Ok(format!("input_{index}"))
            }
            Expr::Paren(inner) => self.int_expr_in_context(inner, depth + 1, context),
            Expr::BinaryOp(left, op, right) => {
                let operator = match (context, op) {
                    (IntegerExpressionContext::Body, Op::Add)
                    | (IntegerExpressionContext::Condition, Op::Add) => "bvadd",
                    (IntegerExpressionContext::Body, Op::Sub)
                    | (IntegerExpressionContext::Condition, Op::Sub) => "bvsub",
                    (IntegerExpressionContext::Body, Op::Mul)
                    | (IntegerExpressionContext::Condition, Op::Mul) => "bvmul",
                    (IntegerExpressionContext::Body, Op::Div) => "bvsdiv",
                    (IntegerExpressionContext::Body, Op::Rem) => "bvsrem",
                    _ => return Err(CorrespondenceExportError::UnsupportedSource),
                };
                let left = self.int_expr_in_context(left, depth + 1, context)?;
                let right = self.int_expr_in_context(right, depth + 1, context)?;
                if self.collect_definedness
                    && context == IntegerExpressionContext::Body
                    && matches!(op, Op::Div | Op::Rem)
                {
                    self.append_definedness(&left, &right);
                }
                Ok(format!("({operator} {left} {right})"))
            }
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond = self.bool_expr(cond, depth + 1, true)?;
                let then_expr = single_braced_branch_expr(then_branch)?;
                let else_expr = single_braced_branch_expr(else_branch)?;
                let collect_paths =
                    self.collect_definedness && context == IntegerExpressionContext::Body;
                if collect_paths {
                    self.path_conditions.push(cond.clone());
                }
                let then_branch = self.int_expr_in_context(then_expr, depth + 1, context)?;
                if collect_paths {
                    let _ = self.path_conditions.pop();
                    self.path_conditions.push(format!("(not {cond})"));
                }
                let else_branch = self.int_expr_in_context(else_expr, depth + 1, context)?;
                if collect_paths {
                    let _ = self.path_conditions.pop();
                }
                Ok(format!("(ite {cond} {then_branch} {else_branch})"))
            }
            _ => Err(CorrespondenceExportError::UnsupportedSource),
        }
    }

    fn append_definedness(&mut self, left: &str, right: &str) {
        let defined = format!(
            "(and (not (= {right} #x0000000000000000)) (not (and (= {left} #x8000000000000000) (= {right} #xffffffffffffffff))))"
        );
        let obligation = match self.path_conditions.as_slice() {
            [] => defined,
            [guard] => format!("(=> {guard} {defined})"),
            guards => format!("(=> (and {}) {defined})", guards.join(" ")),
        };
        self.definedness_obligations.push(obligation);
    }

    fn bool_expr(
        &mut self,
        expr: &Expr,
        depth: usize,
        implementation_condition: bool,
    ) -> Result<String, CorrespondenceExportError> {
        self.enter_node(depth)?;
        match expr {
            Expr::Variable(name) if name == "true" || name == "false" => Ok(name.clone()),
            Expr::Variable(name) if name == "result" => {
                Err(CorrespondenceExportError::UnsupportedSource)
            }
            Expr::Paren(inner) => self.bool_expr(inner, depth + 1, implementation_condition),
            Expr::BinaryOp(left, op, right) => match op {
                Op::Eq | Op::Neq | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                    let left =
                        self.comparison_operand(left, depth + 1, implementation_condition)?;
                    let right =
                        self.comparison_operand(right, depth + 1, implementation_condition)?;
                    Ok(match op {
                        Op::Eq => format!("(= {left} {right})"),
                        Op::Neq => format!("(not (= {left} {right}))"),
                        Op::Lt => format!("(bvslt {left} {right})"),
                        Op::Le => format!("(bvsle {left} {right})"),
                        Op::Gt => format!("(bvsgt {left} {right})"),
                        Op::Ge => format!("(bvsge {left} {right})"),
                        _ => unreachable!(),
                    })
                }
                Op::And | Op::Or | Op::Implies => {
                    let left = self.bool_expr(left, depth + 1, implementation_condition)?;
                    let right = self.bool_expr(right, depth + 1, implementation_condition)?;
                    let operator = match op {
                        Op::And => "and",
                        Op::Or => "or",
                        Op::Implies => "=>",
                        _ => unreachable!(),
                    };
                    Ok(format!("({operator} {left} {right})"))
                }
                _ => Err(CorrespondenceExportError::UnsupportedSource),
            },
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } if is_false_statement(then_branch) && is_true_statement(else_branch) => {
                let cond = self.bool_expr(cond, depth + 1, implementation_condition)?;
                Ok(format!("(not {cond})"))
            }
            _ => Err(CorrespondenceExportError::UnsupportedSource),
        }
    }

    fn comparison_operand(
        &mut self,
        expr: &Expr,
        depth: usize,
        implementation_condition: bool,
    ) -> Result<String, CorrespondenceExportError> {
        if is_result_reference(expr) {
            return self.int_expr(self.body, depth);
        }
        if implementation_condition {
            let context = if self.p2 {
                IntegerExpressionContext::Condition
            } else {
                IntegerExpressionContext::V1
            };
            return self.int_expr_in_context(expr, depth, context);
        }
        self.ensures_int_operand(expr, depth)
    }

    fn ensures_int_operand(
        &mut self,
        expr: &Expr,
        depth: usize,
    ) -> Result<String, CorrespondenceExportError> {
        self.enter_node(depth)?;
        match expr {
            Expr::Number(value) => Ok(bitvec_literal(*value)),
            Expr::Variable(name) => {
                let Some(index) = self.parameter_index(name) else {
                    return Err(CorrespondenceExportError::UnsupportedSource);
                };
                Ok(format!("input_{index}"))
            }
            Expr::Paren(inner) => self.ensures_int_operand(inner, depth + 1),
            _ => Err(CorrespondenceExportError::UnsupportedSource),
        }
    }
}

fn specification_identity_bytes(atom: &Atom) -> Result<Vec<u8>, serde_json::Error> {
    let params = atom
        .params
        .iter()
        .map(|param| {
            Ok(format!(
                "{{\"name\":{},\"type\":\"i64\"}}",
                serde_json::to_string(&param.name)?
            ))
        })
        .collect::<Result<Vec<_>, serde_json::Error>>()?
        .join(",");
    Ok(format!(
        "{{\"ensures\":{},\"params\":[{}],\"profile\":\"mumei.pure-i64-comparison/v1\",\"requires\":{},\"return_type\":\"i64\"}}",
        serde_json::to_string(&atom.ensures)?,
        params,
        serde_json::to_string(&atom.requires)?,
    )
    .into_bytes())
}

fn p2_specification_identity_bytes(atom: &Atom) -> Result<Vec<u8>, serde_json::Error> {
    let params = atom
        .params
        .iter()
        .map(|param| {
            Ok(format!(
                "{{\"name\":{},\"type\":\"i64\"}}",
                serde_json::to_string(&param.name)?
            ))
        })
        .collect::<Result<Vec<_>, serde_json::Error>>()?
        .join(",");
    Ok(format!(
        "{{\"ensures\":{},\"params\":[{}],\"profile\":\"{P2_SPECIFICATION_PROFILE}\",\"requires\":{},\"return_type\":\"i64\"}}",
        serde_json::to_string(&atom.ensures)?,
        params,
        serde_json::to_string(&atom.requires)?,
    )
    .into_bytes())
}

fn is_result_reference(expr: &Expr) -> bool {
    match expr {
        Expr::Variable(name) => name == "result",
        Expr::Paren(inner) => is_result_reference(inner),
        _ => false,
    }
}

fn ensures_surface_contains_conditional(input: &str) -> bool {
    let Ok(tokens) = Lexer::new(input).tokenize_checked() else {
        return true;
    };
    tokens
        .iter()
        .any(|token| matches!(token.token, Token::If | Token::Else))
}

fn reject_result_reference(expr: &Expr) -> Result<(), CorrespondenceExportError> {
    if expr.binds_name("result") {
        return Err(CorrespondenceExportError::UnsupportedSource);
    }
    match expr {
        Expr::Variable(name) if name == "result" => {
            Err(CorrespondenceExportError::UnsupportedSource)
        }
        Expr::Paren(inner) => reject_result_reference(inner),
        Expr::BinaryOp(left, _, right) => {
            reject_result_reference(left)?;
            reject_result_reference(right)
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            reject_result_reference(cond)?;
            reject_result_reference_in_stmt(then_branch)?;
            reject_result_reference_in_stmt(else_branch)
        }
        _ => Ok(()),
    }
}

fn reject_result_reference_in_stmt(stmt: &Stmt) -> Result<(), CorrespondenceExportError> {
    match stmt {
        Stmt::Expr(expr, _) => reject_result_reference(expr),
        Stmt::Block(stmts, _) if stmts.len() == 1 => reject_result_reference_in_stmt(&stmts[0]),
        _ => Err(CorrespondenceExportError::UnsupportedSource),
    }
}

fn single_braced_branch_expr(stmt: &Stmt) -> Result<&Expr, CorrespondenceExportError> {
    match stmt {
        Stmt::Block(stmts, _) if stmts.len() == 1 => match &stmts[0] {
            Stmt::Expr(expr, _) => Ok(expr),
            _ => Err(CorrespondenceExportError::UnsupportedSource),
        },
        _ => Err(CorrespondenceExportError::UnsupportedSource),
    }
}

fn single_statement_expr(stmt: &Stmt) -> Result<&Expr, CorrespondenceExportError> {
    match stmt {
        Stmt::Expr(expr, _) => Ok(expr),
        Stmt::Block(stmts, _) if stmts.len() == 1 => match &stmts[0] {
            Stmt::Expr(expr, _) => Ok(expr),
            _ => Err(CorrespondenceExportError::UnsupportedSource),
        },
        _ => Err(CorrespondenceExportError::UnsupportedSource),
    }
}

fn is_boolean_literal(expr: &Expr, expected: &str) -> bool {
    matches!(expr, Expr::Variable(name) if name == expected)
}

fn is_boolean_literal_with_parentheses(expr: &Expr, expected: &str) -> bool {
    match expr {
        Expr::Paren(inner) => is_boolean_literal_with_parentheses(inner, expected),
        _ => is_boolean_literal(expr, expected),
    }
}

fn is_true_statement(stmt: &Stmt) -> bool {
    single_statement_expr(stmt).is_ok_and(|expr| is_boolean_literal(expr, "true"))
}

fn is_false_statement(stmt: &Stmt) -> bool {
    single_statement_expr(stmt).is_ok_and(|expr| is_boolean_literal(expr, "false"))
}

fn bitvec_literal(value: i64) -> String {
    format!("#x{:016x}", value as u64)
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn sized_digest(bytes: &[u8]) -> SizedDigest {
    SizedDigest {
        sha256: digest(bytes),
        size_bytes: bytes.len(),
    }
}

fn configuration_fingerprint() -> Result<String, CorrespondenceExportError> {
    let bytes = format!(
        "{{\"canonicalization\":\"{CANONICALIZATION}\",\"profile\":\"{PROFILE}\",\"solver_logic\":\"{SOLVER_LOGIC}\",\"validation_method\":\"{VALIDATION_METHOD}\"}}"
    )
    .into_bytes();
    Ok(digest(&bytes))
}

fn p2_configuration_fingerprint() -> Result<String, CorrespondenceExportError> {
    let bytes = format!(
        "{{\"canonicalization\":\"{CANONICALIZATION}\",\"profile\":\"{P2_PROFILE}\",\"solver_logic\":\"{SOLVER_LOGIC}\",\"validation_method\":\"{VALIDATION_METHOD}\"}}"
    )
    .into_bytes();
    Ok(digest(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAMP_POSITIVE: &str = "atom clamp_positive(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: { if x < 0 { 0 } else { x } };\n";
    const P2_DIVISION: &str = "atom divide(x: i64, y: i64) -> i64\nrequires: y != 0;\nensures: result == x;\nbody: { x / y };\n";

    #[test]
    fn exports_canonical_conditional_comparison_input() {
        let bundle = export_source(CLAMP_POSITIVE).unwrap();
        assert_eq!(
            String::from_utf8(bundle.solver_input).unwrap(),
            "(set-logic QF_BV)\n(declare-fun input_0 () (_ BitVec 64))\n(assert (and true (not (bvsge (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 input_0) #x0000000000000000))))\n(check-sat)\n"
        );
        let manifest: serde_json::Value = serde_json::from_slice(&bundle.manifest).unwrap();
        assert_eq!(manifest["schema_version"], MANIFEST_SCHEMA);
        assert_eq!(manifest["source_profile"], PROFILE);
        assert_eq!(manifest["solver_logic"], SOLVER_LOGIC);
        let contract: serde_json::Value =
            serde_json::from_slice(&bundle.semantic_contract).unwrap();
        assert_eq!(contract["schema_version"], CONTRACT_SCHEMA);
        assert_eq!(
            contract["numeric_semantics"]["solver_integer"],
            "bitvector_64"
        );
    }

    #[test]
    fn p2_addition_uses_wrapping_bitvector_encoding_without_definedness() {
        let source = "atom add_one(x: i64) -> i64\nrequires: true;\nensures: result > x;\nbody: { x + 1 };\n";
        let bundle = export_source(source).unwrap();
        assert_eq!(
            String::from_utf8(bundle.solver_input).unwrap(),
            "(set-logic QF_BV)\n(declare-fun input_0 () (_ BitVec 64))\n(assert (and true (not (bvsgt (bvadd input_0 #x0000000000000001) input_0))))\n(check-sat)\n"
        );
        let manifest: serde_json::Value = serde_json::from_slice(&bundle.manifest).unwrap();
        let contract: serde_json::Value =
            serde_json::from_slice(&bundle.semantic_contract).unwrap();
        assert_eq!(manifest["source_profile"], P2_PROFILE);
        assert_eq!(
            manifest["exporter"]["configuration_fingerprint"],
            "be6b9aad0cde9e5da8661b9945dc37333e0db7e39087c56b84edb38a473c5160"
        );
        assert_eq!(manifest["integer_model"], "wrapping_i64");
        assert_eq!(manifest["solver_logic"], "QF_BV");
        assert_eq!(manifest["canonicalization"], CANONICALIZATION);
        assert_eq!(contract["profile"], P2_PROFILE);
        assert_eq!(
            contract["numeric_semantics"]["arithmetic"],
            "wrapping_bitvector_64"
        );
        assert_eq!(
            contract["numeric_semantics"]["division"],
            "signed_truncating_bitvector_64_definedness_obligation"
        );
        assert_eq!(
            contract["transformation"]["relation"],
            "requires_and_negated_definedness_and_postcondition_after_result_substitution"
        );
    }

    #[test]
    fn p2_division_has_one_definedness_obligation_and_pinned_identity() {
        let bundle = export_source(P2_DIVISION).unwrap();
        let definedness = "(and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff))))";
        let expected = format!(
            "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(assert (and (not (= input_1 #x0000000000000000)) (not (and {definedness} (= (bvsdiv input_0 input_1) input_0)))))\n\
(check-sat)\n"
        );
        assert_eq!(String::from_utf8(bundle.solver_input).unwrap(), expected);
        let contract: serde_json::Value =
            serde_json::from_slice(&bundle.semantic_contract).unwrap();
        assert_eq!(
            contract["specification_sha256"],
            "f25d58c0d56572ca207670e067f3d63f78e2b3a14f8d9057dbfd1fb2f7a13566"
        );
        assert_eq!(
            contract["digest_algorithms"]["specification_identity"],
            P2_SPECIFICATION_IDENTITY
        );
        assert_eq!(
            contract["assumptions"],
            serde_json::json!([
                "inputs_range_over_all_signed_bitvector_64_values",
                "validator_implementation_and_runtime_remain_host_trusted_computing_base",
                "requires_clause_is_a_trusted_caller_precondition"
            ])
        );
    }

    #[test]
    fn p2_branch_definedness_is_guarded() {
        let source = "atom guarded_divide(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if x > 0 { x / y } else { 0 } };\n";
        let bundle = export_source(source).unwrap();
        let condition = "(bvsgt input_0 #x0000000000000000)";
        let definedness = format!(
            "(=> {condition} (and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff)))))"
        );
        let expected = format!(
            "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(assert (and true (not (and {definedness} (= (ite {condition} (bvsdiv input_0 input_1) #x0000000000000000) input_0)))))\n\
(check-sat)\n"
        );
        assert_eq!(String::from_utf8(bundle.solver_input).unwrap(), expected);
    }

    #[test]
    fn p2_nested_branch_definedness_uses_outermost_first_guards() {
        let source = "atom nested_divide(x: i64, y: i64, z: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if x > 0 { if y > 0 { x / z } else { 0 } } else { 0 } };\n";
        let bundle = export_source(source).unwrap();
        let outer = "(bvsgt input_0 #x0000000000000000)";
        let inner = "(bvsgt input_1 #x0000000000000000)";
        let definedness = format!(
            "(=> (and {outer} {inner}) (and (not (= input_2 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_2 #xffffffffffffffff)))))"
        );
        let body = format!(
            "(ite {outer} (ite {inner} (bvsdiv input_0 input_2) #x0000000000000000) #x0000000000000000)"
        );
        let expected = format!(
            "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(declare-fun input_2 () (_ BitVec 64))\n\
(assert (and true (not (and {definedness} (= {body} input_0)))))\n\
(check-sat)\n"
        );
        assert_eq!(String::from_utf8(bundle.solver_input).unwrap(), expected);
    }

    #[test]
    fn p2_remainder_uses_signed_remainder_and_conservative_definedness() {
        let source = "atom remainder(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x % y };\n";
        let bundle = export_source(source).unwrap();
        let definedness = "(and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff))))";
        let expected = format!(
            "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(assert (and true (not (and {definedness} (= (bvsrem input_0 input_1) input_0)))))\n\
(check-sat)\n"
        );
        assert_eq!(String::from_utf8(bundle.solver_input).unwrap(), expected);
    }

    #[test]
    fn p2_definedness_is_postorder_left_to_right_and_independent_of_result_uses() {
        let source = "atom order_divisions(x: i64, y: i64, z: i64) -> i64\nrequires: 0 <= x < y;\nensures: (result == result) && (result == x);\nbody: { x / y + y / z };\n";
        let bundle = export_source(source).unwrap();
        let first = "(and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff))))";
        let second = "(and (not (= input_2 #x0000000000000000)) (not (and (= input_1 #x8000000000000000) (= input_2 #xffffffffffffffff))))";
        let body = "(bvadd (bvsdiv input_0 input_1) (bvsdiv input_1 input_2))";
        let expected = format!(
            "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(declare-fun input_2 () (_ BitVec 64))\n\
(assert (and (and (bvsle #x0000000000000000 input_0) (bvslt input_0 input_1)) (not (and {first} {second} (and (= {body} {body}) (= {body} input_0))))))\n\
(check-sat)\n"
        );
        assert_eq!(String::from_utf8(bundle.solver_input).unwrap(), expected);
    }

    #[test]
    fn p2_repeated_result_substitution_counts_against_emitted_node_limit() {
        fn balanced_and(terms: &[&str]) -> String {
            if terms.len() == 1 {
                return terms[0].to_owned();
            }
            let mid = terms.len() / 2;
            format!(
                "({} && {})",
                balanced_and(&terms[..mid]),
                balanced_and(&terms[mid..])
            )
        }

        let condition = vec!["x > 0"; 20].join(" && ");
        let body = format!("if {condition} {{ x + 1 }} else {{ 0 }}");
        let one_result = format!(
            "atom bounded(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: {{ {body} }};\n"
        );
        assert!(export_source(&one_result).is_ok());

        let result_terms = vec!["result == x"; 50];
        let ensures = balanced_and(&result_terms);
        let many_results = format!(
            "atom bounded(x: i64) -> i64\nrequires: true;\nensures: {ensures};\nbody: {{ {body} }};\n"
        );
        assert!(matches!(
            export_source(&many_results),
            Err(CorrespondenceExportError::UnsupportedSource)
        ));
    }

    #[test]
    fn p2_arithmetic_precedence_and_associativity_match_core() {
        let cases = [
            (
                "atom precedence(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x + y * 2 };\n",
                "(bvadd input_0 (bvmul input_1 #x0000000000000002))",
            ),
            (
                "atom left_subtract(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x - y - 1 };\n",
                "(bvsub (bvsub input_0 input_1) #x0000000000000001)",
            ),
        ];
        for (source, body) in cases {
            let bundle = export_source(source).unwrap();
            let input = String::from_utf8(bundle.solver_input).unwrap();
            assert_eq!(
                input,
                format!(
                    "(set-logic QF_BV)\n\
(declare-fun input_0 () (_ BitVec 64))\n\
(declare-fun input_1 () (_ BitVec 64))\n\
(assert (and true (not (= {body} input_0))))\n\
(check-sat)\n"
                )
            );
        }
    }

    #[test]
    fn p2_rejects_unary_minus_on_non_literals_but_keeps_subtracting_a_negative_literal() {
        let unsupported = [
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { -x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { -(x) };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if -x > 0 { x } else { 0 } };\n",
        ];
        for source in unsupported {
            assert!(matches!(
                export_source(source),
                Err(CorrespondenceExportError::UnsupportedSource)
            ));
        }

        let source = "atom subtract_negative(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x - -1 };\n";
        let bundle = export_source(source).unwrap();
        assert!(String::from_utf8(bundle.solver_input)
            .unwrap()
            .contains("(bvsub input_0 #xffffffffffffffff)"));
    }

    #[test]
    fn p2_rejects_arithmetic_in_contracts_and_division_in_conditions() {
        let cases = [
            "atom f(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if x / y > 0 { x } else { 0 } };\n",
            "atom f(x: i64) -> i64\nrequires: x + 1 > 0;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x + 1;\nbody: { x + 1 };\n",
            "atom f(x: i64) -> i64\nrequires: result > 0;\nensures: result == x;\nbody: { x };\n",
        ];
        for source in cases {
            assert!(matches!(
                export_source(source),
                Err(CorrespondenceExportError::UnsupportedSource)
            ));
        }
    }

    #[test]
    fn p2_rejects_literal_false_requires_but_does_not_check_satisfiability() {
        let literal_false_cases = [
            "atom false_precondition(x: i64) -> i64\nrequires: false;\nensures: result == x;\nbody: { x };\n",
            "atom false_precondition(x: i64) -> i64\nrequires: (false);\nensures: result == x;\nbody: { x };\n",
        ];
        for source in literal_false_cases {
            assert!(matches!(
                export_source(source),
                Err(CorrespondenceExportError::UnsupportedSource)
            ));
        }

        let semantically_unsatisfiable =
            "atom unsatisfiable_precondition(x: i64) -> i64\nrequires: x > 0 && x <= 0;\nensures: result == x;\nbody: { x };\n";
        assert!(export_source(semantically_unsatisfiable).is_ok());
    }

    #[test]
    fn p2_conditions_allow_addition_subtraction_and_multiplication() {
        let source = "atom condition_arithmetic(x: i64, y: i64) -> i64\nrequires: !(x < y);\nensures: result == x;\nbody: { if x + y * 2 > 0 { x } else { 0 } };\n";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains(
            "(ite (bvsgt (bvadd input_0 (bvmul input_1 #x0000000000000002)) #x0000000000000000) input_0 #x0000000000000000)"
        ));
        assert!(input.contains("(and (not (bvslt input_0 input_1))"));
    }

    #[test]
    fn p2_exports_are_deterministic_and_v1_admissible_sources_stay_v1() {
        let first = export_source(P2_DIVISION).unwrap();
        let second = export_source(P2_DIVISION).unwrap();
        assert_eq!(first.manifest, second.manifest);
        assert_eq!(first.semantic_contract, second.semantic_contract);
        assert_eq!(first.solver_input, second.solver_input);

        let v1 = export_source(CLAMP_POSITIVE).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&v1.manifest).unwrap();
        let contract: serde_json::Value = serde_json::from_slice(&v1.semantic_contract).unwrap();
        assert_eq!(manifest["source_profile"], PROFILE);
        assert_eq!(contract["profile"], PROFILE);
    }

    #[test]
    fn export_is_deterministic() {
        let first = export_source(CLAMP_POSITIVE).unwrap();
        let second = export_source(CLAMP_POSITIVE).unwrap();
        assert_eq!(first.manifest, second.manifest);
        assert_eq!(first.semantic_contract, second.semantic_contract);
        assert_eq!(first.solver_input, second.solver_input);
    }

    #[test]
    fn negative_literals_are_two_complement_constants() {
        let source = "atom negative_constant(x: i64) -> i64\nrequires: true;\nensures: result == -1;\nbody: { -1 };\n";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("#xffffffffffffffff"));
    }

    #[test]
    fn implication_and_boolean_connectives_have_fixed_encoding() {
        let source = include_str!("../../tests/fixtures/semantic_contract_clamp.mm");
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(and (=> (bvslt input_0 #x0000000000000000) (= (ite"));
        assert!(input.contains("(=> (bvsge input_0 #x0000000000000000) (= (ite"));
    }

    #[test]
    fn specification_identity_uses_sorted_canonical_json_bytes() {
        let source = "atom order_sensitive(z: i64, a: i64) -> i64
requires: true;
ensures: result == a;
body: { a };
";
        let mut items = parse_module_checked(source).unwrap();
        let Some(Item::Atom(atom)) = items.pop() else {
            panic!()
        };
        let bytes = specification_identity_bytes(&atom).unwrap();
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            r#"{"ensures":"result == a","params":[{"name":"z","type":"i64"},{"name":"a","type":"i64"}],"profile":"mumei.pure-i64-comparison/v1","requires":"true","return_type":"i64"}"#
        );
    }

    #[test]
    fn unicode_identifier_identity_uses_direct_utf8_json() {
        let source = "atom identity(変数: i64) -> i64
requires: true;
ensures: result == 変数;
body: { 変数 };
";
        let bundle = export_source(source).unwrap();
        let contract: serde_json::Value =
            serde_json::from_slice(&bundle.semantic_contract).unwrap();
        assert_eq!(
            contract["specification_sha256"],
            "43be0e74798871be7062e917d36c57005cc2724e59a1be16edbce12b5634f5b6"
        );
    }

    #[test]
    fn unbraced_single_expression_body_is_supported() {
        let source = "atom identity(x: i64) -> i64
requires: true;
ensures: result == x;
body: x;
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(assert (and true (not (= input_0 input_0))))"));
    }

    #[test]
    fn documented_boolean_precedence_and_implication_associativity_are_fixed() {
        let source = "atom precedence(x: i64) -> i64
requires: true;
ensures: x < 1 => x < 2 => x < 3 || x < 4 && x < 5;
body: { x };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains(
            "(=> (=> (bvslt input_0 #x0000000000000001) (bvslt input_0 #x0000000000000002)) (or (bvslt input_0 #x0000000000000003) (and (bvslt input_0 #x0000000000000004) (bvslt input_0 #x0000000000000005))))"
        ));
    }

    #[test]
    fn zero_parameter_input_has_no_declarations() {
        let source = "atom zero() -> i64
requires: true;
ensures: result == 0;
body: { 0 };
";
        let bundle = export_source(source).unwrap();
        assert_eq!(
            String::from_utf8(bundle.solver_input).unwrap(),
            "(set-logic QF_BV)
(assert (and true (not (= #x0000000000000000 #x0000000000000000))))
(check-sat)
"
        );
    }

    #[test]
    fn comparison_polarity_mapping_is_fixed() {
        let source = "atom polarity(x: i64) -> i64
requires: true;
ensures: (((((result == x) && (result != x)) && (result < x)) && (result <= x)) && (result > x)) && (result >= x);
body: { x };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        for needle in [
            "(= input_0 input_0)",
            "(not (= input_0 input_0))",
            "(bvslt input_0 input_0)",
            "(bvsle input_0 input_0)",
            "(bvsgt input_0 input_0)",
            "(bvsge input_0 input_0)",
        ] {
            assert!(input.contains(needle), "{needle}");
        }
    }

    #[test]
    fn comparison_chains_use_parser_conjunction_before_encoding() {
        let source = "atom small_positive(x: i64) -> i64
requires: true;
ensures: 0 <= result < 10;
body: { x };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains(
            "(and (bvsle #x0000000000000000 input_0) (bvslt input_0 #x000000000000000a))"
        ));
    }

    #[test]
    fn parenthesized_result_is_substituted() {
        let source = "atom identity(x: i64) -> i64
requires: true;
ensures: (result) == x;
body: { x };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(assert (and true (not (= input_0 input_0))))"));
    }

    #[test]
    fn parser_desugared_logical_not_has_fixed_encoding() {
        let source = "atom positive_or_zero(x: i64) -> i64
requires: true;
ensures: result >= 0;
body: { if !(x < 0) { x } else { 0 } };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(ite (not (bvslt input_0 #x0000000000000000))"));
    }

    #[test]
    fn implementation_body_is_admitted_even_when_result_is_unused() {
        for body in ["{ x - x }", "{ if x < 0 0 else { x } }"] {
            let source = format!(
                "atom unused_result(x: i64) -> i64
requires: true;
ensures: true;
body: {body};
"
            );
            assert!(matches!(
                export_source_v1(&source),
                Err(CorrespondenceExportError::UnsupportedSource)
            ));
        }

        let valid = "atom unused_result(x: i64) -> i64
requires: true;
ensures: true;
body: { x };
";
        let bundle = export_source_v1(valid).unwrap();
        assert_eq!(
            String::from_utf8(bundle.solver_input).unwrap(),
            "(set-logic QF_BV)
(declare-fun input_0 () (_ BitVec 64))
(assert (and true (not true)))
(check-sat)
"
        );
    }

    #[test]
    fn implementation_branch_conditions_may_compare_nested_conditionals() {
        let source = "atom nested_condition(x: i64) -> i64
requires: true;
ensures: result >= 0;
body: { if (if x < 0 { 0 } else { 1 }) < 2 { if x < 0 { 0 } else { x } } else { 0 } };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains(
            "(ite (bvslt (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 #x0000000000000001) #x0000000000000002)"
        ));
    }

    #[test]
    fn parenthesized_conditional_allows_branch_terminators() {
        let source = "atom parenthesized(x: i64) -> i64
requires: true;
ensures: result >= 0;
body: { (if x < 0 { 0; } else { x; }) };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(ite (bvslt input_0 #x0000000000000000)"));
    }

    #[test]
    fn excessive_lexical_nesting_fails_before_parser_recursion() {
        let nested = format!("{}x{}", "(".repeat(80), ")".repeat(80));
        let source = format!(
            "atom identity(x: i64) -> i64
requires: true;
ensures: result == x;
body: {{ {nested} }};
"
        );
        assert!(matches!(
            export_source(&source),
            Err(CorrespondenceExportError::UnsupportedSource)
        ));
    }

    #[test]
    fn documented_clause_order_and_trailing_parameter_comma_are_supported() {
        let source = "atom identity(x: i64,) -> i64
ensures: result == x;
requires: true;
body: { x };
";
        let bundle = export_source(source).unwrap();
        let input = String::from_utf8(bundle.solver_input).unwrap();
        assert!(input.contains("(assert (and true (not (= input_0 input_0))))"));
    }

    #[test]
    fn rejects_unsupported_or_ambiguous_sources() {
        let cases = [
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x + 1;\nbody: { x + 1 };\n",
            "atom f(x: i64) -> i64\nrequires: x + 1 >= 0;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: result >= 0;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64, x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom @(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom true(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(@: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(true: i64) -> i64\nrequires: true;\nensures: result == true;\nbody: { true };\n",
            "atom f(if: i64) -> i64\nrequires: true;\nensures: result == if;\nbody: { if };\n",
            "atom f(result: i64) -> i64\nrequires: true;\nensures: result == result;\nbody: { result };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\natom g(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { { x } };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if x < 0 0 else { x } };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x garbage;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x }\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { (x;) };\n",
            "atom f(x: i64) -> i64\nrequires: true;;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;;\nbody: { x };\n",
            "atom f(x: i64) -> i64\n;requires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64,, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(, x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64,,) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;,\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;,\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\n:\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { 1.0 };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == - 1;\nbody: { - 1 };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { \"x\" };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\neffects: [];\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == (if x < 0 { 0 } else { x });\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: if x < 0 { false } else { true };\nbody: { x };\n",
            "atom f(x: i64) -> i64\nensures: result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x };\neffect IO;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: );\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: ((x;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (x));\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { (; };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { ); };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { ( } );\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: if x < 0 { 0\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x } };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: (result == x;\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x);\nbody: { x };\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: );\nbody: { x };\n",
        ];
        for source in cases {
            assert!(
                matches!(
                    export_source(source),
                    Err(CorrespondenceExportError::UnsupportedSource)
                ),
                "{source}"
            );
        }
    }
}
