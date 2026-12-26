use super::{caller_requires_obligation, contract_view, ContractView, ModuleEnv};
use crate::parser::ast::{MatchArm, Param, Pattern};
use crate::parser::lexer::Lexer;
use crate::parser::token::Token;
use crate::parser::{parse_atom_body, parse_expression_checked, Atom, Expr, Op, Stmt};
use crate::resolver::collect_acquired_resource_names_stmt;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallbackTarget {
    AtomRef(String),
    LocalLambda(LambdaBinding),
    Unknown,
}

#[derive(Clone, Debug)]
pub(crate) struct LambdaBinding(Rc<()>);

impl PartialEq for LambdaBinding {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LambdaBinding {}

impl CallbackTarget {
    fn local_lambda() -> Self {
        Self::LocalLambda(LambdaBinding(Rc::new(())))
    }
}

#[derive(Clone)]
pub(crate) struct CallbackEnv {
    scopes: Vec<HashMap<String, CallbackTarget>>,
}

impl Default for CallbackEnv {
    fn default() -> Self {
        Self {
            scopes: vec![HashMap::new()],
        }
    }
}

impl CallbackEnv {
    pub(crate) fn for_atom(atom: &Atom) -> Self {
        let mut bindings = Self::default();
        for param in &atom.params {
            bindings.bind_let(&param.name, CallbackTarget::Unknown);
        }
        bindings
    }

    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub(crate) fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub(crate) fn bind_let(&mut self, name: &str, target: CallbackTarget) {
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.to_owned(), target);
    }

    fn binding_scope(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rposition(|scope| scope.contains_key(name))
    }

    pub(crate) fn assign(&mut self, name: &str, target: CallbackTarget) {
        let slot = self.binding_scope(name).unwrap_or(self.scopes.len() - 1);
        self.scopes[slot].insert(name.to_owned(), target);
    }

    fn lookup(&self, name: &str) -> CallbackTarget {
        self.binding_scope(name)
            .map_or(CallbackTarget::Unknown, |slot| {
                self.scopes[slot][name].clone()
            })
    }

