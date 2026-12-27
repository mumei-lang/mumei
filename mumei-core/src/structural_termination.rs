//! Structural termination evidence for a deliberately small, soundly closed subset.
//!
//! This module does not implement general termination proving. It recognizes
//! only atoms whose entire transitive closure is loop-free, non-recursive,
//! statically resolvable, free of dynamic/first-class calls, and free of
//! effectful, asynchronous, concurrent, or runtime-blocking operations.
//! Panic/abort, resource exhaustion, OS/runtime/loader behavior, and semantic
//! equivalence remain outside the claim even when this assessment is positive.

use crate::parser::{
    parse_atom_body_checked, parse_expression_checked, Atom, Expr, Pattern, Stmt, TrustLevel,
};
use crate::trust_boundary::classify_trust_boundaries;
use crate::verification::ModuleEnv;
use std::collections::{BTreeSet, HashMap, HashSet};

pub const STRUCTURAL_TERMINATION_BASIS: &str =
    "mumei.structural-termination/loop-free-static-dag/v1";
pub const STRUCTURAL_TERMINATION_SCOPE_DETAIL: &str = "structural termination evidence applies only to the loop-free, non-recursive, statically resolvable, effect-free call closure; it does not cover panic/abort, runtime resource exhaustion, time bounds, OS/runtime/loader behavior, dynamic calls, concurrency, effects, type/encoding well-formedness, or semantic equivalence";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralTerminationAssessment {
    pub proven: bool,
    pub closure: Vec<String>,
    pub reasons: Vec<String>,
}

pub fn positive_evidence_detail(closure: &[String]) -> String {
    let closure = if closure.is_empty() {
        "none".to_string()
    } else {
        closure.join(",")
    };
    format!("{STRUCTURAL_TERMINATION_SCOPE_DETAIL}; transitive_static_call_closure={closure}")
}

#[derive(Debug, Clone, Default)]
struct Scan {
    calls: BTreeSet<(String, usize)>,
    binders: BTreeSet<String>,
    reasons: BTreeSet<String>,
}

impl Scan {
    fn reason(&mut self, reason: impl Into<String>) {
        self.reasons.insert(reason.into());
    }
}

fn scan_expr(expr: &Expr, scan: &mut Scan) {
    match expr {
        Expr::Number(_) | Expr::Float(_) | Expr::StringLit(_) | Expr::Variable(_) => {}
        Expr::ArrayLit(elements) => {
            for element in elements {
                scan_expr(element, scan);
            }
        }
        Expr::ArrayAccess(_, index) => scan_expr(index, scan),
        Expr::BinaryOp(left, op, right) => {
            if matches!(op, crate::parser::Op::Pow) {
                scan.reason("input_dependent_primitive_iteration:pow");
            }
            scan_expr(left, scan);
            scan_expr(right, scan);
        }
        Expr::Paren(inner) => scan_expr(inner, scan),
        Expr::Block(stmt) => scan_stmt(stmt, scan),
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            scan_expr(cond, scan);
            scan_stmt(then_branch, scan);
            scan_stmt(else_branch, scan);
        }
        Expr::Call(name, args) => {
            scan.calls.insert((name.clone(), args.len()));
            for arg in args {
                scan_expr(arg, scan);
            }
        }
        Expr::StructInit { fields, .. } => {
            for (_, value) in fields {
                scan_expr(value, scan);
            }
        }
        Expr::FieldAccess(inner, _) => scan_expr(inner, scan),
        Expr::Match { target, arms } => {
            scan_expr(target, scan);
            for arm in arms {
                collect_pattern_binders(&arm.pattern, scan);
                if let Some(guard) = &arm.guard {
                    scan_expr(guard, scan);
                }
                scan_stmt(&arm.body, scan);
            }
        }
        Expr::Async { body } => {
            scan.reason("async_or_concurrent_execution");
            scan_stmt(body, scan);
        }
        Expr::Await { expr } => {
            scan.reason("runtime_blocking_await");
            scan_expr(expr, scan);
        }
        Expr::AtomRef { .. } => {
            scan.reason("dynamic_or_first_class_call");
        }
        Expr::CallRef { callee, args } => {
            scan.reason("dynamic_or_first_class_call");
            scan_expr(callee, scan);
            for arg in args {
                scan_expr(arg, scan);
            }
        }
        Expr::Perform { args, .. } => {
            scan.reason("effectful_or_runtime_blocking_operation");
            for arg in args {
                scan_expr(arg, scan);
            }
        }
        Expr::Lambda { body, .. } => {
            scan.reason("unanalyzable_lambda_control_flow");
            scan_stmt(body, scan);
        }
        Expr::ChanSend { channel, value } => {
            scan.reason("effectful_or_runtime_blocking_operation");
            scan_expr(channel, scan);
            scan_expr(value, scan);
        }
        Expr::ChanRecv { channel } => {
            scan.reason("effectful_or_runtime_blocking_operation");
            scan_expr(channel, scan);
        }
    }
}

