// =============================================================================
// Top-level item parsing (token-based recursive descent -- no regex)
// =============================================================================

use crate::ast::TypeRef;
use crate::parser::{
    Atom, CapabilityDef, ClauseKind, ClauseLabel, ClauseMode, ClauseTrustMode, CoverClause, Effect,
    EffectDef, EffectDefParam, EffectParam, EnumDef, EnumVariant, Expr, ExternBlock, ExternFn,
    ImplBlock, ImplDef, ImportDecl, Item, Param, Pattern, Quantifier, QuantifierType, RefinedType,
    ResourceDef, ResourceField, ResourceMode, Span, Stmt, StructDef, StructField, TraitDef,
    TraitMethod, TrustLevel, TypeParamBound,
};
use std::collections::HashSet;

use super::expr::parse_expr;
use super::lexer::Lexer;
use super::token::{SpannedToken, Token};
use super::ParseContext;

// ---- Helper functions (preserved from old parser) ----

fn parse_type_params_from_str(input: &str) -> (Vec<String>, usize) {
    if !input.starts_with('<') {
        return (vec![], 0);
    }
    let mut depth = 0;
    let mut end = 0;
    for (i, c) in input.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    if end == 0 {
        return (vec![], 0);
    }
    let inner = &input[1..end];
    let params: Vec<String> = inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    (params, end + 1)
}

pub fn parse_type_ref(input: &str) -> TypeRef {
    let input = input.trim();

    if input.starts_with('(') && input.ends_with(')') {
        let inner = &input[1..input.len() - 1];
        let elements = split_type_args(inner);
        if elements.len() > 1 {
            return TypeRef::generic(
                "tuple",
                elements
                    .iter()
                    .map(|element| parse_type_ref(element))
                    .collect(),
            );
        }
    }

    if input.starts_with('[') && input.ends_with(']') {
        let inner = &input[1..input.len() - 1];
        return TypeRef::array(parse_type_ref(inner));
    }

    if let Some(after_paren) = input.strip_prefix("atom_ref(") {
        let mut depth = 1;
        let mut close_pos = 0;
        for (i, c) in after_paren.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close_pos = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let params_str = &after_paren[..close_pos];
        let param_types: Vec<TypeRef> = if params_str.trim().is_empty() {
            vec![]
        } else {
            split_type_args(params_str)
                .iter()
                .map(|a| parse_type_ref(a))
                .collect()
        };

        let rest = after_paren[close_pos + 1..].trim();
        let (return_type, effect_set) = if let Some(arrow_rest) = rest.strip_prefix("->") {
            let arrow_rest = arrow_rest.trim();
            if let Some(with_pos) = arrow_rest.find(" with ") {
                let return_type_str = &arrow_rest[..with_pos];
                let effect_part = arrow_rest[with_pos + 6..].trim();
                let effects = if effect_part.starts_with('[') && effect_part.ends_with(']') {
                    effect_part[1..effect_part.len() - 1]
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                } else {
                    vec![effect_part.to_string()]
                };
                (parse_type_ref(return_type_str.trim()), Some(effects))
            } else {
                (parse_type_ref(arrow_rest), None)
            }
        } else {
            (TypeRef::simple("i64"), None)
        };

        let mut type_ref = TypeRef::fn_type(param_types, return_type);
        type_ref.effect_set = effect_set;
        return type_ref;
    }

    if let Some(angle_pos) = input.find('<') {
        let name = input[..angle_pos].trim().to_string();
        let inner = if input.ends_with('>') {
            &input[angle_pos + 1..input.len() - 1]
        } else {
            &input[angle_pos + 1..]
        };
        let args = split_type_args(inner);
        let type_args: Vec<TypeRef> = args.iter().map(|a| parse_type_ref(a)).collect();
        TypeRef::generic(&name, type_args)
    } else {
        TypeRef::simple(input)
    }
}

pub fn parse_type_ref_from_ctx(ctx: &mut super::ParseContext) -> TypeRef {
    let mut type_str = String::new();
    if ctx.peek() == &Token::LBracket {
        type_str.push('[');
        ctx.advance();
        let mut depth = 1;
        while depth > 0 && ctx.peek() != &Token::Eof {
            match ctx.peek().clone() {
                Token::LBracket => {
                    depth += 1;
                    type_str.push('[');
                    ctx.advance();
                }
                Token::RBracket => {
                    depth -= 1;
                    type_str.push(']');
                    ctx.advance();
                    if depth == 0 {
                        break;
                    }
                }
                ref tok => {
                    type_str.push_str(&format!("{}", tok));
                    ctx.advance();
                }
            }
        }
        return parse_type_ref(&type_str);
    }
    match ctx.peek().clone() {
        Token::Ident(s) => {
            type_str.push_str(&s);
            ctx.advance();
        }
        ref tok => {
            let name = format!("{}", tok);
            if name.chars().next().is_some_and(|c| c.is_alphabetic()) {
                type_str.push_str(&name);
                ctx.advance();
            }
        }
    }
    if ctx.peek() == &Token::LParen {
        type_str.push('(');
        ctx.advance();
        let mut depth = 1;
        while depth > 0 && ctx.peek() != &Token::Eof {
            match ctx.peek().clone() {
                Token::LParen => {
                    depth += 1;
                    type_str.push('(');
                    ctx.advance();
                }
                Token::RParen => {
                    depth -= 1;
                    type_str.push(')');
                    ctx.advance();
                }
                Token::Comma => {
                    type_str.push_str(", ");
                    ctx.advance();
                }
                ref tok => {
                    type_str.push_str(&format!("{}", tok));
                    ctx.advance();
                }
            }
        }
        return parse_type_ref(&type_str);
    }
    if ctx.peek() == &Token::Lt {
        type_str.push('<');
        ctx.advance();
        let mut depth = 1;
        while depth > 0 && ctx.peek() != &Token::Eof {
            match ctx.peek().clone() {
                Token::Lt => {
                    depth += 1;
                    type_str.push('<');
                    ctx.advance();
                }
                Token::Gt => {
                    depth -= 1;
                    type_str.push('>');
                    ctx.advance();
                }
                // The lexer merges `>>`/`<<` into shift tokens, so nested
                // generics such as `[]<[]<i64>>` arrive as a single token here.
                Token::Shr => {
                    if depth >= 2 {
                        ctx.advance();
                        depth -= 2;
                        type_str.push_str(">>");
                    } else {
                        // Only one level is open: the surplus `>` is put back
                        // so the surrounding grammar rejects it.
                        ctx.split_shr();
                        ctx.advance();
                        depth = 0;
                        type_str.push('>');
                    }
                }
                Token::Shl => {
                    depth += 2;
                    type_str.push_str("<<");
                    ctx.advance();
                }
                Token::Comma => {
                    type_str.push_str(", ");
                    ctx.advance();
                }
                ref tok => {
                    type_str.push_str(&format!("{}", tok));
                    ctx.advance();
                }
            }
        }
    }
    parse_type_ref(&type_str)
}

fn split_type_args(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut angle_depth = 0;
    let mut paren_depth = 0;
    let mut current = String::new();
    for c in input.chars() {
        match c {
            '<' => {
                angle_depth += 1;
                current.push(c);
            }
            '>' => {
                angle_depth -= 1;
                current.push(c);
            }
            '(' => {
                paren_depth += 1;
                current.push(c);
            }
            ')' => {
                paren_depth -= 1;
                current.push(c);
            }
            ',' if angle_depth == 0 && paren_depth == 0 => {
                let trimmed = current.trim().to_string();
                if !trimmed.is_empty() {
                    result.push(trimmed);
                }
                current.clear();
            }
            _ => {
                current.push(c);
            }
        }
    }
    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        result.push(trimmed);
    }
    result
}

fn parse_type_params_with_bounds(input: &str) -> (Vec<String>, Vec<TypeParamBound>) {
    let (raw_params, _) = parse_type_params_from_str(input);
    let mut type_params = Vec::new();
    let mut bounds = Vec::new();
    for raw in &raw_params {
        if let Some((param, bound_str)) = raw.split_once(':') {
            let param = param.trim().to_string();
            let param_bounds: Vec<String> = bound_str
                .split('+')
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty())
                .collect();
            bounds.push(TypeParamBound {
                param: param.clone(),
                bounds: param_bounds,
            });
            type_params.push(param);
        } else {
            type_params.push(raw.trim().to_string());
        }
    }
    (type_params, bounds)
}

fn split_variants(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut depth = 0;
    let mut current = String::new();
    for c in input.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(c);
            }
            ',' if depth == 0 => {
                let trimmed = current.trim().to_string();
                if !trimmed.is_empty() {
                    result.push(trimmed);
                }
                current.clear();
            }
            _ => {
                current.push(c);
            }
        }
    }
    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        result.push(trimmed);
    }
    result
}

fn split_params(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut depth = 0;
    // Angle brackets only appear in type-argument lists inside a
    // parameter (`p: Duo<i64, bool>`) — parameter entries carry no
    // expressions, so `<`/`>` never mean comparison here. The `>`
    // decrement saturates at 0 so a `->` in a function type
    // (`atom_ref(i64) -> i64`) cannot push the depth negative.
    let mut angle_depth = 0i32;
    let mut current = String::new();
    for c in input.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(c);
            }
            '<' => {
                angle_depth += 1;
                current.push(c);
            }
            '>' => {
                if angle_depth > 0 {
                    angle_depth -= 1;
                }
                current.push(c);
            }
            ',' if depth == 0 && angle_depth == 0 => {
                let trimmed = current.trim().to_string();
                if !trimmed.is_empty() {
                    result.push(trimmed);
                }
                current.clear();
            }
            _ => {
                current.push(c);
            }
        }
    }
    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        result.push(trimmed);
    }
    result
}