    pub(crate) fn bind_pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Variable(name) => self.bind_let(name, CallbackTarget::Unknown),
            Pattern::Variant { fields, .. } => {
                for field in fields {
                    self.bind_pattern(field);
                }
            }
            Pattern::Wildcard | Pattern::Literal(_) => {}
        }
    }

    pub(crate) fn merge_branches(&self, branches: &[Self]) -> Self {
        let mut merged = self.clone();
        for (slot, scope) in merged.scopes.iter_mut().enumerate() {
            for (name, target) in scope {
                *target = agreeing_target(branches.iter().map(|branch| &branch.scopes[slot][name]));
            }
        }
        merged
    }

    pub(crate) fn eval_expr(&self, expr: &Expr, env: &ModuleEnv) -> CallbackTarget {
        match expr {
            Expr::AtomRef { name } => CallbackTarget::AtomRef(name.clone()),
            Expr::Lambda { .. } => CallbackTarget::local_lambda(),
            Expr::Variable(name) => self.lookup(name),
            Expr::Paren(inner) => self.eval_expr(inner, env),
            Expr::Block(_) | Expr::IfThenElse { .. } | Expr::Match { .. } => {
                self.clone().walk_expr(expr, &mut Ignore(env))
            }
            _ => CallbackTarget::Unknown,
        }
    }

    pub(crate) fn invalidate_assigned_in_stmt(&mut self, stmt: &Stmt, env: &ModuleEnv) {
        self.invalidate_writes(env, |bindings, writes| {
            bindings.walk_stmt(stmt, writes);
        });
    }

    pub(crate) fn invalidate_match_guard_writes(&mut self, arms: &[MatchArm], env: &ModuleEnv) {
        // A guard can run even when its arm does not win. Do not carry a
        // concrete target past a possible write on such a fall-through path.
        self.invalidate_writes(env, |bindings, writes| {
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    let mut scope = bindings.clone();
                    scope.push_scope();
                    scope.bind_pattern(&arm.pattern);
                    scope.walk_expr(guard, writes);
                }
            }
        });
    }

    fn invalidate_writes(
        &mut self,
        env: &ModuleEnv,
        walk: impl FnOnce(&mut Self, &mut Writes<'_>),
    ) {
        let mut writes = Writes {
            env,
            outer_depth: self.scopes.len(),
            names: HashSet::new(),
        };
        walk(&mut self.clone(), &mut writes);
        for (slot, name) in writes.names {
            self.scopes[slot].insert(name, CallbackTarget::Unknown);
        }
    }

    fn walk_stmt(&mut self, stmt: &Stmt, visit: &mut impl Visit) -> CallbackTarget {
        match stmt {
            Stmt::Let { var, value, .. } => {
                let target = self.walk_expr(value, visit);
                self.bind_let(var, target);
            }
            Stmt::Assign { var, value, .. } => {
                let target = self.walk_expr(value, visit);
                if let Some(slot) = self.binding_scope(var) {
                    visit.write(slot, var);
                }
                self.assign(var, target);
            }
            Stmt::Block(stmts, _) => {
                self.push_scope();
                let tail = stmts.iter().fold(CallbackTarget::Unknown, |_, stmt| {
                    self.walk_stmt(stmt, visit)
                });
                self.pop_scope();
                return tail;
            }
            Stmt::Expr(expr, _) => return self.walk_expr(expr, visit),
            Stmt::ArrayStore { index, value, .. } => {
                self.walk_expr(value, visit);
                self.walk_expr(index, visit);
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                // The loop may run zero or many times; no single iteration defines its exit.
                // A write-only walk need not rescan nested loops to compute their values.
                if !visit.writes_only() {
                    self.invalidate_assigned_in_stmt(stmt, visit.module_env());
                }
                self.clone().walk_expr(cond, visit);
                self.clone().walk_expr(invariant, visit);
                if let Some(decreases) = decreases {
                    self.clone().walk_expr(decreases, visit);
                }
                self.clone().walk_stmt(body, visit);
            }
            Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => {
                self.walk_stmt(body, visit);
            }
            Stmt::TaskGroup { children, .. } => {
                for child in children {
                    self.walk_stmt(child, visit);
                }
            }
            Stmt::Cancel { .. } => {}
        }
        CallbackTarget::Unknown
    }

    fn walk_expr(&mut self, expr: &Expr, visit: &mut impl Visit) -> CallbackTarget {
        match expr {
            Expr::AtomRef { .. } | Expr::Variable(_) => {
                return self.eval_expr(expr, visit.module_env())
            }
            Expr::Paren(inner) => return self.walk_expr(inner, visit),
            Expr::Block(stmt) => return self.walk_stmt(stmt, visit),
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => {
                self.walk_expr(cond, visit);
                let mut branches = [self.clone(), self.clone()];
                let then_target = branches[0].walk_stmt(then_branch, visit);
                let else_target = branches[1].walk_stmt(else_branch, visit);
                *self = self.merge_branches(&branches);
                return joined_expression_target(&[then_target, else_target]);
            }
            Expr::Match { target, arms } => {
                self.walk_expr(target, visit);
                if !visit.writes_only() {
                    self.invalidate_match_guard_writes(arms, visit.module_env());
                }
                let mut branches = Vec::with_capacity(arms.len());
                let mut targets = Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut branch = self.clone();
                    branch.push_scope();
                    branch.bind_pattern(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        branch.walk_expr(guard, visit);
                    }
                    targets.push(branch.walk_stmt(&arm.body, visit));
                    branch.pop_scope();
                    branches.push(branch);
                }
                *self = self.merge_branches(&branches);
                return joined_expression_target(&targets);
            }
            Expr::Call(name, args) => {
                if matches!(name.as_str(), "forall" | "exists")
                    || (matches!(name.as_str(), "sum" | "count")
                        && !has_direct_atom(visit.module_env(), name, args.len()))
                {
                    if let [Expr::Variable(var), start, end, body] = args.as_slice() {
                        self.walk_expr(start, visit);
                        self.walk_expr(end, visit);
                        let mut branch = self.clone();
                        branch.push_scope();
                        branch.bind_let(var, CallbackTarget::Unknown);
                        branch.walk_expr(body, visit);
                        return CallbackTarget::Unknown;
                    }
                }
                let is_local_lambda = matches!(self.lookup(name), CallbackTarget::LocalLambda(_));
                if !is_local_lambda {
                    visit.direct_call(name);
                }
                for (index, arg) in args.iter().enumerate() {
                    if !is_local_lambda {
                        visit.argument(name, index, arg, self);
                    }
                    self.walk_expr(arg, visit);
                }
            }
            Expr::CallRef { callee, args } => {
                let target = self.walk_expr(callee, visit);
                visit.ref_call(&target);
                for (index, arg) in args.iter().enumerate() {
                    if let CallbackTarget::AtomRef(name) = &target {
                        visit.argument(name, index, arg, self);
                    }
                    self.walk_expr(arg, visit);
                }
            }
            Expr::Lambda { params, body, .. } => {
                if !visit.writes_only() {
                    let mut local = self.clone();
                    local.push_scope();
                    for param in params {
                        local.bind_let(&param.name, CallbackTarget::Unknown);
                    }
                    local.walk_stmt(body, visit);
                }
                return CallbackTarget::local_lambda();
            }
            Expr::Async { body } => {
                self.walk_stmt(body, visit);
            }
            Expr::BinaryOp(left, Op::And | Op::Or | Op::Implies, right) => {
                self.walk_expr(left, visit);
                let mut branch = self.clone();
                branch.walk_expr(right, visit);
                *self = self.merge_branches(&[self.clone(), branch]);
            }
            Expr::BinaryOp(left, _, right)
            | Expr::ChanSend {
                channel: left,
                value: right,
            } => {
                self.walk_expr(left, visit);
                self.walk_expr(right, visit);
            }
            Expr::ArrayAccess(_, inner)
            | Expr::FieldAccess(inner, _)
            | Expr::Await { expr: inner }
            | Expr::ChanRecv { channel: inner } => {
                self.walk_expr(inner, visit);
            }
            Expr::ArrayLit(args) | Expr::Perform { args, .. } => {
                for arg in args {
                    self.walk_expr(arg, visit);
                }
            }
            Expr::StructInit { fields, .. } => {
                for (_, value) in fields {
                    self.walk_expr(value, visit);
                }
            }
            Expr::Number(_) | Expr::Float(_) | Expr::StringLit(_) => {}
        }
        CallbackTarget::Unknown
    }
}