fn collect_pattern_binders(pattern: &Pattern, scan: &mut Scan) {
    match pattern {
        Pattern::Variable(name) => {
            scan.binders.insert(name.clone());
        }
        Pattern::Variant { fields, .. } => {
            for field in fields {
                collect_pattern_binders(field, scan);
            }
        }
        Pattern::Wildcard | Pattern::Literal(_) => {}
    }
}

fn scan_stmt(stmt: &Stmt, scan: &mut Scan) {
    match stmt {
        Stmt::Let { var, value, .. } => {
            scan.binders.insert(var.clone());
            scan_expr(value, scan);
        }
        Stmt::Assign { value, .. } => scan_expr(value, scan),
        Stmt::ArrayStore { index, value, .. } => {
            scan_expr(index, scan);
            scan_expr(value, scan);
        }
        Stmt::Block(stmts, _) => {
            for stmt in stmts {
                scan_stmt(stmt, scan);
            }
        }
        Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            ..
        } => {
            scan.reason("loop");
            scan_expr(cond, scan);
            scan_expr(invariant, scan);
            if let Some(decreases) = decreases {
                scan_expr(decreases, scan);
            }
            scan_stmt(body, scan);
        }
        Stmt::Acquire { body, .. } => {
            scan.reason("resource_acquisition_or_runtime_blocking_operation");
            scan_stmt(body, scan);
        }
        Stmt::Task { body, .. } => {
            scan.reason("async_or_concurrent_execution");
            scan_stmt(body, scan);
        }
        Stmt::TaskGroup { children, .. } => {
            scan.reason("async_or_concurrent_execution");
            for child in children {
                scan_stmt(child, scan);
            }
        }
        Stmt::Cancel { .. } => {
            scan.reason("async_or_concurrent_execution");
        }
        Stmt::Expr(expr, _) => scan_expr(expr, scan),
    }
}

pub(crate) fn body_static_call_surface(stmt: &Stmt) -> (BTreeSet<String>, BTreeSet<String>, bool) {
    let mut scan = Scan::default();
    scan_stmt(stmt, &mut scan);
    (
        scan.calls.into_iter().map(|(name, _)| name).collect(),
        scan.binders,
        !scan.reasons.contains("dynamic_or_first_class_call")
            && !scan.reasons.contains("unanalyzable_lambda_control_flow"),
    )
}

fn scan_spec_expression(source: &str, label: &str, scan: &mut Scan) {
    if source.trim().is_empty() {
        return;
    }
    match parse_expression_checked(source) {
        Ok(expr) => scan_expr(&expr, scan),
        Err(_) => scan.reason(format!("unparseable_contract_expression:{label}")),
    }
}

