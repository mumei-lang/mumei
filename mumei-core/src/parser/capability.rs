use super::{parse_body_expr, parse_body_expr_checked, Atom, Expr, Pattern, Stmt};
use std::collections::HashMap;

/// Parse a body and resolve capability receivers using its atom's parameters.
pub fn parse_atom_body(atom: &Atom) -> Stmt {
    let mut stmt = parse_body_expr(&atom.body_expr);
    resolve_performs(&mut stmt, atom);
    stmt
}

/// Fail-closed variant of `parse_atom_body`.
pub fn parse_atom_body_checked(atom: &Atom) -> Result<Stmt, Vec<String>> {
    let mut stmt = parse_body_expr_checked(&atom.body_expr)?;
    resolve_performs(&mut stmt, atom);
    Ok(stmt)
}

fn resolve_performs(stmt: &mut Stmt, atom: &Atom) {
    let capabilities: HashMap<_, _> = atom
        .params
        .iter()
        .filter_map(|param| {
            let capability = param.type_ref.as_ref()?.capability.as_ref()?;
            Some((param.name.as_str(), capability.effect.as_str()))
        })
        .collect();
    if atom.body_span.is_some()
        || !capabilities.is_empty()
        || !atom.perform_effect_substitutions.is_empty()
    {
        PerformResolver {
            atom,
            capabilities,
            shadowed: Vec::new(),
        }
        .stmt(stmt);
    }
}

struct PerformResolver<'a> {
    atom: &'a Atom,
    capabilities: HashMap<&'a str, &'a str>,
    shadowed: Vec<String>,
}

impl PerformResolver<'_> {
    fn stmt(&mut self, stmt: &mut Stmt) {
        match stmt {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => self.expr(value),
            Stmt::ArrayStore { index, value, .. } => {
                self.expr(index);
                self.expr(value);
            }
            Stmt::Block(stmts, _)
            | Stmt::TaskGroup {
                children: stmts, ..
            } => {
                let scope = self.shadowed.len();
                for stmt in stmts {
                    self.stmt(stmt);
                    if let Stmt::Let { var, .. } = stmt {
                        self.bind(var);
                    }
                }
                self.shadowed.truncate(scope);
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                self.expr(cond);
                self.expr(invariant);
                if let Some(decreases) = decreases {
                    self.expr(decreases);
                }
                self.stmt(body);
            }
            Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => self.stmt(body),
            Stmt::Cancel { .. } => {}
            Stmt::Expr(expr, _) => self.expr(expr),
        }
    }

    fn bind(&mut self, name: &str) {
        if self.capabilities.contains_key(name) {
            self.shadowed.push(name.to_owned());
        }
    }

    fn bind_pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Variable(name) => self.bind(name),
            Pattern::Variant { fields, .. } => {
                for field in fields {
                    self.bind_pattern(field);
                }
            }
            Pattern::Literal(_) | Pattern::Wildcard => {}
        }
    }

    fn expr(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Perform {
                effect,
                receiver,
                args,
                span,
                ..
            } => {
                // Resolve on the AST rather than editing source text: the backing effect
                // still drives admission, while the receiver and source position survive.
                if receiver.is_none() && !self.shadowed.contains(effect) {
                    if let Some(backing_effect) = self.capabilities.get(effect.as_str()) {
                        *receiver = Some(std::mem::replace(effect, (*backing_effect).to_owned()));
                    }
                }
                if receiver.is_none() {
                    if let Some(concrete) = self.atom.perform_effect_substitutions.get(effect) {
                        effect.clone_from(concrete);
                    }
                }
                if let (Some(span), Some(origin)) = (span, &self.atom.body_span) {
                    if span.line == 1 {
                        span.col += origin.col - 1;
                    }
                    span.line += origin.line - 1;
                    span.file.clone_from(&self.atom.span.file);
                }
                for arg in args {
                    self.expr(arg);
                }
            }
            Expr::Number(_)
            | Expr::Float(_)
            | Expr::StringLit(_)
            | Expr::Variable(_)
            | Expr::AtomRef { .. } => {}
            Expr::ArrayLit(args) | Expr::Call(_, args) => {
                for arg in args {
                    self.expr(arg);
                }
            }
            Expr::ArrayAccess(_, expr)
            | Expr::Paren(expr)
            | Expr::FieldAccess(expr, _)
            | Expr::Await { expr }
            | Expr::ChanRecv { channel: expr } => self.expr(expr),
            Expr::BinaryOp(left, _, right)
            | Expr::ChanSend {
                channel: left,
                value: right,
            } => {
                self.expr(left);
                self.expr(right);
            }
            Expr::Block(body) | Expr::Async { body } => self.stmt(body),
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => {
                self.expr(cond);
                self.stmt(then_branch);
                self.stmt(else_branch);
            }
            Expr::StructInit { fields, .. } => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            Expr::Match { target, arms } => {
                self.expr(target);
                for arm in arms {
                    let scope = self.shadowed.len();
                    self.bind_pattern(&arm.pattern);
                    if let Some(guard) = &mut arm.guard {
                        self.expr(guard);
                    }
                    self.stmt(&mut arm.body);
                    self.shadowed.truncate(scope);
                }
            }
            Expr::CallRef { callee, args } => {
                self.expr(callee);
                for arg in args {
                    self.expr(arg);
                }
            }
            Expr::Lambda { params, body, .. } => {
                let scope = self.shadowed.len();
                for param in params {
                    self.bind(&param.name);
                }
                self.stmt(body);
                self.shadowed.truncate(scope);
            }
        }
    }
}