fn agreeing_target<'a>(targets: impl IntoIterator<Item = &'a CallbackTarget>) -> CallbackTarget {
    let mut targets = targets.into_iter();
    match targets.next() {
        Some(first @ (CallbackTarget::AtomRef(_) | CallbackTarget::LocalLambda(_)))
            if targets.all(|target| first == target) =>
        {
            first.clone()
        }
        _ => CallbackTarget::Unknown,
    }
}

fn joined_expression_target(targets: &[CallbackTarget]) -> CallbackTarget {
    match agreeing_target(targets) {
        CallbackTarget::Unknown
            if !targets.is_empty()
                && targets
                    .iter()
                    .all(|target| matches!(target, CallbackTarget::LocalLambda(_))) =>
        {
            // A conditional value can itself be bound as a new local lambda.
            CallbackTarget::local_lambda()
        }
        target => target,
    }
}

trait Visit {
    fn module_env(&self) -> &ModuleEnv;
    fn argument(&mut self, _: &str, _: usize, _: &Expr, _: &CallbackEnv) {}
    fn direct_call(&mut self, _: &str) {}
    fn ref_call(&mut self, _: &CallbackTarget) {}
    fn write(&mut self, _: usize, _: &str) {}
    fn writes_only(&self) -> bool {
        false
    }
}

pub(crate) fn ref_call_targets(env: &ModuleEnv, atom: &Atom, body: &Stmt) -> Vec<String> {
    classify_ref_calls(env, atom, body).targets
}

fn classify_ref_calls<'a>(env: &'a ModuleEnv, atom: &Atom, body: &Stmt) -> RefCalls<'a> {
    let mut calls = RefCalls::new(env);
    CallbackEnv::for_atom(atom).walk_stmt(body, &mut calls);
    calls
}

pub(crate) fn ref_call_targets_in_expr(env: &ModuleEnv, atom: &Atom, expr: &Expr) -> Vec<String> {
    let mut calls = RefCalls::new(env);
    CallbackEnv::for_atom(atom).walk_expr(expr, &mut calls);
    calls.targets
}

struct RefCalls<'a> {
    env: &'a ModuleEnv,
    targets: Vec<String>,
    direct_targets: Vec<String>,
    unresolved: bool,
}

impl<'a> RefCalls<'a> {
    fn new(env: &'a ModuleEnv) -> Self {
        Self {
            env,
            targets: Vec::new(),
            direct_targets: Vec::new(),
            unresolved: false,
        }
    }
}

