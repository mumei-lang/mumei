use crate::correspondence_export::unary_minus_uses_integer_literals;
use crate::parser::{self, Atom, ClauseTrustMode, Expr, Op, Stmt, TrustLevel};
use crate::proof_cert::{AtomCertificate, LeanResultMetadata, ProofEncoding};
use std::collections::{BTreeMap, HashSet};

pub const PROFILE: &str = "mumei.kernel-statement-correspondence.int-scalar/v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Correspondence {
    Match,
    Mismatch(String),
    NotApplicable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Canon {
    Lit(i128),
    Var(String),
    Result,
    Add(Box<Self>, Box<Self>),
    Sub(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
    Eq(Box<Self>, Box<Self>),
    Ne(Box<Self>, Box<Self>),
    Lt(Box<Self>, Box<Self>),
    Le(Box<Self>, Box<Self>),
    Gt(Box<Self>, Box<Self>),
    Ge(Box<Self>, Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
    Implies(Box<Self>, Box<Self>),
    True,
    False,
    Ite(Box<Self>, Box<Self>, Box<Self>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Int,
    Bool,
}

struct CoreObligation {
    params: HashSet<String>,
    requires: Canon,
    ensures: Canon,
    body: Canon,
}

pub fn compare(
    atom: &Atom,
    cert_atom: &AtomCertificate,
    metadata: &LeanResultMetadata,
) -> Correspondence {
    let Some(obligation) = admit(atom, cert_atom) else {
        return Correspondence::NotApplicable;
    };
    let Some(statement_text) = metadata.kernel_statement.as_deref() else {
        return Correspondence::NotApplicable;
    };
    let statement = match parse_statement(statement_text) {
        Ok(statement) => statement,
        Err(detail) => return Correspondence::Mismatch(detail),
    };
    if statement.theorem_name != metadata.theorem_name {
        return Correspondence::Mismatch("theorem name differs from metadata".to_owned());
    }
    let allowed = obligation
        .params
        .iter()
        .cloned()
        .chain(std::iter::once("result".to_owned()))
        .collect::<HashSet<_>>();
    if !distinct(&statement.theorem_binders)
        || statement
            .theorem_binders
            .iter()
            .any(|name| !allowed.contains(name))
    {
        return Correspondence::Mismatch(
            "theorem binders are not the mapped parameters and result".to_owned(),
        );
    }
    if !vars_bound(&statement.requires, &statement.theorem_binders)
        || !vars_bound(&statement.ensures, &statement.theorem_binders)
    {
        return Correspondence::Mismatch("theorem contains an unbound variable".to_owned());
    }
    if infer_sort(&statement.requires) != Some(Sort::Bool)
        || infer_sort(&statement.ensures) != Some(Sort::Bool)
    {
        return Correspondence::Mismatch(
            "theorem contracts are not Boolean expressions".to_owned(),
        );
    }
    if statement.requires != obligation.requires {
        return Correspondence::Mismatch("requires expression differs".to_owned());
    }
    if statement.ensures != obligation.ensures {
        return Correspondence::Mismatch("ensures expression differs".to_owned());
    }

    let needs_body = contains_result(&obligation.ensures);
    match (&statement.definition, &statement.h_body) {
        (None, None) if !needs_body => {}
        (Some(definition), Some(h_body)) => {
            if !distinct(&definition.binders)
                || definition.binders.len() != obligation.params.len()
                || definition
                    .binders
                    .iter()
                    .any(|name| !obligation.params.contains(name))
            {
                return Correspondence::Mismatch(
                    "definition binders are not mapped parameters".to_owned(),
                );
            }
            if h_body.function != definition.name || h_body.args != definition.binders {
                return Correspondence::Mismatch(
                    "h_body function or arguments differ from the definition".to_owned(),
                );
            }
            if h_body
                .args
                .iter()
                .any(|arg| !statement.theorem_binders.contains(arg))
            {
                return Correspondence::Mismatch("h_body contains an unbound argument".to_owned());
            }
            if !statement
                .theorem_binders
                .iter()
                .any(|name| name == "result")
            {
                return Correspondence::Mismatch("h_body requires a result binder".to_owned());
            }
            if !vars_bound(&definition.body, &definition.binders) {
                return Correspondence::Mismatch(
                    "definition contains an unbound variable".to_owned(),
                );
            }
            if infer_sort(&definition.body) != Some(Sort::Int) {
                return Correspondence::Mismatch(
                    "definition body is not an Int expression".to_owned(),
                );
            }
            if definition.body != obligation.body {
                return Correspondence::Mismatch("definition body differs".to_owned());
            }
        }
        (Some(definition), None) if !needs_body => {
            if !distinct(&definition.binders)
                || definition.binders.len() != obligation.params.len()
                || definition
                    .binders
                    .iter()
                    .any(|name| !obligation.params.contains(name))
            {
                return Correspondence::Mismatch(
                    "definition binders are not mapped parameters".to_owned(),
                );
            }
            if !vars_bound(&definition.body, &definition.binders)
                || infer_sort(&definition.body) != Some(Sort::Int)
            {
                return Correspondence::Mismatch(
                    "definition body is not a closed Int expression".to_owned(),
                );
            }
            if definition.body != obligation.body {
                return Correspondence::Mismatch("definition body differs".to_owned());
            }
        }
        (None, Some(_)) => {
            return Correspondence::Mismatch("h_body is present without a definition".to_owned())
        }
        _ => {
            return Correspondence::Mismatch(
                "result-dependent ensures requires def and h_body".to_owned(),
            )
        }
    }
    Correspondence::Match
}

fn admit(atom: &Atom, cert_atom: &AtomCertificate) -> Option<CoreObligation> {
    if cert_atom.name != atom.name
        || cert_atom.encoding != ProofEncoding::Int
        || atom.trust_level != TrustLevel::Verified
        || cert_atom.status == crate::proof_cert::status::TRUSTED
        || !atom.type_params.is_empty()
        || !atom.effects.is_empty()
        || !cert_atom.effects.is_empty()
        || !atom.forall_constraints.is_empty()
        || !cert_atom.forall_constraints.is_empty()
        || !cert_atom.assumed_clauses.is_empty()
        || atom
            .clause_modes
            .iter()
            .any(|mode| mode.mode == ClauseTrustMode::Assume)
        || atom.return_type.as_deref().is_some_and(|ty| ty != "i64")
    {
        return None;
    }
    if atom
        .params
        .iter()
        .any(|param| param.type_name.as_deref().is_some_and(|ty| ty != "i64"))
    {
        return None;
    }
    if cert_atom
        .binder_mapping
        .values()
        .collect::<HashSet<_>>()
        .len()
        != cert_atom.binder_mapping.len()
        || cert_atom
            .binder_mapping
            .get("result")
            .is_some_and(|name| name != "result")
    {
        return None;
    }
    let mut params = HashSet::new();
    for param in &atom.params {
        let name = cert_atom.binder_mapping.get(&param.name)?;
        if name == "result" || !params.insert(name.clone()) {
            return None;
        }
    }
    if !unary_minus_uses_integer_literals(&atom.requires)
        || !unary_minus_uses_integer_literals(&atom.ensures)
        || !unary_minus_uses_integer_literals(&atom.body_expr)
    {
        return None;
    }
    let requires = core_expr(
        parser::parse_expression_checked(&atom.requires).ok()?,
        &cert_atom.binder_mapping,
        false,
    )?;
    let ensures = core_expr(
        parser::parse_expression_checked(&atom.ensures).ok()?,
        &cert_atom.binder_mapping,
        true,
    )?;
    let body_stmt = parser::parse_body_expr_checked(&atom.body_expr).ok()?;
    let body_expr = single_expr(&body_stmt)?;
    let body = core_expr(body_expr.clone(), &cert_atom.binder_mapping, false)?;
    if infer_sort(&requires) != Some(Sort::Bool)
        || infer_sort(&ensures) != Some(Sort::Bool)
        || infer_sort(&body) != Some(Sort::Int)
        || !body_expr_supported(&body)
        || !comparisons_have_anchors(&requires)
        || !comparisons_have_anchors(&ensures)
        || !comparisons_have_anchors(&body)
        || contains_unreduced_ite(&requires)
        || contains_unreduced_ite(&ensures)
    {
        return None;
    }
    Some(CoreObligation {
        params,
        requires,
        ensures,
        body,
    })
}

fn single_expr(stmt: &Stmt) -> Option<&Expr> {
    match stmt {
        Stmt::Expr(expr, _) => Some(expr),
        Stmt::Block(stmts, _) if stmts.len() == 1 => single_expr(&stmts[0]),
        _ => None,
    }
}

fn stmt_expr(stmt: &Stmt, mapping: &BTreeMap<String, String>, allow_result: bool) -> Option<Canon> {
    core_expr(single_expr(stmt)?.clone(), mapping, allow_result)
}

fn core_expr(expr: Expr, mapping: &BTreeMap<String, String>, allow_result: bool) -> Option<Canon> {
    let canon = match expr {
        Expr::Number(value) => Canon::Lit(i128::from(value)),
        Expr::Variable(name) if name == "true" => Canon::True,
        Expr::Variable(name) if name == "false" => Canon::False,
        Expr::Variable(name) if name == "result" && allow_result => Canon::Result,
        Expr::Variable(name) if name == "result" => return None,
        Expr::Variable(name) => Canon::Var(mapping.get(&name)?.clone()),
        Expr::Paren(inner) => return core_expr(*inner, mapping, allow_result),
        Expr::BinaryOp(left, op, right) => {
            let left = Box::new(core_expr(*left, mapping, allow_result)?);
            let right = Box::new(core_expr(*right, mapping, allow_result)?);
            match op {
                Op::Add => Canon::Add(left, right),
                Op::Sub => Canon::Sub(left, right),
                Op::Mul => Canon::Mul(left, right),
                Op::Eq => Canon::Eq(left, right),
                Op::Neq => Canon::Ne(left, right),
                Op::Lt => Canon::Lt(left, right),
                Op::Le => Canon::Le(left, right),
                Op::Gt => Canon::Gt(left, right),
                Op::Ge => Canon::Ge(left, right),
                Op::And => Canon::And(left, right),
                Op::Or => Canon::Or(left, right),
                Op::Implies => Canon::Implies(left, right),
                _ => return None,
            }
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => Canon::Ite(
            Box::new(core_expr(*cond, mapping, allow_result)?),
            Box::new(stmt_expr(&then_branch, mapping, allow_result)?),
            Box::new(stmt_expr(&else_branch, mapping, allow_result)?),
        ),
        _ => return None,
    };
    Some(normalize_not(canon))
}

fn normalize_not(expr: Canon) -> Canon {
    match expr {
        Canon::Add(a, b) => Canon::Add(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Sub(a, b) => Canon::Sub(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Mul(a, b) => Canon::Mul(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Eq(a, b) => Canon::Eq(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Ne(a, b) => Canon::Ne(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Lt(a, b) => Canon::Lt(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Le(a, b) => Canon::Le(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Gt(a, b) => Canon::Gt(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Ge(a, b) => Canon::Ge(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::And(a, b) => Canon::And(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Or(a, b) => Canon::Or(Box::new(normalize_not(*a)), Box::new(normalize_not(*b))),
        Canon::Implies(a, b) => {
            Canon::Implies(Box::new(normalize_not(*a)), Box::new(normalize_not(*b)))
        }
        Canon::Ite(c, t, e) => {
            let c = normalize_not(*c);
            let t = normalize_not(*t);
            let e = normalize_not(*e);
            if t == Canon::False && e == Canon::True {
                Canon::Not(Box::new(c))
            } else {
                Canon::Ite(Box::new(c), Box::new(t), Box::new(e))
            }
        }
        other => other,
    }
}

fn infer_sort(expr: &Canon) -> Option<Sort> {
    use Canon::*;
    match expr {
        Lit(_) | Var(_) | Result => Some(Sort::Int),
        True | False => Some(Sort::Bool),
        Add(a, b) | Sub(a, b) | Mul(a, b) => {
            (infer_sort(a)? == Sort::Int && infer_sort(b)? == Sort::Int).then_some(Sort::Int)
        }
        Eq(a, b) | Ne(a, b) => (infer_sort(a)? == infer_sort(b)?).then_some(Sort::Bool),
        Lt(a, b) | Le(a, b) | Gt(a, b) | Ge(a, b) => {
            (infer_sort(a)? == Sort::Int && infer_sort(b)? == Sort::Int).then_some(Sort::Bool)
        }
        And(a, b) | Or(a, b) | Implies(a, b) => {
            (infer_sort(a)? == Sort::Bool && infer_sort(b)? == Sort::Bool).then_some(Sort::Bool)
        }
        Not(a) => (infer_sort(a)? == Sort::Bool).then_some(Sort::Bool),
        Ite(c, t, e) => {
            if infer_sort(c)? == Sort::Bool && infer_sort(t)? == infer_sort(e)? {
                infer_sort(t)
            } else {
                None
            }
        }
    }
}

fn contains_unreduced_ite(expr: &Canon) -> bool {
    match expr {
        Canon::Ite(..) => true,
        Canon::Add(a, b)
        | Canon::Sub(a, b)
        | Canon::Mul(a, b)
        | Canon::Eq(a, b)
        | Canon::Ne(a, b)
        | Canon::Lt(a, b)
        | Canon::Le(a, b)
        | Canon::Gt(a, b)
        | Canon::Ge(a, b)
        | Canon::And(a, b)
        | Canon::Or(a, b)
        | Canon::Implies(a, b) => contains_unreduced_ite(a) || contains_unreduced_ite(b),
        Canon::Not(a) => contains_unreduced_ite(a),
        _ => false,
    }
}

fn body_expr_supported(expr: &Canon) -> bool {
    match expr {
        Canon::Lit(_) | Canon::Var(_) => true,
        Canon::Add(a, b) | Canon::Sub(a, b) | Canon::Mul(a, b) => {
            body_expr_supported(a) && body_expr_supported(b)
        }
        Canon::Ite(condition, then_branch, else_branch) => {
            bool_expr_supported(condition)
                && body_expr_supported(then_branch)
                && body_expr_supported(else_branch)
        }
        _ => false,
    }
}

fn comparisons_have_anchors(expr: &Canon) -> bool {
    match expr {
        Canon::Eq(a, b)
        | Canon::Ne(a, b)
        | Canon::Lt(a, b)
        | Canon::Le(a, b)
        | Canon::Gt(a, b)
        | Canon::Ge(a, b) => {
            (arithmetic_has_variable(a) || arithmetic_has_variable(b))
                && comparisons_have_anchors(a)
                && comparisons_have_anchors(b)
        }
        Canon::Add(a, b)
        | Canon::Sub(a, b)
        | Canon::Mul(a, b)
        | Canon::And(a, b)
        | Canon::Or(a, b)
        | Canon::Implies(a, b) => comparisons_have_anchors(a) && comparisons_have_anchors(b),
        Canon::Not(inner) => comparisons_have_anchors(inner),
        Canon::Ite(condition, then_branch, else_branch) => {
            comparisons_have_anchors(condition)
                && comparisons_have_anchors(then_branch)
                && comparisons_have_anchors(else_branch)
        }
        Canon::Lit(_) | Canon::Var(_) | Canon::Result | Canon::True | Canon::False => true,
    }
}

fn arithmetic_has_variable(expr: &Canon) -> bool {
    match expr {
        Canon::Var(_) | Canon::Result => true,
        Canon::Add(a, b) | Canon::Sub(a, b) | Canon::Mul(a, b) => {
            arithmetic_has_variable(a) || arithmetic_has_variable(b)
        }
        Canon::Lit(_)
        | Canon::Eq(_, _)
        | Canon::Ne(_, _)
        | Canon::Lt(_, _)
        | Canon::Le(_, _)
        | Canon::Gt(_, _)
        | Canon::Ge(_, _)
        | Canon::And(_, _)
        | Canon::Or(_, _)
        | Canon::Not(_)
        | Canon::Implies(_, _)
        | Canon::True
        | Canon::False
        | Canon::Ite(_, _, _) => false,
    }
}

fn int_scalar_expr_supported(expr: &Canon) -> bool {
    match expr {
        Canon::Lit(_) | Canon::Var(_) => true,
        Canon::Add(a, b) | Canon::Sub(a, b) | Canon::Mul(a, b) => {
            int_scalar_expr_supported(a) && int_scalar_expr_supported(b)
        }
        _ => false,
    }
}

fn bool_expr_supported(expr: &Canon) -> bool {
    match expr {
        Canon::True | Canon::False => true,
        Canon::Eq(a, b) | Canon::Ne(a, b) => match (infer_sort(a), infer_sort(b)) {
            (Some(Sort::Int), Some(Sort::Int)) => {
                int_scalar_expr_supported(a) && int_scalar_expr_supported(b)
            }
            (Some(Sort::Bool), Some(Sort::Bool)) => {
                bool_expr_supported(a) && bool_expr_supported(b)
            }
            _ => false,
        },
        Canon::Lt(a, b) | Canon::Le(a, b) | Canon::Gt(a, b) | Canon::Ge(a, b) => {
            int_scalar_expr_supported(a) && int_scalar_expr_supported(b)
        }
        Canon::And(a, b) | Canon::Or(a, b) | Canon::Implies(a, b) => {
            bool_expr_supported(a) && bool_expr_supported(b)
        }
        Canon::Not(inner) => bool_expr_supported(inner),
        _ => false,
    }
}

fn contains_result(expr: &Canon) -> bool {
    match expr {
        Canon::Result => true,
        Canon::Add(a, b)
        | Canon::Sub(a, b)
        | Canon::Mul(a, b)
        | Canon::Eq(a, b)
        | Canon::Ne(a, b)
        | Canon::Lt(a, b)
        | Canon::Le(a, b)
        | Canon::Gt(a, b)
        | Canon::Ge(a, b)
        | Canon::And(a, b)
        | Canon::Or(a, b)
        | Canon::Implies(a, b) => contains_result(a) || contains_result(b),
        Canon::Not(a) => contains_result(a),
        Canon::Ite(c, t, e) => contains_result(c) || contains_result(t) || contains_result(e),
        _ => false,
    }
}

fn vars_bound(expr: &Canon, binders: &[String]) -> bool {
    match expr {
        Canon::Var(name) => binders.iter().any(|binder| binder == name),
        Canon::Result => binders.iter().any(|binder| binder == "result"),
        Canon::Add(a, b)
        | Canon::Sub(a, b)
        | Canon::Mul(a, b)
        | Canon::Eq(a, b)
        | Canon::Ne(a, b)
        | Canon::Lt(a, b)
        | Canon::Le(a, b)
        | Canon::Gt(a, b)
        | Canon::Ge(a, b)
        | Canon::And(a, b)
        | Canon::Or(a, b)
        | Canon::Implies(a, b) => vars_bound(a, binders) && vars_bound(b, binders),
        Canon::Not(a) => vars_bound(a, binders),
        Canon::Ite(c, t, e) => {
            vars_bound(c, binders) && vars_bound(t, binders) && vars_bound(e, binders)
        }
        _ => true,
    }
}

fn distinct(names: &[String]) -> bool {
    names.iter().collect::<HashSet<_>>().len() == names.len()
}

#[derive(Clone, Debug)]
struct Definition {
    name: String,
    binders: Vec<String>,
    body: Canon,
}

#[derive(Clone, Debug)]
struct HBody {
    function: String,
    args: Vec<String>,
}

#[derive(Clone, Debug)]
struct Statement {
    definition: Option<Definition>,
    theorem_name: String,
    theorem_binders: Vec<String>,
    h_body: Option<HBody>,
    requires: Canon,
    ensures: Canon,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Ident(String),
    Number(i128),
    LParen,
    RParen,
    Colon,
    Assign,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    And,
    Or,
    Not,
    Implies,
    Eof,
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let mut chars = input.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        let token = match ch {
            '(' => Token::LParen,
            ')' => Token::RParen,
            ':' if chars.peek() == Some(&'=') => {
                chars.next();
                Token::Assign
            }
            ':' => Token::Colon,
            '=' => Token::Eq,
            '<' if chars.peek() == Some(&'=') => {
                chars.next();
                Token::Le
            }
            '<' => Token::Lt,
            '>' if chars.peek() == Some(&'=') => {
                chars.next();
                Token::Ge
            }
            '>' => Token::Gt,
            '≠' => Token::Ne,
            '≤' => Token::Le,
            '≥' => Token::Ge,
            '∧' => Token::And,
            '∨' => Token::Or,
            '¬' => Token::Not,
            '→' => Token::Implies,
            '+' => Token::Plus,
            '-' => Token::Minus,
            '*' => Token::Star,
            ch if ch.is_ascii_digit() => {
                let mut digits = ch.to_string();
                while chars.peek().is_some_and(char::is_ascii_digit) {
                    digits.push(chars.next().expect("peeked digit"));
                }
                Token::Number(
                    digits
                        .parse()
                        .map_err(|_| "integer literal is outside the supported range".to_owned())?,
                )
            }
            ch if is_ident_start(ch) => {
                let mut ident = ch.to_string();
                while chars.peek().is_some_and(|next| is_ident_continue(*next)) {
                    ident.push(chars.next().expect("peeked identifier character"));
                }
                Token::Ident(ident)
            }
            _ => return Err(format!("unsupported token `{ch}`")),
        };
        tokens.push(token);
    }
    tokens.push(Token::Eof);
    Ok(tokens)
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn is_ident_continue(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '\'')
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(input: &str) -> Result<Self, String> {
        Ok(Self {
            tokens: tokenize(input)?,
            pos: 0,
        })
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&Token::Eof)
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if token != Token::Eof {
            self.pos += 1;
        }
        token
    }

    fn eat_keyword(&mut self, keyword: &str) -> bool {
        if self.peek() == &Token::Ident(keyword.to_owned()) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: Token) -> Result<(), String> {
        if self.peek() == &expected {
            self.advance();
            Ok(())
        } else {
            Err(format!("expected {expected:?}, found {:?}", self.peek()))
        }
    }

    fn ident(&mut self) -> Result<String, String> {
        match self.advance() {
            Token::Ident(name) => Ok(name),
            token => Err(format!("expected identifier, found {token:?}")),
        }
    }

    fn looks_like_binder_group(&self) -> bool {
        if self.peek() != &Token::LParen {
            return false;
        }
        let mut pos = self.pos + 1;
        let mut found_name = false;
        while matches!(self.tokens.get(pos), Some(Token::Ident(name)) if name != "Int") {
            found_name = true;
            pos += 1;
        }
        found_name
            && self.tokens.get(pos) == Some(&Token::Colon)
            && self.tokens.get(pos + 1) == Some(&Token::Ident("Int".to_owned()))
            && self.tokens.get(pos + 2) == Some(&Token::RParen)
    }

    fn binder_group(&mut self) -> Result<Vec<String>, String> {
        self.expect(Token::LParen)?;
        let mut names = Vec::new();
        while self.peek() != &Token::Colon {
            names.push(self.ident()?);
        }
        if names.is_empty() {
            return Err("binder group is empty".to_owned());
        }
        self.expect(Token::Colon)?;
        if !self.eat_keyword("Int") {
            return Err("binder type is not Int".to_owned());
        }
        self.expect(Token::RParen)?;
        Ok(names)
    }

    fn binder_groups(&mut self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        while self.looks_like_binder_group() {
            names.extend(self.binder_group()?);
        }
        Ok(names)
    }

    fn statement(mut self) -> Result<Statement, String> {
        let definition = if self.eat_keyword("def") {
            let name = self.ident()?;
            let binders = self.binder_groups()?;
            self.expect(Token::Colon)?;
            if !self.eat_keyword("Int") {
                return Err("definition result type is not Int".to_owned());
            }
            self.expect(Token::Assign)?;
            let body = normalize_not(self.expression(0)?);
            Some(Definition {
                name,
                binders,
                body,
            })
        } else {
            None
        };
        if !self.eat_keyword("theorem") {
            return Err("expected theorem declaration".to_owned());
        }
        let theorem_name = self.ident()?;
        let theorem_binders = self.binder_groups()?;
        let h_body = if self.peek() == &Token::LParen
            && self.tokens.get(self.pos + 1) == Some(&Token::Ident("h_body".to_owned()))
        {
            self.advance();
            self.eat_keyword("h_body");
            self.expect(Token::Colon)?;
            if !self.eat_keyword("result") {
                return Err("h_body does not bind result".to_owned());
            }
            self.expect(Token::Eq)?;
            let function = self.ident()?;
            let mut args = Vec::new();
            while self.peek() != &Token::RParen {
                args.push(self.ident()?);
            }
            self.expect(Token::RParen)?;
            Some(HBody { function, args })
        } else {
            None
        };
        self.expect(Token::Colon)?;
        let requires = self.parenthesized_expression()?;
        self.expect(Token::Implies)?;
        let ensures = self.parenthesized_expression()?;
        self.expect(Token::Eof)?;
        Ok(Statement {
            definition,
            theorem_name,
            theorem_binders,
            h_body,
            requires,
            ensures,
        })
    }

    fn parenthesized_expression(&mut self) -> Result<Canon, String> {
        self.expect(Token::LParen)?;
        let expr = self.expression(0)?;
        self.expect(Token::RParen)?;
        Ok(normalize_not(expr))
    }

    fn expression(&mut self, min_bp: u8) -> Result<Canon, String> {
        let mut lhs = self.prefix()?;
        while let Some((left_bp, right_bp, op)) = self.infix() {
            if left_bp < min_bp {
                break;
            }
            self.advance();
            let rhs = self.expression(right_bp)?;
            lhs = match op {
                Token::Plus => Canon::Add(Box::new(lhs), Box::new(rhs)),
                Token::Minus => Canon::Sub(Box::new(lhs), Box::new(rhs)),
                Token::Star => Canon::Mul(Box::new(lhs), Box::new(rhs)),
                Token::Eq => Canon::Eq(Box::new(lhs), Box::new(rhs)),
                Token::Ne => Canon::Ne(Box::new(lhs), Box::new(rhs)),
                Token::Lt => Canon::Lt(Box::new(lhs), Box::new(rhs)),
                Token::Le => Canon::Le(Box::new(lhs), Box::new(rhs)),
                Token::Gt => Canon::Gt(Box::new(lhs), Box::new(rhs)),
                Token::Ge => Canon::Ge(Box::new(lhs), Box::new(rhs)),
                Token::And => Canon::And(Box::new(lhs), Box::new(rhs)),
                Token::Or => Canon::Or(Box::new(lhs), Box::new(rhs)),
                Token::Implies => Canon::Implies(Box::new(lhs), Box::new(rhs)),
                _ => unreachable!("infix token table only returns binary operators"),
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Canon, String> {
        match self.advance() {
            Token::Number(value) => Ok(Canon::Lit(value)),
            Token::Minus => match self.advance() {
                Token::Number(value) => Ok(Canon::Lit(-value)),
                token => Err(format!(
                    "unary minus is not on an integer literal: {token:?}"
                )),
            },
            Token::Ident(name) if name == "True" => Ok(Canon::True),
            Token::Ident(name) if name == "False" => Ok(Canon::False),
            Token::Ident(name) if name == "result" => Ok(Canon::Result),
            Token::Ident(name) if name == "if" => {
                let cond = self.expression(0)?;
                if !self.eat_keyword("then") {
                    return Err("if expression has no then".to_owned());
                }
                let then_branch = self.expression(0)?;
                if !self.eat_keyword("else") {
                    return Err("if expression has no else".to_owned());
                }
                let else_branch = self.expression(0)?;
                Ok(Canon::Ite(
                    Box::new(cond),
                    Box::new(then_branch),
                    Box::new(else_branch),
                ))
            }
            Token::Ident(name) => Ok(Canon::Var(name)),
            Token::Not => Ok(Canon::Not(Box::new(self.expression(31)?))),
            Token::LParen => {
                let expr = self.expression(0)?;
                self.expect(Token::RParen)?;
                Ok(expr)
            }
            token => Err(format!("expected expression, found {token:?}")),
        }
    }

    fn infix(&self) -> Option<(u8, u8, Token)> {
        let (precedence, right_associative) = match self.peek() {
            Token::Implies => (10, true),
            Token::Or => (20, true),
            Token::And => (30, true),
            Token::Eq | Token::Ne | Token::Lt | Token::Le | Token::Gt | Token::Ge => (50, false),
            Token::Plus | Token::Minus => (60, false),
            Token::Star => (70, false),
            _ => return None,
        };
        Some((
            precedence,
            if right_associative {
                precedence
            } else {
                precedence + 1
            },
            self.peek().clone(),
        ))
    }
}

fn parse_statement(input: &str) -> Result<Statement, String> {
    Parser::new(input)?.statement()
}
