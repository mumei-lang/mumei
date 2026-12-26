use crate::parser::{parse_atom_body_checked, Atom, Expr, MatchArm, Op, Pattern, Stmt, TrustLevel};
use crate::structural_termination::{
    assess_structural_termination, body_static_call_surface, unconditionally_primitive_call,
};
use crate::trust_boundary::is_alias_of_extern;
use crate::verification::ModuleEnv;
use std::collections::{BTreeSet, HashMap, HashSet};

pub const KNOWN_NORETURN_FFI: &[&str] = &[
    "abort",
    "exit",
    "_exit",
    "_Exit",
    "quick_exit",
    "__assert_fail",
    "pthread_exit",
    "longjmp",
    "siglongjmp",
];

fn is_known_noreturn_extern(name: &str, env: &ModuleEnv) -> Option<String> {
    let qualified_name = name.replace('.', "::");
    let alias_atom = env
        .atoms
        .get(name)
        .or_else(|| env.atoms.get(&qualified_name));

    env.extern_blocks
        .iter()
        .flat_map(|block| &block.functions)
        .find(|function| {
            (function.name == name
                || function.name == qualified_name
                || alias_atom.is_some_and(|atom| is_alias_of_extern(atom, function)))
                && KNOWN_NORETURN_FFI.contains(&function.name.as_str())
        })
        .map(|function| function.name.clone())
}

pub fn noreturn_ffi_in_closure(atom: &Atom, env: &ModuleEnv) -> Vec<String> {
    let assessment = assess_structural_termination(atom, env);
    let mut names = std::iter::once(atom.name.as_str())
        .chain(assessment.closure.iter().map(String::as_str))
        .filter_map(|name| is_known_noreturn_extern(name, env))
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

const MAX_HELPER_DEPTH: usize = 32;
type NoReturn = Option<BTreeSet<String>>;

struct Body<'a> {
    atom: &'a Atom,
    stmt: Stmt,
    binders: BTreeSet<String>,
}

impl Body<'_> {
    fn shadows_call(&self, name: &str) -> bool {
        let base = name.split(['.', ':']).next().unwrap_or(name);
        self.binders.contains(base)
            || self.atom.params.iter().any(|param| param.name == base)
            || self.stmt.binds_name(base)
    }

    fn covers_match(&self, target: &Expr, arms: &[MatchArm], env: &ModuleEnv) -> bool {
        let unguarded = || arms.iter().filter(|arm| arm.guard.is_none());
        if unguarded().any(|arm| irrefutable(&arm.pattern)) {
            return true;
        }
        let Expr::Variable(name) = target else {
            return false;
        };
        if self.binders.contains(name) || self.stmt.binds_name(name) {
            return false;
        }
        let Some(enum_def) = self
            .atom
            .params
            .iter()
            .find(|param| param.name == *name)
            .and_then(|param| {
                let ty = param.type_name.as_deref()?;
                (!self.atom.type_params.iter().any(|name| name == ty))
                    .then(|| env.get_enum(ty))
                    .flatten()
            })
        else {
            return false;
        };
        !enum_def.variants.is_empty()
            && enum_def.variants.iter().all(|variant| {
                let qualified = format!("{}::{}", enum_def.name, variant.name);
                unguarded().any(|arm| {
                    matches!(&arm.pattern, Pattern::Variant { variant_name, fields }
                        if (variant_name == &variant.name || variant_name == &qualified)
                            && fields.len() == variant.fields.len()
                            && fields.iter().all(irrefutable))
                })
            })
    }
}

fn irrefutable(pattern: &Pattern) -> bool {
    matches!(pattern, Pattern::Wildcard | Pattern::Variable(_))
}

fn is_array_literal(expr: &Expr) -> bool {
    match expr {
        Expr::ArrayLit(_) => true,
        Expr::Paren(inner) => is_array_literal(inner),
        _ => false,
    }
}