impl Visit for RefCalls<'_> {
    fn module_env(&self) -> &ModuleEnv {
        self.env
    }

    fn ref_call(&mut self, target: &CallbackTarget) {
        match target {
            CallbackTarget::AtomRef(name) if self.env.get_atom(name).is_some() => {
                self.targets.push(name.clone());
            }
            CallbackTarget::LocalLambda(_) => {}
            _ => self.unresolved = true,
        }
    }

    fn direct_call(&mut self, name: &str) {
        self.direct_targets.push(name.to_owned());
    }
}

pub(crate) fn has_direct_atom(env: &ModuleEnv, name: &str, arity: usize) -> bool {
    env.get_atom(name)
        .is_some_and(|atom| atom.params.len() == arity)
}

struct Ignore<'a>(&'a ModuleEnv);
impl Visit for Ignore<'_> {
    fn module_env(&self) -> &ModuleEnv {
        self.0
    }
}

struct Writes<'a> {
    env: &'a ModuleEnv,
    outer_depth: usize,
    names: HashSet<(usize, String)>,
}

impl Visit for Writes<'_> {
    fn module_env(&self) -> &ModuleEnv {
        self.env
    }
    fn write(&mut self, slot: usize, name: &str) {
        if slot < self.outer_depth {
            self.names.insert((slot, name.to_owned()));
        }
    }

    fn writes_only(&self) -> bool {
        true
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Transfer {
    schema: &'static str,
    parameter: usize,
    expected: Contract,
    actual: Option<Contract>,
    status: &'static str,
    pub(crate) reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct Contract {
    owner: String,
    parameter: Option<usize>,
    inputs: Vec<String>,
    output: String,
    requires: Clause,
    ensures: Clause,
    effects: Option<Vec<String>>,
    resolved_effects: Vec<String>,
    resources: Vec<String>,
    #[serde(skip)]
    unresolved_resource_calls: bool,
    ownership: Vec<&'static str>,
    termination: Option<String>,
    termination_status: &'static str,
    cancellation: &'static str,
}

#[derive(Debug, Serialize)]
struct Clause {
    origin: &'static str,
    source: Option<String>,
    query: Option<Value>,
    query_status: &'static str,
    query_id: Option<String>,
}

impl Clause {
    fn new(
        source: Option<String>,
        origin: &'static str,
        inputs: &[String],
        output: Option<&str>,
        slot: impl Fn(&str) -> Option<usize>,
        int_semantics: bool,
    ) -> Self {
        let (query, query_status) = if let Some(source) = source.as_deref() {
            match parse_expression_checked(source) {
                Err(_) => (None, "parse_error"),
                Ok(expr) if int_semantics => match query_expr(&expr, inputs, output, &slot) {
                    Some(query) => (Some(query), "lowered"),
                    None => (None, "unsupported_expression"),
                },
                Ok(_) => (None, "not_int_semantics"),
            }
        } else if !int_semantics {
            (None, "not_int_semantics")
        } else {
            (Some(json!(["bool", true])), "lowered")
        };
        let query_id = query
            .as_ref()
            .map(crate::canonical_contract::callback_query_id);
        Self {
            origin,
            source,
            query,
            query_status,
            query_id,
        }
    }
}

impl Contract {
    fn has_parse_error(&self) -> bool {
        self.requires.query_status == "parse_error" || self.ensures.query_status == "parse_error"
    }
}

fn query_expr(
    expr: &Expr,
    inputs: &[String],
    output: Option<&str>,
    slot: &impl Fn(&str) -> Option<usize>,
) -> Option<Value> {
    fn variable(
        name: &str,
        ty: &str,
        inputs: &[String],
        output: Option<&str>,
        slot: &impl Fn(&str) -> Option<usize>,
    ) -> Option<Value> {
        if name == "result" && output.is_some() {
            return (output == Some(ty)).then(|| json!(["result"]));
        }
        let index = slot(name)?;
        (inputs.get(index)?.as_str() == ty).then(|| json!(["arg", index]))
    }

    fn int_expr(
        expr: &Expr,
        inputs: &[String],
        output: Option<&str>,
        slot: &impl Fn(&str) -> Option<usize>,
    ) -> Option<Value> {
        let recurse = |expr| int_expr(expr, inputs, output, slot);
        match expr {
            Expr::Paren(inner) => recurse(inner),
            Expr::Number(n) => Some(json!(["i64", n.to_string()])),
            Expr::Variable(name) => variable(name, "i64", inputs, output, slot),
            Expr::BinaryOp(left, op, right) => {
                let op = match op {
                    Op::Add => "add",
                    Op::Sub => "sub",
                    Op::Mul => "mul",
                    _ => return None,
                };
                Some(json!(["int", op, recurse(left)?, recurse(right)?]))
            }
            _ => None,
        }
    }

    let boolean = |expr: &Expr| query_expr(expr, inputs, output, slot);
    match expr {
        Expr::Paren(inner) => boolean(inner),
        Expr::Variable(name) => match name.as_str() {
            "true" => Some(json!(["bool", true])),
            "false" => Some(json!(["bool", false])),
            _ => variable(name, "bool", inputs, output, slot),
        },
        // The parser desugars unary ! to this conditional.
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } if matches!(then_branch.as_ref(), Stmt::Expr(Expr::Variable(name), _) if name == "false")
            && matches!(else_branch.as_ref(), Stmt::Expr(Expr::Variable(name), _) if name == "true") =>
        {
            Some(json!(["not", boolean(cond)?]))
        }
        Expr::BinaryOp(left, op, right) => {
            let connective = match op {
                Op::And => Some("and"),
                Op::Or => Some("or"),
                Op::Implies => Some("implies"),
                _ => None,
            };
            if let Some(connective) = connective {
                return Some(json!([connective, boolean(left)?, boolean(right)?]));
            }
            let comparison = match op {
                Op::Eq | Op::Neq => {
                    if let (Some(left), Some(right)) = (boolean(left), boolean(right)) {
                        return Some(json!([
                            if *op == Op::Eq { "bool_eq" } else { "bool_ne" },
                            left,
                            right
                        ]));
                    }
                    if *op == Op::Eq {
                        "eq"
                    } else {
                        "ne"
                    }
                }
                Op::Lt => "lt",
                Op::Le => "le",
                Op::Gt => "gt",
                Op::Ge => "ge",
                _ => return None,
            };
            let int = |expr| int_expr(expr, inputs, output, slot);
            Some(json!(["int", comparison, int(left)?, int(right)?]))
        }
        _ => None,
    }
}

fn callback_slot(name: &str) -> Option<usize> {
    match name {
        "x" => Some(0),
        "y" => Some(1),
        _ => {
            let number = name.strip_prefix("arg")?;
            let index = number.parse::<usize>().ok()?;
            (index.to_string() == number).then_some(index)
        }
    }
}

fn source_int_mode(atom: &Atom, env: &ModuleEnv) -> bool {
    atom.spec_metadata
        .get("semantics")
        .is_none_or(|mode| mode == "int")
        && !super::fragment::atom_requires_bitvector_semantics_in_module(atom, env)
}

fn resolved_effects(env: &ModuleEnv, effects: &[String]) -> Vec<String> {
    let mut leaves: Vec<_> = env.resolve_leaf_effects(effects).into_iter().collect();
    leaves.sort_unstable();
    leaves
}

fn expected_contract(
    owner: &Atom,
    index: usize,
    param: &Param,
    env: &ModuleEnv,
) -> Option<Contract> {
    if !param.has_callback_contract() {
        return None;
    }
    let ty = param.type_ref.as_ref().filter(|ty| ty.is_fn_type())?;
    let (output, inputs) = ty.type_args.split_last()?;
    let inputs: Vec<_> = inputs.iter().map(|ty| ty.display_name()).collect();
    let output = output.display_name();
    let int_mode = source_int_mode(owner, env);
    let clause = |source: &Option<String>, output| {
        Clause::new(
            source.clone(),
            if source.is_some() {
                "annotation"
            } else {
                "default"
            },
            &inputs,
            output,
            callback_slot,
            int_mode,
        )
    };
    Some(Contract {
        owner: owner.name.clone(),
        parameter: Some(index),
        requires: clause(&param.fn_contract_requires, None),
        ensures: clause(&param.fn_contract_ensures, Some(output.as_str())),
        effects: ty.effect_set.clone(),
        resolved_effects: resolved_effects(env, ty.effect_set.as_deref().unwrap_or_default()),
        resources: param.fn_contract_resources.clone().unwrap_or_default(),
        unresolved_resource_calls: false,
        // Indirect MIR/LLVM calls do not carry the borrow/consume ABI.
        ownership: vec!["value"; inputs.len()],
        termination: param.fn_contract_termination.clone(),
        termination_status: if param.fn_contract_termination.is_some() {
            "declared_total"
        } else {
            "not_declared"
        },
        cancellation: "not_declared",
        inputs,
        output,
    })
}

pub(crate) fn reachable_resources(atom: &Atom, env: &ModuleEnv) -> (BTreeSet<String>, bool) {
    let mut resources = BTreeSet::new();
    let mut unresolved = false;
    let mut visited = HashSet::new();
    let mut pending = vec![atom];
    while let Some(callee) = pending.pop() {
        if !visited.insert(callee.name.as_str()) {
            continue;
        }
        resources.extend(callee.resources.iter().cloned());
        let body = parse_atom_body(callee);
        collect_acquired_resource_names_stmt(&body, &mut resources);
        let calls = classify_ref_calls(env, callee, &body);
        unresolved |= calls.unresolved;
        pending.extend(
            calls
                .direct_targets
                .into_iter()
                .chain(calls.targets)
                .filter_map(|name| {
                    env.get_atom(&name)
                        .or_else(|| env.get_atom(&name.replace('.', "::")))
                }),
        );
    }
    (resources, unresolved)
}

fn actual_contract(atom: &Atom, env: &ModuleEnv) -> Contract {
    let (resources, unresolved_resource_calls) = reachable_resources(atom, env);
    let inputs: Vec<_> = atom
        .params
        .iter()
        .map(|param| param.type_name.as_deref().unwrap_or("i64").to_owned())
        .collect();
    let output = atom.return_type.clone().unwrap_or_else(|| {
        crate::mir::infer_atom_return_type(atom).unwrap_or_else(|| "i64".to_string())
    });
    let slot = |name: &str| atom.params.iter().position(|param| param.name == name);
    let requires = caller_requires_obligation(atom);
    let ensures = contract_view(atom, ContractView::CallerEnsures);
    let int_mode = source_int_mode(atom, env);
    let clause = |name: &str, surface: &str, effective: String| {
        let origin = if surface != effective {
            "caller_view"
        } else if atom.spec_metadata.contains_key(name) || surface != "true" {
            "declaration"
        } else {
            "default"
        };
        let output = (name == Atom::DECLARED_ENSURES).then_some(output.as_str());
        Clause::new(
            (origin != "default").then_some(effective),
            origin,
            &inputs,
            output,
            slot,
            int_mode,
        )
    };
    let tokens = Lexer::new(&atom.body_expr).tokenize();
    // The atom-level recursion measure is not evidence that a loop terminates.
    let termination_status = if tokens
        .iter()
        .any(|token| matches!(token.token, Token::While | Token::For))
    {
        "unsupported_loop"
    } else if atom.decreases.is_some() {
        "declared_measure"
    } else {
        "not_declared"
    };
    let concurrent = atom.is_async
        || tokens.iter().any(|token| {
            matches!(
                token.token,
                Token::Async
                    | Token::Await
                    | Token::Task
                    | Token::TaskGroup
                    | Token::Cancel
                    | Token::Chan
                    | Token::Send
                    | Token::Recv
            )
        });
    let effects: Vec<_> = atom
        .effects
        .iter()
        .map(|effect| effect.name.clone())
        .collect();
    Contract {
        owner: atom.name.clone(),
        parameter: None,
        requires: clause(Atom::DECLARED_REQUIRES, &atom.requires, requires),
        ensures: clause(Atom::DECLARED_ENSURES, &atom.ensures, ensures),
        resolved_effects: resolved_effects(env, &effects),
        effects: Some(effects),
        resources: resources.into_iter().collect(),
        unresolved_resource_calls,
        ownership: atom
            .params
            .iter()
            .map(|param| {
                if atom.consumes_param(&param.name) {
                    "consume"
                } else if param.is_ref_mut {
                    "ref_mut"
                } else if param.is_ref {
                    "ref"
                } else {
                    "value"
                }
            })
            .collect(),
        termination: atom.decreases.clone(),
        termination_status,
        cancellation: if concurrent {
            "unsupported"
        } else {
            "not_declared"
        },
        inputs,
        output,
    }
}

fn mismatch(
    env: &ModuleEnv,
    expected: &Contract,
    actual: &Contract,
    atom: &Atom,
) -> Option<&'static str> {
    if actual.inputs != expected.inputs || actual.output != expected.output {
        Some("signature mismatch")
    } else if actual.ownership != expected.ownership {
        Some("ownership mismatch")
    } else if expected.termination_status == "not_declared"
        && actual.termination_status != "not_declared"
    {
        Some("termination component has no callback type representation")
    } else if actual.termination_status == "unsupported_loop" {
        Some("callback termination: total does not support loops")
    // Cancellation is not modeled in Z3, even when the callback promises totality.
    } else if actual.cancellation == "unsupported" {
        Some("cancellation/concurrency has no callback type representation")
    } else if actual.unresolved_resource_calls {
        Some("cannot determine resources of an unresolved indirect call")
    } else if actual
        .resources
        .iter()
        .any(|resource| !expected.resources.contains(resource))
    {
        Some("resource set is not contained in the callback contract")
    } else if atom
        .effects
        .iter()
        .any(|effect| effect.negated || !effect.params.is_empty())
    {
        Some("resource or qualified effect has no callback type representation")
    // MIR erases the dynamic callee to __indirect_call, so temporal analysis
    // cannot enforce a callback's pre-state or apply its post-state.
    } else if !atom.effect_pre.is_empty() || !atom.effect_post.is_empty() {
        Some("non-flat effect has no callback type representation")
    } else {
        for contract in [expected, actual] {
            let effects = contract.effects.as_deref().unwrap_or_default();
            for name in env.resolve_effect_set(effects) {
                for name in std::iter::once(name.clone()).chain(env.get_effect_ancestors(&name)) {
                    let Some(def) = env
                        .effects
                        .get(&name)
                        .or_else(|| env.effect_defs.get(&name))
                    else {
                        return Some("unresolved effect");
                    };
                    if !def.states.is_empty()
                        || def.initial_state.is_some()
                        || !def.transitions.is_empty()
                        || !def.params.is_empty()
                        || def.constraint.is_some()
                        || def.refinement.is_some()
                    {
                        return Some("non-flat effect has no callback type representation");
                    }
                }
            }
            if effects.iter().any(|name| {
                env.resolve_leaf_effects(std::slice::from_ref(name))
                    .is_empty()
            }) {
                return Some("unresolved effect");
            }
        }
        actual
            .resolved_effects
            .iter()
            .any(|leaf| {
                !expected
                    .resolved_effects
                    .iter()
                    .any(|allowed| leaf == allowed || env.is_subeffect(leaf, allowed))
            })
            .then_some("effect set is not contained in the callback type")
    }
}

