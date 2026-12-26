// =============================================================================
// Lexer: converts source string into Vec<SpannedToken>
// =============================================================================

use super::token::{SpannedToken, Token};

/// Lexer that converts a source string into a sequence of tokens.
pub struct Lexer<'a> {
    // NOTE: source is retained for future span-to-source-text resolution and error reporting
    #[allow(dead_code)]
    source: &'a str,
    chars: Vec<char>,
    pos: usize,
    byte_pos: usize,
    line: usize,
    col: usize,
    lex_errors: Vec<String>,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Lexer {
            source,
            chars: source.chars().collect(),
            pos: 0,
            byte_pos: 0,
            line: 1,
            col: 1,
            lex_errors: Vec::new(),
        }
    }

    pub fn tokenize(&mut self) -> Vec<SpannedToken> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments();
            if self.pos >= self.chars.len() {
                tokens.push(SpannedToken {
                    token: Token::Eof,
                    line: self.line,
                    col: self.col,
                    len: 0,
                    byte_range: self.byte_pos..self.byte_pos,
                });
                break;
            }
            let tok = self.next_token();
            tokens.push(tok);
        }
        tokens
    }

    /// Reject failed numeric conversion and unknown string escapes, while
    /// allowing ordinary IEEE float rounding.
    pub fn tokenize_checked(&mut self) -> Result<Vec<SpannedToken>, Vec<String>> {
        let tokens = self.tokenize();
        if self.lex_errors.is_empty() {
            Ok(tokens)
        } else {
            Err(self.lex_errors.clone())
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn advance(&mut self) -> char {
        let c = self.chars[self.pos];
        self.pos += 1;
        self.byte_pos += c.len_utf8();
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        c
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            // Skip whitespace
            while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
                self.advance();
            }
            // Skip line comments: // ...
            if self.pos + 1 < self.chars.len()
                && self.chars[self.pos] == '/'
                && self.chars[self.pos + 1] == '/'
            {
                while self.pos < self.chars.len() && self.chars[self.pos] != '\n' {
                    self.advance();
                }
                continue;
            }
            break;
        }
    }

    fn next_token(&mut self) -> SpannedToken {
        let start_pos = self.pos;
        let start_byte = self.byte_pos;
        let start_line = self.line;
        let start_col = self.col;
        let c = self.advance();

        let token = match c {
            '+' => Token::Plus,
            '*' => {
                if self.peek() == Some('*') {
                    self.advance();
                    Token::StarStar
                } else {
                    Token::Star
                }
            }
            ',' => Token::Comma,
            ':' => {
                if self.peek() == Some(':') {
                    self.advance();
                    Token::ColonColon
                } else {
                    Token::Colon
                }
            }
            ';' => Token::Semicolon,
            '(' => Token::LParen,
            ')' => Token::RParen,
            '{' => Token::LBrace,
            '}' => Token::RBrace,
            '[' => Token::LBracket,
            ']' => Token::RBracket,
            '@' => Token::At,
            '.' => {
                if self.peek() == Some('.') {
                    self.advance();
                    Token::DotDot
                } else {
                    Token::Dot
                }
            }

            '-' => {
                if self.peek() == Some('>') {
                    self.advance();
                    Token::Arrow
                } else {
                    Token::Minus
                }
            }

            '=' => {
                if self.peek() == Some('=') {
                    self.advance();
                    Token::Eq
                } else if self.peek() == Some('>') {
                    self.advance();
                    Token::FatArrow
                } else {
                    Token::Assign
                }
            }

            '!' => {
                if self.peek() == Some('=') {
                    self.advance();
                    Token::Neq
                } else {
                    Token::Bang
                }
            }

            '>' => {
                if self.peek() == Some('=') {
                    self.advance();
                    Token::Ge
                } else if self.peek() == Some('>') {
                    self.advance();
                    Token::Shr
                } else {
                    Token::Gt
                }
            }

            '<' => {
                if self.peek() == Some('=') {
                    self.advance();
                    Token::Le
                } else if self.peek() == Some('<') {
                    self.advance();
                    Token::Shl
                } else {
                    Token::Lt
                }
            }

            '&' => {
                if self.peek() == Some('&') {
                    self.advance();
                    Token::And
                } else {
                    Token::Amp
                }
            }

            '^' => Token::Caret,

            '|' => {
                if self.peek() == Some('|') {
                    self.advance();
                    Token::Or
                } else if self.peek() == Some('>') {
                    self.advance();
                    Token::Pipe
                } else {
                    Token::Bar
                }
            }

            '/' => Token::Slash,
            '%' => Token::Percent,

            '"' => self.read_string_literal(),

            _ if c.is_ascii_digit() => self.read_number(c, start_line, start_col),

            _ if c.is_alphabetic() || c == '_' => self.read_identifier(c),

            _ => {
                // Unknown character, skip
                Token::Ident(c.to_string())
            }
        };

        let len = match &token {
            Token::Ident(s) => s.len(),
            Token::StringLit(s) => s.len() + 2,
            Token::IntLit(n) => format!("{}", n).len(),
            Token::FloatLit(_) => self.pos - start_pos,
            _ => format!("{}", token).len(),
        };

        SpannedToken {
            token,
            line: start_line,
            col: start_col,
            len,
            byte_range: start_byte..self.byte_pos,
        }
    }

    fn read_string_literal(&mut self) -> Token {
        let mut s = String::new();
        while self.pos < self.chars.len() && self.chars[self.pos] != '"' {
            let c = self.advance();
            if c == '\\' {
                // `advance` has already moved past the backslash, so the
                // backslash itself is at the previous column on this line.
                let escape_line = self.line;
                let escape_col = self.col.saturating_sub(1);
                if self.pos < self.chars.len() {
                    let escaped = self.advance();
                    match escaped {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '0' => s.push('\0'),
                        '\\' => s.push('\\'),
                        '"' => s.push('"'),
                        _ => {
                            // Tolerant lexing preserves unknown escapes for legacy
                            // callers, but checked parsing rejects them: accepting
                            // `\q` as backslash+q would silently change user data.
                            self.record_lex_error(
                                escape_line,
                                escape_col,
                                format!("unknown escape sequence `\\{escaped}`"),
                            );
                            s.push('\\');
                            s.push(escaped);
                        }
                    }
                } else {
                    self.record_lex_error(
                        escape_line,
                        escape_col,
                        "unterminated escape sequence at end of string literal".to_owned(),
                    );
                    s.push('\\');
                }
            } else {
                s.push(c);
            }
        }
        // consume closing quote
        if self.pos < self.chars.len() {
            self.advance();
        }
        Token::StringLit(s)
    }

    fn read_number(&mut self, first: char, start_line: usize, start_col: usize) -> Token {
        let mut num_str = String::new();
        num_str.push(first);
        let mut is_float = false;

        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c.is_ascii_digit() {
                num_str.push(c);
                self.advance();
            } else if c == '.' && self.peek_next().is_some_and(|n| n.is_ascii_digit()) {
                // Only treat as float if digit follows the dot
                is_float = true;
                num_str.push(c);
                self.advance();
            } else if matches!(c, 'e' | 'E') && {
                let mut lookahead = self.pos + 1;
                if matches!(self.chars.get(lookahead), Some('+' | '-')) {
                    lookahead += 1;
                }
                self.chars
                    .get(lookahead)
                    .is_some_and(|next| next.is_ascii_digit())
            } {
                is_float = true;
                num_str.push(c);
                self.advance();
                if matches!(self.peek(), Some('+' | '-')) {
                    num_str.push(self.advance());
                }
                while self.peek().is_some_and(|next| next.is_ascii_digit()) {
                    num_str.push(self.advance());
                }
            } else {
                break;
            }
        }

        if is_float {
            match num_str.parse::<f64>() {
                Ok(value) if value.is_finite() => Token::FloatLit(value),
                value => {
                    self.record_numeric_error(start_line, start_col);
                    Token::FloatLit(value.unwrap_or(0.0))
                }
            }
        } else {
            match num_str.parse::<i64>() {
                Ok(value) => Token::IntLit(value),
                Err(_) => {
                    self.record_numeric_error(start_line, start_col);
                    Token::IntLit(0)
                }
            }
        }
    }

    fn record_numeric_error(&mut self, line: usize, col: usize) {
        self.record_lex_error(
            line,
            col,
            "invalid or out-of-range numeric literal".to_owned(),
        );
    }

    fn record_lex_error(&mut self, line: usize, col: usize, message: String) {
        if self.lex_errors.len() < 100 {
            self.lex_errors
                .push(format!("{message} at line {line}, column {col}"));
        }
    }

    fn read_identifier(&mut self, first: char) -> Token {
        let mut ident = String::new();
        ident.push(first);
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c.is_alphanumeric() || c == '_' {
                ident.push(c);
                self.advance();
            } else {
                break;
            }
        }

        // Match keywords (identifier reader already consumed underscores,
        // so compound keywords like atom_ref come in as full strings)
        match ident.as_str() {
            "atom_ref" => Token::AtomRef,
            "atom" => Token::Atom,
            "task_group" => Token::TaskGroup,
            "task" => Token::Task,
            "max_unroll" => Token::MaxUnroll,
            "str_bound" => Token::StrBound,
            "semantics" => Token::Semantics,
            "let" => Token::Let,
            "if" => Token::If,
            "else" => Token::Else,
            "while" => Token::While,
            "match" => Token::Match,
            "fn" => Token::Fn,
            "struct" => Token::Struct,
            "enum" => Token::Enum,
            "trait" => Token::Trait,
            "impl" => Token::Impl,
            "import" => Token::Import,
            "type" => Token::Type,
            "where" => Token::Where,
            "requires" => Token::Requires,
            "ensures" => Token::Ensures,
            "body" => Token::Body,
            "true" => Token::True,
            "false" => Token::False,
            "trusted" => Token::Trusted,
            "unverified" => Token::Unverified,
            "async" => Token::Async,
            "await" => Token::Await,
            "acquire" => Token::Acquire,
            "resource" => Token::Resource,
            "effect" => Token::Effect,
            "extern" => Token::Extern,
            "consume" => Token::Consume,
            "invariant" => Token::Invariant,
            "decreases" => Token::Decreases,
            "effects" => Token::Effects,
            "resources" => Token::Resources,
            "for" => Token::For,
            "forall" => Token::Forall,
            "exists" => Token::Exists,
            "ref" => Token::Ref,
            "mut" => Token::Mut,
            "call" => Token::Call,
            "perform" => Token::Perform,
            "law" => Token::Law,
            "priority" => Token::Priority,
            "mode" => Token::Mode,
            "exclusive" => Token::Exclusive,
            "shared" => Token::Shared,
            "includes" => Token::Includes,
            "parent" => Token::Parent,
            "as" => Token::As,
            "contract" => Token::Contract,
            // Plan 8: Concurrency keywords
            "chan" => Token::Chan,
            "send" => Token::Send,
            "recv" => Token::Recv,
            "cancel" => Token::Cancel,
            _ => Token::Ident(ident),
        }
    }
}