fn scan_atom_surface(atom: &Atom, module_env: &ModuleEnv) -> Scan {
    let mut scan = Scan::default();

    if atom.trust_level == TrustLevel::Unverified {
        scan.reason("unverified_atom");
    }
    if module_env.unproven_imports.contains_key(&atom.name) {
        scan.reason("unproven_import_boundary");
    }
    for boundary in classify_trust_boundaries(atom, &module_env.extern_blocks) {
        scan.reason(format!("trusted_or_assumed_boundary:{}", boundary.as_str()));
    }
    if atom.is_async {
        scan.reason("async_or_concurrent_execution");
    }
    if crate::verification::unsupported_semantics_value(atom).is_some() {
        scan.reason("unsupported_semantics_mode");
    }
    if !atom.effects.is_empty() || !atom.effect_pre.is_empty() || !atom.effect_post.is_empty() {
        scan.reason("effectful_or_runtime_blocking_operation");
    }
    if !atom.resources.is_empty() {
        scan.reason("resource_acquisition_or_runtime_blocking_operation");
    }
    if atom
        .params
        .iter()
        .any(|param| param.fn_contract_requires.is_some() || param.fn_contract_ensures.is_some())
    {
        scan.reason("dynamic_or_first_class_call");
    }
    for param in &atom.params {
        scan.binders.insert(param.name.clone());
    }

    match parse_atom_body_checked(atom) {
        Ok(body) => scan_stmt(&body, &mut scan),
        Err(_) => scan.reason("unparseable_body"),
    }

    scan_spec_expression(&atom.requires, "requires", &mut scan);
    scan_spec_expression(&atom.ensures, "ensures", &mut scan);
    if let Some(invariant) = &atom.invariant {
        scan_spec_expression(invariant, "invariant", &mut scan);
    }
    if let Some(decreases) = &atom.decreases {
        scan_spec_expression(decreases, "decreases", &mut scan);
    }
    for cover in &atom.covers {
        scan_spec_expression(&cover.clause, "cover", &mut scan);
    }
    for quantifier in &atom.forall_constraints {
        scan_spec_expression(&quantifier.start, "quantifier_start", &mut scan);
        scan_spec_expression(&quantifier.end, "quantifier_end", &mut scan);
        scan_spec_expression(&quantifier.condition, "quantifier_condition", &mut scan);
    }

    if scan
        .calls
        .iter()
        .any(|(call, _)| scan.binders.contains(call))
    {
        scan.reason("dynamic_or_first_class_call");
    }

    scan
}

#[derive(Debug, Clone, Default)]
struct NodeAssessment {
    closure: BTreeSet<String>,
    reasons: BTreeSet<String>,
}

impl NodeAssessment {
    fn eligible(&self) -> bool {
        self.reasons.is_empty()
    }
}

pub(crate) fn unconditionally_primitive_call(name: &str) -> bool {
    matches!(
        name,
        "forall"
            | "exists"
            | "len"
            | "sqrt"
            | "cast_to_int"
            | "matches"
            | "match_regex"
            | "re_match"
            | "starts_with"
            | "ends_with"
            | "contains"
            | "not_contains"
            | "server_bound"
            | "server_listening"
            | "request_live"
    )
}

fn verifier_resolves_aggregate_to_atom(module_env: &ModuleEnv, name: &str, arity: usize) -> bool {
    module_env
        .atoms
        .get(name)
        .is_some_and(|atom| atom.params.len() == arity)
}

fn inspectable_atom_matches_arity(
    module_env: &ModuleEnv,
    root: &Atom,
    name: &str,
    arity: usize,
) -> bool {
    if name == root.name {
        return root.params.len() == arity;
    }
    module_env
        .atoms
        .get(name)
        .is_some_and(|atom| atom.params.len() == arity)
}

fn resolve_statically_inspectable_call(
    module_env: &ModuleEnv,
    root: &Atom,
    name: &str,
    arity: usize,
) -> Option<String> {
    if unconditionally_primitive_call(name) {
        return None;
    }
    if matches!(name, "sum" | "count")
        && !verifier_resolves_aggregate_to_atom(module_env, name, arity)
    {
        return None;
    }
    if module_env.atoms.contains_key(name) || name == root.name {
        return inspectable_atom_matches_arity(module_env, root, name, arity)
            .then(|| name.to_string());
    }
    let qualified = name.replace('.', "::");
    if module_env.atoms.contains_key(&qualified) || qualified == root.name {
        return inspectable_atom_matches_arity(module_env, root, &qualified, arity)
            .then_some(qualified);
    }
    None
}

struct Analyzer<'a> {
    root: &'a Atom,
    module_env: &'a ModuleEnv,
    visiting: HashSet<String>,
    memo: HashMap<String, NodeAssessment>,
}

impl<'a> Analyzer<'a> {
    fn new(root: &'a Atom, module_env: &'a ModuleEnv) -> Self {
        Self {
            root,
            module_env,
            visiting: HashSet::new(),
            memo: HashMap::new(),
        }
    }

