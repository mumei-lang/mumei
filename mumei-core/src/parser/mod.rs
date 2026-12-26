// =============================================================================
// Parser module: recursive descent parser with proper lexer
// =============================================================================
//
// Module structure:
//   token.rs   — Token enum and SpannedToken
//   lexer.rs   — Lexer: source string → Vec<SpannedToken>
//   ast.rs     — All AST type definitions
//   expr.rs    — Expression and statement parsing (Pratt parser)
//   item.rs    — Top-level item parsing (replaces regex)
//   pattern.rs — Pattern parsing

pub mod ast;
mod capability;
pub mod expr;
pub mod item;
pub mod lexer;
pub mod pattern;
pub mod token;

// Re-export all AST types for backward compatibility
// (callers use `use crate::parser::*`)
pub use ast::*;
pub use capability::{parse_atom_body, parse_atom_body_checked};

// Re-export item helpers that other modules need
pub use item::parse_type_ref;

use token::{SpannedToken, Token};

// =============================================================================
// ParseContext: shared parsing state for expression/statement/pattern parsing
// =============================================================================

/// Shared parsing context used by expr.rs, pattern.rs, etc.
pub struct ParseContext {
    tokens: Vec<SpannedToken>,
    pos: usize,
    expect_failures: Vec<String>,
    track_parens: bool,
    checked: bool,
    source: Option<ModuleSource>,
}

struct ModuleSource {
    text: String,
    bodies: std::collections::HashMap<(usize, usize), OriginalBody>,
}

struct OriginalBody {
    range: std::ops::Range<usize>,
    span: Span,
    has_perform: bool,
}

impl ParseContext {
    pub fn new(tokens: Vec<SpannedToken>) -> Self {
        ParseContext {
            tokens,
            pos: 0,
            expect_failures: Vec::new(),
            track_parens: false,
            checked: false,
            source: None,
        }
    }

    fn with_source(mut self, source: &str) -> Self {
        self.source = Some(ModuleSource {
            text: source.to_owned(),
            bodies: std::collections::HashMap::new(),
        });
        self
    }

    fn record_body_source(&mut self, atom_start: &SpannedToken, start: usize) {
        let Some(source) = &mut self.source else {
            return;
        };
        let Some(body) = self
            .tokens
            .get(start..self.pos)
            .filter(|body| !body.is_empty())
        else {
            return;
        };
        let first = &body[0];
        let range = first.byte_range.start..body.last().unwrap().byte_range.end;
        let span = Span::new("", first.line, first.col, range.len());
        let has_perform = body.iter().any(|tok| tok.token == Token::Perform);
        source.bodies.insert(
            (atom_start.line, atom_start.col),
            OriginalBody {
                range,
                span,
                has_perform,
            },
        );
    }

    fn preserve_perform_body(&mut self, atom: &mut Atom) {
        let Some(source) = &mut self.source else {
            return;
        };
        let Some(OriginalBody {
            range,
            span,
            has_perform,
        }) = source.bodies.remove(&(atom.span.line, atom.span.col))
        else {
            return;
        };
        if has_perform
            || atom.params.iter().any(|param| {
                param
                    .type_ref
                    .as_ref()
                    .is_some_and(|ty| ty.capability.is_some())
            })
        {
            atom.body_expr = source.text[range].to_owned();
            atom.body_span = Some(span);
        }
    }

    /// Preserve whether a comparison was explicitly parenthesized until
    /// comparison-chain normalization has used that boundary.
    pub(crate) fn new_tracking_parens(tokens: Vec<SpannedToken>) -> Self {
        let mut ctx = Self::new(tokens);
        ctx.track_parens = true;
        ctx
    }

    pub(crate) fn track_parens(&self) -> bool {
        self.track_parens
    }

    /// Diagnostics recorded by `expect` calls whose token was missing.
    /// Callers that want fail-closed parsing (e.g. `mumei check`) read
    /// these after parsing instead of losing the information.
    pub fn expect_failures(&self) -> &[String] {
        &self.expect_failures
    }

    /// Record a non-`expect` syntax failure (e.g. an unrecognized clause
    /// keyword a grammar loop skipped past) so fail-closed callers treat
    /// the input as malformed just like a missing expected token.
    pub fn syntax_failure(&mut self, message: String) {
        if self.expect_failures.len() < 100 {
            self.expect_failures.push(message);
        }
    }

    pub fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .map(|t| &t.token)
            .unwrap_or(&Token::Eof)
    }

    pub fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset).map(|t| &t.token)
    }

    pub fn advance(&mut self) -> &SpannedToken {
        let tok = &self.tokens[self.pos];
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        tok
    }

    /// Split the `>>` token at the cursor into two `>` tokens.
    ///
    /// The lexer merges `>>` into a shift token, so a generic argument list
    /// closes two nesting levels at once. When only one level is open the
    /// second `>` belongs to the surrounding grammar (and is a syntax error
    /// there), so it is put back into the stream instead of being swallowed.
    pub fn split_shr(&mut self) {
        if self.peek() != &Token::Shr {
            return;
        }
        let (line, col) = (self.tokens[self.pos].line, self.tokens[self.pos].col);
        let offset = self.tokens[self.pos].byte_range.start;
        let first = SpannedToken {
            token: Token::Gt,
            line,
            col,
            len: 1,
            byte_range: offset..offset + 1,
        };
        let second = SpannedToken {
            token: Token::Gt,
            line,
            col: col + 1,
            len: 1,
            byte_range: offset + 1..offset + 2,
        };
        self.tokens
            .splice(self.pos..=self.pos, [first, second])
            .for_each(drop);
    }

    pub fn expect(&mut self, expected: Token) {
        if self.peek() == &expected {
            self.advance();
        } else {
            // Tolerant by design (the parser recovers and continues), but
            // record the miss so callers can elect to treat malformed
            // input as an error instead of silently accepting it.
            let (found, line, col) = match self.tokens.get(self.pos) {
                Some(tok) => (format!("{}", tok.token), tok.line, tok.col),
                None => ("<eof>".to_string(), 0, 0),
            };
            if self.expect_failures.len() < 100 {
                self.expect_failures.push(format!(
                    "expected {expected}, found {found} at {line}:{col}"
                ));
            }
        }
    }

    pub fn tokens_ref(&self) -> &[SpannedToken] {
        &self.tokens
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Snapshot for speculative parsing. `split_shr` mutates the token
    /// stream (a `>>` becomes two `>` tokens), so rolling back a failed
    /// lookahead needs the pre-split stream, not just the cursor.
    pub(crate) fn snapshot(&self) -> (usize, Vec<SpannedToken>) {
        (self.pos, self.tokens.clone())
    }

    /// Rewind to a `snapshot` taken before a speculative parse, undoing
    /// any `split_shr` splices made since.
    pub(crate) fn rewind(&mut self, snapshot: (usize, Vec<SpannedToken>)) {
        self.pos = snapshot.0;
        self.tokens = snapshot.1;
    }

    /// Get a Span from the current token position.
    pub fn current_span(&self) -> crate::parser::Span {
        if let Some(tok) = self.tokens.get(self.pos) {
            crate::parser::Span::new("", tok.line, tok.col, tok.len)
        } else {
            crate::parser::Span::default()
        }
    }

    pub fn expect_ident(&mut self) -> String {
        match self.peek().clone() {
            Token::Ident(s) => {
                self.advance();
                s
            }
            // Many keywords can appear as identifiers in various contexts
            ref tok => {
                let name = format!("{}", tok);
                if name.chars().next().is_some_and(|c| c.is_alphabetic()) {
                    self.advance();
                    name
                } else {
                    self.advance();
                    "unknown".to_string()
                }
            }
        }
    }
}

// =============================================================================
// Public API — same signatures as the old parser.rs
// =============================================================================

/// Parse a full module source into a list of Items.
pub fn parse_module(source: &str) -> Vec<Item> {
    item::parse_module_from_source(source)
}

/// Strict variant of `parse_module`: returns the accumulated `expect`
/// diagnostics as `Err` when any token the grammar required was missing,
/// so a syntactically malformed `.mm` file cannot report success.
pub fn parse_module_checked(source: &str) -> Result<Vec<Item>, Vec<String>> {
    item::parse_module_from_source_checked(source)
}

/// Parse a pure expression (for requires/ensures/conditions).
pub fn parse_expression(input: &str) -> Expr {
    let mut lexer = lexer::Lexer::new(input);
    let tokens = lexer.tokenize();
    let mut ctx = ParseContext::new_tracking_parens(tokens);
    let parsed = expr::parse_expr(&mut ctx, 0);
    expr::normalize_comparison_chains(parsed)
}

/// Parse a body expression (blocks and statements).
pub fn parse_body_expr(input: &str) -> Stmt {
    let mut lexer = lexer::Lexer::new(input);
    let tokens = lexer.tokenize();
    let mut ctx = ParseContext::new(tokens);
    expr::parse_block_or_stmt(&mut ctx)
}

/// Fail-closed variant of `parse_expression`: returns the recorded
/// `expect`/`syntax_failure` diagnostics as `Err`, and also rejects input that
/// leaves trailing tokens after the expression (e.g. `x > 0 -> y` keeps `-> y`
/// unconsumed). Use this when the parsed AST feeds code generation rather than
/// a tolerant path.
pub fn parse_expression_checked(input: &str) -> Result<Expr, Vec<String>> {
    let mut lexer = lexer::Lexer::new(input);
    let tokens = lexer.tokenize_checked()?;
    let mut ctx = ParseContext::new_tracking_parens(tokens);
    let parsed = expr::parse_expr(&mut ctx, 0);
    let mut failures = ctx.expect_failures().to_vec();
    if expr::nested_comparison_chain_operand(&parsed) {
        failures.push("nested comparison inside a comparison-chain operand".to_owned());
    }
    if ctx.peek() != &Token::Eof {
        failures.push(format!(
            "unexpected trailing input starting at token `{:?}`",
            ctx.peek()
        ));
    }
    if failures.is_empty() {
        Ok(expr::normalize_comparison_chains(parsed))
    } else {
        Err(failures)
    }
}

/// Fail-closed variant of `parse_body_expr`: returns the recorded
/// `expect`/`syntax_failure` diagnostics as `Err` so callers can reject a
/// malformed atom body instead of running verification on a recovered AST.
pub fn parse_body_expr_checked(input: &str) -> Result<Stmt, Vec<String>> {
    let mut lexer = lexer::Lexer::new(input);
    let tokens = lexer.tokenize_checked()?;
    let mut ctx = ParseContext::new(tokens);
    let stmt = expr::parse_block_or_stmt(&mut ctx);
    let mut failures = ctx.expect_failures().to_vec();
    if ctx.peek() != &Token::Eof {
        failures.push(format!(
            "unexpected trailing input starting at token `{:?}`",
            ctx.peek()
        ));
    }
    if failures.is_empty() {
        Ok(stmt)
    } else {
        Err(failures)
    }
}

/// Parse a single atom definition from source text.
// NOTE: parse_atom is a public API preserved for backward compatibility and used in tests (e.g., test_parse_task_group)
#[allow(dead_code)]
pub fn parse_atom(source: &str) -> Atom {
    item::parse_atom_from_source(source)
}