struct Analysis<'a> {
    env: &'a ModuleEnv,
    visiting: HashSet<&'a str>,
    acyclic: HashMap<(&'a str, usize), bool>,
    summaries: HashMap<(&'a str, usize), NoReturn>,
}

impl<'a> Analysis<'a> {
    fn atom(&self, name: &str) -> Option<&'a Atom> {
        self.env
            .get_atom(name)
            .or_else(|| self.env.get_atom(&name.replace('.', "::")))
    }

    fn has_acyclic_body(&mut self, atom: &'a Atom, depth: usize) -> bool {
        if depth > MAX_HELPER_DEPTH || self.visiting.contains(atom.name.as_str()) {
            return false;
        }
        let key = (atom.name.as_str(), depth);
        if let Some(&acyclic) = self.acyclic.get(&key) {
            return acyclic;
        }
        self.visiting.insert(&atom.name);
        // Include conditional calls: the must walk can skip an edge and still
        // find an abort elsewhere in a recursive helper.
        let acyclic = parse_atom_body_checked(atom).is_ok_and(|stmt| {
            let (calls, _, is_static) = body_static_call_surface(&stmt);
            is_static
                && calls.into_iter().all(|name| {
                    self.atom(&name).is_none_or(|callee| {
                        callee.body_expr.trim().is_empty()
                            || self.has_acyclic_body(callee, depth + 1)
                    })
                })
        });
        self.visiting.remove(atom.name.as_str());
        self.acyclic.insert(key, acyclic);
        acyclic
    }

    fn helper(&mut self, atom: &'a Atom, depth: usize) -> NoReturn {
        if atom.trust_level != TrustLevel::Verified
            || atom.is_async
            || atom.body_expr.trim().is_empty()
            || !self.has_acyclic_body(atom, depth)
        {
            return None;
        }
        let key = (atom.name.as_str(), depth);
        if let Some(summary) = self.summaries.get(&key) {
            return summary.clone();
        }
        let summary = self.body(atom, depth);
        self.summaries.insert(key, summary.clone());
        summary
    }

    fn body(&mut self, atom: &Atom, depth: usize) -> NoReturn {
        let stmt = parse_atom_body_checked(atom).ok()?;
        let (_, binders, _) = body_static_call_surface(&stmt);
        let body = Body {
            atom,
            stmt,
            binders,
        };
        self.stmt(&body.stmt, &body, depth)
    }

    fn stmt(&mut self, stmt: &Stmt, body: &Body<'_>, depth: usize) -> NoReturn {
        match stmt {
            Stmt::Block(stmts, _) => stmts.iter().find_map(|stmt| self.stmt(stmt, body, depth)),
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => self.expr(value, body, depth),
            Stmt::Expr(expr, _) => self.expr(expr, body, depth),
            Stmt::ArrayStore { index, value, .. } => self
                .expr(value, body, depth)
                .or_else(|| self.expr(index, body, depth)),
            Stmt::While { .. }
            | Stmt::Acquire { .. }
            | Stmt::Task { .. }
            | Stmt::TaskGroup { .. }
            | Stmt::Cancel { .. } => None,
        }
    }

    fn expr(&mut self, expr: &Expr, body: &Body<'_>, depth: usize) -> NoReturn {
        match expr {
            Expr::Paren(inner)
            | Expr::ArrayAccess(_, inner)
            | Expr::FieldAccess(inner, _)
            | Expr::Await { expr: inner }
            | Expr::ChanRecv { channel: inner } => self.expr(inner, body, depth),
            Expr::Block(stmt) => self.stmt(stmt, body, depth),
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => self.expr(cond, body, depth).or_else(|| {
                let mut names = self.stmt(then_branch, body, depth)?;
                names.extend(self.stmt(else_branch, body, depth)?);
                Some(names)
            }),
            Expr::Match { target, arms } => self.expr(target, body, depth).or_else(|| {
                // The verifier has not checked exhaustiveness yet, and LLVM
                // can fall through to a value when no arm matches.
                if !body.covers_match(target, arms, self.env) {
                    return None;
                }
                let mut names = BTreeSet::new();
                for arm in arms {
                    names.extend(self.stmt(&arm.body, body, depth)?);
                }
                Some(names)
            }),
            Expr::BinaryOp(left, op, right) => self.expr(left, body, depth).or_else(|| {
                if matches!(op, Op::And | Op::Or | Op::Implies) {
                    None
                } else {
                    self.expr(right, body, depth)
                }
            }),
            Expr::Call(name, args) => {
                if unconditionally_primitive_call(name)
                    || matches!(name.as_str(), "alloc_raw" | "dealloc_raw")
                {
                    // Quantifier operands are not runtime evaluations, and
                    // LLVM obtains a literal array's length without its elements.
                    if matches!(name.as_str(), "forall" | "exists")
                        || (name == "len" && args.first().is_some_and(is_array_literal))
                    {
                        return None;
                    }
                    return args.iter().find_map(|arg| self.expr(arg, body, depth));
                }
                let callee = self.atom(name);
                let ffi = if callee.is_none_or(|atom| atom.body_expr.trim().is_empty()) {
                    is_known_noreturn_extern(name, self.env)
                } else {
                    None
                };
                if (callee.is_none() && ffi.is_none())
                    || callee.is_some_and(|atom| atom.params.len() != args.len())
                    || body.shadows_call(name)
                {
                    return None;
                }
                args.iter()
                    .find_map(|arg| self.expr(arg, body, depth))
                    .or_else(|| ffi.map(|name| BTreeSet::from([name])))
                    .or_else(|| self.helper(callee?, depth + 1))
            }
            Expr::ArrayLit(args) | Expr::Perform { args, .. } => {
                args.iter().find_map(|arg| self.expr(arg, body, depth))
            }
            Expr::StructInit { fields, .. } => fields
                .iter()
                .find_map(|(_, value)| self.expr(value, body, depth)),
            Expr::ChanSend { channel, value } => self
                .expr(channel, body, depth)
                .or_else(|| self.expr(value, body, depth)),
            Expr::CallRef { callee, args } => self
                .expr(callee, body, depth)
                .or_else(|| args.iter().find_map(|arg| self.expr(arg, body, depth))),
            Expr::Lambda { .. }
            | Expr::Async { .. }
            | Expr::AtomRef { .. }
            | Expr::Number(_)
            | Expr::Float(_)
            | Expr::StringLit(_)
            | Expr::Variable(_) => None,
        }
    }
}