    fn atom_named(&self, name: &str) -> Option<&'a Atom> {
        if name == self.root.name {
            Some(self.root)
        } else {
            self.module_env.atoms.get(name)
        }
    }

    fn visit(&mut self, name: &str) -> NodeAssessment {
        if let Some(cached) = self.memo.get(name) {
            return cached.clone();
        }
        if self.visiting.contains(name) {
            return NodeAssessment {
                closure: BTreeSet::new(),
                reasons: BTreeSet::from(["recursion_or_call_cycle".to_string()]),
            };
        }
        let Some(atom) = self.atom_named(name) else {
            return NodeAssessment {
                closure: BTreeSet::new(),
                reasons: BTreeSet::from([format!("unresolved_or_uninspectable_call:{name}")]),
            };
        };

        self.visiting.insert(name.to_string());
        let scan = scan_atom_surface(atom, self.module_env);
        let mut assessment = NodeAssessment {
            closure: BTreeSet::new(),
            reasons: scan.reasons,
        };
        for (callee, arity) in scan.calls {
            if let Some(resolved_callee) =
                resolve_statically_inspectable_call(self.module_env, self.root, &callee, arity)
            {
                let callee_assessment = self.visit(&resolved_callee);
                assessment.closure.extend(callee_assessment.closure);
                assessment.reasons.extend(callee_assessment.reasons);
                assessment.closure.insert(resolved_callee);
            } else {
                assessment
                    .reasons
                    .insert(format!("unresolved_or_uninspectable_call:{callee}"));
            }
        }
        self.visiting.remove(name);
        self.memo.insert(name.to_string(), assessment.clone());
        assessment
    }
}