/// Decode one complete quoted string literal using the same escape rules as
/// checked lexing. Callers that keep contract/effect text in source form use
/// this instead of stripping quotes by hand, which would leave `\\r` and
/// `\\0` as two characters.
pub(crate) fn decode_string_literal_source(source: &str) -> Result<String, Vec<String>> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize_checked()?;
    match tokens.as_slice() {
        [SpannedToken {
            token: Token::StringLit(value),
            ..
        }, SpannedToken {
            token: Token::Eof, ..
        }] => Ok(value.clone()),
        _ => Err(vec!["expected exactly one quoted string literal".to_owned()]),
    }
}

/// Legacy tokenize function for backward compatibility.
/// Converts source string to Vec<String> tokens.
pub fn legacy_tokenize(input: &str) -> Vec<String> {
    let mut lexer = Lexer::new(input);
    let tokens = lexer.tokenize();
    tokens
        .into_iter()
        .filter(|t| !matches!(t.token, Token::Eof))
        .map(|t| match &t.token {
            Token::IntLit(n) => format!("{}", n),
            Token::FloatLit(n) => {
                let s = format!("{}", n);
                // Preserve the float format with decimal point
                if s.contains('.') {
                    s
                } else {
                    format!("{}.0", s)
                }
            }
            Token::StringLit(s) => {
                format!("\"{}\"", crate::parser::token::escape_string_content(s))
            }
            Token::Ident(s) => s.clone(),
            // Keywords and operators use their Display impl
            other => format!("{}", other),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_module_rejects_nonfinite_literals_before_they_can_become_identifiers() {
        let source = format!("atom identity(inf: i64) -> i64 requires: true; ensures: result == {}.0; body: {{ inf }};", "9".repeat(400));
        assert!(crate::parser::parse_module_checked(&source).is_err());
        let underflow = format!("0.{}1", "0".repeat(400));
        assert_eq!(
            Lexer::new(&underflow).tokenize_checked().unwrap()[0].token,
            Token::FloatLit(0.0)
        );
    }

    #[test]
    fn exponent_float_literals_round_trip_small_decimal_values() {
        for (source, expected) in [("1e-5", 0.00001), ("1E+5", 100000.0), ("2.5e2", 250.0)] {
            let tok = &Lexer::new(source).tokenize_checked().unwrap()[0];
            assert_eq!(tok.token, Token::FloatLit(expected));
            assert_eq!(tok.len, source.len());
        }
    }

    #[test]
    fn float_literal_spans_match_source_lexeme_length() {
        let cases = [
            // Exponent forms whose Display length exceeds source lexeme length
            ("1e-5", 0.00001),
            ("1E5", 100000.0),
            ("1E+5", 100000.0),
            ("1e10", 10_000_000_000.0),
            ("1e-10", 1e-10),
            // Exponent forms whose Display length is shorter than source lexeme length
            ("2.5e+3", 2500.0),
            ("2.5e2", 250.0),
            ("1.0e+0", 1.0),
            ("1e0", 1.0),
            ("0e-5", 0.0),
            ("1.500e+002", 150.0),
            // Trailing and leading zeros
            ("1.0", 1.0),
            ("0.0", 0.0),
            ("1.500", 1.5),
            ("00.5", 0.5),
            ("001.2500", 1.25),
            // Underflow to finite 0.0
            ("1e-400", 0.0),
        ];

        for (source, expected) in cases {
            let tokens = Lexer::new(source).tokenize_checked().unwrap();
            assert_eq!(tokens.len(), 2, "expected literal + EOF for `{source}`");
            let tok = &tokens[0];
            assert_eq!(tok.token, Token::FloatLit(expected), "value for `{source}`");
            assert_eq!(tok.line, 1, "line for `{source}`");
            assert_eq!(tok.col, 1, "col for `{source}`");
            assert_eq!(tok.len, source.len(), "span len for `{source}`");
        }

        // Long underflow literal
        let underflow = format!("0.{}1", "0".repeat(400));
        let underflow_tok = &Lexer::new(&underflow).tokenize_checked().unwrap()[0];
        assert_eq!(underflow_tok.token, Token::FloatLit(0.0));
        assert_eq!(underflow_tok.len, underflow.len());
    }

    #[test]
    fn float_literal_recovery_and_non_float_boundaries_preserve_lexeme_spans() {
        // Tolerant lexing recovery for overflow and malformed float still tracks source lexeme length
        for source in ["1e400", "1.2.3", "1e2e3"] {
            assert!(Lexer::new(source).tokenize_checked().is_err());
            let tok = &Lexer::new(source).tokenize()[0];
            assert!(
                matches!(tok.token, Token::FloatLit(_)),
                "expected FloatLit recovery for `{source}`"
            );
            assert_eq!(tok.len, source.len(), "recovery span len for `{source}`");
        }

        // Non-float boundaries: exponent marker without digits must not be absorbed into the number
        let bare_e = Lexer::new("1e").tokenize_checked().unwrap();
        assert_eq!(bare_e[0].token, Token::IntLit(1));
        assert_eq!((bare_e[0].col, bare_e[0].len), (1, 1));
        assert_eq!(bare_e[1].token, Token::Ident("e".to_string()));
        assert_eq!((bare_e[1].col, bare_e[1].len), (2, 1));

        let sign_no_digit = Lexer::new("1e+").tokenize_checked().unwrap();
        assert_eq!(sign_no_digit[0].token, Token::IntLit(1));
        assert_eq!(sign_no_digit[1].token, Token::Ident("e".to_string()));
        assert_eq!(sign_no_digit[2].token, Token::Plus);

        let dot_before_exp = Lexer::new("1.e5").tokenize_checked().unwrap();
        assert_eq!(dot_before_exp[0].token, Token::IntLit(1));
        assert_eq!(dot_before_exp[1].token, Token::Dot);
        assert_eq!(dot_before_exp[2].token, Token::Ident("e5".to_string()));
        assert_eq!((dot_before_exp[2].col, dot_before_exp[2].len), (3, 2));

        let range_tokens = Lexer::new("1..5").tokenize_checked().unwrap();
        assert_eq!(range_tokens[0].token, Token::IntLit(1));
        assert_eq!(range_tokens[1].token, Token::DotDot);
        assert_eq!(range_tokens[2].token, Token::IntLit(5));
    }

    #[test]
    fn float_literal_spans_in_adjacent_and_multiline_token_streams() {
        // Adjacent tokens with no whitespace between them
        let tokens = Lexer::new("1e-5+2.5e+3;").tokenize_checked().unwrap();
        assert_eq!(tokens[0].token, Token::FloatLit(0.00001));
        assert_eq!((tokens[0].line, tokens[0].col, tokens[0].len), (1, 1, 4));
        assert_eq!(tokens[1].token, Token::Plus);
        assert_eq!((tokens[1].line, tokens[1].col, tokens[1].len), (1, 5, 1));
        assert_eq!(tokens[2].token, Token::FloatLit(2500.0));
        assert_eq!((tokens[2].line, tokens[2].col, tokens[2].len), (1, 6, 6));
        assert_eq!(tokens[3].token, Token::Semicolon);
        assert_eq!((tokens[3].line, tokens[3].col, tokens[3].len), (1, 12, 1));

        // Unary minus followed by exponent literal
        let neg = Lexer::new("-1e-5").tokenize_checked().unwrap();
        assert_eq!(neg[0].token, Token::Minus);
        assert_eq!((neg[0].col, neg[0].len), (1, 1));
        assert_eq!(neg[1].token, Token::FloatLit(0.00001));
        assert_eq!((neg[1].col, neg[1].len), (2, 4));

        // Multiline with multibyte UTF-8 preceding the literal on the same line
        let src = "// 日本語コメント\nlet s = \"あ\"; 1e-5 + 1E5";
        let toks = Lexer::new(src).tokenize_checked().unwrap();
        let floats: Vec<_> = toks
            .iter()
            .filter(|t| matches!(t.token, Token::FloatLit(_)))
            .collect();
        assert_eq!(floats.len(), 2);
        for (tok, expected_lexeme) in [(floats[0], "1e-5"), (floats[1], "1E5")] {
            let span = crate::parser::Span::new("test.mm", tok.line, tok.col, tok.len);
            let source_span = crate::verification::span_to_source_span(src, &span);
            let start = source_span.offset();
            let end = start + source_span.len();
            assert_eq!(&src[start..end], expected_lexeme);
        }
    }

    #[test]
    fn float_literal_diagnostic_underlines_exact_source_lexeme() {
        let handler = miette::GraphicalReportHandler::new_themed(miette::GraphicalTheme::none());

        for lexeme in ["1e-5", "1E5", "2.5e+3", "1.0"] {
            let source = format!("{{ {lexeme}; }}");
            let stmt = crate::parser::parse_body_expr_checked(&source).unwrap();
            let span = match stmt {
                crate::parser::Stmt::Block(stmts, _) => match &stmts[0] {
                    crate::parser::Stmt::Expr(_, span) => span.clone(),
                    other => panic!("expected Stmt::Expr for `{lexeme}`, got {other:?}"),
                },
                other => panic!("expected Stmt::Block for `{lexeme}`, got {other:?}"),
            };

            assert_eq!(span.line, 1);
            assert_eq!(span.col, 3);
            assert_eq!(span.len, lexeme.len());

            let source_span = crate::verification::span_to_source_span(&source, &span);
            assert_eq!(
                &source[source_span.offset()..source_span.offset() + source_span.len()],
                lexeme
            );

            let err = crate::verification::MumeiError::verification_with_source(
                "float literal diagnostic",
                &span,
                &source,
                None,
            );
            let mut rendered = String::new();
            handler.render_report(&mut rendered, &err).unwrap();

            let lines: Vec<&str> = rendered.lines().collect();
            let source_idx = lines
                .iter()
                .position(|line| line.contains(&source))
                .unwrap_or_else(|| panic!("expected source line `{source}` in:\n{rendered}"));
            let source_line = lines[source_idx];
            let underline_line = lines[source_idx + 1];

            let lexeme_start = source_line
                .find(lexeme)
                .unwrap_or_else(|| panic!("expected `{lexeme}` on source line `{source_line}`"));
            let lexeme_end = lexeme_start + lexeme.len();

            // Every underline character (`^` / `|`) must align exactly with `lexeme`
            // and must not bleed onto the trailing `;` or `}`.
            let underline_positions: Vec<usize> = underline_line
                .char_indices()
                .filter_map(|(idx, ch)| {
                    (idx >= source_line.find('|').unwrap() + 1 && matches!(ch, '^' | '|'))
                        .then_some(idx)
                })
                .collect();
            let expected_positions: Vec<usize> = (lexeme_start..lexeme_end).collect();
            assert_eq!(
                underline_positions, expected_positions,
                "underline did not match `{lexeme}` in:\n{rendered}"
            );
        }
    }

    #[test]
    fn string_escapes_decode_cr_nul_and_existing_escapes_exactly() {
        for (source, expected) in [
            (r#""a\rb""#, "a\rb"),
            (r#""a\0b""#, "a\0b"),
            (r#""a\nb""#, "a\nb"),
            (r#""a\tb""#, "a\tb"),
            (r#""a\\b""#, "a\\b"),
            (r#""a\"b""#, "a\"b"),
        ] {
            let tokens = Lexer::new(source).tokenize_checked().unwrap();
            assert_eq!(tokens[0].token, Token::StringLit(expected.to_string()));
        }

        let cr = Lexer::new(r#""\r""#).tokenize_checked().unwrap();
        let Token::StringLit(cr) = &cr[0].token else {
            panic!("expected string literal")
        };
        assert_eq!(cr.chars().count(), 1);
        assert_eq!(cr.as_bytes(), b"\r");

        let nul = Lexer::new(r#""\0""#).tokenize_checked().unwrap();
        let Token::StringLit(nul) = &nul[0].token else {
            panic!("expected string literal")
        };
        assert_eq!(nul.chars().count(), 1);
        assert_eq!(nul.as_bytes(), b"\0");
    }

    #[test]
    fn checked_lexing_rejects_unknown_string_escapes_with_clear_error() {
        for (source, expected) in [
            (r#""a\qb""#, "unknown escape sequence `\\q`"),
            (r#""a\xd""#, "unknown escape sequence `\\x`"),
            (r#""a\u1234""#, "unknown escape sequence `\\u`"),
            ("\"abc\\", "unterminated escape sequence"),
        ] {
            let errors = Lexer::new(source)
                .tokenize_checked()
                .expect_err("unknown or dangling escapes must be rejected");
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected `{expected}` in {errors:?}"
            );
        }

        // Tolerant lexing still recovers for legacy callers, preserving the
        // unknown escape as backslash+character instead of dropping it.
        let recovered = Lexer::new(r#""a\qb""#).tokenize();
        assert_eq!(recovered[0].token, Token::StringLit("a\\qb".to_string()));
    }

    #[test]
    fn decoded_control_escapes_round_trip_through_token_display() {
        let decoded = "a\rb\0c\nd\te\"f\\日本";
        let rendered = Token::StringLit(decoded.to_string()).to_string();
        assert!(rendered.contains(r"\r"));
        assert!(rendered.contains(r"\0"));
        assert!(!rendered.contains('\r'));
        assert!(!rendered.contains('\0'));
        assert_eq!(
            decode_string_literal_source(&rendered).unwrap(),
            decoded,
            "rendered literal {rendered:?} must re-lex to the original value"
        );
    }

    #[test]
    fn checked_lexing_rejects_numeric_recovery_but_ignores_comments_and_strings() {
        for source in [
            "9223372036854775808".to_owned(),
            "-9223372036854775808".to_owned(),
            "1.2.3".to_owned(),
        ] {
            assert!(Lexer::new(&source).tokenize_checked().is_err());
        }
        for source in [
            "0",
            "9223372036854775807",
            "0.5",
            "// 9223372036854775808\n0",
            "\"9223372036854775808\"",
        ] {
            assert!(Lexer::new(source).tokenize_checked().is_ok());
        }
        assert_eq!(
            Lexer::new("9223372036854775808").tokenize()[0].token,
            Token::IntLit(0)
        );
        assert!(crate::parser::parse_expression_checked("x < 9223372036854775808").is_err());
        assert!(crate::parser::parse_body_expr_checked("{ 9223372036854775808 }").is_err());
    }
}