/// Return the known no-return extern found on every path to a return,
/// or a disjunction of extern names when different branches call different externs.
pub fn unconditional_noreturn_ffi_call(atom: &Atom, env: &ModuleEnv) -> Option<String> {
    if !env
        .extern_blocks
        .iter()
        .flat_map(|block| &block.functions)
        .any(|function| KNOWN_NORETURN_FFI.contains(&function.name.as_str()))
    {
        return None;
    }
    Analysis {
        env,
        visiting: HashSet::from([atom.name.as_str()]),
        acyclic: HashMap::new(),
        summaries: HashMap::new(),
    }
    .body(atom, 0)
    .map(|names| names.into_iter().collect::<Vec<_>>().join(" or "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_atom, ExternBlock, ExternFn, Span};
    use crate::verification::ModuleEnv;

    fn register_extern(env: &mut ModuleEnv, name: &str) -> ExternFn {
        let function = ExternFn {
            name: name.to_string(),
            param_names: Vec::new(),
            param_types: Vec::new(),
            return_type: "void".to_string(),
            requires: None,
            ensures: None,
            span: Span::default(),
        };
        let block = ExternBlock {
            language: "C".to_string(),
            functions: vec![function.clone()],
            span: Span::default(),
        };
        env.register_extern_block(&block);
        env.register_atom(&crate::trust_boundary::extern_fn_as_trusted_atom(&function));
        function
    }

    fn register_extern_alias(env: &mut ModuleEnv, function: &ExternFn, alias: &str) {
        let mut atom = crate::trust_boundary::extern_fn_as_trusted_atom(function);
        atom.name = format!("{alias}::{}", function.name);
        env.register_atom(&atom);
    }

    #[test]
    fn known_noreturn_extern_is_found_through_a_transitive_helper() {
        let helper = parse_atom(
            "atom helper(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { abort(); x };\n",
        );
        let root = parse_atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: helper(x);\n",
        );
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        env.register_atom(&helper);
        env.register_atom(&root);

        assert_eq!(
            noreturn_ffi_in_closure(&root, &env),
            vec!["abort".to_string()]
        );
    }

    #[test]
    fn direct_top_level_calls_and_let_initializers_are_unconditional() {
        let env = {
            let mut env = ModuleEnv::new();
            register_extern(&mut env, "abort");
            env
        };
        for source in [
            "atom direct() -> i64\nrequires: true;\nensures: true;\nbody: abort();\n",
            "atom statement() -> i64\nrequires: true;\nensures: true;\nbody: { abort(); 1 };\n",
            "atom initializer() -> i64\nrequires: true;\nensures: true;\nbody: { let result = abort(); 1 };\n",
        ] {
            let atom = parse_atom(source);
            assert_eq!(
                unconditional_noreturn_ffi_call(&atom, &env).as_deref(),
                Some("abort")
            );
        }
    }

    #[test]
    fn conditional_noreturn_call_is_not_unconditional() {
        let atom = parse_atom(
            "atom conditional(x: i64) -> i64\nrequires: true;\nensures: true;\nbody: { if x > 0 { abort(); x } else { x } };\n",
        );
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");

        assert_eq!(unconditional_noreturn_ffi_call(&atom, &env), None);
    }

    fn with_body(name: &str, body: &str) -> Atom {
        parse_atom(&format!(
            "atom {name}(x: i64) -> i64\nrequires: true;\nensures: true;\nbody: {body};"
        ))
    }

    #[test]
    fn branch_join_requires_every_path_to_call_a_noreturn_extern() {
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        register_extern(&mut env, "exit");
        for (source, expected) in [
            ("if x > 0 { abort(); x } else { abort(); x }", Some("abort")),
            (
                "if x > 0 { abort(); x } else { exit(); x }",
                Some("abort or exit"),
            ),
            (
                "match x { 0 => { abort(); x }, _ => { abort(); x } }",
                Some("abort"),
            ),
            ("match x { 0 => { abort(); x }, _ => x }", None),
            ("match x { 0 => { abort(); x } }", None),
            ("match x {}", None),
            ("match x { _ if x > 0 => { abort(); x } }", None),
            ("match x { _ if { abort(); x > 0 } => x, _ => x }", None),
            ("{ while x > 0 invariant: true { abort(); }; x }", None),
            ("{ let b = x > 0 && { abort(); true }; x }", None),
            ("{ let b = x > 0 || { abort(); true }; x }", None),
            ("{ let b = x > 0 => { abort(); true }; x }", None),
            ("{ let deferred = |y: i64| { abort(); y }; x }", None),
            ("{ let deferred = async { abort(); x }; x }", None),
        ] {
            let atom = with_body("root", source);
            assert!(parse_atom_body_checked(&atom).is_ok(), "{source}");
            assert_eq!(
                unconditional_noreturn_ffi_call(&atom, &env).as_deref(),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn primitive_calls_only_analyze_eager_arguments() {
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        for (source, expected) in [
            ("{ sqrt({ abort(); 1.0 }); x }", Some("abort")),
            ("{ alloc_raw({ abort(); x }); x }", Some("abort")),
            ("{ sqrt(1.0); x }", None),
            ("len(([{ abort(); x }]))", None),
            ("{ forall(i, 0, 0, { abort(); true }); x }", None),
        ] {
            let atom = with_body("root", source);
            assert!(parse_body_expr_checked(&atom.body_expr).is_ok(), "{source}");
            assert_eq!(
                unconditional_noreturn_ffi_call(&atom, &env).as_deref(),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn eager_call_arguments_and_array_stores_follow_evaluation_order() {
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        register_extern(&mut env, "exit");
        env.register_atom(&parse_atom(
            "atom first(a: i64, b: i64) -> i64\nrequires: true;\nensures: true;\nbody: a;",
        ));

        for (source, expected) in [
            ("first({ abort(); x }, { exit(); x })", "abort"),
            ("first(x, { exit(); x })", "exit"),
            (
                "{ let a = [x]; a[{ abort(); 0 }] = { exit(); x }; x }",
                "exit",
            ),
            ("{ let a = [x]; a[{ abort(); 0 }] = x; x }", "abort"),
        ] {
            let atom = with_body("root", source);
            assert!(parse_body_expr_checked(&atom.body_expr).is_ok(), "{source}");
            assert_eq!(
                unconditional_noreturn_ffi_call(&atom, &env).as_deref(),
                Some(expected),
                "{source}"
            );
        }
    }

    #[test]
    fn helper_analysis_is_bounded_and_rejects_recursive_or_shadowed_calls() {
        let mut env = ModuleEnv::new();
        register_extern(&mut env, "abort");
        for (name, source) in [
            ("stop", "{ abort(); x }"),
            ("relay", "stop(x)"),
            (
                "self_cycle",
                "{ if x > 0 { self_cycle(x - 1) } else { x }; abort(); x }",
            ),
            (
                "first",
                "{ if x > 0 { second(x - 1) } else { x }; abort(); x }",
            ),
            ("second", "first(x)"),
        ] {
            env.register_atom(&with_body(name, source));
        }
        for source in ["stop(x)", "relay(x)"] {
            assert_eq!(
                unconditional_noreturn_ffi_call(&with_body("root", source), &env).as_deref(),
                Some("abort"),
                "{source}"
            );
        }
        for source in [
            "self_cycle(x)",
            "first(x)",
            "second(x)",
            "{ let stop = |y: i64| y; stop(x) }",
        ] {
            assert_eq!(
                unconditional_noreturn_ffi_call(&with_body("root", source), &env),
                None,
                "{source}"
            );
        }
        for i in 1..=MAX_HELPER_DEPTH {
            let next = if i == MAX_HELPER_DEPTH {
                "stop".to_string()
            } else {
                format!("hop{}", i + 1)
            };
            env.register_atom(&with_body(&format!("hop{i}"), &format!("{next}(x)")));
        }
        assert_eq!(
            unconditional_noreturn_ffi_call(&with_body("root", "hop1(x)"), &env),
            None
        );
        assert_eq!(
            unconditional_noreturn_ffi_call(&with_body("root", "hop2(x)"), &env).as_deref(),
            Some("abort")
        );
    }

    #[test]
    fn qualified_extern_call_forms_resolve_to_the_declared_name_in_checks_and_closure() {
        let mut env = ModuleEnv::new();
        let abort = register_extern(&mut env, "abort");
        register_extern_alias(&mut env, &abort, "ffi");

        for call in ["ffi::abort()", "ffi.abort()"] {
            let direct = parse_atom(&format!(
                "atom direct() -> i64\nrequires: true;\nensures: true;\nbody: {{ {call}; 1 }};\n"
            ));
            assert_eq!(
                unconditional_noreturn_ffi_call(&direct, &env).as_deref(),
                Some("abort")
            );

            let helper = parse_atom(&format!(
                "atom helper(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: {{ {call}; x }};\n"
            ));
            let root = parse_atom(
                "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: helper(x);\n",
            );
            env.register_atom(&helper);
            env.register_atom(&root);
            assert_eq!(
                noreturn_ffi_in_closure(&root, &env),
                vec!["abort".to_string()]
            );
        }
    }
}