fn parse_effect_list(input: &str) -> Vec<Effect> {
    let mut effects = Vec::new();
    let input = input.trim();
    if input.is_empty() {
        return effects;
    }
    let mut depth = 0;
    let mut current_start = 0;
    for (byte_idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                let token = input[current_start..byte_idx].trim();
                if !token.is_empty() {
                    effects.push(parse_single_effect(token));
                }
                current_start = byte_idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let token = input[current_start..].trim();
    if !token.is_empty() {
        effects.push(parse_single_effect(token));
    }
    effects
}

fn parse_single_effect(input: &str) -> Effect {
    let input = input.trim();
    // Plan 6: Detect negated effects (e.g., `!IO`)
    let (negated, input) = if let Some(stripped) = input.strip_prefix('!') {
        (true, stripped.trim())
    } else {
        (false, input)
    };
    if let Some(paren_start) = input.find('(') {
        let name = input[..paren_start].trim().to_string();
        let paren_end = input.rfind(')').unwrap_or(input.len());
        let params_str = &input[paren_start + 1..paren_end];
        let params = parse_effect_params(params_str);
        Effect {
            name,
            params,
            span: Span::default(),
            negated,
        }
    } else {
        Effect {
            name: input.to_string(),
            params: vec![],
            span: Span::default(),
            negated,
        }
    }
}

fn parse_effect_params(input: &str) -> Vec<EffectParam> {
    let mut params = Vec::new();
    let mut in_quote = false;
    let mut escaped = false;
    let mut current_start = 0;
    for (byte_idx, ch) in input.char_indices() {
        if in_quote && escaped {
            escaped = false;
            continue;
        }
        if in_quote && ch == '\\' {
            escaped = true;
            continue;
        }
        match ch {
            '"' => in_quote = !in_quote,
            ',' if !in_quote => {
                let part = input[current_start..byte_idx].trim();
                if !part.is_empty() {
                    params.push(parse_single_effect_param(part));
                }
                current_start = byte_idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let part = input[current_start..].trim();
    if !part.is_empty() {
        params.push(parse_single_effect_param(part));
    }
    params
}

fn parse_single_effect_param(part: &str) -> EffectParam {
    if part.starts_with('"') && part.ends_with('"') {
        // Checked module lexing rejects unknown escapes before this point, so
        // the raw-slice fallback only serves tolerant legacy parse callers.
        let value = crate::parser::lexer::decode_string_literal_source(part)
            .unwrap_or_else(|_| part[1..part.len() - 1].to_string());
        EffectParam {
            value,
            refinement: None,
            is_constant: true,
        }
    } else if part.starts_with('\'') && part.ends_with('\'') {
        EffectParam {
            value: part[1..part.len() - 1].to_string(),
            refinement: None,
            is_constant: true,
        }
    } else {
        EffectParam {
            value: part.to_string(),
            refinement: None,
            is_constant: false,
        }
    }
}

// =============================================================================
// Token-based helpers
// =============================================================================

fn span_from_token(tok: &SpannedToken) -> Span {
    Span::new("", tok.line, tok.col, tok.len)
}

/// Append a token's text to a string with smart spacing:
/// no space before `)`, `,`, `;`, `:`, `.`, `]`
/// no space after `(`, `.`, `[`
fn append_token(text: &mut String, tok: &Token) {
    let no_leading_space = matches!(
        tok,
        Token::RParen
            | Token::Comma
            | Token::Semicolon
            | Token::Colon
            | Token::RBrace
            | Token::RBracket
            | Token::Dot
            | Token::LParen
            | Token::LBracket
    );
    let after_no_space = text.ends_with('(') || text.ends_with('.') || text.ends_with('[');
    if !text.is_empty() && !no_leading_space && !after_no_space {
        text.push(' ');
    }
    match tok {
        Token::StringLit(s) => {
            text.push('"');
            text.push_str(&crate::parser::token::escape_string_content(s));
            text.push('"');
        }
        other => text.push_str(&format!("{}", other)),
    }
}

/// Recognise a struct-body `invariant: <expr>` clause and return `<expr>`.
/// Returns `None` for ordinary field declarations.
fn struct_invariant_clause(clause: &str) -> Option<String> {
    let rest = clause.strip_prefix("invariant")?;
    if !rest.starts_with(|c: char| c == ':' || c.is_whitespace()) {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(':').unwrap_or(rest).trim();
    if rest.is_empty() {
        return None;
    }
    Some(rest.to_string())
}

/// Split a struct body on the commas that separate its clauses, leaving
/// commas nested in `()`, `[]`, `{}` or string literals alone
/// (`invariant: within(self.lo, self.hi)`). Angle brackets cannot be
/// tracked during the split because `<`/`>` are comparison operators
/// inside invariants; instead a `name: Type` fragment whose type text is
/// left with unbalanced `<`/`>` is rejoined with the following fragment
/// (`inner: Duo<i64` + `bool>` → `inner: Duo<i64, bool>`).
fn split_struct_clauses(body: &str) -> Vec<String> {
    let mut fragments = Vec::new();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut start = 0usize;
    for (idx, ch) in body.char_indices() {
        match ch {
            '"' => in_string = !in_string,
            _ if in_string => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth <= 0 => {
                fragments.push(&body[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    fragments.push(&body[start..]);

    let mut clauses: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for fragment in fragments {
        match pending.take() {
            Some(mut acc) => {
                acc.push(',');
                acc.push_str(fragment);
                if field_clause_angle_open(&acc) {
                    pending = Some(acc);
                } else {
                    clauses.push(acc);
                }
            }
            None => {
                if field_clause_angle_open(fragment) {
                    pending = Some(fragment.to_string());
                } else {
                    clauses.push(fragment.to_string());
                }
            }
        }
    }
    if let Some(acc) = pending {
        clauses.push(acc);
    }
    clauses
}

/// Whether a clause is a `name: Type` field declaration whose type text
/// still has an unclosed `<` — the fragment ended inside the type's
/// argument list and must be joined with the next one. `invariant`
/// clauses are expressions where `<`/`>` are comparisons and keep the
/// previous split behavior.
fn field_clause_angle_open(fragment: &str) -> bool {
    let trimmed = fragment.trim_start();
    if struct_invariant_clause(trimmed).is_some() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let mut ident_len = 0usize;
    while ident_len < bytes.len()
        && (bytes[ident_len].is_ascii_alphanumeric() || bytes[ident_len] == b'_')
    {
        ident_len += 1;
    }
    if ident_len == 0 {
        return false;
    }
    if !trimmed[ident_len..].trim_start().starts_with(':') {
        return false;
    }
    // Only the type text admits `<`/`>` as type-argument brackets; in a
    // `where` constraint they are comparisons (`x: i64 where v < 10`).
    // The type ends at the first `where` word outside string literals.
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut in_string = false;
    let mut escaped = false;
    let mut type_end = trimmed.len();
    for i in 0..bytes.len() {
        let b = bytes[i];
        if in_string && escaped {
            escaped = false;
            continue;
        }
        match b {
            b'"' => in_string = !in_string,
            b'\\' if in_string => escaped = true,
            b'w' if !in_string
                && trimmed[i..].starts_with("where")
                && (i == 0 || !is_ident(bytes[i - 1]))
                && bytes.get(i + 5).is_none_or(|&b| !is_ident(b)) =>
            {
                type_end = i;
                break;
            }
            _ => {}
        }
    }
    let mut depth = 0i32;
    for c in trimmed[..type_end].chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

fn collect_until_semicolon(ctx: &mut ParseContext) -> String {
    collect_until_semicolon_or(ctx, |_| false)
}

fn starts_atom_clause(ctx: &ParseContext) -> bool {
    if follows_lambda_parameter_separator(ctx) {
        return false;
    }
    let colon_at = |offset| ctx.peek_at(offset) == Some(&Token::Colon);
    match ctx.peek() {
        Token::Requires | Token::Ensures => {
            let mut offset = 1;
            if matches!(ctx.peek_at(offset), Some(Token::Ident(_))) {
                offset += 1;
            }
            if matches!(ctx.peek_at(offset), Some(Token::StringLit(_))) {
                offset += 1;
            }
            colon_at(offset)
        }
        Token::Ident(name) if name == "cover" => {
            colon_at(1) || matches!(ctx.peek_at(1), Some(Token::StringLit(_))) && colon_at(2)
        }
        Token::Ident(name) if name == "effect_pre" || name == "effect_post" => colon_at(1),
        Token::Contract => {
            ctx.peek_at(1) == Some(&Token::LParen)
                && ctx.peek_at(2).is_some_and(is_clause_argument)
                && ctx.peek_at(3) == Some(&Token::RParen)
                && colon_at(4)
        }
        Token::Consume => {
            ctx.peek_at(1).is_some_and(is_clause_argument)
                && matches!(ctx.peek_at(2), Some(Token::Comma | Token::Semicolon))
        }
        Token::Body
        | Token::Resources
        | Token::Semantics
        | Token::MaxUnroll
        | Token::StrBound
        | Token::Invariant
        | Token::Decreases
        | Token::Effects => colon_at(1),
        _ => false,
    }
}

fn is_clause_argument(token: &Token) -> bool {
    matches!(token, Token::Ident(_)) || token.is_word_like()
}

fn follows_lambda_parameter_separator(ctx: &ParseContext) -> bool {
    matches!(
        ctx.pos().checked_sub(1).map(|i| &ctx.tokens_ref()[i].token),
        Some(Token::Bar | Token::Comma)
    )
}

fn collect_atom_clause(ctx: &mut ParseContext) -> String {
    collect_until_semicolon_or(ctx, starts_atom_clause)
}

fn collect_callback_clause(ctx: &mut ParseContext) -> String {
    let start = ctx.pos();
    let starts_with_callback_condition = matches!(ctx.peek(), Token::Requires | Token::Ensures)
        && ctx.peek_at(1) == Some(&Token::Colon);
    collect_until_semicolon_or(ctx, |ctx| {
        !(starts_with_callback_condition && ctx.pos() == start) && starts_atom_clause(ctx)
    })
}

fn collect_until_semicolon_or(
    ctx: &mut ParseContext,
    starts_next_clause: impl Fn(&ParseContext) -> bool,
) -> String {
    let mut text = String::new();
    let mut depth_brace = 0i32;
    let mut depth_paren = 0i32;
    let mut depth_bracket = 0i32;
    loop {
        if ctx.peek() == &Token::Eof {
            break;
        }
        if depth_brace == 0 && depth_paren == 0 && depth_bracket == 0 {
            if ctx.peek() == &Token::Semicolon {
                break;
            }
            if ctx.checked && starts_next_clause(ctx) {
                let next = &ctx.tokens_ref()[ctx.pos()];
                ctx.syntax_failure(format!(
                    "preceding clause is missing its terminating `;` before `{}` at {}:{} — a `//` line comment may have consumed it",
                    next.token, next.line, next.col
                ));
                break;
            }
        }
        let tok = ctx.advance().clone();
        match &tok.token {
            Token::LBrace => depth_brace += 1,
            Token::RBrace => depth_brace -= 1,
            Token::LParen => depth_paren += 1,
            Token::RParen => depth_paren -= 1,
            Token::LBracket => depth_bracket += 1,
            Token::RBracket => depth_bracket -= 1,
            _ => {}
        }
        // A clause is a single expression terminated by `;`, so its token
        // stream is always balanced: a negative depth means the collector
        // just consumed a closer that belongs to the *enclosing* grammar —
        // typically the atom's own closing brace — because the terminating
        // semicolon never arrived. The common cause is a `//` line comment
        // inside the clause (mumei has no `//` division operator): it eats
        // the rest of the line, semicolon included. Without this check the
        // collector silently absorbs following atoms' clause text into the
        // corrupted clause, which then verifies — and misattributes any
        // lowering failure — under the wrong atom.
        if depth_brace < 0 || depth_paren < 0 || depth_bracket < 0 {
            ctx.syntax_failure(
                "clause is missing its terminating `;` before the end of the enclosing block — a `//` line comment inside the clause may have consumed it (mumei has no `//` division operator; use `/` for division)"
                    .to_string(),
            );
            break;
        }
        append_token(&mut text, &tok.token);
    }
    text
}

fn collect_brace_body(ctx: &mut ParseContext) -> String {
    let mut text = String::new();
    let mut depth = 0i32;
    loop {
        match ctx.peek() {
            Token::Eof => break,
            Token::RBrace if depth == 0 => break,
            _ => {}
        }
        let tok = ctx.advance().clone();
        match &tok.token {
            Token::LBrace => depth += 1,
            Token::RBrace => depth -= 1,
            _ => {}
        }
        append_token(&mut text, &tok.token);
    }
    text
}

fn collect_braced_block(ctx: &mut ParseContext) -> String {
    if ctx.peek() == &Token::LBrace {
        ctx.advance();
    }
    let body = collect_brace_body(ctx);
    if ctx.peek() == &Token::RBrace {
        ctx.advance();
    }
    body
}

fn parse_type_params_from_ctx(ctx: &mut ParseContext) -> Vec<String> {
    if ctx.peek() != &Token::Lt {
        return vec![];
    }
    let text = collect_angle_brackets(ctx);
    let (params, _) = parse_type_params_from_str(&text);
    params
}

fn collect_angle_brackets(ctx: &mut ParseContext) -> String {
    let mut text = String::new();
    let mut depth = 0;
    loop {
        match ctx.peek() {
            Token::Lt => {
                depth += 1;
                text.push('<');
                ctx.advance();
            }
            Token::Gt => {
                depth -= 1;
                text.push('>');
                ctx.advance();
                if depth == 0 {
                    break;
                }
            }
            // `>>`/`<<` are lexed as shift tokens; inside a generic argument
            // list they close/open two nesting levels. With a single level
            // open the second closer is surplus and is put back into the
            // stream so the surrounding grammar rejects it.
            Token::Shr => {
                if depth >= 2 {
                    ctx.advance();
                    depth -= 2;
                    text.push_str(">>");
                } else {
                    ctx.split_shr();
                    ctx.advance();
                    depth = 0;
                    text.push('>');
                }
                if depth == 0 {
                    break;
                }
            }
            Token::Shl => {
                depth += 2;
                text.push_str("<<");
                ctx.advance();
            }
            Token::Eof => break,
            _ => {
                let tok = ctx.advance();
                text.push_str(&format!("{}", tok.token));
            }
        }
    }
    text
}

fn collect_balanced_parens(ctx: &mut ParseContext) -> String {
    if ctx.peek() != &Token::LParen {
        return String::new();
    }
    ctx.advance();
    let mut text = String::new();
    let mut paren_depth = 1;
    let mut bracket_depth = 0;
    loop {
        match ctx.peek() {
            Token::Eof => break,
            Token::LParen => {
                paren_depth += 1;
                text.push('(');
                ctx.advance();
            }
            Token::RParen => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    ctx.advance();
                    break;
                }
                text.push(')');
                ctx.advance();
            }
            Token::LBracket => {
                bracket_depth += 1;
                if !text.is_empty() && !text.ends_with('(') && !text.ends_with('[') {
                    text.push(' ');
                }
                text.push('[');
                ctx.advance();
            }
            Token::RBracket => {
                bracket_depth -= 1;
                text.push(']');
                ctx.advance();
            }
            _ => {
                let tok = ctx.advance();
                if !text.is_empty()
                    && !text.ends_with('(')
                    && !text.ends_with('[')
                    && !matches!(tok.token, Token::Comma | Token::RParen | Token::RBracket)
                {
                    text.push(' ');
                }
                match &tok.token {
                    Token::StringLit(s) => {
                        text.push('"');
                        text.push_str(&crate::parser::token::escape_string_content(s));
                        text.push('"');
                    }
                    other => text.push_str(&format!("{}", other)),
                }
                let _ = bracket_depth;
            }
        }
    }
    text
}

fn skip_balanced(ctx: &mut ParseContext, open: Token, close: Token) {
    if ctx.peek() != &open {
        return;
    }
    ctx.advance();
    let mut depth = 1;
    while depth > 0 && ctx.peek() != &Token::Eof {
        if *ctx.peek() == open {
            depth += 1;
        } else if *ctx.peek() == close {
            depth -= 1;
        }
        ctx.advance();
    }
}

fn parse_bracket_list(ctx: &mut ParseContext) -> Vec<String> {
    let mut result = Vec::new();
    if ctx.peek() != &Token::LBracket {
        return result;
    }
    ctx.advance();
    while ctx.peek() != &Token::RBracket && ctx.peek() != &Token::Eof {
        let name = ctx.expect_ident();
        result.push(name);
        if ctx.peek() == &Token::Comma {
            ctx.advance();
        }
    }
    ctx.expect(Token::RBracket);
    result
}

fn parse_integer_literal(ctx: &mut ParseContext) -> i64 {
    let negative = if ctx.peek() == &Token::Minus {
        ctx.advance();
        true
    } else {
        false
    };
    if let Token::IntLit(n) = ctx.peek().clone() {
        ctx.advance();
        if negative {
            -n
        } else {
            n
        }
    } else {
        0
    }
}

fn collect_body(ctx: &mut ParseContext) -> String {
    if ctx.peek() == &Token::LBrace {
        let mut text = String::from("{");
        ctx.advance();
        let mut depth = 1;
        while depth > 0 && ctx.peek() != &Token::Eof {
            let tok = ctx.advance().clone();
            match &tok.token {
                Token::LBrace => {
                    depth += 1;
                    text.push_str(" {");
                }
                Token::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        text.push_str(" }");
                        break;
                    }
                    text.push_str(" }");
                }
                other => {
                    append_token(&mut text, other);
                }
            }
        }
        if depth > 0 {
            ctx.syntax_failure("unclosed `{` in `body` clause before end of file".to_string());
        }
        text
    } else {
        let mut text = String::new();
        let mut depth_brace = 0i32;
        let mut depth_paren = 0i32;
        loop {
            if ctx.peek() == &Token::Eof {
                if depth_brace != 0 || depth_paren != 0 {
                    ctx.syntax_failure(
                        "unclosed delimiter in `body` clause before end of file".to_string(),
                    );
                }
                break;
            }
            if depth_brace == 0 && depth_paren == 0 {
                match ctx.peek() {
                    Token::Atom
                    | Token::Struct
                    | Token::Enum
                    | Token::Trait
                    | Token::Impl
                    | Token::Import
                    | Token::Extern
                    | Token::Resource
                    | Token::Effect
                    | Token::Async
                    | Token::Trusted
                    | Token::Unverified
                    | Token::Semicolon
                    | Token::RBrace => break,
                    _ => {}
                }
            }
            let tok = ctx.advance().clone();
            match &tok.token {
                Token::LBrace => depth_brace += 1,
                Token::RBrace => depth_brace -= 1,
                Token::LParen => depth_paren += 1,
                Token::RParen => depth_paren -= 1,
                _ => {}
            }
            if depth_brace < 0 || depth_paren < 0 {
                ctx.syntax_failure("unmatched closing delimiter in `body` clause".to_string());
                break;
            }
            append_token(&mut text, &tok.token);
        }
        text
    }
}

// =============================================================================
// Token-based module parser
// =============================================================================

fn collect_predicate_binders(expr: &Expr, bound: &mut HashSet<String>) {
    fn collect_pattern_binders(pattern: &Pattern, bound: &mut HashSet<String>) {
        match pattern {
            Pattern::Variable(name) => {
                bound.insert(name.clone());
            }
            Pattern::Variant { fields, .. } => {
                for field in fields {
                    collect_pattern_binders(field, bound);
                }
            }
            Pattern::Wildcard | Pattern::Literal(_) => {}
        }
    }

    fn collect_stmt_binders(stmt: &Stmt, bound: &mut HashSet<String>) {
        match stmt {
            Stmt::Let { var, value, .. } => {
                bound.insert(var.clone());
                collect_predicate_binders(value, bound);
            }
            Stmt::Assign { value, .. } => collect_predicate_binders(value, bound),
            Stmt::ArrayStore { index, value, .. } => {
                collect_predicate_binders(index, bound);
                collect_predicate_binders(value, bound);
            }
            Stmt::Block(stmts, _)
            | Stmt::TaskGroup {
                children: stmts, ..
            } => {
                for stmt in stmts {
                    collect_stmt_binders(stmt, bound);
                }
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                collect_predicate_binders(cond, bound);
                collect_predicate_binders(invariant, bound);
                if let Some(decreases) = decreases {
                    collect_predicate_binders(decreases, bound);
                }
                collect_stmt_binders(body, bound);
            }
            Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => {
                collect_stmt_binders(body, bound);
            }
            Stmt::Cancel { .. } => {}
            Stmt::Expr(expr, _) => collect_predicate_binders(expr, bound),
        }
    }

    match expr {
        Expr::Paren(inner) => collect_predicate_binders(inner, bound),
        Expr::Number(_)
        | Expr::Float(_)
        | Expr::StringLit(_)
        | Expr::Variable(_)
        | Expr::AtomRef { .. } => {}
        Expr::ArrayLit(elements) => {
            for element in elements {
                collect_predicate_binders(element, bound);
            }
        }
        Expr::ArrayAccess(_, index) | Expr::Await { expr: index } => {
            collect_predicate_binders(index, bound);
        }
        Expr::BinaryOp(left, _, right) => {
            collect_predicate_binders(left, bound);
            collect_predicate_binders(right, bound);
        }
        Expr::Block(stmt) | Expr::Async { body: stmt } => collect_stmt_binders(stmt, bound),
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_predicate_binders(cond, bound);
            collect_stmt_binders(then_branch, bound);
            collect_stmt_binders(else_branch, bound);
        }
        Expr::Call(name, args) => {
            if matches!(name.as_str(), "forall" | "exists" | "sum" | "count") && args.len() == 4 {
                if let Some(Expr::Variable(var)) = args.first() {
                    bound.insert(var.clone());
                }
            }
            for arg in args {
                collect_predicate_binders(arg, bound);
            }
        }
        Expr::StructInit { fields, .. } => {
            for (_, value) in fields {
                collect_predicate_binders(value, bound);
            }
        }
        Expr::FieldAccess(inner, _) => collect_predicate_binders(inner, bound),
        Expr::Match { target, arms } => {
            collect_predicate_binders(target, bound);
            for arm in arms {
                collect_pattern_binders(&arm.pattern, bound);
                if let Some(guard) = &arm.guard {
                    collect_predicate_binders(guard, bound);
                }
                collect_stmt_binders(&arm.body, bound);
            }
        }
        Expr::CallRef { callee, args } => {
            collect_predicate_binders(callee, bound);
            for arg in args {
                collect_predicate_binders(arg, bound);
            }
        }
        Expr::Perform { args, .. } => {
            for arg in args {
                collect_predicate_binders(arg, bound);
            }
        }
        Expr::Lambda { params, body, .. } => {
            bound.extend(params.iter().map(|param| param.name.clone()));
            collect_stmt_binders(body, bound);
        }
        Expr::ChanSend { channel, value } => {
            collect_predicate_binders(channel, bound);
            collect_predicate_binders(value, bound);
        }
        Expr::ChanRecv { channel } => collect_predicate_binders(channel, bound),
    }
}

pub fn parse_module_from_tokens(ctx: &mut ParseContext) -> Vec<Item> {
    let mut items = Vec::new();

    loop {
        match ctx.peek().clone() {
            Token::Eof => break,

            Token::Import => {
                let start_tok = ctx.advance().clone();
                if let Token::StringLit(path) = ctx.peek().clone() {
                    ctx.advance();
                    let alias = if ctx.peek() == &Token::As {
                        ctx.advance();
                        Some(ctx.expect_ident())
                    } else {
                        None
                    };
                    ctx.expect(Token::Semicolon);
                    items.push(Item::Import(ImportDecl {
                        span: span_from_token(&start_tok),
                        path,
                        alias,
                    }));
                }
            }

            Token::Type => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();
                ctx.expect(Token::Assign);

                // Contextual keyword: `capability` is only a keyword directly after
                // `type X = `. Anywhere else it stays a plain `Token::Ident`.
                if matches!(ctx.peek(), Token::Ident(kw) if kw == "capability") {
                    ctx.advance();
                    items.push(Item::CapabilityDef(parse_capability_def(
                        ctx,
                        name,
                        span_from_token(&start_tok),
                    )));
                    continue;
                }

                let base_type = ctx.expect_ident();
                // Contextual keyword: `unit` directly after the base type tags
                // the alias with a unit of measure (`type Usd = i64 unit USD;`).
                let unit = if matches!(ctx.peek(), Token::Ident(kw) if kw == "unit") {
                    ctx.advance();
                    Some(ctx.expect_ident())
                } else {
                    None
                };
                let (predicate_raw, operand) = if ctx.peek() == &Token::Where {
                    ctx.advance();
                    let predicate_raw = collect_until_semicolon(ctx);
                    let tokens = super::lexer::Lexer::new(&predicate_raw).tokenize();
                    let predicate_expr = crate::parser::parse_expression(&predicate_raw);
                    let mut bound_names = HashSet::new();
                    collect_predicate_binders(&predicate_expr, &mut bound_names);
                    let operand = tokens
                        .iter()
                        .enumerate()
                        .find_map(|(index, token)| {
                            let Token::Ident(name) = &token.token else {
                                return None;
                            };
                            if bound_names.contains(name)
                                || matches!(
                                    tokens.get(index.wrapping_sub(1)).map(|t| &t.token),
                                    Some(Token::ColonColon)
                                )
                                || matches!(
                                    tokens.get(index + 1).map(|t| &t.token),
                                    Some(Token::LParen | Token::ColonColon)
                                )
                            {
                                return None;
                            }
                            Some(name.clone())
                        })
                        .unwrap_or_else(|| "v".to_string());
                    (predicate_raw, operand)
                } else {
                    ("true".to_string(), "v".to_string())
                };
                ctx.expect(Token::Semicolon);
                items.push(Item::TypeDef(RefinedType {
                    name,
                    _base_type: base_type,
                    operand,
                    predicate_raw,
                    unit,
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Struct => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();
                let type_params = parse_type_params_from_ctx(ctx);
                let fields_raw = collect_braced_block(ctx);
                let mut invariants: Vec<String> = Vec::new();
                let fields: Vec<StructField> = split_struct_clauses(&fields_raw)
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .filter(|s| {
                        // `invariant` is a keyword, so a clause that starts with it
                        // can never be a field declaration. `invariant: <expr>`
                        // (or `invariant <expr>`) declares a cross-field invariant.
                        match struct_invariant_clause(s.as_str()) {
                            Some(expr) => {
                                invariants.push(expr);
                                false
                            }
                            None => true,
                        }
                    })
                    .map(|s| {
                        let (field_part, constraint) = if let Some(idx) = s.find("where") {
                            (s[..idx].trim(), Some(s[idx + 5..].trim().to_string()))
                        } else {
                            (s.trim(), None)
                        };
                        let parts: Vec<&str> = field_part.splitn(2, ':').collect();
                        let type_name_str = parts
                            .get(1)
                            .map(|t| t.trim().to_string())
                            .unwrap_or_else(|| "i64".to_string());
                        let type_ref = parse_type_ref(&type_name_str);
                        // `type_name` is the normalized display name
                        // (`Pair < i64 >` → `Pair<i64>`) so declared-name
                        // lookups match the `type_ref`'s canonical form.
                        StructField {
                            name: parts[0].trim().to_string(),
                            type_name: type_ref.display_name(),
                            type_ref,
                            constraint,
                        }
                    })
                    .collect();
                items.push(Item::StructDef(StructDef {
                    name,
                    type_params,
                    fields,
                    invariants,
                    method_names: vec![],
                    methods: vec![],
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Enum => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();
                let type_params = parse_type_params_from_ctx(ctx);
                let variants_raw = collect_braced_block(ctx);
                let mut any_recursive = false;
                let variant_strs = split_variants(&variants_raw);
                let variants: Vec<EnumVariant> = variant_strs
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if let Some(paren_start) = s.find('(') {
                            let variant_name = s[..paren_start].trim().to_string();
                            let fields_str = &s[paren_start + 1..s.rfind(')').unwrap_or(s.len())];
                            let fields: Vec<String> = fields_str
                                .split(',')
                                .map(|f| {
                                    let f = f.trim().to_string();
                                    if f == "Self" {
                                        name.clone()
                                    } else {
                                        f
                                    }
                                })
                                .filter(|f| !f.is_empty())
                                .collect();
                            // `fields` keeps a named field's verbatim
                            // `name: type` text (it is the arity/display
                            // surface), but `field_types` must hold only
                            // the declared type — consumers resolve the
                            // name as a type, so `b: bool` would
                            // otherwise be read as an unknown type.
                            let field_types: Vec<TypeRef> = fields
                                .iter()
                                .map(|f| {
                                    let ty = f
                                        .split_once(':')
                                        .map(|(_, t)| t.trim())
                                        .unwrap_or(f.as_str());
                                    parse_type_ref(if ty == "Self" { name.as_str() } else { ty })
                                })
                                .collect();
                            let is_recursive = field_types.iter().any(|t| t.name == name);
                            if is_recursive {
                                any_recursive = true;
                            }
                            EnumVariant {
                                name: variant_name,
                                fields,
                                field_types,
                                is_recursive,
                            }
                        } else {
                            EnumVariant {
                                name: s.to_string(),
                                fields: vec![],
                                field_types: vec![],
                                is_recursive: false,
                            }
                        }
                    })
                    .collect();
                items.push(Item::EnumDef(EnumDef {
                    name,
                    type_params,
                    variants,
                    is_recursive: any_recursive,
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Trait => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();
                let body = collect_braced_block(ctx);
                let mut methods = Vec::new();
                let mut laws = Vec::new();
                // Token reconstruction produces single-line text; use flat parser
                // which scans for "fn " and "law " prefixes regardless of newlines.
                parse_trait_body_flat(&body, &mut methods, &mut laws);
                items.push(Item::TraitDef(TraitDef {
                    name,
                    methods,
                    laws,
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Impl => {
                let start_tok = ctx.advance().clone();
                let first_name = ctx.expect_ident();

                // Distinguish: `impl Trait for Type { fn ... }` vs `impl StructName { atom ... }`
                if ctx.peek() == &Token::For {
                    // --- trait impl: `impl Trait for Type { fn ... }` ---
                    ctx.advance();
                    let target_type = ctx.expect_ident();
                    if ctx.peek() == &Token::LBrace {
                        ctx.advance();
                    }
                    let mut method_bodies = Vec::new();
                    while ctx.peek() != &Token::RBrace && ctx.peek() != &Token::Eof {
                        if ctx.peek() == &Token::Fn {
                            ctx.advance();
                            let method_name = ctx.expect_ident();
                            if ctx.peek() == &Token::LParen {
                                skip_balanced(ctx, Token::LParen, Token::RParen);
                            }
                            if ctx.peek() == &Token::Arrow {
                                ctx.advance();
                                ctx.expect_ident();
                            }
                            let method_body = collect_braced_block(ctx);
                            method_bodies.push((method_name, method_body));
                        } else {
                            ctx.advance();
                        }
                    }
                    if ctx.peek() == &Token::RBrace {
                        ctx.advance();
                    }
                    items.push(Item::ImplDef(ImplDef {
                        trait_name: first_name,
                        target_type,
                        method_bodies,
                        span: span_from_token(&start_tok),
                    }));
                } else {
                    // --- struct impl block: `impl StructName { atom method(...) ... }` ---
                    let struct_name = first_name;
                    if ctx.peek() == &Token::LBrace {
                        ctx.advance();
                    }
                    let mut methods = Vec::new();
                    while ctx.peek() != &Token::RBrace && ctx.peek() != &Token::Eof {
                        // Parse optional modifiers (async, trusted, unverified)
                        let mut is_async = false;
                        let mut trust_level = TrustLevel::Verified;
                        loop {
                            match ctx.peek() {
                                Token::Async => {
                                    is_async = true;
                                    ctx.advance();
                                }
                                Token::Trusted => {
                                    trust_level = TrustLevel::Trusted;
                                    ctx.advance();
                                }
                                Token::Unverified => {
                                    trust_level = TrustLevel::Unverified;
                                    ctx.advance();
                                }
                                _ => break,
                            }
                        }
                        if ctx.peek() == &Token::Atom {
                            let atom_tok = ctx.tokens_ref()[ctx.pos()].clone();
                            ctx.advance(); // consume `atom`
                            let mut atom = parse_atom_body(ctx, &atom_tok);
                            atom.is_async = is_async;
                            atom.trust_level = trust_level;
                            methods.push(atom);
                        } else {
                            ctx.advance();
                        }
                    }
                    if ctx.peek() == &Token::RBrace {
                        ctx.advance();
                    }
                    items.push(Item::ImplBlock(ImplBlock {
                        struct_name,
                        methods,
                        span: span_from_token(&start_tok),
                    }));
                }
            }

            Token::Resource => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();
                let mut state = Vec::new();
                if ctx.peek() == &Token::LBrace {
                    ctx.advance();
                    while ctx.peek() != &Token::RBrace && ctx.peek() != &Token::Eof {
                        let field_span = ctx.current_span();
                        let field_name = ctx.expect_ident();
                        ctx.expect(Token::Colon);
                        let ty = ctx.expect_ident();
                        if !matches!(ty.as_str(), "i64" | "bool" | "f64") {
                            ctx.syntax_failure(format!(
                                "resource state field '{field_name}' has unsupported type '{ty}'"
                            ));
                        }
                        state.push(ResourceField {
                            name: field_name,
                            ty,
                            span: field_span,
                        });
                        if ctx.peek() == &Token::Comma {
                            ctx.advance();
                        } else if ctx.peek() != &Token::RBrace {
                            ctx.syntax_failure(
                                "expected ',' or '}' in resource state block".to_string(),
                            );
                            break;
                        }
                    }
                    ctx.expect(Token::RBrace);
                }
                ctx.expect(Token::Priority);
                ctx.expect(Token::Colon);
                let priority = parse_integer_literal(ctx);
                ctx.expect(Token::Mode);
                ctx.expect(Token::Colon);
                let mode = match ctx.peek() {
                    Token::Exclusive => {
                        ctx.advance();
                        ResourceMode::Exclusive
                    }
                    Token::Shared => {
                        ctx.advance();
                        ResourceMode::Shared
                    }
                    _ => {
                        let ident = ctx.expect_ident();
                        if ident == "exclusive" {
                            ResourceMode::Exclusive
                        } else {
                            ResourceMode::Shared
                        }
                    }
                };
                let invariant = if ctx.peek() == &Token::Invariant {
                    if state.is_empty() {
                        ctx.syntax_failure("resource invariant requires a state block".to_string());
                    }
                    ctx.advance();
                    if ctx.peek() == &Token::Colon {
                        ctx.advance();
                    }
                    Some(parse_expr(ctx, 0))
                } else {
                    None
                };
                ctx.expect(Token::Semicolon);
                items.push(Item::ResourceDef(ResourceDef {
                    name,
                    state,
                    priority,
                    mode,
                    invariant,
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Effect => {
                let start_tok = ctx.advance().clone();
                let name = ctx.expect_ident();

                // Plan 6: Effect alias syntax — `effect IO = FileRead | FileWrite;`
                if ctx.peek() == &Token::Assign {
                    ctx.advance(); // consume `=`
                    let mut alias_names = Vec::new();
                    alias_names.push(ctx.expect_ident());
                    while ctx.peek() == &Token::Bar {
                        ctx.advance(); // consume `|`
                        alias_names.push(ctx.expect_ident());
                    }
                    ctx.expect(Token::Semicolon);
                    items.push(Item::EffectDef(EffectDef {
                        name,
                        params: vec![],
                        constraint: None,
                        includes: alias_names,
                        refinement: None,
                        parent: vec![],
                        span: span_from_token(&start_tok),
                        states: vec![],
                        transitions: vec![],
                        initial_state: None,
                    }));
                    continue;
                }

                let params: Vec<EffectDefParam> = if ctx.peek() == &Token::LParen {
                    ctx.advance();
                    let mut ps = Vec::new();
                    while ctx.peek() != &Token::RParen && ctx.peek() != &Token::Eof {
                        let pname = ctx.expect_ident();
                        let ptype = if ctx.peek() == &Token::Colon {
                            ctx.advance();
                            ctx.expect_ident()
                        } else {
                            "Str".to_string()
                        };
                        ps.push(EffectDefParam {
                            name: pname,
                            type_name: ptype,
                        });
                        if ctx.peek() == &Token::Comma {
                            ctx.advance();
                        }
                    }
                    ctx.expect(Token::RParen);
                    ps
                } else {
                    vec![]
                };
                reject_duplicate_effect_formal_params(ctx, "effect", &name, &params);
                // Plan 6: Multi-parent support — `parent: Name` or `parent: [A, B]`
                let parent: Vec<String> = if ctx.peek() == &Token::Parent {
                    ctx.advance();
                    ctx.expect(Token::Colon);
                    if ctx.peek() == &Token::LBracket {
                        // Multi-parent: parent: [Network, Encrypted]
                        parse_bracket_list(ctx)
                    } else {
                        // Single parent: parent: Network
                        vec![ctx.expect_ident()]
                    }
                } else {
                    vec![]
                };
                let includes: Vec<String> = if ctx.peek() == &Token::Includes {
                    ctx.advance();
                    ctx.expect(Token::Colon);
                    parse_bracket_list(ctx)
                } else {
                    vec![]
                };
                let refinement = if ctx.peek() == &Token::Where {
                    ctx.advance();
                    let text = collect_until_semicolon(ctx);
                    Some(text)
                } else {
                    None
                };

                // Parse stateful effect fields (states, initial, transition)
                // NOTE: Combining a `where` clause with stateful fields is not currently
                // supported. The `where` parser (collect_until_semicolon) leaves the
                // semicolon unconsumed, which causes the stateful-fields loop below to
                // break immediately. If this combination is needed in the future, the
                // parser must consume the `where` semicolon before entering this loop.
                let mut states: Vec<String> = vec![];
                let mut transitions: Vec<crate::parser::EffectTransition> = vec![];
                let mut initial_state: Option<String> = None;
                let mut is_stateful = false;

                loop {
                    match ctx.peek().clone() {
                        Token::Ident(ref s) if s == "states" => {
                            is_stateful = true;
                            ctx.advance();
                            ctx.expect(Token::Colon);
                            states = parse_bracket_list(ctx);
                            ctx.expect(Token::Semicolon);
                        }
                        Token::Ident(ref s) if s == "initial" => {
                            is_stateful = true;
                            ctx.advance();
                            ctx.expect(Token::Colon);
                            initial_state = Some(ctx.expect_ident());
                            ctx.expect(Token::Semicolon);
                        }
                        Token::Ident(ref s) if s == "transition" => {
                            is_stateful = true;
                            ctx.advance();
                            let operation = ctx.expect_ident();
                            ctx.expect(Token::Colon);
                            let from_state = ctx.expect_ident();
                            ctx.expect(Token::Arrow);
                            let to_state = ctx.expect_ident();
                            ctx.expect(Token::Semicolon);
                            transitions.push(crate::parser::EffectTransition {
                                operation,
                                from_state,
                                to_state,
                            });
                        }
                        _ => break,
                    }
                }

                if !is_stateful {
                    ctx.expect(Token::Semicolon);
                }

                let constraint = refinement.clone();
                items.push(Item::EffectDef(EffectDef {
                    name,
                    params,
                    constraint,
                    includes,
                    refinement,
                    parent,
                    span: span_from_token(&start_tok),
                    states,
                    transitions,
                    initial_state,
                }));
            }

            Token::Extern => {
                let start_tok = ctx.advance().clone();
                let language = if let Token::StringLit(s) = ctx.peek().clone() {
                    ctx.advance();
                    s
                } else {
                    ctx.expect_ident()
                };
                if ctx.peek() == &Token::LBrace {
                    ctx.advance();
                }
                let mut functions = Vec::new();
                while ctx.peek() != &Token::RBrace && ctx.peek() != &Token::Eof {
                    if ctx.peek() == &Token::Fn {
                        let fn_tok = ctx.advance().clone();
                        let fn_name = ctx.expect_ident();
                        ctx.expect(Token::LParen);
                        let mut param_names = Vec::new();
                        let mut param_types = Vec::new();
                        while ctx.peek() != &Token::RParen && ctx.peek() != &Token::Eof {
                            let first = ctx.expect_ident();
                            if ctx.peek() == &Token::Colon {
                                ctx.advance();
                                let type_name = ctx.expect_ident();
                                param_names.push(first);
                                param_types.push(type_name);
                            } else {
                                // No colon: treat as type-only (no name)
                                param_names.push(format!("arg{}", param_types.len()));
                                param_types.push(first);
                            }
                            if ctx.peek() == &Token::Comma {
                                ctx.advance();
                            }
                        }
                        ctx.expect(Token::RParen);
                        let return_type = if ctx.peek() == &Token::Arrow {
                            ctx.advance();
                            ctx.expect_ident()
                        } else {
                            "i64".to_string()
                        };
                        // Parse optional requires/ensures contracts for verified FFI
                        let mut ext_requires: Option<String> = None;
                        let mut ext_ensures: Option<String> = None;
                        loop {
                            match ctx.peek() {
                                Token::Requires => {
                                    ctx.advance();
                                    let _ = take_clause_label(ctx);
                                    ctx.expect(Token::Colon);
                                    ext_requires = Some(collect_until_semicolon(ctx));
                                    ctx.expect(Token::Semicolon);
                                }
                                Token::Ensures => {
                                    ctx.advance();
                                    let _ = take_clause_label(ctx);
                                    ctx.expect(Token::Colon);
                                    ext_ensures = Some(collect_until_semicolon(ctx));
                                    ctx.expect(Token::Semicolon);
                                }
                                _ => break,
                            }
                        }
                        // If no contracts were parsed, consume the trailing semicolon
                        if ext_requires.is_none() && ext_ensures.is_none() {
                            ctx.expect(Token::Semicolon);
                        }
                        functions.push(ExternFn {
                            name: fn_name,
                            param_names,
                            param_types,
                            return_type,
                            requires: ext_requires,
                            ensures: ext_ensures,
                            span: span_from_token(&fn_tok),
                        });
                    } else {
                        ctx.advance();
                    }
                }
                if ctx.peek() == &Token::RBrace {
                    ctx.advance();
                }
                items.push(Item::ExternBlock(ExternBlock {
                    language,
                    functions,
                    span: span_from_token(&start_tok),
                }));
            }

            Token::Atom | Token::Async | Token::Trusted | Token::Unverified => {
                let start_tok = ctx.tokens_ref()[ctx.pos()].clone();
                let mut is_async = false;
                let mut trust_level = TrustLevel::Verified;
                loop {
                    match ctx.peek() {
                        Token::Async => {
                            is_async = true;
                            ctx.advance();
                        }
                        Token::Trusted => {
                            trust_level = TrustLevel::Trusted;
                            ctx.advance();
                        }
                        Token::Unverified => {
                            trust_level = TrustLevel::Unverified;
                            ctx.advance();
                        }
                        _ => break,
                    }
                }
                if ctx.peek() != &Token::Atom {
                    ctx.advance();
                    continue;
                }
                ctx.advance();
                let mut atom = parse_atom_body(ctx, &start_tok);
                atom.is_async = is_async;
                atom.trust_level = trust_level;
                items.push(Item::Atom(atom));
            }

            // A `;` after an item (e.g. `body: { ... };`) is accepted.
            Token::Semicolon => {
                ctx.advance();
            }

            other => {
                let (line, col) = ctx
                    .tokens_ref()
                    .get(ctx.pos())
                    .map(|t| (t.line, t.col))
                    .unwrap_or((0, 0));
                ctx.syntax_failure(format!(
                    "unexpected token {other} at top level at {line}:{col}; expected an item such as `atom`, `type`, `struct` or `import`"
                ));
                ctx.advance();
            }
        }
    }

    resolve_capability_params(&mut items);
    items
}

fn reject_duplicate_effect_formal_params(
    ctx: &mut ParseContext,
    kind: &str,
    name: &str,
    params: &[EffectDefParam],
) {
    let mut seen = std::collections::HashSet::new();
    for param in params {
        if !seen.insert(param.name.as_str()) {
            ctx.syntax_failure(format!(
                "{kind} '{name}' has duplicate formal parameter name '{}'",
                param.name
            ));
        }
    }
}

/// Parse the body of `type X = capability E(params) where C;` (the `capability`
/// keyword has already been consumed). Mirrors the `Token::Effect` branch for
/// parameters and the optional `where` refinement.
fn parse_capability_def(ctx: &mut ParseContext, name: String, span: Span) -> CapabilityDef {
    let effect_name = ctx.expect_ident();

    let params: Vec<EffectDefParam> = if ctx.peek() == &Token::LParen {
        ctx.advance();
        let mut ps = Vec::new();
        while ctx.peek() != &Token::RParen && ctx.peek() != &Token::Eof {
            let pname = ctx.expect_ident();
            let ptype = if ctx.peek() == &Token::Colon {
                ctx.advance();
                ctx.expect_ident()
            } else {
                "Str".to_string()
            };
            ps.push(EffectDefParam {
                name: pname,
                type_name: ptype,
            });
            if ctx.peek() == &Token::Comma {
                ctx.advance();
            }
        }
        ctx.expect(Token::RParen);
        ps
    } else {
        vec![]
    };
    reject_duplicate_effect_formal_params(ctx, "capability", &name, &params);

    let constraint = if ctx.peek() == &Token::Where {
        ctx.advance();
        Some(collect_until_semicolon(ctx))
    } else {
        None
    };
    ctx.expect(Token::Semicolon);

    CapabilityDef {
        name,
        effect_name,
        params,
        constraint,
        span,
    }
}

/// Annotate parameters typed with a capability declared in this module.
///
/// A `cap: FileCap` parameter becomes a parameter whose `TypeRef` carries
/// `effect_set = Some(["SafeFileRead"])` plus the capability metadata, so the
/// existing effect containment / propagation rules apply unchanged. Inside such
/// an atom, `perform cap.op(x)` denotes the underlying effect and is rewritten
/// to `perform SafeFileRead.op(x)`.
fn resolve_capability_params(items: &mut [Item]) {
    let capabilities: std::collections::HashMap<String, crate::ast::CapabilityType> = items
        .iter()
        .filter_map(|item| match item {
            Item::CapabilityDef(def) => Some((
                def.name.clone(),
                crate::ast::CapabilityType {
                    effect: def.effect_name.clone(),
                    constraint: def.constraint.clone(),
                },
            )),
            _ => None,
        })
        .collect();
    if capabilities.is_empty() {
        return;
    }

    for item in items.iter_mut() {
        match item {
            Item::Atom(atom) => annotate_capability_params(atom, &capabilities),
            Item::ImplBlock(impl_block) => {
                for method in impl_block.methods.iter_mut() {
                    annotate_capability_params(method, &capabilities);
                }
            }
            _ => {}
        }
    }
}

fn annotate_capability_params(
    atom: &mut Atom,
    capabilities: &std::collections::HashMap<String, crate::ast::CapabilityType>,
) {
    let mut bindings: Vec<(String, String)> = Vec::new();
    for param in atom.params.iter_mut() {
        let type_name = match param.type_name.as_deref() {
            Some(name) => name.trim().to_string(),
            None => continue,
        };
        let Some(capability) = capabilities.get(&type_name) else {
            continue;
        };
        let type_ref = param
            .type_ref
            .get_or_insert_with(|| TypeRef::simple(&type_name));
        type_ref.effect_set = Some(vec![capability.effect.clone()]);
        type_ref.capability = Some(capability.clone());
        bindings.push((param.name.clone(), capability.effect.clone()));
    }
    if !bindings.is_empty() {
        atom.body_expr = rewrite_capability_performs(&atom.body_expr, &bindings);
    }
}

/// Rewrite `perform <cap>.op(..)` into `perform <Effect>.op(..)` for capability
/// bindings of the enclosing atom. String literals and line comments are copied
/// verbatim, so text such as `"perform cap.read(p)"` keeps its original value.
fn rewrite_capability_performs(body: &str, bindings: &[(String, String)]) -> String {
    let mut result = String::with_capacity(body.len());
    let mut rest = body;
    let mut prev: Option<char> = None;
    while let Some(ch) = rest.chars().next() {
        if ch == '"' {
            let len = string_literal_len(rest);
            result.push_str(&rest[..len]);
            rest = &rest[len..];
            prev = Some('"');
            continue;
        }
        if rest.starts_with("//") {
            let end = rest.find('\n').unwrap_or(rest.len());
            result.push_str(&rest[..end]);
            rest = &rest[end..];
            prev = Some('\n');
            continue;
        }
        let keyword_boundary = prev
            .map(|c| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(true);
        if keyword_boundary && rest.starts_with("perform") {
            let after = &rest["perform".len()..];
            let ws_end = after.len() - after.trim_start().len();
            let (ws, tail) = after.split_at(ws_end);
            let ident_len = tail
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(tail.len());
            let ident = &tail[..ident_len];
            let effect = if ws.is_empty() || !tail[ident_len..].starts_with('.') {
                None
            } else {
                bindings
                    .iter()
                    .find(|(name, _)| name == ident)
                    .map(|(_, effect)| effect.as_str())
            };
            result.push_str("perform");
            match effect {
                Some(effect) => {
                    result.push_str(ws);
                    result.push_str(effect);
                    rest = &tail[ident_len..];
                    prev = effect.chars().last();
                }
                None => {
                    rest = after;
                    prev = Some('m');
                }
            }
            continue;
        }
        result.push(ch);
        rest = &rest[ch.len_utf8()..];
        prev = Some(ch);
    }
    result
}

/// Length in bytes of the string literal starting at `rest` (including quotes).
fn string_literal_len(rest: &str) -> usize {
    let mut idx = '"'.len_utf8();
    while let Some(ch) = rest[idx..].chars().next() {
        idx += ch.len_utf8();
        match ch {
            '\\' => {
                if let Some(escaped) = rest[idx..].chars().next() {
                    idx += escaped.len_utf8();
                }
            }
            '"' => break,
            _ => {}
        }
    }
    idx
}

// =============================================================================
// Atom body parsing
// =============================================================================

fn take_clause_label(ctx: &mut ParseContext) -> Option<String> {
    match ctx.peek().clone() {
        Token::StringLit(label) => {
            ctx.advance();
            Some(label)
        }
        _ => None,
    }
}

fn take_clause_trust_mode(ctx: &mut ParseContext) -> Option<ClauseTrustMode> {
    match ctx.peek().clone() {
        Token::Ident(mode) if mode == "assume" => {
            ctx.advance();
            Some(ClauseTrustMode::Assume)
        }
        Token::Ident(mode) if mode == "check" => {
            ctx.advance();
            Some(ClauseTrustMode::Check)
        }
        Token::Ident(mode) => {
            let (line, col) = ctx
                .tokens_ref()
                .get(ctx.pos())
                .map(|token| (token.line, token.col))
                .unwrap_or((0, 0));
            ctx.syntax_failure(format!(
                "unknown clause trust mode '{mode}' at {line}:{col} — expected assume or check"
            ));
            ctx.advance();
            None
        }
        _ => None,
    }
}

fn parse_atom_body(ctx: &mut ParseContext, start_tok: &SpannedToken) -> Atom {
    let name = ctx.expect_ident();

    let (type_params, where_bounds) = if ctx.peek() == &Token::Lt {
        let type_params_str = collect_angle_brackets(ctx);
        parse_type_params_with_bounds(&type_params_str)
    } else {
        (vec![], vec![])
    };

    let params_str = if ctx.peek() == &Token::LParen {
        collect_balanced_parens(ctx)
    } else {
        String::new()
    };
    let params: Vec<Param> = split_params(&params_str)
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (is_ref, is_ref_mut, consume, s_stripped) =
                if let Some(rest) = s.strip_prefix("ref mut ") {
                    (false, true, false, rest.trim())
                } else if let Some(rest) = s.strip_prefix("ref ") {
                    (true, false, false, rest.trim())
                } else if let Some(rest) = s.strip_prefix("consume ") {
                    (false, false, true, rest.trim())
                } else {
                    (false, false, false, s)
                };
            if let Some((param_name, type_name)) = s_stripped.split_once(':') {
                let type_name_str = type_name.trim().to_string();
                let type_ref = parse_type_ref(&type_name_str);
                Param {
                    name: param_name.trim().to_string(),
                    // Normalized display name (`Pair < i64 >` →
                    // `Pair<i64>`) so declared-name lookups match the
                    // `type_ref`'s canonical form.
                    type_name: Some(type_ref.display_name()),
                    type_ref: Some(type_ref),
                    consume,
                    is_ref,
                    is_ref_mut,
                    fn_contract_requires: None,
                    fn_contract_ensures: None,
                }
            } else {
                Param {
                    name: s_stripped.to_string(),
                    type_name: None,
                    type_ref: None,
                    consume,
                    is_ref,
                    is_ref_mut,
                    fn_contract_requires: None,
                    fn_contract_ensures: None,
                }
            }
        })
        .collect();

    // Plan 18: Parse optional return type annotation
    // (e.g., `-> Str`, `-> [i64]`, `-> Stack<i64>`)
    let return_type = if ctx.peek() == &Token::Arrow {
        ctx.advance();
        Some(parse_type_ref_from_ctx(ctx).display_name())
    } else {
        None
    };

    // Clauses may be wrapped in braces: `atom f(x: i64) -> i64 { ... }`.
    let braced = ctx.peek() == &Token::LBrace;
    if braced {
        ctx.advance();
    }

    let mut requires_raw = "true".to_string();
    let mut ensures = "true".to_string();
    let mut clause_labels = Vec::new();
    let mut clause_modes = Vec::new();
    let mut covers = Vec::new();
    let mut body_raw = String::new();
    let mut consumed_params: Vec<String> = Vec::new();
    let mut resources: Vec<String> = Vec::new();
    let mut max_unroll: Option<usize> = None;
    let mut str_bound: Option<usize> = None;
    let mut spec_metadata: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut invariant: Option<String> = None;
    let mut decreases: Option<String> = None;
    let mut effects: Vec<Effect> = Vec::new();
    let mut contracts: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut effect_pre: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut effect_post: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();

    loop {
        match ctx.peek().clone() {
            Token::Requires => {
                ctx.advance();
                spec_metadata.insert(Atom::DECLARED_REQUIRES.to_string(), String::new());
                let mode = take_clause_trust_mode(ctx);
                let label = take_clause_label(ctx);
                ctx.expect(Token::Colon);
                let clause = collect_atom_clause(ctx);
                if let Some(label) = label {
                    clause_labels.push(ClauseLabel {
                        kind: ClauseKind::Requires,
                        clause: clause.clone(),
                        label,
                    });
                }
                if let Some(mode) = mode {
                    if !quantifier_spans(&clause).is_empty() {
                        ctx.syntax_failure(
                            "clause trust modes (assume/check) are not supported on requires clauses containing quantifiers (forall/exists)"
                                .to_string(),
                        );
                    }
                    clause_modes.push(ClauseMode {
                        kind: ClauseKind::Requires,
                        clause: clause.clone(),
                        mode,
                    });
                }
                requires_raw = conjoin_clause(&requires_raw, &clause);
                ctx.expect(Token::Semicolon);
            }
            Token::Ensures => {
                ctx.advance();
                spec_metadata.insert(Atom::DECLARED_ENSURES.to_string(), String::new());
                let mode = take_clause_trust_mode(ctx);
                let label = take_clause_label(ctx);
                ctx.expect(Token::Colon);
                let clause = collect_atom_clause(ctx);
                if let Some(label) = label {
                    clause_labels.push(ClauseLabel {
                        kind: ClauseKind::Ensures,
                        clause: clause.clone(),
                        label,
                    });
                }
                if let Some(mode) = mode {
                    clause_modes.push(ClauseMode {
                        kind: ClauseKind::Ensures,
                        clause: clause.clone(),
                        mode,
                    });
                }
                ensures = conjoin_clause(&ensures, &clause);
                ctx.expect(Token::Semicolon);
            }
            Token::Ident(ref ident) if ident == "cover" => {
                ctx.advance();
                let label = take_clause_label(ctx);
                ctx.expect(Token::Colon);
                let clause = collect_atom_clause(ctx);
                covers.push(CoverClause { clause, label });
                ctx.expect(Token::Semicolon);
            }
            Token::Body => {
                ctx.advance();
                ctx.expect(Token::Colon);
                body_raw = collect_body(ctx);
                break;
            }
            Token::Consume => {
                ctx.advance();
                let text = collect_atom_clause(ctx);
                for p in text.split(',') {
                    let p = p.trim();
                    if !p.is_empty() {
                        consumed_params.push(p.to_string());
                    }
                }
                ctx.expect(Token::Semicolon);
            }
            Token::Resources => {
                ctx.advance();
                ctx.expect(Token::Colon);
                if ctx.peek() == &Token::LBracket {
                    resources = parse_bracket_list(ctx);
                } else {
                    let text = collect_atom_clause(ctx);
                    for r in text.split(',') {
                        let r = r.trim();
                        if !r.is_empty() {
                            resources.push(r.to_string());
                        }
                    }
                }
                ctx.expect(Token::Semicolon);
            }
            // `semantics: bitvec;` — verify this atom with the bit-vector
            // encoding (`i64` as `BV(64)`) even when `--bitvec-i64` is off, for
            // contracts whose meaning depends on two's complement wrapping but
            // that use no bitwise operator (so it cannot be inferred).
            Token::Semantics => {
                ctx.advance();
                ctx.expect(Token::Colon);
                let value = collect_atom_clause(ctx);
                ctx.expect(Token::Semicolon);
                spec_metadata.insert("semantics".to_string(), value.trim().to_string());
            }
            Token::MaxUnroll => {
                ctx.advance();
                ctx.expect(Token::Colon);
                if let Token::IntLit(n) = ctx.peek().clone() {
                    ctx.advance();
                    max_unroll = Some(n as usize);
                }
                ctx.expect(Token::Semicolon);
            }
            Token::StrBound => {
                ctx.advance();
                ctx.expect(Token::Colon);
                if let Token::IntLit(n) = ctx.peek().clone() {
                    ctx.advance();
                    str_bound = Some(n as usize);
                }
                ctx.expect(Token::Semicolon);
            }
            Token::Invariant => {
                ctx.advance();
                ctx.expect(Token::Colon);
                invariant = Some(collect_atom_clause(ctx));
                ctx.expect(Token::Semicolon);
            }
            Token::Decreases => {
                ctx.advance();
                ctx.expect(Token::Colon);
                let clause = collect_atom_clause(ctx);
                ctx.expect(Token::Semicolon);
                if decreases.is_some() {
                    ctx.syntax_failure(format!("duplicate `decreases` clause in atom '{name}'"));
                }
                decreases = Some(clause);
            }
            Token::Effects => {
                ctx.advance();
                ctx.expect(Token::Colon);
                if ctx.peek() == &Token::LBracket {
                    ctx.advance();
                    let mut effect_text = String::new();
                    while ctx.peek() != &Token::RBracket && ctx.peek() != &Token::Eof {
                        if !effect_text.is_empty() {
                            effect_text.push(' ');
                        }
                        let tok = ctx.advance();
                        match &tok.token {
                            Token::StringLit(s) => {
                                effect_text.push('"');
                                effect_text
                                    .push_str(&crate::parser::token::escape_string_content(s));
                                effect_text.push('"');
                            }
                            other => effect_text.push_str(&format!("{}", other)),
                        }
                    }
                    ctx.expect(Token::RBracket);
                    effects = parse_effect_list(&effect_text);
                } else {
                    let text = collect_atom_clause(ctx);
                    effects = parse_effect_list(&text);
                }
                ctx.expect(Token::Semicolon);
            }
            Token::Contract => {
                ctx.advance();
                ctx.expect(Token::LParen);
                let param_name = ctx.expect_ident();
                ctx.expect(Token::RParen);
                ctx.expect(Token::Colon);
                let clauses = collect_callback_clause(ctx);
                ctx.expect(Token::Semicolon);
                let (fn_req, fn_ens) = parse_contract_clauses(&clauses);
                contracts.push((param_name, fn_req, fn_ens));
            }
            Token::Ident(ref s) if s == "effect_pre" || s == "effect_post" => {
                let is_pre = s == "effect_pre";
                ctx.advance();
                ctx.expect(Token::Colon);
                // Parse { EffectName: StateName, EffectName2: StateName2 }
                let map = parse_effect_state_map(ctx);
                ctx.expect(Token::Semicolon);
                if is_pre {
                    effect_pre = map;
                } else {
                    effect_post = map;
                }
            }
            Token::Atom
            | Token::Async
            | Token::Trusted
            | Token::Unverified
            | Token::Struct
            | Token::Enum
            | Token::Trait
            | Token::Impl
            | Token::Import
            | Token::Extern
            | Token::Resource
            | Token::Effect
            | Token::RBrace
            | Token::Eof => break,
            // An unrecognized `keyword:` line (e.g. `inputs:`) used to be
            // skipped token-by-token, silently dropping whatever contract
            // or body text followed — the atom then verified vacuously.
            // Keep recovering for the LSP-style tolerant path, but record a
            // syntax failure so `parse_module_checked` (verify/build/check)
            // rejects the file.
            ref tok if tok.is_word_like() && ctx.peek_at(1) == Some(&Token::Colon) => {
                let (line, col) = ctx
                    .tokens_ref()
                    .get(ctx.pos())
                    .map(|t| (t.line, t.col))
                    .unwrap_or((0, 0));
                ctx.syntax_failure(format!(
                    "unknown atom clause keyword '{tok}:' at {line}:{col} — expected requires/ensures/cover/body/invariant/effects/contract/consume/resources/semantics/max_unroll/str_bound/effect_pre/effect_post"
                ));
                ctx.advance();
            }
            _ => {
                ctx.advance();
            }
        }
    }
    if braced {
        ctx.expect(Token::RBrace);
    }

    let mut params = params;
    let mut seen_contracts = HashSet::new();
    for (param_name, fn_req, fn_ens) in &contracts {
        if !seen_contracts.insert(param_name) {
            ctx.syntax_failure(format!(
                "ambiguous callback contract for '{param_name}' in '{name}'"
            ));
            continue;
        }
        let mut targets = params.iter_mut().filter(|p| p.name == *param_name);
        match (targets.next(), targets.next()) {
            (Some(p), None) if p.type_ref.as_ref().is_some_and(TypeRef::is_fn_type) => {
                if fn_req.is_none() && fn_ens.is_none() {
                    ctx.syntax_failure(format!("missing callback contract clauses for '{param_name}' in '{name}'"));
                }
                for clause in [fn_req, fn_ens].into_iter().flatten() {
                    if let Err(errors) = super::parse_expression_checked(clause) {
                        ctx.syntax_failure(format!(
                            "invalid callback contract for '{param_name}' in '{name}': {}",
                            errors.join("; ")
                        ));
                    }
                }
                p.fn_contract_requires = fn_req.clone();
                p.fn_contract_ensures = fn_ens.clone();
            }
            _ => ctx.syntax_failure(format!("callback contract for '{param_name}' in '{name}' requires a unique atom_ref parameter")),
        }
    }

    let forall_constraints = extract_quantifiers(&requires_raw);
    let requires_cleaned = strip_quantifiers(&requires_raw);

    Atom {
        name,
        type_params,
        where_bounds,
        params,
        trace_id: None,
        spec_metadata,
        requires: requires_cleaned,
        clause_labels,
        clause_modes,
        covers,
        forall_constraints,
        ensures,
        body_expr: body_raw,
        consumed_params,
        resources,
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll,
        str_bound,
        invariant,
        effects,
        return_type,
        decreases,
        span: span_from_token(start_tok),
        effect_pre,
        effect_post,
    }
}

/// Parse a { Key: Value, Key2: Value2 } map for effect_pre/effect_post.
fn parse_effect_state_map(ctx: &mut ParseContext) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if ctx.peek() != &Token::LBrace {
        return map;
    }
    ctx.advance(); // consume '{'
    loop {
        if ctx.peek() == &Token::RBrace || ctx.peek() == &Token::Eof {
            break;
        }
        let key = ctx.expect_ident();
        ctx.expect(Token::Colon);
        let value = ctx.expect_ident();
        map.insert(key, value);
        if ctx.peek() == &Token::Comma {
            ctx.advance();
        } else {
            break;
        }
    }
    ctx.expect(Token::RBrace);
    map
}

// =============================================================================
// String-based helpers for trait/law/contract parsing
// =============================================================================

/// Conjoin repeated `requires:` / `ensures:` clauses of one atom.
///
/// A clause list such as
/// ```text
/// requires: a >= 0;
/// requires: a <= 10;
/// ```
/// denotes the conjunction of every clause; the trailing clause alone is not
/// the contract. The default `"true"` seed is absorbed instead of being
/// conjoined so single-clause atoms keep their verbatim contract text.
fn conjoin_clause(existing: &str, addition: &str) -> String {
    let existing = existing.trim();
    let addition = addition.trim();
    if addition.is_empty() || addition == "true" {
        return existing.to_string();
    }
    if existing.is_empty() || existing == "true" {
        return addition.to_string();
    }
    format!("({existing}) && ({addition})")
}

fn parse_contract_clauses(clauses: &str) -> (Option<String>, Option<String>) {
    let tokens = Lexer::new(clauses).tokenize();
    let tokens: Vec<_> = tokens.iter().map(|token| &token.token).collect();
    let [first @ (Token::Requires | Token::Ensures), Token::Colon, rest @ .., Token::Eof] =
        tokens.as_slice()
    else {
        return (None, None);
    };
    let other = if **first == Token::Requires {
        Token::Ensures
    } else {
        Token::Requires
    };
    let mut depth = 0;
    let split = rest.iter().enumerate().find_map(|(index, token)| {
        match token {
            Token::LParen | Token::LBrace | Token::LBracket => depth += 1,
            Token::RParen | Token::RBrace | Token::RBracket => depth -= 1,
            Token::Comma
                if depth == 0
                    && rest.get(index + 1) == Some(&&other)
                    && rest.get(index + 2) == Some(&&Token::Colon) =>
            {
                return Some(index)
            }
            _ => {}
        }
        None
    });
    let source = |tokens: &[&Token]| {
        let mut text = String::new();
        for token in tokens {
            append_token(&mut text, token);
        }
        text
    };
    let (first_clause, second_clause) = match split {
        Some(index) => (
            Some(source(&rest[..index])),
            Some(source(&rest[index + 3..])),
        ),
        None => (Some(source(rest)), None),
    };
    if **first == Token::Requires {
        (first_clause, second_clause)
    } else {
        (second_clause, first_clause)
    }
}

fn parse_trait_method_from_str(line: &str) -> Option<TraitMethod> {
    let line = line.trim();
    if !line.starts_with("fn ") {
        return None;
    }
    let rest = &line[3..];
    let paren_start = rest.find('(')?;
    let method_name = rest[..paren_start].trim().to_string();
    let paren_end = rest.rfind(')')?;
    let params_str = &rest[paren_start + 1..paren_end];
    let arrow_pos = rest[paren_end..].find("->");
    let return_type = if let Some(ap) = arrow_pos {
        rest[paren_end + ap + 2..]
            .trim()
            .trim_end_matches(';')
            .trim()
            .to_string()
    } else {
        "i64".to_string()
    };
    let mut param_types = Vec::new();
    let mut param_constraints = Vec::new();
    for p in params_str.split(',') {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((before_where, constraint)) = p.split_once("where") {
            let type_str = if let Some((_, t)) = before_where.split_once(':') {
                t.trim().to_string()
            } else {
                before_where.trim().to_string()
            };
            param_types.push(type_str);
            param_constraints.push(Some(constraint.trim().to_string()));
        } else if let Some((_, t)) = p.split_once(':') {
            param_types.push(t.trim().to_string());
            param_constraints.push(None);
        } else {
            param_types.push(p.to_string());
            param_constraints.push(None);
        }
    }
    Some(TraitMethod {
        name: method_name,
        param_types,
        return_type,
        param_constraints,
    })
}

fn parse_law_from_str(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if !line.starts_with("law ") {
        return None;
    }
    let rest = &line[4..];
    let colon_pos = rest.find(':')?;
    let law_name = rest[..colon_pos].trim().to_string();
    let law_expr = rest[colon_pos + 1..].trim().to_string();
    Some((law_name, law_expr))
}

fn parse_trait_body_flat(
    body: &str,
    methods: &mut Vec<TraitMethod>,
    laws: &mut Vec<(String, String)>,
) {
    let body = body.trim();
    if body.is_empty() {
        return;
    }
    let mut i = 0;
    let len = body.len();
    while i < len {
        while i < len
            && body
                .as_bytes()
                .get(i)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            i += 1;
        }
        if i >= len {
            break;
        }
        if i + 3 <= len && &body[i..i + 3] == "fn " {
            let start = i;
            let end = find_next_trait_item(body, i + 3);
            if let Some(method) = parse_trait_method_from_str(body[start..end].trim()) {
                methods.push(method);
            }
            i = end;
        } else if i + 4 <= len && &body[i..i + 4] == "law " {
            let start = i;
            let end = find_next_trait_item(body, i + 4);
            if let Some(law) = parse_law_from_str(body[start..end].trim()) {
                laws.push(law);
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

fn find_next_trait_item(body: &str, start: usize) -> usize {
    let mut i = start;
    while i < body.len() {
        if i + 3 <= body.len() && &body[i..i + 3] == "fn " {
            return i;
        }
        if i + 4 <= body.len() && &body[i..i + 4] == "law " {
            return i;
        }
        i += 1;
    }
    body.len()
}

/// Spans of `forall(`/`exists(` quantifier expressions in `requires`,
/// scanned left to right. A match inside an already-found quantifier's
/// span belongs to that quantifier's condition and is skipped — e.g. in
/// `exists(i, 0, n, forall(j, 0, m, p))` only the `exists` is extracted;
/// hoisting the inner `forall` as a separate conjunct would free its
/// outer bound variable and strengthen the hypothesis unsoundly.
fn quantifier_spans(requires: &str) -> Vec<(usize, usize, usize, QuantifierType)> {
    let mut spans = Vec::new();
    let mut pos = 0;
    while pos < requires.len() {
        let forall_at = requires[pos..].find("forall(").map(|p| pos + p);
        let exists_at = requires[pos..].find("exists(").map(|p| pos + p);
        let (start, prefix_len, q_type) = match (forall_at, exists_at) {
            (Some(f), Some(e)) if f <= e => (f, "forall(".len(), QuantifierType::ForAll),
            (Some(_), Some(e)) => (e, "exists(".len(), QuantifierType::Exists),
            (Some(f), None) => (f, "forall(".len(), QuantifierType::ForAll),
            (None, Some(e)) => (e, "exists(".len(), QuantifierType::Exists),
            (None, None) => break,
        };
        let inner_start = start + prefix_len;
        let mut depth = 1;
        let mut end_pos = requires.len();
        for (i, c) in requires[inner_start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end_pos = inner_start + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        spans.push((start, inner_start, end_pos, q_type));
        pos = end_pos + 1;
    }
    spans
}

/// Byte ranges (into `s`) of the leaf top-level conjuncts of a contract
/// string. Splits only at depth-0 `&&` (depth over `()[]{}`, skipping the
/// inside of `"..."` string literals including `\"` escapes), then trims
/// each piece and strips every enclosing paren pair — but only when the
/// first `(` matches the final `)` — recursing into a stripped piece that
/// splits further. A level is kept whole (a single leaf) when its depth 0
/// contains `||`, `=>`, any `|` (lambda / bit-or / `|>`), or the
/// whole-word keywords `if`, `then`, `else`, `match`: those bind looser
/// than `&&` or swallow a trailing `&&`, so a quantifier nested under
/// them is not a top-level conjunct.
fn top_level_conjunct_ranges(s: &str) -> Vec<(usize, usize)> {
    let mut leaves = Vec::new();
    collect_conjunct_leaves(s, 0, &mut leaves);
    leaves
}

fn collect_conjunct_leaves(s: &str, base: usize, out: &mut Vec<(usize, usize)>) {
    if level_blocks_conjunct_split(s) {
        let (a, b) = trim_bounds(s, 0, s.len());
        if a < b {
            out.push((base + a, base + b));
        }
        return;
    }
    let bytes = s.as_bytes();
    let mut piece_start = 0usize;
    let mut i = 0usize;
    let mut depth = 0i64;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string_literal(bytes, i),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'&' if depth == 0 && bytes.get(i + 1) == Some(&b'&') => {
                push_conjunct_piece(s, base, piece_start, i, out);
                i += 2;
                piece_start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    push_conjunct_piece(s, base, piece_start, s.len(), out);
}

fn push_conjunct_piece(
    s: &str,
    base: usize,
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let bytes = s.as_bytes();
    let (mut a, mut b) = trim_bounds(s, start, end);
    let mut stripped = false;
    loop {
        if b > a + 1 && bytes[a] == b'(' && bytes[b - 1] == b')' {
            if let Some(close) = matching_paren(s, a) {
                if close == b - 1 {
                    a += 1;
                    b -= 1;
                    let t = trim_bounds(s, a, b);
                    a = t.0;
                    b = t.1;
                    stripped = true;
                    continue;
                }
            }
        }
        break;
    }
    if a < b {
        if stripped {
            // Removing enclosing parens can expose a deeper `&&` split.
            collect_conjunct_leaves(&s[a..b], base + a, out);
        } else {
            out.push((base + a, base + b));
        }
    }
}

fn trim_bounds(s: &str, mut a: usize, mut b: usize) -> (usize, usize) {
    let bytes = s.as_bytes();
    while a < b && bytes[a].is_ascii_whitespace() {
        a += 1;
    }
    while b > a && bytes[b - 1].is_ascii_whitespace() {
        b -= 1;
    }
    (a, b)
}

fn skip_string_literal(bytes: &[u8], quote: usize) -> usize {
    let mut i = quote + 1;
    while i < bytes.len() && bytes[i] != b'"' {
        if bytes[i] == b'\\' {
            i += 1;
        }
        i += 1;
    }
    i
}

/// Byte index of the `)` matching the `(` at `open`, tracking `()[]{}`
/// depth and skipping string literals.
fn matching_paren(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i64;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string_literal(bytes, i),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether depth 0 of `s` contains an operator or keyword that must keep
/// the level from splitting at `&&` (see `top_level_conjunct_ranges`).
fn level_blocks_conjunct_split(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut depth = 0i64;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = skip_string_literal(bytes, i),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'|' if depth == 0 => return true,
            b'=' if depth == 0 && bytes.get(i + 1) == Some(&b'>') => return true,
            _ if depth == 0 && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let preceded = start > 0
                    && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
                if !preceded && matches!(&s[start..i], "if" | "then" | "else" | "match") {
                    return true;
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Like `quantifier_spans`, but keeps only the spans that cover a whole
/// leaf top-level conjunct — quantifiers nested under `||`, `!`, `if`,
/// parens shared with other text, etc. stay in the requires text and are
/// lowered in place by `expr_to_z3` instead of being hoisted into
/// `forall_constraints`.
fn top_level_quantifier_spans(requires: &str) -> Vec<(usize, usize, usize, QuantifierType)> {
    let leaves = top_level_conjunct_ranges(requires);
    quantifier_spans(requires)
        .into_iter()
        .filter(|(start, _inner_start, end_pos, _q_type)| {
            let end = (*end_pos + 1).min(requires.len());
            leaves.contains(&(*start, end))
        })
        .collect()
}

fn extract_quantifiers(requires: &str) -> Vec<Quantifier> {
    let mut quantifiers = Vec::new();
    for (_start, inner_start, end_pos, q_type) in top_level_quantifier_spans(requires) {
        let inner = &requires[inner_start..end_pos];
        // Split on top-level commas only — bound expressions like
        // `min(0, n)` contain commas inside parens.
        let mut parts: Vec<&str> = Vec::new();
        let mut last = 0;
        let mut inner_depth = 0;
        for (i, c) in inner.char_indices() {
            match c {
                '(' => inner_depth += 1,
                ')' => inner_depth -= 1,
                ',' if inner_depth == 0 && parts.len() < 3 => {
                    parts.push(&inner[last..i]);
                    last = i + 1;
                }
                _ => {}
            }
        }
        parts.push(&inner[last..]);
        if parts.len() >= 4 {
            let condition = parts[3].trim();
            // A single trailing comma before the quantifier's closing paren
            // is an argument-list separator, not part of the condition.
            let condition = condition
                .strip_suffix(',')
                .map(str::trim_end)
                .unwrap_or(condition);
            quantifiers.push(Quantifier {
                q_type,
                var: parts[0].trim().to_string(),
                start: parts[1].trim().to_string(),
                end: parts[2].trim().to_string(),
                condition: condition.to_string(),
            });
        }
    }
    quantifiers
}

fn strip_quantifiers(requires: &str) -> String {
    let mut result = String::with_capacity(requires.len());
    let mut last = 0;
    for (start, _inner_start, end_pos, _q_type) in top_level_quantifier_spans(requires) {
        result.push_str(&requires[last..start]);
        result.push_str("true");
        // Unclosed `forall(` scans to the end of the string — clamp so
        // the final slice below stays in bounds.
        last = (end_pos + 1).min(requires.len());
    }
    result.push_str(&requires[last..]);
    result
}

// =============================================================================
// Backward-compatible public API
// =============================================================================

pub fn parse_module_from_source(source: &str) -> Vec<Item> {
    let mut lexer = super::lexer::Lexer::new(source);
    let tokens = lexer.tokenize();
    let mut ctx = ParseContext::new(tokens);
    parse_module_from_tokens(&mut ctx)
}

/// Fail-closed variant of `parse_module_from_source`: returns the items
/// plus surfaces any tokens the grammar expected but did not find, so
/// callers like `mumei check` can reject malformed input instead of
/// silently reporting success.
pub fn parse_module_from_source_checked(source: &str) -> Result<Vec<Item>, Vec<String>> {
    let mut lexer = super::lexer::Lexer::new(source);
    let tokens = lexer.tokenize_checked()?;
    let mut ctx = ParseContext::new(tokens);
    ctx.checked = true;
    let items = parse_module_from_tokens(&mut ctx);
    let failures = ctx.expect_failures();
    if failures.is_empty() {
        Ok(items)
    } else {
        Err(failures.to_vec())
    }
}

pub fn parse_atom_from_source(source: &str) -> Atom {
    let mut lexer = super::lexer::Lexer::new(source);
    let tokens = lexer.tokenize();
    let mut ctx = ParseContext::new(tokens);
    let start_tok = ctx.tokens_ref()[0].clone();
    let mut is_async = false;
    let mut trust_level = TrustLevel::Verified;
    loop {
        match ctx.peek() {
            Token::Async => {
                is_async = true;
                ctx.advance();
            }
            Token::Trusted => {
                trust_level = TrustLevel::Trusted;
                ctx.advance();
            }
            Token::Unverified => {
                trust_level = TrustLevel::Unverified;
                ctx.advance();
            }
            _ => break,
        }
    }
    if ctx.peek() == &Token::Atom {
        ctx.advance();
    }
    let mut atom = parse_atom_body(&mut ctx, &start_tok);
    atom.is_async = is_async;
    atom.trust_level = trust_level;
    atom
}

#[allow(dead_code)]
fn offset_to_line_col(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (i, c) in source.char_indices() {
        if i >= offset {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

#[allow(dead_code)]
fn span_from_offset(source: &str, offset: usize, len: usize) -> Span {
    let (line, col) = offset_to_line_col(source, offset);
    Span::new("", line, col, len)
}