pub(crate) fn transfer_with_bindings<'a>(
    env: &'a ModuleEnv,
    callee: &Atom,
    index: usize,
    argument: &Expr,
    bindings: &CallbackEnv,
) -> Option<(Transfer, Option<&'a Atom>)> {
    let expected = expected_contract(callee, index, callee.params.get(index)?, env)?;
    let atom = match bindings.eval_expr(argument, env) {
        CallbackTarget::AtomRef(name) => env.get_atom(&name),
        CallbackTarget::LocalLambda(_) | CallbackTarget::Unknown => None,
    };
    let actual = atom.map(|atom| actual_contract(atom, env));
    let (status, reason) =
        if expected.has_parse_error() || actual.as_ref().is_some_and(Contract::has_parse_error) {
            ("unresolved", Some("contract clause does not parse"))
        } else {
            match (atom, actual.as_ref()) {
                (Some(atom), Some(actual)) => {
                    let reason = mismatch(env, &expected, actual, atom);
                    let status = match reason {
                        None => "metadata_coherent",
                        Some(
                            "unresolved effect"
                            | "cannot determine resources of an unresolved indirect call",
                        ) => "unresolved",
                        Some(_) => "incompatible",
                    };
                    (status, reason)
                }
                _ => ("unresolved", Some("a concrete atom_ref is required")),
            }
        };
    Some((
        Transfer {
            schema: "mumei.higher-order-contract/v2",
            parameter: index,
            expected,
            actual,
            status,
            reason,
        },
        atom,
    ))
}