/// Assess whether `atom` belongs to the schema-versioned structural subset.
///
/// Positive means only finite control structure under the language semantics
/// modeled here. It is not a whole-program, time-bound, resource, panic/abort,
/// OS/runtime/loader, or semantic-equivalence claim.
pub fn assess_structural_termination(
    atom: &Atom,
    module_env: &ModuleEnv,
) -> StructuralTerminationAssessment {
    let mut analyzer = Analyzer::new(atom, module_env);
    let assessment = analyzer.visit(&atom.name);
    let proven = assessment.eligible();
    let mut closure = assessment.closure;
    closure.remove(&atom.name);
    StructuralTerminationAssessment {
        proven,
        closure: closure.into_iter().collect(),
        reasons: assessment.reasons.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(source: &str) -> Atom {
        crate::parser::parse_atom(source)
    }

    fn env_with(atoms: &[&Atom]) -> ModuleEnv {
        let mut env = ModuleEnv::new();
        for atom in atoms {
            env.register_atom(atom);
        }
        env
    }

    #[test]
    fn simple_loop_free_atom_is_positive() {
        let atom =
            atom("atom id(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(assessment.proven, "reasons: {:?}", assessment.reasons);
        assert!(assessment.closure.is_empty());
    }

    #[test]
    fn transitive_static_call_closure_is_positive() {
        let leaf =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: leaf(x);\n",
        );
        let env = env_with(&[&leaf, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(assessment.proven, "reasons: {:?}", assessment.reasons);
        assert_eq!(assessment.closure, vec!["leaf".to_string()]);
    }

    #[test]
    fn dotted_call_uses_exact_first_then_qualified_fallback() {
        let mut qualified =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        qualified.name = "dep::leaf".to_string();
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: dep.leaf(x);\n",
        );
        let env = env_with(&[&qualified, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(assessment.proven, "reasons: {:?}", assessment.reasons);
        assert_eq!(assessment.closure, vec!["dep::leaf".to_string()]);

        let mut exact = atom(
            "atom exact_leaf(x: i64) -> i64\nrequires: true;\nensures: result == 0;\nbody: 0;\n",
        );
        exact.name = "dep.leaf".to_string();
        let mut looping = atom(
            "atom looping(x: i64) -> i64\nrequires: x >= 0;\nensures: result == 0;\nbody: { while x > 0 invariant: x >= 0 decreases: x { x = x - 1; } x };\n",
        );
        looping.name = "dep::leaf".to_string();
        let env = env_with(&[&exact, &looping, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(
            assessment.proven,
            "exact lookup must win over the qualified fallback: {:?}",
            assessment.reasons
        );
        assert_eq!(assessment.closure, vec!["dep.leaf".to_string()]);
    }

    #[test]
    fn dotted_transitive_loop_and_call_cycle_are_outside_profile() {
        let mut looping = atom(
            "atom looping(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: { while n > 0 invariant: n >= 0 decreases: n { n = n - 1; } n };\n",
        );
        looping.name = "dep::looping".to_string();
        let mut leaf = atom(
            "atom leaf(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: dep.looping(n);\n",
        );
        leaf.name = "dep::leaf".to_string();
        let root = atom(
            "atom root(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: dep.leaf(n);\n",
        );
        let env = env_with(&[&looping, &leaf, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment.reasons.iter().any(|reason| reason == "loop"));

        let mut a = atom(
            "atom a(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: dep.b(x);\n",
        );
        a.name = "dep::a".to_string();
        let mut b = atom(
            "atom b(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: dep.a(x);\n",
        );
        b.name = "dep::b".to_string();
        let env = env_with(&[&a, &b]);
        let assessment = assess_structural_termination(&a, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "recursion_or_call_cycle"));
    }

    #[test]
    fn source_atom_is_authoritative_over_a_same_named_module_env_entry() {
        let source = atom(
            "atom root(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: { while n > 0 invariant: n >= 0 decreases: n { n = n - 1; } n };\n",
        );
        let clean_env_entry =
            atom("atom root(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: 0;\n");
        let env = env_with(&[&clean_env_entry]);
        let assessment = assess_structural_termination(&source, &env);
        assert!(!assessment.proven);
        assert!(assessment.reasons.iter().any(|reason| reason == "loop"));
    }

    #[test]
    fn arity_mismatched_static_call_is_not_inspectable_evidence() {
        let leaf =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: leaf(x, x);\n",
        );
        let env = env_with(&[&leaf, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "unresolved_or_uninspectable_call:leaf"));

        let mut qualified =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        qualified.name = "dep::leaf".to_string();
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: dep.leaf(x, x);\n",
        );
        let env = env_with(&[&qualified, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "unresolved_or_uninspectable_call:dep.leaf"));
    }

    #[test]
    fn loop_is_outside_profile() {
        let atom = atom(
            "atom count(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: { while n > 0 invariant: n >= 0 decreases: n { n = n - 1; } n };\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment.reasons.iter().any(|reason| reason == "loop"));
    }

    #[test]
    fn direct_recursion_is_outside_profile() {
        let atom = atom(
            "atom rec(n: i64) -> i64\nrequires: true;\nensures: result == 0;\nbody: rec(n);\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "recursion_or_call_cycle"));
    }

    #[test]
    fn mutual_call_cycle_is_outside_profile() {
        let a =
            atom("atom a(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: b(x);\n");
        let b =
            atom("atom b(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: a(x);\n");
        let env = env_with(&[&a, &b]);
        let assessment = assess_structural_termination(&a, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "recursion_or_call_cycle"));
    }

    #[test]
    fn unresolved_dependency_is_outside_profile_with_reason() {
        let atom = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: missing(x);\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason.starts_with("unresolved_or_uninspectable_call:missing")));
    }

    #[test]
    fn unproven_import_boundary_is_outside_profile_with_reason() {
        let mut leaf =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        leaf.name = "dep::leaf".to_string();
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: dep.leaf(x);\n",
        );
        let mut env = env_with(&[&leaf, &root]);
        env.unproven_imports.insert(
            "dep::leaf".to_string(),
            crate::verification::UnprovenImport::Dependency,
        );
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "unproven_import_boundary"));
    }

    #[test]
    fn trusted_dependency_is_outside_profile_with_reason() {
        let mut trusted = atom(
            "atom trusted_leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n",
        );
        trusted.trust_level = TrustLevel::Trusted;
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: trusted_leaf(x);\n",
        );
        let env = env_with(&[&trusted, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| { reason.starts_with("trusted_or_assumed_boundary:trusted_atom") }));
    }

    #[test]
    fn transitive_loop_in_callee_is_outside_profile() {
        let looping = atom(
            "atom looping(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: { while n > 0 invariant: n >= 0 decreases: n { n = n - 1; } n };\n",
        );
        let root = atom(
            "atom root(n: i64) -> i64\nrequires: n >= 0;\nensures: result == 0;\nbody: looping(n);\n",
        );
        let env = env_with(&[&looping, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment.reasons.iter().any(|reason| reason == "loop"));
    }

    #[test]
    fn assumed_clause_is_outside_profile_with_reason() {
        let atom = atom(
            "atom assumed(x: i64) -> i64\nrequires assume \"trusted input\": x > 0;\nensures: result == x;\nbody: x;\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "trusted_or_assumed_boundary:assumed_clause"));
    }

    #[test]
    fn extern_dependency_is_outside_profile_with_reason() {
        let ext_fn = crate::parser::ExternFn {
            name: "native_leaf".to_string(),
            param_names: vec!["x".to_string()],
            param_types: vec!["i64".to_string()],
            return_type: "i64".to_string(),
            requires: None,
            ensures: None,
            span: crate::parser::Span::default(),
        };
        let block = crate::parser::ExternBlock {
            language: "C".to_string(),
            functions: vec![ext_fn.clone()],
            span: crate::parser::Span::default(),
        };
        let extern_atom = crate::trust_boundary::extern_fn_as_trusted_atom(&ext_fn);
        let root = atom(
            "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: native_leaf(x);\n",
        );
        let mut env = env_with(&[&extern_atom, &root]);
        env.register_extern_block(&block);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "trusted_or_assumed_boundary:extern_ffi"));
    }

    #[test]
    fn callback_parameter_colliding_with_a_static_name_is_outside_profile() {
        let leaf =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let root = atom(
            "atom root(leaf: atom_ref(i64) -> i64, x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: leaf(x);\n",
        );
        let env = env_with(&[&leaf, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "dynamic_or_first_class_call"));
    }

    #[test]
    fn dynamic_first_class_call_is_outside_profile() {
        let leaf =
            atom("atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let root = atom(
            "atom root(f: fn(i64) -> i64, x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: call(f, x);\n",
        );
        let env = env_with(&[&leaf, &root]);
        let assessment = assess_structural_termination(&root, &env);
        assert!(!assessment.proven);
    }

    #[test]
    fn exponentiation_is_conservatively_outside_profile() {
        let atom = atom(
            "atom pow(x: i64, y: i64) -> i64\nrequires: y >= 0;\nensures: result >= 0;\nbody: x ** y;\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "input_dependent_primitive_iteration:pow"));
    }

    #[test]
    fn unsupported_semantics_mode_is_outside_profile() {
        let atom = atom(
            "atom unknown_semantics(x: i64) -> i64\nrequires: true;\nensures: result == x;\nsemantics: bogus;\nbody: x;\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "unsupported_semantics_mode"));
    }

    #[test]
    fn runtime_blocking_await_is_outside_profile() {
        let atom = atom(
            "atom waiting(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: await x;\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "runtime_blocking_await"));
    }

    #[test]
    fn async_and_resource_metadata_are_outside_profile() {
        for mutate in [
            (|atom: &mut Atom| atom.is_async = true) as fn(&mut Atom),
            (|atom: &mut Atom| atom.resources = vec!["db".to_string()]) as fn(&mut Atom),
        ] {
            let mut atom = atom(
                "atom bounded(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n",
            );
            mutate(&mut atom);
            let env = env_with(&[&atom]);
            let assessment = assess_structural_termination(&atom, &env);
            assert!(!assessment.proven);
        }
    }

    #[test]
    fn effect_perform_is_outside_profile() {
        let atom = atom(
            "atom effectful(x: i64) -> i64\nrequires: true;\nensures: result == x;\neffects: IO;\nbody: { perform IO.write(x); x };\n",
        );
        let env = env_with(&[&atom]);
        let assessment = assess_structural_termination(&atom, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "effectful_or_runtime_blocking_operation"));
    }

    #[test]
    fn primitive_name_collision_is_not_static_user_atom_evidence() {
        for primitive in ["len", "contains", "server_bound"] {
            let callee = atom(&format!(
                "atom {primitive}(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n"
            ));
            let root = atom(&format!(
                "atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: {primitive}(x);\n"
            ));
            let env = env_with(&[&callee, &root]);
            let assessment = assess_structural_termination(&root, &env);
            assert!(
                !assessment.proven,
                "{primitive} collision must stay outside the profile: {:?}",
                assessment.reasons
            );
            assert!(assessment
                .reasons
                .iter()
                .any(|reason| reason == &format!("unresolved_or_uninspectable_call:{primitive}")));
        }
    }

    #[test]
    fn aggregate_arity_determines_whether_sum_is_user_atom_evidence() {
        let sum =
            atom("atom sum(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let aggregate_root = atom(
            "atom aggregate_root(x: i64) -> i64\nrequires: true;\nensures: true;\nbody: sum(k, 0, 2, k);\n",
        );
        let env = env_with(&[&sum, &aggregate_root]);
        let assessment = assess_structural_termination(&aggregate_root, &env);
        assert!(!assessment.proven);
        assert!(assessment
            .reasons
            .iter()
            .any(|reason| reason == "unresolved_or_uninspectable_call:sum"));

        let direct_root = atom(
            "atom direct_root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: sum(x);\n",
        );
        let env = env_with(&[&sum, &direct_root]);
        let assessment = assess_structural_termination(&direct_root, &env);
        assert!(assessment.proven, "reasons: {:?}", assessment.reasons);
        assert_eq!(assessment.closure, vec!["sum".to_string()]);
    }
}