/// Legacy tokenize function for backward compatibility.
// NOTE: tokenize is a legacy public API preserved for backward compatibility and used in tests (e.g., test_legacy_tokenize_compat)
#[allow(dead_code)]
pub fn tokenize(input: &str) -> Vec<String> {
    lexer::legacy_tokenize(input)
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn capability_atom(body: &str) -> Atom {
        let source = format!(
            "effect SafeFileRead(path: Str) where starts_with(path, \"/tmp/\");\n\
             type FileCap = capability SafeFileRead(path: Str) where starts_with(path, \"/tmp/\");\n\
             atom use_cap(cap: FileCap, p: Str)\n\
             effects: [SafeFileRead(path)]\n\
             requires: true;\n\
             ensures: result >= 0;\n\
             body: {{ {body} }}"
        );
        parse_module(&source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) if atom.name == "use_cap" => Some(atom),
                _ => None,
            })
            .expect("atom use_cap")
    }

    #[test]
    fn test_capability_perform_is_resolved_to_underlying_effect() {
        let atom = capability_atom("perform cap.read(p); 1");
        assert_eq!(atom.body_expr, "{ perform cap.read(p); 1 }");
        assert_perform_statements(&atom, &[Some("cap")]);
    }

    #[test]
    fn test_capability_body_preserves_source() {
        let body = "let msg = \"é: perform cap.read(p)\"; // perform cap.read(p)\n    perform cap.read(p); 1";
        let atom = capability_atom(body);
        assert_eq!(atom.body_expr, format!("{{ {body} }}"));
        let Stmt::Block(stmts, _) = parse_atom_body_checked(&atom).unwrap() else {
            panic!("expected block");
        };
        assert!(matches!(&stmts[0], Stmt::Let { value, .. }
            if matches!(value.as_ref(), Expr::StringLit(s) if s == "é: perform cap.read(p)")));
        let Stmt::Expr(
            Expr::Perform {
                span: Some(span), ..
            },
            _,
        ) = &stmts[1]
        else {
            panic!("expected perform with source span");
        };
        assert_eq!((span.line, span.col, span.len), (8, 5, 7));
    }

    fn assert_perform_statements(atom: &Atom, expected: &[Option<&str>]) {
        use crate::hir::{lower_atom_to_hir, HirExpr, HirStmt};

        let hir = lower_atom_to_hir(atom);
        let Stmt::Block(ast_stmts, _) = parse_atom_body_checked(atom).unwrap() else {
            panic!("expected AST block");
        };
        let HirStmt::Block {
            stmts: hir_stmts, ..
        } = &hir.body
        else {
            panic!("expected HIR block");
        };
        assert_eq!(hir_stmts.len(), expected.len());
        for ((ast, hir), expected_receiver) in ast_stmts.iter().zip(hir_stmts).zip(expected) {
            let Stmt::Expr(
                Expr::Perform {
                    effect,
                    receiver,
                    span,
                    ..
                },
                _,
            ) = ast
            else {
                panic!("expected AST perform");
            };
            let HirStmt::Expr(HirExpr::Perform {
                effect: hir_effect,
                receiver: hir_receiver,
                span: hir_span,
                effect_usage,
                ..
            }) = hir
            else {
                panic!("expected HIR perform");
            };
            assert_eq!(effect, "SafeFileRead");
            assert_eq!(receiver.as_deref(), *expected_receiver);
            assert!(span.is_some());
            assert_eq!(
                (hir_effect, hir_receiver, hir_span),
                (effect, receiver, span)
            );
            assert_eq!(effect_usage.as_ref().unwrap().receiver, *receiver);
        }
    }

    #[test]
    fn test_performs_preserve_same_type_and_distinct_type_receivers() {
        for second_type in ["FileCap", "OtherCap"] {
            let source = format!(
                "effect SafeFileRead(path: Str);\n\
                 type FileCap = capability SafeFileRead(path: Str);\n\
                 type OtherCap = capability SafeFileRead(path: Str);\n\
                 atom read(cap1: FileCap, cap2: {second_type}, p: Str)\n\
                 body: {{ perform cap1.read(p); perform cap2.read(p); perform SafeFileRead.read(p); 1 }}"
            );
            let items = parse_module_checked(&source).unwrap();
            let Item::Atom(atom) = &items[3] else {
                panic!("expected atom");
            };
            assert_perform_statements(atom, &[Some("cap1"), Some("cap2"), None]);
        }
    }

    #[test]
    fn test_capability_perform_in_impl_method() {
        let items = parse_module_checked(
            "effect SafeFileRead(path: Str);\n\
             type FileCap = capability SafeFileRead(path: Str);\n\
             impl Reader { atom read(cap: FileCap, p: Str) body: { perform cap.read(p); 1 } }",
        )
        .unwrap();
        let Item::ImplBlock(implementation) = &items[2] else {
            panic!("expected impl");
        };
        assert_perform_statements(&implementation.methods[0], &[Some("cap")]);
    }

    #[test]
    fn test_capability_perform_nested_and_shadowed() {
        let atom = capability_atom(
            "let callback = |cap| perform cap.read(p);\n\
             let capture = |x| perform cap.read(x);\n\
             let nested = if true { let cap = perform cap.read(p); perform cap.read(p) }\n\
             else { match p { cap => perform cap.read(p), _ => perform cap.read(p) } };\n\
             while false invariant: true { consume_arg(perform cap.read(p), 1 + perform cap.read(p)); };\n\
             perform cap.read(perform cap.read(p))",
        );
        fn assert_site(expr: &Expr, resolved: bool) -> &[Expr] {
            let Expr::Perform {
                effect,
                receiver,
                args,
                ..
            } = expr
            else {
                panic!("expected perform, found {expr:?}");
            };
            assert_eq!(effect, if resolved { "SafeFileRead" } else { "cap" });
            assert_eq!(receiver.as_deref(), resolved.then_some("cap"));
            args
        }
        let stmt = parse_atom_body_checked(&atom).unwrap();
        let Stmt::Block(stmts, _) = stmt else {
            panic!("expected block")
        };
        let [callback, capture, nested, while_loop, outer] = stmts.as_slice() else {
            panic!("expected five statements");
        };
        for (stmt, resolved) in [(callback, false), (capture, true)] {
            let Stmt::Let { value, .. } = stmt else {
                panic!("expected let")
            };
            let Expr::Lambda { body, .. } = value.as_ref() else {
                panic!("expected lambda")
            };
            let Stmt::Expr(expr, _) = body.as_ref() else {
                panic!("expected lambda expression")
            };
            assert_site(expr, resolved);
        }
        let Stmt::Let { value, .. } = nested else {
            panic!("expected let")
        };
        let Expr::IfThenElse {
            then_branch,
            else_branch,
            ..
        } = value.as_ref()
        else {
            panic!("expected if");
        };
        let Stmt::Block(then_stmts, _) = then_branch.as_ref() else {
            panic!("expected then block")
        };
        let [Stmt::Let { value, .. }, Stmt::Expr(shadowed_expr, _)] = then_stmts.as_slice() else {
            panic!("expected shadowing let");
        };
        assert_site(value, true);
        assert_site(shadowed_expr, false);
        let Stmt::Block(else_stmts, _) = else_branch.as_ref() else {
            panic!("expected else block")
        };
        let [Stmt::Expr(Expr::Match { arms, .. }, _)] = else_stmts.as_slice() else {
            panic!("expected match");
        };
        for (arm, resolved) in arms.iter().zip([false, true]) {
            let Stmt::Expr(expr, _) = arm.body.as_ref() else {
                panic!("expected match expression")
            };
            assert_site(expr, resolved);
        }
        let Stmt::While { body, .. } = while_loop else {
            panic!("expected loop")
        };
        let Stmt::Block(loop_stmts, _) = body.as_ref() else {
            panic!("expected loop block")
        };
        let [Stmt::Expr(Expr::Call(_, args), _)] = loop_stmts.as_slice() else {
            panic!("expected call")
        };
        assert_site(&args[0], true);
        let Expr::BinaryOp(_, _, rhs) = &args[1] else {
            panic!("expected binary operation")
        };
        assert_site(rhs, true);
        let Stmt::Expr(expr, _) = outer else {
            panic!("expected outer expression")
        };
        assert_site(&assert_site(expr, true)[0], true);
    }

    #[test]
    fn test_capability_receivers_in_match_guards_and_for_loops() {
        let atom = capability_atom(
            "match perform cap.read(p) {
                Outer(Inner(cap)) if perform cap.read(p) => perform cap.read(p),
                _ if perform cap.read(p) => perform cap.read(p),
                _ => 0
             };
             for cap in perform cap.read(p)..perform cap.read(p)
                 invariant: perform cap.read(p)
                 decreases: perform cap.read(p)
             { perform cap.read(p); };
             perform cap.read(p)",
        );
        fn assert_site(expr: &Expr, resolved: bool) {
            assert!(
                matches!(expr, Expr::Perform { effect, receiver, .. }
                if effect == if resolved { "SafeFileRead" } else { "cap" }
                    && receiver.as_deref() == resolved.then_some("cap")),
                "{expr:?}"
            );
        }

        let Stmt::Block(stmts, _) = parse_atom_body_checked(&atom).unwrap() else {
            panic!("expected atom block");
        };
        let [Stmt::Expr(Expr::Match { target, arms }, _), Stmt::Block(loop_stmts, _), Stmt::Expr(after, _)] =
            stmts.as_slice()
        else {
            panic!("expected match, desugared for, and final perform");
        };
        assert_site(target, true);
        for (arm, resolved) in arms.iter().zip([false, true]) {
            assert_site(arm.guard.as_deref().unwrap(), resolved);
            let Stmt::Expr(expr, _) = arm.body.as_ref() else {
                panic!("expected match arm expression");
            };
            assert_site(expr, resolved);
        }
        let [Stmt::Let { value: lo, .. }, Stmt::Let { value: hi, .. }, _, Stmt::While {
            invariant,
            decreases,
            body,
            ..
        }] = loop_stmts.as_slice()
        else {
            panic!("expected desugared loop bindings and while");
        };
        assert_site(lo, true);
        assert_site(hi, true);
        let Expr::BinaryOp(_, Op::And, user_invariant) = invariant.as_ref() else {
            panic!("expected user invariant");
        };
        assert_site(user_invariant, false);
        assert_site(decreases.as_deref().unwrap(), false);
        let Stmt::Block(body_stmts, _) = body.as_ref() else {
            panic!("expected loop body");
        };
        let Stmt::Expr(inner, _) = &body_stmts[0] else {
            panic!("expected loop perform");
        };
        assert_site(inner, false);
        assert_site(after, true);
    }

    #[test]
    fn test_perform_span_uses_character_columns_on_first_body_line() {
        let body = "let label = \"é漢\"; perform cap.read(p)";
        let atom = capability_atom(body);
        let Stmt::Block(stmts, _) = parse_atom_body_checked(&atom).unwrap() else {
            panic!("expected atom block");
        };
        let Stmt::Expr(
            Expr::Perform {
                span: Some(span), ..
            },
            _,
        ) = &stmts[1]
        else {
            panic!("expected perform with a source span");
        };
        assert_eq!(
            (span.line, span.col, span.len),
            (7, "body: { let label = \"é漢\"; ".chars().count() + 1, 7)
        );
    }

    #[test]
    fn test_checked_capability_body_rejects_malformed_perform() {
        let atom = capability_atom("perform cap read(p); 1");
        assert!(parse_atom_body_checked(&atom).is_err());
    }

    #[test]
    fn test_capability_body_with_only_comment_and_string_containing_perform() {
        let body = "// perform cap.read(p)\n    \"perform cap.read(p)\"";
        let atom = capability_atom(body);
        assert_eq!(atom.body_expr, format!("{{ {body} }}"));
        let Stmt::Block(stmts, _) = parse_atom_body(&atom) else {
            panic!("expected block");
        };
        assert!(
            matches!(stmts.as_slice(), [Stmt::Expr(Expr::StringLit(s), _)]
            if s == "perform cap.read(p)")
        );
    }

    #[test]
    fn test_parse_type_ref_simple() {
        let tr = parse_type_ref("i64");
        assert_eq!(tr.name, "i64");
        assert!(tr.type_args.is_empty());
    }

    #[test]
    fn test_parse_type_ref_generic() {
        let tr = parse_type_ref("Stack<i64>");
        assert_eq!(tr.name, "Stack");
        assert_eq!(tr.type_args.len(), 1);
        assert_eq!(tr.type_args[0].name, "i64");
    }

    #[test]
    fn test_parse_type_ref_array() {
        let tr = parse_type_ref("[f64]");
        assert_eq!(tr.name, "[]");
        assert_eq!(tr.type_args.len(), 1);
        assert_eq!(tr.type_args[0].name, "f64");
        assert_eq!(tr.display_name(), "[f64]");
    }

    #[test]
    fn test_parse_tuple_return_type() {
        let atom = parse_atom(
            "atom tuple_result(x: u64, y: u64) -> (u64, bool)\n\
             requires: true;\n\
             ensures: true;\n\
             body: x;",
        );
        assert_eq!(atom.return_type.as_deref(), Some("(u64, bool)"));
        let tuple = parse_type_ref("(u64, bool)");
        assert_eq!(tuple.name, "tuple");
        assert_eq!(tuple.tuple_element_types().unwrap().len(), 2);
    }

    /// Root operator of an expression, for precedence assertions.
    fn root_op(source: &str) -> Op {
        match parse_expression(source) {
            Expr::BinaryOp(_, op, _) => op,
            other => panic!("expected a binary expression, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_bitwise_operators() {
        assert_eq!(root_op("a & b"), Op::BitAnd);
        assert_eq!(root_op("a | b"), Op::BitOr);
        assert_eq!(root_op("a ^ b"), Op::BitXor);
        assert_eq!(root_op("x << n"), Op::Shl);
        assert_eq!(root_op("x >> n"), Op::Shr);
    }

    #[test]
    fn test_parse_logical_operators_are_not_bitwise() {
        assert_eq!(root_op("a && b"), Op::And);
        assert_eq!(root_op("a || b"), Op::Or);
    }

    #[test]
    fn test_parse_bitwise_precedence() {
        // `&` binds tighter than `^`, which binds tighter than `|`,
        // and shifts bind tighter than all three but looser than `+`.
        assert_eq!(root_op("a | b ^ c & d"), Op::BitOr);
        assert_eq!(root_op("a ^ b & c"), Op::BitXor);
        assert_eq!(root_op("a & b << c"), Op::BitAnd);
        assert_eq!(root_op("a << b + c"), Op::Shl);
        // Comparisons are looser than bitwise operators, so `a & b == 0`
        // parses as `(a & b) == 0`.
        let cmp = parse_expression("a & b == 0");
        match cmp {
            Expr::BinaryOp(lhs, Op::Eq, _) => {
                assert!(matches!(*lhs, Expr::BinaryOp(_, Op::BitAnd, _)));
            }
            other => panic!("expected `(a & b) == 0`, got {other:?}"),
        }
    }

    #[test]
    fn test_prefix_not_and_minus_bind_field_access() {
        // `!r.ok` is `!(r.ok)`, not `(!r).ok`.
        match parse_expression("!r.ok") {
            Expr::IfThenElse { cond, .. } => {
                assert!(
                    matches!(*cond, Expr::FieldAccess(_, ref f) if f == "ok"),
                    "{cond:?}"
                );
            }
            other => panic!("expected `!(r.ok)`, got {other:?}"),
        }
        match parse_expression("!a.b.c") {
            Expr::IfThenElse { cond, .. } => match *cond {
                Expr::FieldAccess(inner, f) => {
                    assert_eq!(f, "c");
                    assert!(matches!(*inner, Expr::FieldAccess(_, ref g) if g == "b"));
                }
                other => panic!("expected `!(a.b.c)`, got {other:?}"),
            },
            other => panic!("expected `!(a.b.c)`, got {other:?}"),
        }
        // `-p.x` is `0 - (p.x)`.
        match parse_expression("-p.x") {
            Expr::BinaryOp(lhs, Op::Sub, rhs) => {
                assert!(matches!(*lhs, Expr::Number(0)));
                assert!(
                    matches!(*rhs, Expr::FieldAccess(_, ref f) if f == "x"),
                    "{rhs:?}"
                );
            }
            other => panic!("expected `0 - p.x`, got {other:?}"),
        }
        // Infix operators still bind looser than the prefix.
        match parse_expression("!a.ok && b") {
            Expr::BinaryOp(lhs, Op::And, _) => {
                assert!(matches!(*lhs, Expr::IfThenElse { .. }));
            }
            other => panic!("expected `(!a.ok) && b`, got {other:?}"),
        }
        match parse_expression("-a + b") {
            Expr::BinaryOp(lhs, Op::Add, _) => {
                assert!(matches!(*lhs, Expr::BinaryOp(_, Op::Sub, _)));
            }
            other => panic!("expected `(-a) + b`, got {other:?}"),
        }
        match parse_expression("!f(x) || y") {
            Expr::BinaryOp(lhs, Op::Or, _) => {
                assert!(matches!(*lhs, Expr::IfThenElse { .. }));
            }
            other => panic!("expected `(!f(x)) || y`, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_lambda_still_uses_bar() {
        // Prefix `|` keeps introducing a lambda even though infix `|` is now
        // bitwise OR.
        let expr = parse_expression("map(xs, |x| x + 1)");
        match expr {
            Expr::Call(name, args) => {
                assert_eq!(name, "map");
                assert_eq!(args.len(), 2);
                assert!(matches!(args[1], Expr::Lambda { .. }));
            }
            other => panic!("expected a call with a lambda argument, got {other:?}"),
        }
    }

    #[test]
    fn test_lexer_keeps_pipeline_and_bitwise_tokens_distinct() {
        let mut lexer = lexer::Lexer::new("a |> f | b || c & d && e ^ g << h >> i");
        let tokens: Vec<_> = lexer.tokenize().into_iter().map(|t| t.token).collect();
        assert_eq!(
            tokens
                .iter()
                .filter(|t| matches!(
                    t,
                    token::Token::Pipe
                        | token::Token::Bar
                        | token::Token::Or
                        | token::Token::Amp
                        | token::Token::And
                        | token::Token::Caret
                        | token::Token::Shl
                        | token::Token::Shr
                ))
                .count(),
            8,
            "unexpected tokenization: {tokens:?}"
        );
        assert_eq!(tokens[1], token::Token::Pipe);
        assert_eq!(tokens[3], token::Token::Bar);
        assert_eq!(tokens[5], token::Token::Or);
        assert_eq!(tokens[7], token::Token::Amp);
        assert_eq!(tokens[9], token::Token::And);
        assert_eq!(tokens[11], token::Token::Caret);
        assert_eq!(tokens[13], token::Token::Shl);
        assert_eq!(tokens[15], token::Token::Shr);
    }

    #[test]
    fn test_parse_effect_alias_bar_is_not_bitwise() {
        let items = parse_module("effect IoLike = Read | Write;\n");
        let alias = items
            .iter()
            .find_map(|item| match item {
                Item::EffectDef(def) if def.name == "IoLike" => Some(def),
                _ => None,
            })
            .expect("effect alias must still parse as an effect definition");
        assert_eq!(alias.includes, vec!["Read", "Write"]);
    }

    #[test]
    fn test_parse_atom_semantics_metadata() {
        let atom = parse_atom(
            "atom wrapping(a: i64, b: i64) -> i64\n\
             semantics: bitvec;\n\
             requires: true;\n\
             ensures: result == a + b;\n\
             body: a + b;",
        );
        assert_eq!(
            atom.spec_metadata.get("semantics").map(String::as_str),
            Some("bitvec")
        );
    }

    #[test]
    fn test_parse_explicit_type_arg_call() {
        // `name<T, …>(args)` produces `Expr::Call` whose name carries the
        // instantiation — the same key the monomorphizer/atom registry use.
        let expr = parse_expression("apply<i64, Network>(42, atom_ref(net_fn))");
        match expr {
            Expr::Call(name, args) => {
                assert_eq!(name, "apply<i64, Network>");
                assert_eq!(args.len(), 2);
                assert!(matches!(args[1], Expr::AtomRef { .. }));
            }
            other => panic!("expected explicit-type call, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_explicit_type_arg_call_spacing_and_nesting() {
        for (src, expected) in [
            ("f<i64>(x)", "f<i64>"),
            ("f < i64 > (x)", "f<i64>"),
            ("pipe<[i64]>(x)", "pipe<[i64]>"),
            ("f<Map<String, i64>>(x)", "f<Map<String, i64>>"),
            ("f<A<B<C>>>(x)", "f<A<B<C>>>"),
        ] {
            match parse_expression(src) {
                Expr::Call(name, _) => assert_eq!(name, expected, "src: {src}"),
                other => panic!("expected explicit-type call for {src}, got {other:?}"),
            }
        }
    }

    #[test]
    fn test_parse_less_than_still_comparison() {
        // Without the `>` `(` terminator the `<` stays a comparison —
        // including `>>` that a speculative scan spliced and undid.
        for src in [
            "a < b",
            "a < b > c",
            "a < 1",
            "a < f<c >> d",
            "a < b[i]",
            "a < b >",
        ] {
            assert!(
                matches!(parse_expression(src), Expr::BinaryOp(..)),
                "expected comparison for {src}"
            );
        }
        // `a < b > c` normalizes to a conjunction of comparisons.
        match parse_expression("a < b > c") {
            Expr::BinaryOp(_, Op::And, _) => {}
            other => panic!("expected chained comparison, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_explicit_call_nested_in_comparison_rhs() {
        match parse_expression("a < f<i64>(x)") {
            Expr::BinaryOp(_, Op::Lt, rhs) => {
                assert!(matches!(*rhs, Expr::Call(ref n, _) if n == "f<i64>"));
            }
            other => panic!("expected `a < f<i64>(x)` comparison, got {other:?}"),
        }
    }

    #[test]
    fn test_while_cond_less_than_not_generic_call() {
        let stmt = parse_body_expr(
            "while i < n invariant: i >= 0 && i <= n decreases: n - i { i = i + 1 }",
        );
        match stmt {
            Stmt::While { cond, .. } => {
                assert!(matches!(*cond, Expr::BinaryOp(_, Op::Lt, _)));
            }
            other => panic!("expected while, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_type_ref_nested() {
        let tr = parse_type_ref("Map<String, List<i64>>");
        assert_eq!(tr.name, "Map");
        assert_eq!(tr.type_args.len(), 2);
        assert_eq!(tr.type_args[0].name, "String");
        assert_eq!(tr.type_args[1].name, "List");
        assert_eq!(tr.type_args[1].type_args[0].name, "i64");
    }

    #[test]
    fn test_parse_type_ref_display() {
        let tr = parse_type_ref("Stack<i64>");
        assert_eq!(tr.display_name(), "Stack<i64>");

        let tr2 = parse_type_ref("Map<String, List<i64>>");
        assert_eq!(tr2.display_name(), "Map<String, List<i64>>");
    }

    #[test]
    fn test_parse_type_ref_fn() {
        let tr = parse_type_ref("atom_ref(i64) -> i64");
        assert!(tr.is_fn_type());
        assert_eq!(tr.type_args.len(), 2);
    }

    #[test]
    fn test_parse_type_ref_fn_multi_param() {
        let tr = parse_type_ref("atom_ref(i64, i64) -> i64");
        assert!(tr.is_fn_type());
        assert_eq!(tr.type_args.len(), 3);
    }

    #[test]
    fn test_parse_struct() {
        let source = "struct Point { x: f64, y: f64 }";
        let items = parse_module(source);
        let structs: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::StructDef(s) = i {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(structs.len(), 1);
        assert_eq!(structs[0].name, "Point");
        assert_eq!(structs[0].fields.len(), 2);
    }

    #[test]
    fn test_parse_struct_invariant() {
        let source = "struct Scheduler {\n\
            active_tasks: i64 where v >= 0,\n\
            max_tasks: i64 where v > 0,\n\
            invariant: self.active_tasks <= self.max_tasks,\n\
            invariant_count: i64\n\
        }";
        let items = parse_module(source);
        let Some(Item::StructDef(s)) = items.first() else {
            panic!("expected struct");
        };
        assert_eq!(s.fields.len(), 3);
        assert_eq!(s.fields[0].constraint.as_deref(), Some("v >= 0"));
        assert_eq!(s.fields[2].name, "invariant_count");
        assert_eq!(
            s.invariants,
            vec!["self.active_tasks <= self.max_tasks".to_string()]
        );
    }

    #[test]
    fn test_parse_struct_invariant_with_commas() {
        let source = "struct Range {\n\
            lo: i64,\n\
            hi: i64,\n\
            invariant: within(self.lo, self.hi) && forall(i, 0, 2, self.lo <= self.hi),\n\
            width: i64 where v >= 0\n\
        }";
        let items = parse_module(source);
        let Some(Item::StructDef(s)) = items.first() else {
            panic!("expected struct");
        };
        assert_eq!(
            s.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            vec!["lo", "hi", "width"]
        );
        assert_eq!(s.fields[2].constraint.as_deref(), Some("v >= 0"));
        assert_eq!(
            s.invariants,
            vec!["within(self.lo, self.hi) && forall(i, 0, 2, self.lo <= self.hi)".to_string()]
        );
    }

    #[test]
    fn test_parse_struct_without_invariant_has_none() {
        let items = parse_module("struct Point { x: f64, y: f64 }");
        let Some(Item::StructDef(s)) = items.first() else {
            panic!("expected struct");
        };
        assert!(s.invariants.is_empty());
    }

    #[test]
    fn test_parse_generic_struct() {
        let source = "struct Stack<T> { data: T, size: i64 }";
        let items = parse_module(source);
        let structs: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::StructDef(s) = i {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(structs.len(), 1);
        assert_eq!(structs[0].name, "Stack");
        assert_eq!(structs[0].type_params, vec!["T"]);
    }

    #[test]
    fn test_parse_enum() {
        let source = "enum Option<T> { Some(T), None }";
        let items = parse_module(source);
        let enums: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EnumDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(enums.len(), 1);
        assert_eq!(enums[0].name, "Option");
        assert_eq!(enums[0].type_params, vec!["T"]);
        assert_eq!(enums[0].variants.len(), 2);
    }

    #[test]
    fn test_parse_recursive_enum() {
        let source = "enum List { Cons(i64, List), Nil }";
        let items = parse_module(source);
        let enums: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EnumDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(enums.len(), 1);
        assert!(enums[0].is_recursive);
        assert!(enums[0].variants[0].is_recursive);
    }

    #[test]
    fn test_parse_trait() {
        let source = r#"
trait Comparable {
    fn leq(a: Self, b: Self) -> bool;
    law reflexive: leq(x, x) == true;
}
"#;
        let items = parse_module(source);
        let traits: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::TraitDef(t) = i {
                    Some(t)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(traits.len(), 1);
        assert_eq!(traits[0].name, "Comparable");
        assert_eq!(traits[0].methods.len(), 1);
        assert_eq!(traits[0].laws.len(), 1);
    }

    #[test]
    fn test_parse_trait_with_constraint() {
        let source = r#"
trait SafeDiv {
    fn div(a: Self, b: Self where v != 0) -> Self;
}
"#;
        let items = parse_module(source);
        let traits: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::TraitDef(t) = i {
                    Some(t)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(traits.len(), 1);
        assert_eq!(traits[0].methods[0].param_constraints.len(), 2);
        assert_eq!(
            traits[0].methods[0].param_constraints[1],
            Some("v != 0".to_string())
        );
    }

    #[test]
    fn test_parse_impl() {
        let source = r#"
trait Comparable {
    fn leq(a: Self, b: Self) -> bool;
}

impl Comparable for i64 {
    fn leq(a: i64, b: i64) -> bool {
        a <= b
    }
}
"#;
        let items = parse_module(source);
        let impls: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::ImplDef(im) = i {
                    Some(im)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(impls.len(), 1);
        assert_eq!(impls[0].trait_name, "Comparable");
        assert_eq!(impls[0].target_type, "i64");
    }

    #[test]
    fn test_parse_atom_basic() {
        let source = r#"
atom add(a: i64, b: i64)
    requires: a >= 0 && b >= 0;
    ensures: result == a + b;
    body: a + b;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].name, "add");
        assert_eq!(atoms[0].params.len(), 2);
    }

    #[test]
    fn test_parse_optional_clause_labels() {
        let labeled = parse_atom(
            r#"
atom labeled(x: i64) -> i64
    requires "positive input": x > 0;
    requires "small input": x < 10;
    ensures "bounded \"result\"": result >= 0 && result <= 10;
    body: x;
"#,
        );
        let unlabeled = parse_atom(
            r#"
atom labeled(x: i64) -> i64
    requires: x > 0;
    requires: x < 10;
    ensures: result >= 0 && result <= 10;
    body: x;
"#,
        );

        assert_eq!(labeled.requires, unlabeled.requires);
        assert_eq!(labeled.ensures, unlabeled.ensures);
        assert_eq!(
            labeled.clause_labels,
            vec![
                ClauseLabel {
                    kind: ClauseKind::Requires,
                    clause: "x > 0".to_string(),
                    label: "positive input".to_string(),
                },
                ClauseLabel {
                    kind: ClauseKind::Requires,
                    clause: "x < 10".to_string(),
                    label: "small input".to_string(),
                },
                ClauseLabel {
                    kind: ClauseKind::Ensures,
                    clause: "result >= 0 && result <= 10".to_string(),
                    label: "bounded \"result\"".to_string(),
                },
            ]
        );
        assert!(unlabeled.clause_labels.is_empty());
        assert_eq!(
            crate::resolver::compute_proof_hash(&labeled, &crate::verification::ModuleEnv::new()),
            crate::resolver::compute_proof_hash(&unlabeled, &crate::verification::ModuleEnv::new())
        );
        assert_eq!(
            crate::proof_cert::compute_atom_content_hash_v2(&labeled),
            crate::proof_cert::compute_atom_content_hash_v2(&unlabeled)
        );
    }

    #[test]
    fn test_parse_clause_trust_modes_with_optional_labels() {
        let atom = parse_atom(
            r#"
atom modes(x: i64) -> i64
    requires assume "trusted input": x > 0;
    requires check: x < 10;
    ensures assume "trusted result": result > 0;
    ensures check: result < 20;
    body: x;
"#,
        );

        assert_eq!(
            atom.clause_modes,
            vec![
                ClauseMode {
                    kind: ClauseKind::Requires,
                    clause: "x > 0".to_string(),
                    mode: ClauseTrustMode::Assume,
                },
                ClauseMode {
                    kind: ClauseKind::Requires,
                    clause: "x < 10".to_string(),
                    mode: ClauseTrustMode::Check,
                },
                ClauseMode {
                    kind: ClauseKind::Ensures,
                    clause: "result > 0".to_string(),
                    mode: ClauseTrustMode::Assume,
                },
                ClauseMode {
                    kind: ClauseKind::Ensures,
                    clause: "result < 20".to_string(),
                    mode: ClauseTrustMode::Check,
                },
            ]
        );
        assert_eq!(atom.clause_labels.len(), 2);
        assert_eq!(atom.clause_labels[0].label, "trusted input");
        assert_eq!(atom.clause_labels[1].label, "trusted result");

        let errors = item::parse_module_from_source_checked(
            r#"
atom bad_mode(x: i64) -> i64
    requires foo: x > 0;
    ensures: result > 0;
    body: x;
"#,
        )
        .expect_err("unknown clause mode must be a syntax failure");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("unknown clause trust mode 'foo'")),
            "unexpected syntax errors: {errors:?}"
        );
    }

    #[test]
    fn test_parse_rejects_quantified_moded_requires() {
        for (mode, quantifier) in [("check", "forall"), ("assume", "exists")] {
            let source = format!(
                r#"
atom quantified(arr: [i64], n: i64) -> i64
    requires {mode}: {quantifier}(i, 0, n, arr[i] > 0);
    ensures: result > 0;
    body: arr[0];
"#
            );
            let errors = item::parse_module_from_source_checked(&source)
                .expect_err("quantified moded requires must be rejected");
            assert!(
                errors.iter().any(|error| error
                    == "clause trust modes (assume/check) are not supported on requires clauses containing quantifiers (forall/exists)"),
                "unexpected syntax errors: {errors:?}"
            );
        }
    }

    #[test]
    fn test_parse_keeps_unmoded_quantified_requires() {
        let items = item::parse_module_from_source_checked(
            r#"
atom quantified(arr: [i64], n: i64) -> i64
    requires: n >= 1 && forall(i, 0, n, arr[i] > 0);
    ensures: result > 0;
    body: arr[0];
"#,
        )
        .expect("ordinary quantified requires remain supported");
        let atom = items
            .iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("quantified atom");
        assert_eq!(atom.forall_constraints.len(), 1);
    }

    #[test]
    fn test_parse_cover_clauses_and_contextual_cover_identifier() {
        let covered = parse_atom(
            r#"
atom covered(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    cover "zero": result == 0;
    cover: x > 0;
    cover "maximum": x == 100;
    body: x;
"#,
        );

        assert_eq!(
            covered.covers,
            vec![
                CoverClause {
                    clause: "result == 0".to_string(),
                    label: Some("zero".to_string()),
                },
                CoverClause {
                    clause: "x > 0".to_string(),
                    label: None,
                },
                CoverClause {
                    clause: "x == 100".to_string(),
                    label: Some("maximum".to_string()),
                },
            ]
        );

        let identifier = parse_atom(
            r#"
atom identity(cover: i64) -> i64
    body: cover;
"#,
        );
        assert_eq!(identifier.body_expr, "cover");
        assert!(identifier.covers.is_empty());
    }

    #[test]
    fn test_parse_atom_with_trait_bounds() {
        let source = r#"
atom max_val<T: Comparable>(a: T, b: T)
    requires: true;
    ensures: result >= a && result >= b;
    body: if leq(a, b) { b } else { a };
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].type_params, vec!["T"]);
    }

    #[test]
    fn test_parse_resource_def() {
        let source = "resource mutex_a priority: 1 mode: exclusive;";
        let items = parse_module(source);
        let resources: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::ResourceDef(r) = i {
                    Some(r)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].name, "mutex_a");
        assert!(resources[0].state.is_empty());
        assert!(resources[0].invariant.is_none());
        assert_eq!(resources[0].priority, 1);
        assert_eq!(resources[0].mode, ResourceMode::Exclusive);
    }

    #[test]
    fn test_parse_typed_resource_state_and_invariant() {
        let items = parse_module(
            "resource counter { value: i64, ready: bool, ratio: f64 } \
             priority: 1 mode: exclusive invariant: counter.value >= 0;",
        );
        let resource = items
            .iter()
            .find_map(|item| match item {
                Item::ResourceDef(resource) => Some(resource),
                _ => None,
            })
            .expect("resource should parse");
        assert_eq!(
            resource
                .state
                .iter()
                .map(|field| (field.name.as_str(), field.ty.as_str()))
                .collect::<Vec<_>>(),
            vec![("value", "i64"), ("ready", "bool"), ("ratio", "f64")]
        );
        assert!(resource.invariant.is_some());
    }

    #[test]
    fn test_parse_resource_rejects_unsupported_state_type() {
        let failures =
            parse_module_checked("resource counter { value: String } priority: 1 mode: exclusive;")
                .expect_err("unsupported resource state type should fail");
        assert!(failures
            .iter()
            .any(|failure| failure.contains("unsupported type 'String'")));
    }

    #[test]
    fn test_parse_resource_invariant_requires_state() {
        let failures =
            parse_module_checked("resource counter priority: 1 mode: exclusive invariant: true;")
                .expect_err("resource invariant without state should fail");
        assert!(failures
            .iter()
            .any(|failure| failure == "resource invariant requires a state block"));
    }

    #[test]
    fn test_parse_dotted_resource_assignment() {
        let stmt = parse_body_expr_checked("{ counter.value = counter.value + 1; }")
            .expect("dotted assignment should parse");
        let Stmt::Block(stmts, _) = stmt else {
            panic!("expected block");
        };
        let Stmt::Assign { var, .. } = &stmts[0] else {
            panic!("expected assignment");
        };
        assert_eq!(var, "counter.value");
    }

    #[test]
    fn test_parse_async_atom() {
        let source = r#"
async atom fetch(url: i64)
    requires: url >= 0;
    ensures: result >= 0;
    body: url;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(atoms[0].is_async);
    }

    #[test]
    fn test_parse_trusted_atom() {
        let source = r#"
trusted atom ffi_read(fd: i64)
    requires: fd >= 0;
    ensures: result >= 0;
    body: fd;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].trust_level, TrustLevel::Trusted);
    }

    #[test]
    fn test_parse_ref_param() {
        let source = r#"
atom read_data(ref v: i64)
    requires: v >= 0;
    ensures: result == v;
    body: v;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(atoms[0].params[0].is_ref);
        assert!(!atoms[0].params[0].is_ref_mut);
    }

    #[test]
    fn test_parse_ref_mut_param() {
        let source = r#"
atom write_data(ref mut v: i64)
    requires: v >= 0;
    ensures: result >= 0;
    body: v;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(!atoms[0].params[0].is_ref);
        assert!(atoms[0].params[0].is_ref_mut);
    }

    #[test]
    fn test_parse_task_group() {
        let source = r#"
atom concurrent(x: i64)
    requires: x >= 0;
    ensures: result >= 0;
    body: {
        task_group {
            task { x }
            task { x + 1 }
        }
    };
"#;
        let atom = parse_atom(source);
        assert_eq!(atom.name, "concurrent");
    }

    #[test]
    fn test_parse_task_group_any_join_semantics() {
        let body = parse_body_expr(
            r#"{
                task_group:any {
                    task { 1 };
                    task { 2 }
                }
            }"#,
        );

        let Stmt::Block(stmts, _) = body else {
            panic!("expected block body");
        };
        let Stmt::TaskGroup {
            join_semantics,
            children,
            ..
        } = &stmts[0]
        else {
            panic!("expected task_group statement");
        };
        assert_eq!(*join_semantics, JoinSemantics::Any);
        assert!(join_semantics.completes_after_first_child());
        assert!(join_semantics.cancels_remaining_children());
        assert_eq!(children.len(), 2);
    }

    #[test]
    fn test_parse_effect_def() {
        let source = "effect FileWrite;";
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].name, "FileWrite");
    }

    #[test]
    fn test_effect_string_params_decode_escapes_and_do_not_split_escaped_quotes() {
        let source = r#"
atom write() -> i64
    requires: true;
    ensures: result >= 0;
    effects: [FileWrite("a\rb", "x\0y", "a\"b,c")];
    body: 0;
"#;
        let items = parse_module_checked(source).unwrap();
        let atom = items
            .iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("atom");
        assert_eq!(atom.effects.len(), 1);
        assert_eq!(atom.effects[0].params.len(), 3);
        assert_eq!(atom.effects[0].params[0].value, "a\rb");
        assert_eq!(atom.effects[0].params[1].value, "x\0y");
        assert_eq!(atom.effects[0].params[2].value, "a\"b,c");
        let rendered = atom.effects[0].to_string();
        assert!(rendered.contains(r"\r"));
        assert!(rendered.contains(r"\0"));
        assert!(rendered.contains("\\\"b,c"));
        assert!(!rendered.contains('\r'));
        assert!(!rendered.contains('\u{0}'));
    }

    #[test]
    fn test_contract_clauses_reescape_cr_and_nul_for_round_trip() {
        let source = r#"
atom header(value: Str) -> bool
    requires: not_contains(value, "\r") && not_contains(value, "\0");
    ensures: result == true && not_contains(value, "\r") && not_contains(value, "\0");
    body: not_contains(value, "\r") && not_contains(value, "\0");
"#;
        let items = parse_module_checked(source).unwrap();
        let atom = items
            .iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("atom");
        for text in [&atom.requires, &atom.ensures, &atom.body_expr] {
            assert!(text.contains(r"\r"), "missing re-escaped CR in {text:?}");
            assert!(text.contains(r"\0"), "missing re-escaped NUL in {text:?}");
            assert!(!text.contains('\r'), "raw CR leaked into {text:?}");
            assert!(!text.contains('\0'), "raw NUL leaked into {text:?}");
        }
    }

    #[test]
    fn test_parse_effect_with_parent() {
        let source = "effect HttpRead parent: Network;";
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].parent, vec!["Network".to_string()]);
    }

    #[test]
    fn test_parse_effect_with_includes() {
        let source = "effect IO includes: [FileRead, FileWrite];";
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].includes, vec!["FileRead", "FileWrite"]);
    }

    #[test]
    fn test_parse_atom_with_effects() {
        let source = r#"
atom write_log(msg: i64)
    requires: msg >= 0;
    ensures: result >= 0;
    effects: [FileWrite, ConsoleOut];
    body: msg;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].effects.len(), 2);
    }

    #[test]
    fn test_parse_import() {
        let source = r#"import "std/math.mm" as math;"#;
        let items = parse_module(source);
        let imports: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::Import(imp) = i {
                    Some(imp)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].path, "std/math.mm");
        assert_eq!(imports[0].alias.as_deref(), Some("math"));
    }

    #[test]
    fn test_parse_import_no_alias() {
        let source = r#"import "std/math.mm";"#;
        let items = parse_module(source);
        let imports: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::Import(imp) = i {
                    Some(imp)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].path, "std/math.mm");
        assert!(imports[0].alias.is_none());
    }

    #[test]
    fn test_parse_type_def() {
        let source = "type Nat = i64 where v >= 0;";
        let items = parse_module(source);
        let types: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::TypeDef(t) = i {
                    Some(t)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].name, "Nat");
        assert_eq!(types[0].unit, None);
    }

    #[test]
    fn refined_type_operand_uses_the_first_unqualified_value_identifier() {
        for (predicate, expected_operand) in [
            ("(v | 0) <= 10", "v"),
            ("0 <= v && v <= 10", "v"),
            ("(v) <= 10", "v"),
            ("forall(v, 0, 1, v >= 0)", "v"),
            ("forall(i, 0, v, i >= 0)", "v"),
            ("v <= 10 && exists(j, 0, v, j == 1)", "v"),
            ("req_handle > 0", "req_handle"),
            ("len(v) <= 10", "v"),
            ("A::Variant == 1", "v"),
            ("1 <= 10", "v"),
            ("", "v"),
        ] {
            let items = parse_module(&format!("type T = i64 where {predicate};"));
            let refined = items
                .iter()
                .find_map(|item| match item {
                    Item::TypeDef(refined) => Some(refined),
                    _ => None,
                })
                .expect("refined type parsed");
            assert_eq!(refined.operand, expected_operand, "predicate {predicate:?}");
        }
    }

    #[test]
    fn test_parse_type_def_with_unit() {
        let source = r#"
type Usd = i64 unit USD;
type NonNegUsd = i64 unit USD where v >= 0;
type Nat = i64 where v >= 0;
"#;
        let items = parse_module(source);
        let types: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                Item::TypeDef(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(types.len(), 3);

        assert_eq!(types[0].name, "Usd");
        assert_eq!(types[0]._base_type, "i64");
        assert_eq!(types[0].unit.as_deref(), Some("USD"));
        assert_eq!(types[0].operand, "v");
        assert_eq!(types[0].predicate_raw, "true");

        assert_eq!(types[1].name, "NonNegUsd");
        assert_eq!(types[1].unit.as_deref(), Some("USD"));
        assert_eq!(types[1].operand, "v");
        assert!(types[1].predicate_raw.contains(">= 0"));

        assert_eq!(types[2].unit, None);
        assert!(types[2].predicate_raw.contains(">= 0"));
    }

    #[test]
    fn test_parse_atom_with_forall() {
        let source = r#"
atom sum_range(n: i64)
    requires: n >= 0 && forall(i, 0, n, i >= 0);
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(!atoms[0].forall_constraints.is_empty());
        assert_eq!(
            atoms[0].forall_constraints[0].q_type,
            QuantifierType::ForAll
        );
    }

    #[test]
    fn test_parse_atom_with_exists() {
        let source = r#"
atom find_positive(n: i64)
    requires: n > 0 && exists(i, 0, n, i > 0);
    ensures: result >= 0;
    body: 1;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(!atoms[0].forall_constraints.is_empty());
        assert_eq!(
            atoms[0].forall_constraints[0].q_type,
            QuantifierType::Exists
        );
    }

    #[test]
    fn test_forall_constraints_split_on_top_level_commas() {
        // Bound expressions may contain commas inside parens — the four
        // fields must split only at depth-0 commas.
        let source = r#"
atom m(n: i64)
    requires: forall(i, min(0, n), max(n, 0), i >= 0);
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        let q = &atoms[0].forall_constraints[0];
        assert_eq!(q.var, "i");
        assert_eq!(q.start, "min(0, n)");
        assert_eq!(q.end, "max(n, 0)");
        assert_eq!(q.condition, "i >= 0");
    }

    #[test]
    fn test_forall_constraints_strip_one_trailing_argument_comma() {
        let source = r#"
atom m(n: i64)
    requires: forall(i, 0, n, i >= 0,);
    ensures: result >= 0;
    body: 0;
"#;
        let atom = parse_module(source)
            .into_iter()
            .find_map(|item| {
                if let Item::Atom(atom) = item {
                    Some(atom)
                } else {
                    None
                }
            })
            .expect("one atom");
        assert_eq!(atom.forall_constraints.len(), 1);
        assert_eq!(atom.forall_constraints[0].condition, "i >= 0");
    }

    #[test]
    fn test_forall_constraints_skip_nested_quantifiers() {
        // `forall` inside an `exists` condition is part of that exists —
        // hoisting it to a top-level conjunct would free `i` and
        // unsoundly strengthen the hypothesis.
        let source = r#"
atom probe(n: i64)
    requires: n >= 0 && exists(i, 0, n, forall(j, 0, n, i + j >= 0));
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].forall_constraints.len(), 1);
        let q = &atoms[0].forall_constraints[0];
        assert_eq!(q.q_type, QuantifierType::Exists);
        assert_eq!(q.var, "i");
        assert_eq!(q.condition, "forall(j, 0, n, i + j >= 0)");
        assert_eq!(atoms[0].requires, "n >= 0 && true");
    }

    #[test]
    fn test_forall_constraints_unclosed_paren_does_not_panic() {
        // Malformed contract text must not crash the strip pass.
        let source = r#"
atom probe(n: i64)
    requires: n >= 0 && forall(i, 0, n, arr[i] >= 0;
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].requires, "n >= 0 && true");
        assert_eq!(atoms[0].forall_constraints.len(), 1);
        // The unclosed tail is swallowed into the condition — malformed
        // input, but it must not panic.
        assert!(atoms[0].forall_constraints[0]
            .condition
            .starts_with("arr[i] >= 0"));
    }

    fn only_atom(source: &str) -> Atom {
        parse_module(source)
            .into_iter()
            .find_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .expect("one atom")
    }

    #[test]
    fn test_forall_nested_under_disjunction_stays_in_requires() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: n >= 1 && len(arr) >= n && (n == 5 || forall(i, 0, n, arr[i] > 0));
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert!(atom.forall_constraints.is_empty());
        assert_eq!(
            atom.requires,
            "n >= 1 && len(arr) >= n &&(n == 5 || forall(i, 0, n, arr[i] > 0))"
        );
    }

    #[test]
    fn test_forall_nested_under_negation_stays_in_requires() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: n >= 1 && len(arr) >= n && !forall(i, 0, n, arr[i] > 0);
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert!(atom.forall_constraints.is_empty());
        assert_eq!(
            atom.requires,
            "n >= 1 && len(arr) >= n && ! forall(i, 0, n, arr[i] > 0)"
        );
    }

    #[test]
    fn test_forall_wrapped_in_parens_is_extracted() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: n >= 0 && (forall(i, 0, n, arr[i] > 0));
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert_eq!(atom.forall_constraints.len(), 1);
        assert_eq!(atom.requires, "n >= 0 &&(true)");
    }

    #[test]
    fn test_forall_in_repeated_clause_is_extracted() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: n >= 0 && len(arr) >= n;
    requires: forall(i, 0, n, arr[i] > 0);
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert_eq!(atom.forall_constraints.len(), 1);
        assert_eq!(atom.requires, "(n >= 0 && len(arr) >= n) && (true)");
    }

    #[test]
    fn test_forall_under_top_level_disjunction_stays_in_requires() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: a || b && forall(i, 0, n, arr[i] > 0);
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert!(atom.forall_constraints.is_empty());
        assert_eq!(atom.requires, "a || b && forall(i, 0, n, arr[i] > 0)");
    }

    #[test]
    fn test_forall_in_comparison_stays_in_requires() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64, x: i64)
    requires: forall(i, 0, n, arr[i] > 0) == true && x > 0;
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert!(atom.forall_constraints.is_empty());
        assert_eq!(
            atom.requires,
            "forall(i, 0, n, arr[i] > 0) == true && x > 0"
        );
    }

    #[test]
    fn test_forall_next_to_if_expression_stays_in_requires() {
        let atom = only_atom(
            r#"
atom probe(arr: [i64], n: i64)
    requires: if n > 0 { true } else { true } && forall(i, 0, n, arr[i] > 0);
    ensures: result >= 0;
    body: 0;
"#,
        );
        assert!(atom.forall_constraints.is_empty());
        assert_eq!(
            atom.requires,
            "if n > 0 { true} else { true} && forall(i, 0, n, arr[i] > 0)"
        );
    }

    #[test]
    fn test_parse_atom_with_consume() {
        let source = r#"
atom take(x: i64)
    requires: x >= 0;
    ensures: result >= 0;
    consume x;
    body: x;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].consumed_params, vec!["x"]);
    }

    #[test]
    fn test_param_name_strips_ownership_prefixes() {
        // Issue #717: `Param.name` must be the bare identifier; ownership
        // markers live on `consume` / `is_ref` / `is_ref_mut` so spec-side
        // name lookups (`len(xs)`, param equality) resolve.
        let source = r#"
atom f(consume xs: [i64], ref ys: [i64], ref mut zs: [i64], n: i64)
    requires: n >= 0;
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        let params = &atoms[0].params;
        assert_eq!(params[0].name, "xs");
        assert!(params[0].consume);
        assert!(!params[0].is_ref && !params[0].is_ref_mut);
        assert_eq!(params[1].name, "ys");
        assert!(params[1].is_ref && !params[1].is_ref_mut && !params[1].consume);
        assert_eq!(params[2].name, "zs");
        assert!(params[2].is_ref_mut && !params[2].is_ref && !params[2].consume);
        assert_eq!(params[3].name, "n");
        assert!(!params[3].consume && !params[3].is_ref && !params[3].is_ref_mut);
    }

    #[test]
    fn test_consumed_names_unifies_both_spellings() {
        // `consume:` clause targets and signature `consume` markers describe
        // the same concept; `consumed_names()`/`consumes_param()` give the
        // canonical union, deduplicated across spellings.
        let source = r#"
atom f(consume xs: [i64], ys: i64, zs: i64)
    requires: ys >= 0;
    consume ys;
    ensures: result >= 0;
    body: 0;
"#;
        let items = parse_module(source);
        let atom = items
            .iter()
            .find_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .expect("atom");
        assert!(atom.has_consumed_params());
        assert!(atom.consumes_param("xs"));
        assert!(atom.consumes_param("ys"));
        assert!(!atom.consumes_param("zs"));
        assert_eq!(
            atom.consumed_names(),
            vec!["ys".to_string(), "xs".to_string()]
        );
    }

    #[test]
    fn test_parse_atom_with_resources() {
        let source = r#"
atom transfer(x: i64)
    requires: x >= 0;
    ensures: result >= 0;
    resources: [db, cache];
    body: x;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].resources, vec!["db", "cache"]);
    }

    #[test]
    fn test_parse_expression_basic() {
        let expr = parse_expression("a + b * c");
        // Should parse as a + (b * c) due to precedence
        match expr {
            Expr::BinaryOp(_, Op::Add, _) => {}
            _ => panic!("Expected Add at top level"),
        }
    }

    #[test]
    fn test_parse_expression_comparison() {
        let expr = parse_expression("x >= 0 && y <= 10");
        match expr {
            Expr::BinaryOp(_, Op::And, _) => {}
            _ => panic!("Expected And at top level"),
        }
    }

    #[test]
    fn test_parse_expression_normalizes_comparison_chain() {
        let expr = parse_expression("0 <= result <= 10");
        match expr {
            Expr::BinaryOp(left, Op::And, right) => match (*left, *right) {
                (Expr::BinaryOp(_, Op::Le, _), Expr::BinaryOp(_, Op::Le, _)) => {}
                other => panic!("Expected two comparisons joined by And, got {:?}", other),
            },
            other => panic!("Expected And at top level, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_exponent_right_associative() {
        let expr = parse_expression("2 ** 3 ** 2");
        match expr {
            Expr::BinaryOp(left, Op::Pow, right) => {
                assert!(matches!(*left, Expr::Number(2)));
                match *right {
                    Expr::BinaryOp(inner_left, Op::Pow, inner_right) => {
                        assert!(matches!(*inner_left, Expr::Number(3)));
                        assert!(matches!(*inner_right, Expr::Number(2)));
                    }
                    other => panic!("Expected right-associative Pow, got {:?}", other),
                }
            }
            other => panic!("Expected Pow at top level, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_exponent_binds_tighter_than_mul() {
        let expr = parse_expression("2 ** 3 * 4");
        match expr {
            Expr::BinaryOp(left, Op::Mul, right) => {
                assert!(matches!(*right, Expr::Number(4)));
                match *left {
                    Expr::BinaryOp(pow_left, Op::Pow, pow_right) => {
                        assert!(matches!(*pow_left, Expr::Number(2)));
                        assert!(matches!(*pow_right, Expr::Number(3)));
                    }
                    other => panic!("Expected Pow on left side, got {:?}", other),
                }
            }
            other => panic!("Expected Mul at top level, got {:?}", other),
        }
    }

    #[test]
    fn test_normalize_comparison_chain() {
        let expr = parse_expression("a <= b <= c <= d");

        fn count_op(expr: &Expr, target: &Op) -> usize {
            match expr {
                Expr::BinaryOp(left, op, right) => {
                    count_op(left, target) + count_op(right, target) + usize::from(op == target)
                }
                _ => 0,
            }
        }

        assert_eq!(count_op(&expr, &Op::And), 2);
        assert_eq!(count_op(&expr, &Op::Le), 3);
    }

    #[test]
    fn test_ordering_binds_tighter_than_equality() {
        let expr = parse_expression("result == a >= b");
        match expr {
            Expr::BinaryOp(left, Op::Eq, right) => {
                assert!(matches!(*left, Expr::Variable(ref name) if name == "result"));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::Ge, _)));
            }
            other => panic!("Expected result == (a >= b), got {:?}", other),
        }
        match parse_expression("a < b != c < d") {
            Expr::BinaryOp(left, Op::Neq, right) => {
                assert!(matches!(*left, Expr::BinaryOp(_, Op::Lt, _)));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::Lt, _)));
            }
            other => panic!("Expected (a < b) != (c < d), got {:?}", other),
        }
    }

    #[test]
    fn test_equality_chain_is_still_a_chain() {
        match parse_expression("a == b == c") {
            Expr::BinaryOp(left, Op::And, right) => {
                assert!(matches!(*left, Expr::BinaryOp(_, Op::Eq, _)));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::Eq, _)));
            }
            other => panic!("Expected a == b && b == c, got {:?}", other),
        }
        match parse_expression("result == 0 <= x < n") {
            Expr::BinaryOp(left, Op::Eq, right) => {
                assert!(matches!(*left, Expr::Variable(_)));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::And, _)));
            }
            other => panic!("Expected result == (0 <= x && x < n), got {:?}", other),
        }
    }

    #[test]
    fn parenthesized_comparison_operand_is_not_chain_normalized() {
        match parse_expression("(false == false) == false") {
            Expr::BinaryOp(left, Op::Eq, right) => {
                assert!(matches!(*left, Expr::BinaryOp(_, Op::Eq, _)));
                assert!(matches!(*right, Expr::Variable(ref name) if name == "false"));
            }
            other => panic!("expected left-associative equality, got {:?}", other),
        }
        assert!(matches!(
            parse_expression("a == b == c"),
            Expr::BinaryOp(_, Op::And, _)
        ));
    }

    #[test]
    fn parenthesized_comparison_does_not_disable_independent_chain_normalization() {
        match parse_expression("(false == false) == false && a == b == c") {
            Expr::BinaryOp(left, Op::And, right) => {
                assert!(matches!(*left, Expr::BinaryOp(_, Op::Eq, _)));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::And, _)));
            }
            other => panic!(
                "expected independent equality chain to normalize, got {:?}",
                other
            ),
        }
    }

    #[test]
    fn tolerant_parse_normalizes_middle_comparison_operands_correctly() {
        match parse_expression("a == x < y == b") {
            Expr::BinaryOp(left, Op::And, right) => {
                assert!(matches!(*left, Expr::BinaryOp(_, Op::Eq, _)));
                assert!(matches!(*right, Expr::BinaryOp(_, Op::Eq, _)));
            }
            other => panic!(
                "expected middle comparison to duplicate into both links, got {:?}",
                other
            ),
        }
    }

    #[test]
    fn parenthesized_comparison_inside_for_body_does_not_confuse_assignment_scan() {
        let _ = parse_expression("{ for i in 0..n { x = (a < b) == c }; i }");
    }

    #[test]
    fn checked_parse_rejects_nested_comparison_chain_operands() {
        assert!(parse_expression_checked("a == b < c == d").is_err());
        assert!(parse_expression_checked("result == x < y == result").is_err());
        assert!(parse_expression_checked("a < (b < c) < d").is_err());
        assert!(parse_expression_checked("x == a < b").is_ok());
        assert!(parse_expression_checked("x < y == a == b").is_ok());
        assert!(parse_expression_checked("0 <= i < len(a)").is_ok());
        assert!(parse_expression_checked("(false == false) == false").is_ok());
    }

    #[test]
    fn test_normalize_non_chain_comparison_is_unchanged() {
        let expr = crate::parser::expr::normalize_comparison_chains(parse_expression("a < b && c"));
        match expr {
            Expr::BinaryOp(left, Op::And, right) => {
                assert!(matches!(*right, Expr::Variable(_)));
                match *left {
                    Expr::BinaryOp(_, Op::Lt, _) => {}
                    other => panic!("Expected comparison on left side, got {:?}", other),
                }
            }
            other => panic!("Expected And at top level, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_expression_implies() {
        let expr = parse_expression("a >= 0 => b >= 0");
        match expr {
            Expr::BinaryOp(_, Op::Implies, _) => {}
            _ => panic!("Expected Implies at top level"),
        }
    }

    #[test]
    fn test_parse_body_let() {
        let stmt = parse_body_expr("let x = 5");
        match stmt {
            Stmt::Let { var, .. } => assert_eq!(var, "x"),
            _ => panic!("Expected Let statement"),
        }
    }

    #[test]
    fn test_parse_body_block() {
        let stmt = parse_body_expr("{ let x = 1; x + 1 }");
        match stmt {
            Stmt::Block(stmts, _) => assert_eq!(stmts.len(), 2),
            _ => panic!("Expected Block"),
        }
    }

    #[test]
    fn test_parse_block_expression_is_expr_block() {
        let expr = parse_expression("{ let t = 1; t }");
        assert!(
            matches!(expr, Expr::Block(_)),
            "expected Expr::Block: {expr:?}"
        );
    }

    #[test]
    fn test_parse_body_if() {
        let stmt = parse_body_expr("if x > 0 { x } else { 0 }");
        match stmt {
            Stmt::Expr(Expr::IfThenElse { .. }, _) => {}
            _ => panic!("Expected IfThenElse"),
        }
    }

    #[test]
    fn test_parse_body_match() {
        let stmt = parse_body_expr("match x { 0 => 1, _ => 2 }");
        match stmt {
            Stmt::Expr(Expr::Match { arms, .. }, _) => assert_eq!(arms.len(), 2),
            _ => panic!("Expected Match"),
        }
    }

    #[test]
    fn test_parse_match_guards() {
        let expr = parse_expression("match amount { a if a <= 10 => 0, _ => 3 }");
        match expr {
            Expr::Match { arms, .. } => {
                assert_eq!(arms.len(), 2);
                assert!(matches!(
                    arms[0].guard.as_deref(),
                    Some(Expr::BinaryOp(left, Op::Le, right))
                        if matches!(left.as_ref(), Expr::Variable(name) if name == "a")
                            && matches!(right.as_ref(), Expr::Number(10))
                ));
                assert!(matches!(
                    arms[0].body.as_ref(),
                    Stmt::Expr(Expr::Number(0), _)
                ));
                assert!(matches!(
                    arms[1].body.as_ref(),
                    Stmt::Expr(Expr::Number(3), _)
                ));
            }
            _ => panic!("Expected guarded Match"),
        }
    }

    #[test]
    fn test_parse_body_while() {
        let stmt = parse_body_expr("{ while x > 0 invariant: x >= 0 { x = x - 1 } }");
        match stmt {
            Stmt::Block(stmts, _) => {
                assert!(matches!(stmts[0], Stmt::While { .. }));
            }
            _ => panic!("Expected Block with While"),
        }
    }

    #[test]
    fn test_parse_atom_ref_call() {
        let expr = parse_expression("call(f, x)");
        match expr {
            Expr::CallRef { args, .. } => assert_eq!(args.len(), 1),
            _ => panic!("Expected CallRef"),
        }
    }

    #[test]
    fn test_parse_atom_ref_expr() {
        let expr = parse_expression("atom_ref(my_func)");
        match expr {
            Expr::AtomRef { name } => assert_eq!(name, "my_func"),
            _ => panic!("Expected AtomRef"),
        }
    }

    #[test]
    fn test_parse_field_access() {
        let expr = parse_expression("point.x");
        match expr {
            Expr::FieldAccess(_, field) => assert_eq!(field, "x"),
            _ => panic!("Expected FieldAccess"),
        }
    }

    #[test]
    fn test_parse_atom_ref_param() {
        let source = r#"
atom apply(x: i64, y: i64, f: atom_ref(i64, i64) -> i64)
    requires: x >= 0;
    ensures: result >= 0;
    body: call(f, x, y);
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].params.len(), 3);
        assert_eq!(atoms[0].params[2].name, "f");
        assert_eq!(
            atoms[0].params[2].type_name.as_deref(),
            Some("atom_ref(i64, i64) -> i64")
        );
        let type_ref = atoms[0].params[2].type_ref.as_ref().unwrap();
        assert!(type_ref.is_fn_type());
        assert_eq!(type_ref.type_args.len(), 3); // 2 params + 1 return
    }

    #[test]
    fn test_parse_extern_block_c() {
        let source = r#"
extern "C" {
    fn printf(fmt: i64) -> i64;
}
"#;
        let items = parse_module(source);
        let externs: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::ExternBlock(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();

        assert_eq!(externs.len(), 1);
        assert_eq!(externs[0].language, "C");
        assert_eq!(externs[0].functions.len(), 1);
        assert_eq!(externs[0].functions[0].name, "printf");
    }

    #[test]
    fn test_parse_extern_block() {
        let source = r#"
extern "Rust" {
    fn sqrt(x: f64) -> f64;
    fn abs(x: i64) -> i64;
}
"#;
        let items = parse_module(source);
        let externs: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::ExternBlock(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(externs.len(), 1);
        assert_eq!(externs[0].language, "Rust");
        assert_eq!(externs[0].functions.len(), 2);
    }

    #[test]
    fn test_parse_extern_block_with_labeled_contracts() {
        let source = r#"
extern "Rust" {
    fn abs(x: i64) -> i64
        requires "nonnegative input": x >= 0;
        ensures "nonnegative result": result >= 0;
}
"#;
        let items = parse_module(source);
        let extern_fn = items
            .iter()
            .find_map(|item| {
                if let Item::ExternBlock(block) = item {
                    block.functions.first()
                } else {
                    None
                }
            })
            .expect("extern function");
        assert_eq!(extern_fn.requires.as_deref(), Some("x >= 0"));
        assert_eq!(extern_fn.ensures.as_deref(), Some("result >= 0"));
    }

    // --- New tests: Lexer and token-based parsing ---

    #[test]
    fn test_lexer_basic() {
        let mut lexer = lexer::Lexer::new("let x = 42;");
        let tokens = lexer.tokenize();
        assert!(tokens.len() >= 5); // let, x, =, 42, ;, Eof
        assert_eq!(tokens[0].token, token::Token::Let);
    }

    #[test]
    fn test_lexer_string_literal() {
        let mut lexer = lexer::Lexer::new(r#""hello world""#);
        let tokens = lexer.tokenize();
        assert_eq!(
            tokens[0].token,
            token::Token::StringLit("hello world".to_string())
        );
    }

    #[test]
    fn test_lexer_operators() {
        let mut lexer = lexer::Lexer::new("== != >= <= => && || |> ->");
        let tokens = lexer.tokenize();
        assert_eq!(tokens[0].token, token::Token::Eq);
        assert_eq!(tokens[1].token, token::Token::Neq);
        assert_eq!(tokens[2].token, token::Token::Ge);
        assert_eq!(tokens[3].token, token::Token::Le);
        assert_eq!(tokens[4].token, token::Token::FatArrow);
        assert_eq!(tokens[5].token, token::Token::And);
        assert_eq!(tokens[6].token, token::Token::Or);
        assert_eq!(tokens[7].token, token::Token::Pipe);
        assert_eq!(tokens[8].token, token::Token::Arrow);
    }

    #[test]
    fn test_lexer_comments() {
        let mut lexer = lexer::Lexer::new("x + y // this is a comment\nz");
        let tokens = lexer.tokenize();
        // Should have: x, +, y, z, Eof
        let non_eof: Vec<_> = tokens
            .iter()
            .filter(|t| t.token != token::Token::Eof)
            .collect();
        assert_eq!(non_eof.len(), 4);
    }

    #[test]
    fn test_lexer_span_tracking() {
        let mut lexer = lexer::Lexer::new("let x = 1;\nlet y = 2;");
        let tokens = lexer.tokenize();
        assert_eq!(tokens[0].line, 1); // "let" on line 1
                                       // Find "let" on line 2
        let second_let = tokens
            .iter()
            .find(|t| t.token == token::Token::Let && t.line == 2);
        assert!(second_let.is_some());
    }

    #[test]
    fn test_lexer_range_and_field_tokens() {
        let mut lexer = lexer::Lexer::new("0..10 a.b");
        let tokens: Vec<_> = lexer.tokenize().into_iter().map(|t| t.token).collect();
        assert_eq!(tokens[0], token::Token::IntLit(0));
        assert_eq!(tokens[1], token::Token::DotDot);
        assert_eq!(tokens[2], token::Token::IntLit(10));
        assert_eq!(tokens[3], token::Token::Ident("a".to_string()));
        assert_eq!(tokens[4], token::Token::Dot);
        assert_eq!(tokens[5], token::Token::Ident("b".to_string()));
    }

    #[test]
    fn test_parse_for_range_desugars_to_while() {
        let stmt = parse_body_expr("for i in 0..n { acc = acc + i }");
        match stmt {
            Stmt::Block(stmts, _) => {
                assert_eq!(stmts.len(), 4);
                assert!(matches!(
                    &stmts[0],
                    Stmt::Let { var, value, .. }
                        if var == "__for_lo_i" && matches!(value.as_ref(), Expr::Number(0))
                ));
                assert!(matches!(
                    &stmts[1],
                    Stmt::Let { var, value, .. }
                        if var == "__for_hi_i"
                            && matches!(value.as_ref(), Expr::Variable(name) if name == "n")
                ));
                assert!(matches!(
                    &stmts[2],
                    Stmt::Let { var, value, .. }
                        if var == "i"
                            && matches!(value.as_ref(), Expr::Variable(name) if name == "__for_lo_i")
                ));
                match &stmts[3] {
                    Stmt::While {
                        cond,
                        invariant,
                        decreases: Some(decreases),
                        body,
                        ..
                    } => {
                        assert!(matches!(
                            cond.as_ref(),
                            Expr::BinaryOp(left, Op::Lt, right)
                                if matches!(left.as_ref(), Expr::Variable(name) if name == "i")
                                    && matches!(right.as_ref(), Expr::Variable(name) if name == "__for_hi_i")
                        ));
                        assert!(matches!(
                            invariant.as_ref(),
                            Expr::BinaryOp(auto, Op::And, rest)
                                if matches!(
                                    auto.as_ref(),
                                Expr::BinaryOp(left, Op::Le, right)
                                        if matches!(left.as_ref(), Expr::Variable(name) if name == "__for_lo_i")
                                            && matches!(right.as_ref(), Expr::Variable(name) if name == "i")
                                ) && matches!(
                                    rest.as_ref(),
                                    Expr::BinaryOp(bounds, Op::Or, start)
                                        if matches!(
                                            bounds.as_ref(),
                                            Expr::BinaryOp(left, Op::Le, right)
                                                if matches!(left.as_ref(), Expr::Variable(name) if name == "i")
                                                    && matches!(right.as_ref(), Expr::Variable(name) if name == "__for_hi_i")
                                        ) && matches!(
                                            start.as_ref(),
                                            Expr::BinaryOp(left, Op::Eq, right)
                                                if matches!(left.as_ref(), Expr::Variable(name) if name == "i")
                                                    && matches!(right.as_ref(), Expr::Variable(name) if name == "__for_lo_i")
                                        )
                                )
                        ));
                        assert!(matches!(
                            decreases.as_ref(),
                            Expr::BinaryOp(left, Op::Sub, right)
                                if matches!(left.as_ref(), Expr::Variable(name) if name == "__for_hi_i")
                                    && matches!(right.as_ref(), Expr::Variable(name) if name == "i")
                        ));
                        match body.as_ref() {
                            Stmt::Block(body_stmts, _) => {
                                assert_eq!(body_stmts.len(), 2);
                                assert!(
                                    matches!(body_stmts[0], Stmt::Assign { ref var, .. } if var == "acc")
                                );
                                assert!(matches!(
                                    &body_stmts[1],
                                    Stmt::Assign { ref var, value, .. }
                                        if var == "i"
                                            && matches!(
                                                value.as_ref(),
                                                Expr::BinaryOp(left, Op::Add, right)
                                                    if matches!(left.as_ref(), Expr::Variable(name) if name == "i")
                                                        && matches!(right.as_ref(), Expr::Number(1))
                                            )
                                ));
                            }
                            other => panic!("expected loop body block, got {other:?}"),
                        }
                    }
                    other => panic!("expected desugared while, got {other:?}"),
                }
            }
            other => panic!("expected desugared outer block, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_for_range_custom_invariant_and_decreases() {
        let stmt = parse_body_expr(
            "for i in lo..hi invariant: acc >= 0 decreases: hi - i { acc = acc + 1 }",
        );
        let Stmt::Block(stmts, _) = stmt else {
            panic!("expected desugared outer block");
        };
        let Stmt::While {
            invariant,
            decreases: Some(decreases),
            ..
        } = &stmts[3]
        else {
            panic!("expected desugared while");
        };
        assert!(matches!(
            invariant.as_ref(),
            Expr::BinaryOp(auto, Op::And, user)
                    if matches!(user.as_ref(), Expr::BinaryOp(_, Op::Ge, _))
                    && matches!(auto.as_ref(), Expr::BinaryOp(_, Op::And, _))
        ));
        assert!(matches!(
            decreases.as_ref(),
            Expr::BinaryOp(left, Op::Sub, right)
                if matches!(left.as_ref(), Expr::Variable(name) if name == "hi")
                    && matches!(right.as_ref(), Expr::Variable(name) if name == "i")
        ));
    }

    #[test]
    fn test_parse_for_range_missing_syntax_is_recorded() {
        let missing_in = parse_body_expr_checked("for i 0..n { i = i + 1 }")
            .expect_err("missing `in` must be recorded instead of panicking");
        assert!(
            missing_in.iter().any(|failure| failure.contains("'in'")),
            "expected missing `in` diagnostic, got {missing_in:?}"
        );

        let missing_separator = parse_body_expr_checked("for i in 0 { i = i + 1 }")
            .expect_err("missing `..` must be recorded instead of panicking");
        assert!(
            missing_separator
                .iter()
                .any(|failure| failure.contains("'..'")),
            "expected missing range separator diagnostic, got {missing_separator:?}"
        );
    }

    #[test]
    fn test_parse_for_range_rejects_loop_variable_assignment() {
        let failures = parse_body_expr_checked("for i in 0..n { i = i + 1 }")
            .expect_err("assigning the loop variable must be rejected");
        assert!(
            failures.iter().any(|failure| {
                failure.contains("for loop body must not assign to loop variable `i`")
            }),
            "expected loop variable assignment diagnostic, got {failures:?}"
        );

        let nested_failures = parse_body_expr_checked("for i in 0..n { if i >= 0 { i = i } }")
            .expect_err("nested loop-variable assignment must be rejected");
        assert!(
            nested_failures.iter().any(|failure| {
                failure.contains("for loop body must not assign to loop variable `i`")
            }),
            "expected nested loop variable assignment diagnostic, got {nested_failures:?}"
        );
    }

    #[test]
    fn test_parse_pipeline() {
        assert!(matches!(
            parse_expression("x |> f |> g"),
            Expr::Call(name, args)
                if name == "g"
                    && args.len() == 1
                    && matches!(
                        &args[0],
                        Expr::Call(inner_name, inner_args)
                            if inner_name == "f"
                                && matches!(&inner_args[..], [Expr::Variable(x)] if x == "x")
                    )
        ));
        assert!(matches!(
            parse_expression("x |> add(1)"),
            Expr::Call(name, args)
                if name == "add"
                    && matches!(&args[..], [Expr::Number(1), Expr::Variable(x)] if x == "x")
        ));
        assert!(matches!(
            parse_expression("a + 1 |> f"),
            Expr::Call(name, args)
                if name == "f"
                    && matches!(
                        &args[..],
                        [Expr::BinaryOp(left, Op::Add, right)]
                            if matches!(left.as_ref(), Expr::Variable(x) if x == "a")
                                && matches!(right.as_ref(), Expr::Number(1))
                )
        ));
    }

    #[test]
    fn parse_body_expr_checked_rejects_trailing_tokens() {
        assert!(parse_body_expr_checked("x").is_ok());
        let failures = parse_body_expr_checked("x trailing")
            .expect_err("trailing body tokens must be rejected");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("unexpected trailing input")),
            "expected trailing-input diagnostic, got {failures:?}"
        );
    }

    #[test]
    fn test_parse_pipeline_lambda_and_rejects_unsupported_rhs() {
        let failures = parse_body_expr_checked("x |> |y| y + 1 |> g")
            .expect_err("bare pipeline lambda must be rejected");
        assert!(
            failures.iter().any(|failure| {
                failure.contains("pipeline lambda must be parenthesized: x |> (|y| ...)")
            }),
            "expected bare pipeline lambda diagnostic, got {failures:?}"
        );

        assert!(matches!(
            parse_expression("x |> (|y| y + 1)"),
            Expr::CallRef { callee, args }
                if matches!(callee.as_ref(), Expr::Lambda { .. })
                    && matches!(&args[..], [Expr::Variable(name)] if name == "x")
        ));

        assert!(matches!(
            parse_expression("x |> call(f)"),
            Expr::CallRef { callee, args }
                if matches!(callee.as_ref(), Expr::Variable(name) if name == "f")
                    && matches!(&args[..], [Expr::Variable(name)] if name == "x")
        ));

        let failures = parse_body_expr_checked("x |> 42")
            .expect_err("unsupported pipeline RHS must be recorded as a syntax failure");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("pipeline right-hand side")),
            "expected unsupported pipeline RHS diagnostic, got {failures:?}"
        );
    }

    #[test]
    fn test_parse_pipeline_ready() {
        let mut lexer = lexer::Lexer::new("x |> f |> g");
        let tokens = lexer.tokenize();
        let pipes: Vec<_> = tokens
            .iter()
            .filter(|t| t.token == token::Token::Pipe)
            .collect();
        assert_eq!(pipes.len(), 2);
    }

    #[test]
    fn test_legacy_tokenize_compat() {
        let tokens = tokenize("a + b * 3");
        assert_eq!(tokens, vec!["a", "+", "b", "*", "3"]);
    }

    #[test]
    fn test_parse_struct_init() {
        let expr = parse_expression("Point { x: 1, y: 2 }");
        match expr {
            Expr::StructInit { type_name, fields } => {
                assert_eq!(type_name, "Point");
                assert_eq!(fields.len(), 2);
            }
            _ => panic!("Expected StructInit"),
        }
    }

    #[test]
    fn test_parse_function_call() {
        let expr = parse_expression("add(1, 2)");
        match expr {
            Expr::Call(name, args) => {
                assert_eq!(name, "add");
                assert_eq!(args.len(), 2);
            }
            _ => panic!("Expected Call"),
        }
    }

    #[test]
    fn test_parse_array_access() {
        let expr = parse_expression("arr[0]");
        match expr {
            Expr::ArrayAccess(name, _) => assert_eq!(name, "arr"),
            _ => panic!("Expected ArrayAccess"),
        }
    }

    // --- Regression tests for keyword field access and function call fixes ---

    #[test]
    fn test_parse_keyword_field_access() {
        // Keywords like "mode", "priority" must work as field names after "."
        let expr = parse_expression("config.mode");
        match expr {
            Expr::FieldAccess(_, field) => assert_eq!(field, "mode"),
            _ => panic!("Expected FieldAccess for keyword field, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_keyword_field_access_priority() {
        let expr = parse_expression("resource.priority");
        match expr {
            Expr::FieldAccess(_, field) => assert_eq!(field, "priority"),
            _ => panic!("Expected FieldAccess for keyword field, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_keyword_field_access_exclusive() {
        let expr = parse_expression("lock.exclusive");
        match expr {
            Expr::FieldAccess(_, field) => assert_eq!(field, "exclusive"),
            _ => panic!("Expected FieldAccess for keyword field, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_keyword_as_function_call() {
        // Keywords used as function names in expression context
        let expr = parse_expression("shared(x)");
        match expr {
            Expr::Call(name, args) => {
                assert_eq!(name, "shared");
                assert_eq!(args.len(), 1);
            }
            _ => panic!("Expected Call for keyword function, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_implies_left_associative() {
        // a => b => c should parse as (a => b) => c (left-associative)
        let expr = parse_expression("a => b => c");
        match expr {
            Expr::BinaryOp(lhs, Op::Implies, _rhs) => {
                // lhs should be (a => b)
                match *lhs {
                    Expr::BinaryOp(_, Op::Implies, _) => {}
                    _ => panic!("Expected nested Implies on left side, got {:?}", lhs),
                }
            }
            _ => panic!("Expected Implies at top level, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_keyword_variable_assignment() {
        // Keywords used as variable names must support assignment
        let stmt = parse_body_expr("{ mode = mode - 1 }");
        match stmt {
            Stmt::Block(stmts, _) => {
                assert_eq!(stmts.len(), 1);
                match &stmts[0] {
                    Stmt::Assign { var, .. } => assert_eq!(var, "mode"),
                    other => panic!("Expected Assign for keyword variable, got {:?}", other),
                }
            }
            _ => panic!("Expected Block"),
        }
    }

    // =========================================================================
    // Lambda parsing tests (Part 3-9)
    // =========================================================================

    #[test]
    fn test_parse_lambda_simple() {
        // |x| x + 1
        let expr = parse_expression("|x| x + 1");
        match expr {
            Expr::Lambda {
                params,
                return_type,
                ..
            } => {
                assert_eq!(params.len(), 1);
                assert_eq!(params[0].name, "x");
                assert!(params[0].type_ref.is_none());
                assert!(return_type.is_none());
            }
            _ => panic!("Expected Lambda, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_lambda_typed_params() {
        // |x: i64, y: i64| -> i64 { x + y }
        let expr = parse_expression("|x: i64, y: i64| -> i64 { x + y }");
        match expr {
            Expr::Lambda {
                params,
                return_type,
                ..
            } => {
                assert_eq!(params.len(), 2);
                assert_eq!(params[0].name, "x");
                assert!(params[0].type_ref.is_some());
                assert_eq!(params[0].type_ref.as_ref().unwrap().name, "i64");
                assert_eq!(params[1].name, "y");
                assert!(params[1].type_ref.is_some());
                assert_eq!(return_type, Some("i64".to_string()));
            }
            _ => panic!("Expected Lambda, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_lambda_single_typed_param() {
        // |x: i64| x
        let expr = parse_expression("|x: i64| x");
        match expr {
            Expr::Lambda {
                params,
                return_type,
                ..
            } => {
                assert_eq!(params.len(), 1);
                assert_eq!(params[0].name, "x");
                assert!(params[0].type_ref.is_some());
                assert_eq!(params[0].type_ref.as_ref().unwrap().name, "i64");
                assert!(return_type.is_none());
            }
            _ => panic!("Expected Lambda, got {:?}", expr),
        }
    }

    #[test]
    fn test_parse_lambda_block_body() {
        // |x| { let y = x + 1; y }
        let expr = parse_expression("|x| { let y = x + 1; y }");
        match expr {
            Expr::Lambda { params, body, .. } => {
                assert_eq!(params.len(), 1);
                assert_eq!(params[0].name, "x");
                match *body {
                    Stmt::Block(..) => {}
                    _ => panic!("Expected Block body"),
                }
            }
            _ => panic!("Expected Lambda, got {:?}", expr),
        }
    }

    #[test]
    fn test_where_bounds_effect_bound() {
        // atom pipe<E: Effect>(...) のパースが成功し、
        // where_bounds に Effect 境界が記録されることを確認
        let source = r#"
effect FileWrite;

atom pipe<E: Effect>(x: i64)
    requires: true;
    ensures: true;
    body: x;
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms[0].name, "pipe");
        assert_eq!(atoms[0].type_params, vec!["E"]);
        assert_eq!(atoms[0].where_bounds.len(), 1);
        assert_eq!(atoms[0].where_bounds[0].param, "E");
        assert_eq!(atoms[0].where_bounds[0].bounds, vec!["Effect"]);
    }

    #[test]
    fn test_where_bounds_trait_bound_check() {
        // ModuleEnv のトレイト境界チェックが正しく動作するか確認
        let source = r#"
trait Comparable {
    atom compare(a: i64, b: i64) -> i64
        requires: true;
        ensures: true;
        body: a;
}

impl Comparable for i64 {
    atom compare(a: i64, b: i64) -> i64
        requires: true;
        ensures: true;
        body: a;
}
"#;
        let items = parse_module(source);

        let mut module_env = crate::verification::ModuleEnv::new();
        crate::verification::register_builtin_traits(&mut module_env);
        for item in &items {
            match item {
                Item::TraitDef(t) => module_env.register_trait(t),
                Item::ImplDef(i) => module_env.register_impl(i),
                _ => {}
            }
        }

        // i64 は Comparable を実装しているのでチェック成功
        assert!(
            module_env
                .check_trait_bounds("i64", &["Comparable".to_string()])
                .is_ok(),
            "i64 should satisfy Comparable bound"
        );

        // f64 は Comparable を実装していないのでチェック失敗
        assert!(
            module_env
                .check_trait_bounds("f64", &["Comparable".to_string()])
                .is_err(),
            "f64 should NOT satisfy Comparable bound"
        );
    }

    #[test]
    fn test_has_effect_def() {
        // ModuleEnv.has_effect_def() が正しく動作するか確認
        let source = r#"
effect FileWrite;
effect Network;
"#;
        let items = parse_module(source);

        let mut module_env = crate::verification::ModuleEnv::new();
        for item in &items {
            if let Item::EffectDef(e) = item {
                module_env.register_effect(e);
            }
        }

        assert!(
            module_env.has_effect_def("FileWrite"),
            "FileWrite should be a known effect"
        );
        assert!(
            module_env.has_effect_def("Network"),
            "Network should be a known effect"
        );
        assert!(
            !module_env.has_effect_def("Console"),
            "Console should NOT be a known effect"
        );
    }

    #[test]
    fn test_parse_type_ref_with_effect() {
        let tr = parse_type_ref("atom_ref(i64) -> i64 with E");
        assert!(tr.is_fn_type());
        assert_eq!(tr.effect_set, Some(vec!["E".to_string()]));
    }

    #[test]
    fn test_parse_type_ref_with_multiple_effects() {
        let tr = parse_type_ref("atom_ref(i64) -> i64 with [FileWrite, Network]");
        assert!(tr.is_fn_type());
        assert_eq!(
            tr.effect_set,
            Some(vec!["FileWrite".to_string(), "Network".to_string()])
        );
    }

    #[test]
    fn test_parse_type_ref_without_effect() {
        let tr = parse_type_ref("atom_ref(i64) -> i64");
        assert!(tr.is_fn_type());
        assert_eq!(tr.effect_set, None);
    }

    #[test]
    fn test_parse_effect_polymorphic_atom() {
        let source = r#"
effect FileWrite;

atom pipe<E: Effect>(f: atom_ref(i64) -> i64 with E)
    effects: [E];
    requires: true;
    ensures: true;
    body: call(f, 42);
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();

        assert_eq!(atoms[0].name, "pipe");
        assert_eq!(atoms[0].type_params, vec!["E"]);
        assert_eq!(atoms[0].where_bounds[0].bounds, vec!["Effect"]);
        assert_eq!(atoms[0].effects.len(), 1);
        assert_eq!(atoms[0].effects[0].name, "E");

        // Verify parameter f has effect_set
        let f_param = &atoms[0].params[0];
        assert_eq!(f_param.name, "f");
        if let Some(ref type_ref) = f_param.type_ref {
            assert!(type_ref.is_fn_type());
            assert_eq!(type_ref.effect_set, Some(vec!["E".to_string()]));
        } else {
            panic!("Expected type_ref for parameter f");
        }
    }

    #[test]
    fn test_display_name_with_effect() {
        let tr = parse_type_ref("atom_ref(i64) -> i64 with E");
        let display = tr.display_name();
        assert!(
            display.contains("with E"),
            "display_name should contain 'with E': {}",
            display
        );
    }

    // =========================================================================
    // Stateful Effect Parsing Tests (Task 3: Temporal Effect Verification)
    // =========================================================================

    #[test]
    fn test_parse_stateful_effect_def() {
        let source = r#"
effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;
    transition write: Open -> Open;
    transition read: Open -> Open;
    transition close: Open -> Closed;
"#;
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].name, "File");
        assert_eq!(effects[0].states, vec!["Closed", "Open"]);
        assert_eq!(effects[0].initial_state, Some("Closed".to_string()));
        assert_eq!(effects[0].transitions.len(), 4);
        // Check first transition: open: Closed -> Open
        assert_eq!(effects[0].transitions[0].operation, "open");
        assert_eq!(effects[0].transitions[0].from_state, "Closed");
        assert_eq!(effects[0].transitions[0].to_state, "Open");
        // Check last transition: close: Open -> Closed
        assert_eq!(effects[0].transitions[3].operation, "close");
        assert_eq!(effects[0].transitions[3].from_state, "Open");
        assert_eq!(effects[0].transitions[3].to_state, "Closed");
    }

    #[test]
    fn test_parse_stateless_effect_backward_compat() {
        // Existing stateless effect syntax must still work
        let source = "effect FileWrite;";
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].name, "FileWrite");
        assert!(effects[0].states.is_empty());
        assert!(effects[0].transitions.is_empty());
        assert!(effects[0].initial_state.is_none());
    }

    #[test]
    fn test_parse_stateful_effect_partial() {
        // Effect with only states and initial (no transitions)
        let source = r#"
effect Connection
    states: [Disconnected, Connected];
    initial: Disconnected;
"#;
        let items = parse_module(source);
        let effects: Vec<_> = items
            .iter()
            .filter_map(|i| {
                if let Item::EffectDef(e) = i {
                    Some(e)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].name, "Connection");
        assert_eq!(effects[0].states, vec!["Disconnected", "Connected"]);
        assert_eq!(effects[0].initial_state, Some("Disconnected".to_string()));
        assert!(effects[0].transitions.is_empty());
    }

    // =========================================================================
    // Parser tests for effect_pre / effect_post (Plan 24)
    // =========================================================================

    #[test]
    fn test_parse_effect_pre_single() {
        let source = r#"
atom open_file(x: i64)
    effects: [File];
    effect_pre: { File: Open };
    requires: x >= 0;
    ensures: result >= 0;
    body: { x };
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms[0].effect_pre.len(), 1);
        assert_eq!(atoms[0].effect_pre.get("File").unwrap(), "Open");
        assert!(atoms[0].effect_post.is_empty());
    }

    #[test]
    fn test_parse_effect_post_multiple() {
        let source = r#"
atom close_all(x: i64)
    effects: [File, Db];
    effect_post: { File: Closed, Db: Connected };
    requires: x >= 0;
    ensures: result >= 0;
    body: { x };
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(atoms[0].effect_pre.is_empty());
        assert_eq!(atoms[0].effect_post.len(), 2);
        assert_eq!(atoms[0].effect_post.get("File").unwrap(), "Closed");
        assert_eq!(atoms[0].effect_post.get("Db").unwrap(), "Connected");
    }

    #[test]
    fn test_parse_effect_pre_post_omitted_backward_compat() {
        let source = r#"
atom simple(x: i64)
    requires: x >= 0;
    ensures: result >= 0;
    body: { x };
"#;
        let items = parse_module(source);
        let atoms: Vec<_> = items
            .iter()
            .filter_map(|i| if let Item::Atom(a) = i { Some(a) } else { None })
            .collect();
        assert_eq!(atoms.len(), 1);
        assert!(atoms[0].effect_pre.is_empty());
        assert!(atoms[0].effect_post.is_empty());
    }

    #[test]
    fn test_unknown_atom_clause_keyword_is_a_checked_parse_error() {
        // `inputs:`/`th:` lines used to be silently skipped, leaving an
        // atom with no params and a vacuous contract that still verified.
        let source = r#"
atom wrong_syntax
    inputs: x: i64
    requires: true;
    ensures: result >= 999;
    body: { x + 1 };
"#;
        let err = item::parse_module_from_source_checked(source)
            .expect_err("malformed clause keywords must fail the checked parse");
        assert!(
            err.iter().any(|f| f.contains("inputs:")),
            "expected an unknown-clause-keyword failure, got {err:?}"
        );
    }

    #[test]
    fn test_known_atom_clauses_do_not_fail_checked_parse() {
        let source = r#"
atom fine(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    invariant: x >= 0;
    effects: [];
    consume: ;
    resources: ;
    semantics: default;
    max_unroll: 4;
    body: { x };
"#;
        assert!(
            item::parse_module_from_source_checked(source).is_ok(),
            "every known atom clause should parse cleanly"
        );
    }

    #[test]
    fn checked_parse_preserves_a_clause_after_a_terminated_comment_line() {
        let source = r#"
atom probe(x: i64) -> i64
    requires: x >= 0; // comment after the terminator
    ensures: result == x + 2;
    body: { x + 1 }
"#;
        let items = parse_module_checked(source).expect("comment must not hide a real terminator");
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected one atom");
        };
        assert_eq!(atom.requires, "x >= 0");
        assert_eq!(atom.ensures, "result == x + 2");
    }

    #[test]
    fn checked_parse_preserves_contextual_clause_names_in_lambda_binders() {
        let items = parse_module_checked(
            "atom probe() -> i64
               requires: |cover: i64, body: i64, effect_pre: i64| cover == body + effect_pre;
               body: { 0 }",
        )
        .expect("lambda binders are not clause headers");
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected one atom");
        };
        assert!(atom.requires.contains("cover == body + effect_pre"));
    }

    #[test]
    fn checked_parse_preserves_consume_as_an_expression_identifier() {
        let items = parse_module_checked(
            "atom probe(consume: i64) -> i64
               requires: consume >= 0;
               ensures: result == consume;
               body: { consume }",
        )
        .expect("consume used as a variable is not a clause header");
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected one atom");
        };
        assert_eq!(atom.requires, "consume >= 0");
        assert_eq!(atom.ensures, "result == consume");
    }

    #[test]
    fn checked_parse_distinguishes_callback_conditions_from_atom_clauses() {
        for (conditions, expected_requires) in [
            ("ensures: result == 1", None),
            ("requires: x >= 0, ensures: result == 1", Some("x >= 0")),
        ] {
            let source = format!(
                "atom probe(x: i64, f: atom_ref(i64) -> i64) -> i64\n    contract(f): {conditions};\n    requires: x >= 1;\n    body: {{ x }}"
            );
            let items = parse_module_checked(&source).expect("terminated callback contract");
            let [Item::Atom(atom)] = items.as_slice() else {
                panic!("expected one atom");
            };
            assert_eq!(atom.requires, "x >= 1");
            assert_eq!(
                atom.params[1].fn_contract_requires.as_deref(),
                expected_requires
            );
            assert_eq!(
                atom.params[1].fn_contract_ensures.as_deref(),
                Some("result == 1")
            );

            let broken = source.replace("result == 1;", "result == 1 // hidden ;");
            let errors = parse_module_checked(&broken).expect_err("missing callback terminator");
            assert!(
                errors[0].contains("missing its terminating `;` before `requires` at 3:5"),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn missing_clause_terminator_reports_headers_with_underscore_arguments() {
        for (header, keyword) in [
            ("contract(_f): ensures: result == 1;", "contract"),
            ("consume _x;", "consume"),
        ] {
            let source = format!(
                "atom probe(_x: i64, _f: atom_ref(i64) -> i64) -> i64\n    requires: true;\n    {header}\n    body: {{ 0 }}"
            );
            parse_module_checked(&source).expect("underscore clause arguments are valid");
            let broken = source.replace("requires: true;", "requires: true // hidden ;");
            let errors = parse_module_checked(&broken).expect_err("missing clause terminator");
            assert!(
                errors[0].contains(&format!(
                    "missing its terminating `;` before `{keyword}` at 3:5"
                )),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn missing_clause_terminator_reports_the_next_header() {
        for header in [
            "requires: true;",
            "ensures assume \"law\": true;",
            "body: { x }",
            "invariant: true;",
            "decreases: x;",
            "effects: [];",
            "cover \"case\": true;",
            "contract(f): ensures: result == x;",
            "effect_post: { File: Open };",
            "consume x;",
        ] {
            let source = format!("atom probe(x: i64) -> i64\n  requires: x >= 0\n  {header}");
            let errors = parse_module_checked(&source).expect_err(header);
            assert!(
                errors[0].starts_with("preceding clause is missing its terminating `;`")
                    && errors[0].contains("at 3:3")
                    && errors[0].contains("`//`"),
                "{header}: {errors:?}"
            );
        }
    }

    #[test]
    fn test_parse_module_checked_rejects_top_level_junk() {
        let failures = item::parse_module_from_source_checked("this is not valid mumei\n")
            .expect_err("prose is not a module");
        assert!(
            failures
                .iter()
                .any(|failure| failure.starts_with("unexpected token this at top level at 1:1")),
            "expected a top-level diagnostic, got {failures:?}"
        );

        let stray_brace = "atom a(x: i64) -> i64\nensures: result == x;\nbody: { x }\n}\n";
        assert!(item::parse_module_from_source_checked(stray_brace).is_err());

        let items = item::parse_module_from_source_checked(
            "atom a(x: i64) -> i64 { ensures: result == x; body: { x } }\n\
             atom b(x: i64) -> i64\nensures: result == x;\nbody: x;\n",
        )
        .expect("braced atoms and a trailing `;` are valid");
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn test_parse_atom_decreases_clause() {
        let source = r#"
atom tri(n: i64) -> i64
    requires: n >= 0;
    ensures: result >= 0;
    decreases: n;
    body: { if n == 0 { 0 } else { n + tri(n - 1) } };
"#;
        let atom = parse_module(source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) if atom.name == "tri" => Some(atom),
                _ => None,
            })
            .expect("atom tri");
        assert_eq!(atom.decreases.as_deref(), Some("n"));
    }

    #[test]
    fn test_parse_atom_decreases_compound_expression() {
        let source = r#"
atom f(a: i64, b: i64) -> i64
    requires: a >= 0 && b >= 0;
    decreases: a + b;
    body: { a };
"#;
        let atom = parse_module(source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) if atom.name == "f" => Some(atom),
                _ => None,
            })
            .expect("atom f");
        assert_eq!(atom.decreases.as_deref(), Some("a + b"));
    }

    #[test]
    fn test_parse_atom_without_decreases() {
        let source = r#"
atom g(x: i64) -> i64
    requires: true;
    body: { x };
"#;
        let atom = parse_module(source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) if atom.name == "g" => Some(atom),
                _ => None,
            })
            .expect("atom g");
        assert!(atom.decreases.is_none());
    }

    #[test]
    fn test_parse_atom_duplicate_decreases_fails() {
        let source = r#"
atom h(x: i64) -> i64
    requires: true;
    decreases: x;
    decreases: x - 1;
    body: { x };
"#;
        let err = item::parse_module_from_source_checked(source)
            .expect_err("a duplicate decreases clause must fail the checked parse");
        assert!(
            err.iter()
                .any(|f| f.contains("duplicate `decreases` clause in atom 'h'")),
            "expected a duplicate-decreases failure, got {err:?}"
        );
    }

    #[test]
    fn test_parse_atom_unmatched_body_delimiters_terminate_and_fail_checked() {
        let cases = [
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: );\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: ((x;\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (x));\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: if x > 0 { 1\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { x\n",
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (x } ;\n",
        ];
        for source in cases {
            let _ = parse_module(source);
            assert!(
                item::parse_module_from_source_checked(source).is_err(),
                "expected checked parse failure for: {source}"
            );
        }
    }
}