pub(crate) fn inspect(env: &ModuleEnv, atom: &Atom, body: &Stmt) -> Vec<Transfer> {
    struct Transfers<'a> {
        env: &'a ModuleEnv,
        rows: Vec<Transfer>,
    }
    impl Visit for Transfers<'_> {
        fn module_env(&self) -> &ModuleEnv {
            self.env
        }

        fn argument(&mut self, name: &str, index: usize, arg: &Expr, bindings: &CallbackEnv) {
            let callee = self
                .env
                .get_atom(name)
                .or_else(|| self.env.get_atom(&name.replace('.', "::")));
            if let Some((row, _)) = callee
                .and_then(|callee| transfer_with_bindings(self.env, callee, index, arg, bindings))
            {
                self.rows.push(row);
            }
        }
    }

    let mut transfers = Transfers {
        env,
        rows: Vec::new(),
    };
    CallbackEnv::for_atom(atom).walk_stmt(body, &mut transfers);
    transfers.rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reachable_resources_deduplicates_acquisitions_across_a_cycle() {
        let items = crate::parser::parse_module_checked(
            "atom first(x: i64) -> i64 resources: [Db]; body: second(x);\n\
             atom second(x: i64) -> i64 body: { acquire Db { first(x) } };",
        )
        .unwrap();
        let mut env = ModuleEnv::new();
        for item in items {
            if let crate::parser::Item::Atom(atom) = item {
                env.register_atom(&atom);
            }
        }
        assert_eq!(
            reachable_resources(env.get_atom("first").unwrap(), &env),
            (BTreeSet::from(["Db".to_string()]), false)
        );
    }

    #[test]
    fn query_lowers_typed_boolean_and_integer_forms() {
        let types = ["bool".to_string(), "i64".to_string()];
        let arg = json!(["arg", 0]);
        let int = json!(["arg", 1]);
        let zero = json!(["i64", "0"]);
        let compound = json!([
            "implies",
            ["and", arg, ["not", arg]],
            [
                "or",
                ["bool_eq", ["result"], ["bool", false]],
                ["bool_ne", arg, ["bool", true]]
            ]
        ]);
        let arithmetic = json!([
            "int",
            "mul",
            ["int", "add", int, ["i64", "1"]],
            ["int", "sub", ["i64", "2"], int]
        ]);
        for (source, output, expected) in [
            ("((x))", None, arg.clone()),
            (
                "(x && !x) => ((result == false) || (x != true))",
                Some("bool"),
                compound,
            ),
            (
                "(y + 1) * (2 - y) == result",
                Some("i64"),
                json!(["int", "eq", arithmetic, ["result"]]),
            ),
            ("y != 0", None, json!(["int", "ne", int, zero])),
            ("y < 0", None, json!(["int", "lt", int, zero])),
            ("y <= 0", None, json!(["int", "le", int, zero])),
            ("y > 0", None, json!(["int", "gt", int, zero])),
            ("y >= 0", None, json!(["int", "ge", int, zero])),
            (
                "!x || x && y > 0 => y + 1 * 2 >= 0",
                None,
                json!([
                    "implies",
                    ["or", ["not", arg], ["and", arg, ["int", "gt", int, zero]]],
                    [
                        "int",
                        "ge",
                        [
                            "int",
                            "add",
                            int,
                            ["int", "mul", ["i64", "1"], ["i64", "2"]]
                        ],
                        zero
                    ]
                ]),
            ),
        ] {
            let expr = parse_expression_checked(source).unwrap();
            assert_eq!(
                query_expr(&expr, &types, output, &callback_slot),
                Some(expected),
                "{source}"
            );
        }
    }

    #[test]
    fn query_keeps_unsupported_clauses_distinct_from_default() {
        let types = ["i64".to_string(), "bool".to_string(), "[i64]".to_string()];
        for source in [
            "x / 2 == 0",
            "x % 2 == 0",
            "helper(x) == 0",
            "arg2[0] == 0",
            "forall(i, 0, 1, i >= 0)",
            "x == y",
            "x && y",
            "arg3 == 0",
        ] {
            let clause = Clause::new(
                Some(source.to_string()),
                "annotation",
                &types,
                None,
                callback_slot,
                true,
            );
            assert_eq!(clause.origin, "annotation", "{source}");
            assert_eq!(clause.query_status, "unsupported_expression", "{source}");
            assert!(
                clause.query.is_none() && clause.query_id.is_none(),
                "{source}"
            );
        }
        let default = Clause::new(None, "default", &types, None, callback_slot, true);
        assert_eq!(default.query, Some(json!(["bool", true])));
        assert!(default.query_id.is_some());
    }

    #[test]
    fn clause_marks_unparsable_source() {
        let clause = Clause::new(
            Some("result >= 0 0".to_string()),
            "annotation",
            &["i64".to_string()],
            Some("i64"),
            callback_slot,
            true,
        );

        assert_eq!(clause.query_status, "parse_error");
        assert!(clause.query.is_none());
        assert!(clause.query_id.is_none());
    }

    #[test]
    fn clause_parse_error_precedes_non_int_semantics() {
        let clause = Clause::new(
            Some("result >= 0 0".to_string()),
            "annotation",
            &["i64".to_string()],
            Some("i64"),
            callback_slot,
            false,
        );

        assert_eq!(clause.query_status, "parse_error");
        assert!(clause.query.is_none());
        assert!(clause.query_id.is_none());
    }
}
