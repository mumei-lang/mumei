#![allow(unused_imports)]
use super::super::support::*;
use super::super::*;
use super::*;
use crate::lowering::{lower, LoweredType};
use crate::verification::higher_order::CallbackEnv;

pub const DEFAULT_CONSTRAINT_BUDGET: usize = 1000;

pub(crate) type UnfoldCall<'a> = (String, Vec<Dynamic<'a>>);

/// Field values of a struct-returning call's result plus the result
/// handle ast they were keyed under (kept alive so the `usize` key can
/// never alias a newer const).
pub(crate) type CallResultFields<'a> = (Vec<(String, Dynamic<'a>)>, Dynamic<'a>);

#[derive(Clone)]
pub(crate) struct CallResultArray<'a> {
    pub(crate) len: Option<Dynamic<'a>>,
    pub(crate) _keep: Dynamic<'a>,
    pub(crate) struct_leaves: std::collections::HashMap<String, z3::ast::Array<'a>>,
    pub(crate) struct_element_type: Option<String>,
}

/// Run a solver query after supplying every retained literal-containment
/// lemma missing from the solver's current scope. Contract predicates are
/// often lowered without a solver, so direct obligation checks must go
/// through this helper rather than calling the raw solver check.
#[track_caller]
pub(crate) fn check_with_literal_lemmas<'a>(vc: &VCtx<'a>, solver: &Solver<'a>) -> SatResult {
    vc.assert_literal_contains_lemmas(solver);
    crate::verification::phase_artifacts::check(solver)
}

pub(crate) fn check_body_obligation<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    label: &str,
) -> Result<SatResult, MumeiError> {
    let result = check_with_literal_lemmas(vc, solver);
    let unknown_reason =
        (result == SatResult::Unknown).then(|| solver.get_reason_unknown().unwrap_or_default());
    let result = if result == SatResult::Unknown {
        let assertions = solver.get_assertions();
        let tracked_literals = vc.tracked_literals.borrow();
        #[cfg(not(test))]
        let timeout_ms = vc.solver_timeout_ms;
        #[cfg(test)]
        let timeout_ms = crate::verification::unknown_fallback::UNKNOWN_FALLBACK_MAX_TIMEOUT_MS;
        crate::verification::unknown_fallback::recheck_unknown_with_smt_tactic(
            vc.ctx,
            &assertions,
            &tracked_literals,
            timeout_ms,
        )
    } else {
        result
    };
    match result {
        SatResult::Unknown => Err(MumeiError::verification(format!(
            "{label} could not be proven: solver returned unknown (timeout or incompleteness)"
        ))
        .with_verdict(crate::verification::VerdictKind::Inconclusive)
        .with_solver_unknown_reason(unknown_reason.unwrap_or_default(), {
            #[cfg(not(test))]
            {
                vc.solver_timeout_ms > 0
            }
            #[cfg(test)]
            {
                false
            }
        })),
        result => Ok(result),
    }
}

/// P3-S2: record a body-obligation failure and assume the obligation's
/// goal, so translation continues and later obligations still produce
/// (conditional) diagnostics. Sound because the failure stays recorded
/// and the executor never verifies an atom with a non-empty record.
pub(crate) fn record_body_obligation_failure(
    vc: &VCtx<'_>,
    solver: &Solver<'_>,
    goal: &Bool<'_>,
    err: MumeiError,
) {
    vc.body_obligation_failures.borrow_mut().push(err);
    if vc.suppress_obligation_assume.get() {
        return;
    }
    // The obligation was checked under the current branch path
    // conditions, which are not asserted on the persistent solver.
    // Assume it only where it was checked — `path_cond -> goal` — so the
    // assumption never leaks into sibling branches.
    let path_cond = vc.path_cond_conj();
    solver.assert(&Bool::or(vc.ctx, &[&path_cond.not(), goal]));
}

/// Cached `rec_fn#` UF plus the signature it was declared with, so a
/// re-registration with a different domain/range can be caught.
pub(crate) type RecFnEntry<'a> = (
    std::rc::Rc<z3::FuncDecl<'a>>,
    Vec<z3::Sort<'a>>,
    z3::Sort<'a>,
);

/// A lambda-shaped name in `VCtx::local_lambdas`, so an indirect call
/// `f(args)` / `call(f, args)` can resolve instead of failing as an
/// unknown function.
#[derive(Debug, Clone)]
pub(crate) enum LocalLambda<'a> {
    /// A `let`/`assign`-bound lambda (`let f = |a| a + 1`): the call
    /// inlines the body with formal parameters bound to the evaluated
    /// arguments — the call behaves like `let p_i = arg_i in body`.
    Closure {
        /// The `Expr::Lambda` the name was bound to.
        expr: crate::parser::Expr,
        /// The `local_lambdas` contents captured at the binding site: free
        /// lambda-variable names inside `expr`'s body resolve against this
        /// captured scope — not the (possibly rebound) call-site scope — so
        /// `let g = …; let f = |a| g(a); let g = …; f(x)` keeps the `g`
        /// that was live when `f` was defined.
        captured: std::collections::HashMap<String, std::rc::Rc<LocalLambda<'a>>>,
    },
    /// `let h = if c { f } else { g }` where both branch tails resolve to
    /// lambdas: `h(args)` applies as `ite(cond, f(args), g(args))`. `cond`
    /// is evaluated once at the binding site, so a later `c = …` rebind
    /// cannot silently re-pick the branch the call inlines.
    Ite {
        cond: z3::ast::Bool<'a>,
        then_lam: std::rc::Rc<LocalLambda<'a>>,
        else_lam: std::rc::Rc<LocalLambda<'a>>,
    },
    /// Placeholder for a lambda's own parameter while the lambda body is
    /// checked at binding time (`let apply = |f, x| f(x)`): the param's
    /// arity and return type are unknown until a call site supplies a
    /// closure, so a call through it yields a fresh symbolic int. Only
    /// ever present during the bind-time body check — applying a closure
    /// re-binds params that receive lambdas to real `Closure` entries.
    Opaque,
}

/// Congruent recursive-contract state. Only `verify_inner`'s main VCtx sets
/// `enabled = true`; every auxiliary VCtx (spec validation, vacuity,
/// invariant, law, property-based) keeps the default so their solver input
/// is unchanged.
pub(crate) struct RecursionCtx<'a> {
    pub(crate) enabled: std::cell::Cell<bool>,
    /// `recursive_scc` results keyed by atom name (None = not on a cycle).
    pub(crate) scc_cache: std::cell::RefCell<
        std::collections::HashMap<String, Option<std::rc::Rc<super::super::support::RecursiveScc>>>,
    >,
    /// `rec_fn#<callee>` uninterpreted functions, keyed by UF name and
    /// cached with the signature they were declared under, so a
    /// re-registration with a different domain/range is caught loudly
    /// instead of applying the cached decl over a wrong-arity tuple.
    pub(crate) rec_fns: std::cell::RefCell<std::collections::HashMap<String, RecFnEntry<'a>>>,
    /// The current atom's lowered `decreases` measure, when it is verified
    /// inside an eligible SCC.
    pub(crate) current_measure: std::cell::RefCell<Option<Vec<Dynamic<'a>>>>,
    /// The current atom's eligible SCC.
    pub(crate) current_scc:
        std::cell::RefCell<Option<std::rc::Rc<super::super::support::RecursiveScc>>>,
    /// Termination obligations lowered while no solver was available
    /// (requires/ensures lowering passes `solver_opt = None`): each entry is
    /// `(implies(path_conds, obligation), callee_name)` and is drained by the
    /// executor once the preconditions hold.
    pub(crate) pending_termination: std::cell::RefCell<Vec<(Bool<'a>, String)>>,
    /// `rec_fn#` applications recorded while unfolding a constant-argument
    /// contract instance (§8 D7); `Some` while one is active.
    pub(crate) unfold_sink: std::cell::RefCell<Option<Vec<UnfoldCall<'a>>>>,
    /// Depth of lambda bodies being translated at bind time (arbitrary
    /// param constants, not real arguments). Recursive calls there take the
    /// ordinary non-congruent path; the real invocation via
    /// `apply_local_lambda` keeps the full congruent treatment.
    pub(crate) lambda_bind_depth: std::cell::Cell<u32>,
}

impl<'a> Default for RecursionCtx<'a> {
    fn default() -> Self {
        RecursionCtx {
            enabled: std::cell::Cell::new(false),
            scc_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            rec_fns: std::cell::RefCell::new(std::collections::HashMap::new()),
            current_measure: std::cell::RefCell::new(None),
            current_scc: std::cell::RefCell::new(None),
            pending_termination: std::cell::RefCell::new(Vec::new()),
            unfold_sink: std::cell::RefCell::new(None),
            lambda_bind_depth: std::cell::Cell::new(0),
        }
    }
}

/// 検証時に共有するコンテキスト（ctx, module_env を束ねて引数を削減）
pub(crate) struct VCtx<'a> {
    pub(crate) ctx: &'a Context,
    #[cfg(not(test))]
    pub(crate) solver_timeout_ms: u64,
    pub(crate) module_env: &'a ModuleEnv,
    /// Phase B call_with_contract: 現在検証中の atom への参照。
    /// CallRef の動的ケース（パラメトリック関数型）で、呼び出し先の関数パラメータに
    /// 宣言された contract(f) 情報を取得するために使用する。
    pub(crate) current_atom: Option<&'a crate::parser::Atom>,
    /// LinearityCtx for ownership/borrowing tracking during body evaluation.
    /// Wrapped in RefCell so that recursive expr_to_z3/stmt_to_z3 calls can
    /// mutate it without changing every call-site signature.
    pub(crate) linearity_ctx: Option<&'a std::cell::RefCell<LinearityCtx>>,
    pub(crate) inferred_invariants: Option<
        &'a std::cell::RefCell<Vec<crate::verification::invariant_inference::InferredInvariant>>,
    >,
    pub(crate) cover_obligations: Option<std::cell::RefCell<Vec<Bool<'a>>>>,
    pub(crate) spec_domain_obligations: std::cell::RefCell<Vec<Vec<Bool<'a>>>>,
    pub(crate) tracked_literals: std::cell::RefCell<Vec<Bool<'a>>>,
    /// EffectCtx for tracking allowed vs used effects during body evaluation.
    pub(crate) effect_ctx: Option<&'a std::cell::RefCell<EffectCtx>>,
    /// Per-atom constraint budget: tracks the number of solver.assert() calls.
    /// When the count exceeds the limit, verification returns an error to
    /// prevent Z3 explosion on pathological inputs.
    pub(crate) constraint_count: Option<&'a std::cell::Cell<usize>>,
    /// Maximum allowed constraint count for this atom.
    pub(crate) constraint_budget: usize,
    /// Flag set to true when Z3 String Sort constraints are added.
    /// When true, the Sort-aware timeout mechanism doubles timeout_ms
    /// to accommodate the higher complexity of string theory solving.
    pub(crate) has_string_constraints: Option<&'a std::cell::Cell<bool>>,
    /// Stack of path conditions accumulated while descending into nested
    /// `if … else …` branches. These are *not* asserted on the persistent
    /// solver — instead, intermediate check sites (loop-invariant base
    /// case / preservation, decreases monotonicity, …) conjoin the stack
    /// with the negated check so that branch-local guards (e.g. the `n > 1`
    /// implied by being in the `else` of `if n <= 1`) participate in the
    /// satisfiability query without leaking into sibling branches.
    pub(crate) path_cond_stack: std::cell::RefCell<Vec<Bool<'a>>>,
    /// While building the coverage query's duplicate guard translation, the arm
    /// pass performs the authoritative validation. This pass must not record
    /// obligations or mutate linear state merely because the guard was lowered
    /// a second time.
    pub(crate) in_match_guard_coverage: std::cell::Cell<bool>,
    /// P3-S2: body-obligation failures recorded under assert-then-assume
    /// continuation. Translation records each failure here instead of
    /// aborting, assumes the obligation goal, and continues so later
    /// obligations still produce diagnostics. The executor surfaces the
    /// first recorded failure exactly where the aborting error used to
    /// surface, so atom verdicts are unchanged.
    pub(crate) body_obligation_failures: std::cell::RefCell<Vec<MumeiError>>,
    /// When set (speculative invariant-trial evaluation), obligation
    /// failures are still recorded — so the trial can reject the candidate —
    /// but the goal is NOT assumed on the solver. Trial contexts havoc
    /// variables, so a leaked assumption could constrain the main proof
    /// with facts about speculative states.
    pub(crate) suppress_obligation_assume: std::cell::Cell<bool>,
    pub(crate) held_resources: std::cell::RefCell<std::collections::HashMap<String, usize>>,
    pub(crate) acquire_counter: std::cell::RefCell<usize>,
    /// Monotonic per-context ID used to namespace loop snapshots during
    /// nested invariant inference probes.
    pub(crate) loop_counter: std::cell::RefCell<usize>,
    pub(crate) profiler: Option<&'a std::cell::RefCell<IncrementalProfiler<'a>>>,
    /// Opt-in IEEE 754 `f64` verification (`--ieee754-f64`). When `true`,
    /// `f64` parameters/literals are encoded as Z3 IEEE 754 binary64 `Float`
    /// and `f64` arithmetic is lowered to the FP theory (round-nearest-even).
    /// When `false` (default), `f64` uses the exact-rational `Real` encoding.
    pub(crate) ieee754_f64: bool,
    /// Opt-in bit-vector `i64` verification (`--bitvec-i64`). When `true`,
    /// `i64` parameters/results are encoded as Z3 `BV(64)`, so `&`/`|`/`^`/
    /// `<<`/`>>` carry real bit semantics and `+`/`-`/`*` wrap in two's
    /// complement. When `false` (default), `i64` uses the unbounded `Int`
    /// encoding.
    pub(crate) bitvec_i64: bool,
    /// Whether `bitvec_i64` comes from the whole-run opt-in rather than from
    /// this atom's own contract. Under the global opt-in every atom — callees
    /// included — is verified in the bit-vector encoding, which is what decides
    /// whether a callee's `ensures` may be imported at a call site.
    pub(crate) bitvec_i64_global: bool,
    /// `--check-i64-overflow`: body `+`, `-`, `*` under the `Int` encoding
    /// must stay within the range of their operands' integer type (`i64`
    /// unless a parameter or local is declared `u64`, `i32`, ...), as the
    /// compiled code would wrap or panic outside it. Contracts keep unbounded arithmetic.
    /// Set only while the body is lowered.
    pub(crate) check_i64_overflow: std::cell::Cell<bool>,
    /// Shift amounts lowered while no `Solver` was available (contract clauses
    /// and invariants are lowered with `solver_opt = None`), paired with the
    /// path condition in force at that point. `discharge_bv_shift_obligations`
    /// replays them against the atom's solver so that `0 <= n < 64` is enforced
    /// for `requires`/`ensures`/invariant shifts too, not just body shifts.
    pub(crate) bv_shift_obligations: std::cell::RefCell<Vec<(Bool<'a>, BV<'a>)>>,
    /// `(dividend, divisor)` pairs lowered without a solver, like shift
    /// amounts above, so `divisor != 0` and `!(i64::MIN / -1)` are enforced
    /// for contract divisions too, not just body divisions. The trailing
    /// flag marks a `u64` (unsigned) pair, which skips the overflow check —
    /// unsigned division overflow is undefined behavior nowhere.
    /// `discharge_bv_div_obligations` replays them under each entry's path
    /// condition.
    pub(crate) bv_div_obligations: std::cell::RefCell<Vec<(Bool<'a>, BV<'a>, BV<'a>, bool)>>,
    /// Integer and real divisions lowered without a solver, as
    /// `(path condition, divisor == 0)`. Without them a `requires` such as
    /// `a / b > 0` would leave `b == 0` unconstrained and let any `ensures`
    /// through. Checked by `div_safety_status` with the bit-vector pairs.
    pub(crate) div_zero_obligations: std::cell::RefCell<Vec<(Bool<'a>, Bool<'a>)>>,
    /// `--check-i64-overflow` obligations from body arithmetic lowered
    /// without a solver (loop conditions, match guards), as
    /// `(path condition, overflows, integer type)`. Checked after the body.
    pub(crate) i64_overflow_obligations:
        std::cell::RefCell<Vec<(Bool<'a>, Bool<'a>, &'static str)>>,
    /// Result domains for calls lowered without a solver, as
    /// `(path condition, domain)`. Unlike overflow obligations these are
    /// facts, so discharging asserts their path-conditioned implications.
    pub(crate) call_result_domain_facts: std::cell::RefCell<Vec<(Bool<'a>, Bool<'a>)>>,
    /// Exact literal-containment equivalences recorded while translating
    /// contracts. Native `str.contains` remains the primary expression;
    /// these tautological regex lemmas expose the same fact in the
    /// regex/concat form Z3 needs for substring propagation. They are valid
    /// for every string, and are retained as context-level knowledge so a
    /// transient solver scope cannot consume them before later queries.
    pub(crate) literal_contains_lemmas: std::cell::RefCell<Vec<Bool<'a>>>,
    /// Fixed-width integer type (`"u64"`, `"i32"`, ...) of `let`/assign
    /// bound locals, so `--check-i64-overflow` checks arithmetic on them
    /// against their own range rather than `i64`.
    pub(crate) local_int_types:
        std::cell::RefCell<std::collections::HashMap<String, Option<&'static str>>>,
    pub(crate) refined_operand_types: std::cell::RefCell<Vec<(String, &'static str)>>,
    /// Clause booleans asserted so far during spec validation, in source
    /// order. Deferred obligations are conditioned on the clauses already in
    /// scope so a bound in one conjunct (`result <= 62`) discharges a shift
    /// in a later one (`n >> result`).
    pub(crate) clause_context: std::cell::RefCell<Vec<Bool<'a>>>,
    /// P10-C: per-context cache of Z3 `DatatypeSort`s created for finite,
    /// non-recursive enums. Rebuilding the same-named datatype would yield a
    /// distinct sort and break `_eq`/`ite` between two declarations of the
    /// same enum, so the first build is reused.
    pub(crate) enum_sorts:
        std::cell::RefCell<crate::verification::support::datatype::EnumSortCache<'a>>,
    /// Declared enum type inferred for `let`/`assign`-bound variables
    /// (`let e = Mine::Cons(1)` records `e -> Mine`), so a `match e` on a
    /// local binding resolves variant owners the same way a declared
    /// parameter type does. Entries are removed when the variable is
    /// reassigned to a value with no inferable enum type.
    pub(crate) local_enum_types: std::cell::RefCell<std::collections::HashMap<String, String>>,
    /// Declared struct type of each struct-valued binding (parameter,
    /// `let`, `result`), so a field write `q.f = v` resolves the
    /// binding's `StructDef` — its field declarations, refined-type
    /// predicates and invariants — the same way `local_enum_types` lets
    /// a `match` resolve variant owners. Entries are removed when the
    /// variable is rebound to a value with no inferable struct type.
    pub(crate) local_struct_types: std::cell::RefCell<std::collections::HashMap<String, String>>,
    /// Element type name inferred for `let`-bound array literals
    /// (`let a = [1.0, 2.0]` records `a -> "f64"`), so `array_element_sort`
    /// resolves the element type for a local binding the same way a declared
    /// `[T]` parameter type does. Removed when the variable is rebound to a
    /// non-array value.
    pub(crate) local_array_elem_types:
        std::cell::RefCell<std::collections::HashMap<String, String>>,
    /// `let`/`assign`-bound lambdas (`let f = |a| a + 1` records
    /// `f -> LocalLambda`) so `f(args)` / `call(f, args)` inline the body
    /// instead of failing as an unknown function. Entries drop when the
    /// variable is rebound to a non-lambda value and are branch-scoped
    /// the same way `local_enum_types` is. `Rc` wrapping keeps binding
    /// *identity* through map clones — an alias (`let g = f`) shares the
    /// same `Rc`, which is what lets the if/else merge keep a name only
    /// when both sides left the same binding in place (`Rc::ptr_eq`).
    pub(crate) local_lambdas:
        std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<LocalLambda<'a>>>>,
    pub(crate) callback_bindings: std::cell::RefCell<CallbackEnv>,
    /// Len symbol minted for an array-returning call, keyed by the result
    /// array's raw `Z3_ast` pointer. A callee's `ensures: len(result) == k`
    /// asserts on that symbol; the map lets `let t = f(..)` bind `len_t` to
    /// the *same* symbol so the guarantee reaches the caller instead of a
    /// fresh unconstrained `len_t`. The stored `Dynamic` keeps the key ast
    /// alive (Z3 refcount) so a freed pointer can never alias a new const.
    pub(crate) call_result_lens:
        std::cell::RefCell<std::collections::HashMap<usize, CallResultArray<'a>>>,
    /// Field values of a struct-returning call's result, keyed by the
    /// result handle's raw `Z3_ast` pointer — the struct analogue of
    /// `call_result_lens`. A direct read `f(1).x` cannot rebuild the
    /// per-call `call_<name>_<id>` binding name from the expression, so
    /// `FieldAccess` looks the result ast up here and returns the stored
    /// field value (the `rec_fn#<f>#field.<x>` projection on congruent
    /// calls) instead of minting a `field_x` const shared across calls —
    /// which would make `f(1).x == f(2).x` spuriously verify. The second
    /// `Dynamic` keeps the key ast alive (Z3 refcount).
    pub(crate) call_result_fields:
        std::cell::RefCell<std::collections::HashMap<usize, CallResultFields<'a>>>,
    /// Callee atoms whose caller-side contract (`requires`/`ensures`) is being
    /// lowered at a call site right now. A call to one of these while its own
    /// contract is being lowered is a recursive instance: it gets a fresh,
    /// unconstrained result instead of instantiating the contract again, which
    /// only drops assumptions and keeps call lowering finite.
    pub(crate) contracts_in_instantiation: std::cell::RefCell<Vec<String>>,
    /// `(name, declared type)` of the params of each atom whose contract is
    /// being instantiated, innermost last. While a callee's contract is
    /// lowered, its parameter names must resolve to the callee's declared
    /// types — `binding_declared_type` consults this before
    /// `current_atom.params`, which still names the caller.
    pub(crate) instantiation_params: std::cell::RefCell<Vec<(String, Option<String>)>>,
    /// Congruent recursive-contract state (see `RecursionCtx`). Disabled
    /// everywhere except `verify_inner`'s main VCtx.
    pub(crate) recursion: RecursionCtx<'a>,
    pub(crate) fold_functions: std::cell::RefCell<Vec<(Dynamic<'a>, z3::RecFuncDecl<'a>)>>,
    /// Variables bound by `forall` / `exists` quantifiers and `sum` / `count`
    /// folds currently being lowered (innermost last), with their Z3 constants.
    /// A call lowers to one result constant per call site, which would be shared
    /// across every instance of its binder, so dependent calls are rejected.
    pub(crate) quantifier_binders: std::cell::RefCell<Vec<(String, Dynamic<'a>)>>,
    pub(crate) call_result_symbols: std::cell::RefCell<std::collections::HashSet<String>>,
}

impl<'a> VCtx<'a> {
    /// Every tracked assertion must go through this method so unknown-fallback
    /// retries can re-assume its label.
    pub(crate) fn assert_and_track(
        &self,
        solver: &Solver<'a>,
        formula: &Bool<'a>,
        label: &Bool<'a>,
    ) {
        self.assert_literal_contains_lemmas(solver);
        solver.assert_and_track(formula, label);
        self.tracked_literals.borrow_mut().push(label.clone());
    }

    /// Record the equivalence between native literal containment and exact
    /// regex membership. Contract clauses are often lowered before a solver
    /// is available, so lemmas are retained independently of any one solver
    /// and asserted into each solver that needs them.
    pub(crate) fn record_literal_contains_lemma(
        &self,
        solver_opt: Option<&Solver<'a>>,
        lemma: Bool<'a>,
    ) {
        {
            let mut lemmas = self.literal_contains_lemmas.borrow_mut();
            if !lemmas.contains(&lemma) {
                lemmas.push(lemma);
            }
        }
        if let Some(solver) = solver_opt {
            self.assert_literal_contains_lemmas(solver);
        }
    }

    /// Assert every retained literal-containment lemma that is not already
    /// present in this solver. Lemmas may previously have been asserted in a
    /// solver scope that was popped, so presence is checked against the
    /// solver's current assertions rather than a one-shot drain.
    pub(crate) fn assert_literal_contains_lemmas(&self, solver: &Solver<'a>) {
        let lemmas = self.literal_contains_lemmas.borrow();
        if lemmas.is_empty() {
            return;
        }
        let assertions = solver.get_assertions();
        for lemma in lemmas.iter() {
            if !assertions.contains(lemma) {
                solver.assert(lemma);
            }
        }
    }

    pub(crate) fn begin_spec_domain_clause(&self) {
        self.spec_domain_obligations.borrow_mut().push(Vec::new());
    }

    pub(crate) fn finish_spec_domain_clause(&self) -> Vec<Bool<'a>> {
        self.spec_domain_obligations
            .borrow_mut()
            .pop()
            .unwrap_or_default()
    }

    pub(crate) fn record_spec_domain_obligation(&self, obligation: Bool<'a>) -> bool {
        let mut collectors = self.spec_domain_obligations.borrow_mut();
        let Some(collector) = collectors.last_mut() else {
            return false;
        };
        collector.push(obligation);
        true
    }

    /// Innermost active quantifier binder occurring in any of `vals`.
    /// Quantifier sub-terms are not traversed and count as dependent, so the
    /// check errs on the side of rejecting the call.
    pub(crate) fn quantifier_binder_in(&self, vals: &[Dynamic<'a>]) -> Option<String> {
        let binders = self.quantifier_binders.borrow();
        let innermost = binders.last()?.0.clone();
        let mut seen = std::collections::HashSet::new();
        let mut stack: Vec<Dynamic<'a>> = vals.to_vec();
        while let Some(node) = stack.pop() {
            if let Some((name, _)) = binders.iter().rev().find(|(_, bound)| *bound == node) {
                return Some(name.clone());
            }
            if !seen.insert(node.clone()) {
                continue;
            }
            match node.kind() {
                z3::AstKind::App | z3::AstKind::Numeral => stack.extend(node.children()),
                z3::AstKind::Quantifier => return Some(innermost),
                _ => {}
            }
        }
        None
    }

    /// Fail closed on a call whose arguments depend on a quantifier- or
    /// fold-bound variable: the error is classified as an unsupported clause.
    pub(crate) fn reject_quantifier_dependent_call(
        &self,
        callee: &str,
        vals: &[Dynamic<'a>],
    ) -> Result<(), MumeiError> {
        match self.quantifier_binder_in(vals) {
            None => Ok(()),
            Some(binder) => Err(MumeiError::verification(format!(
                "{QUANTIFIER_DEPENDENT_CALL_UNSUPPORTED}: the call to '{callee}' has an \
                 argument that depends on '{binder}', which is bound by an enclosing \
                 forall/exists/sum/count. Sound per-instance encoding of such calls is planned with \
                 the lemma-export work; until then the enclosing clause is unverifiable."
            ))),
        }
    }

    /// Conjunction of the current branch path conditions (or `true` if
    /// no enclosing `if/else` has narrowed the path). Used at intermediate
    /// check sites (see `path_cond_stack` doc) so that branch guards
    /// participate in the SAT query.
    pub(crate) fn path_cond_conj(&self) -> Bool<'a> {
        let stack = self.path_cond_stack.borrow();
        if stack.is_empty() {
            Bool::from_bool(self.ctx, true)
        } else {
            let refs: Vec<&Bool<'a>> = stack.iter().collect();
            Bool::and(self.ctx, &refs)
        }
    }

    /// A fact imported from a call holds only on the path that evaluates it.
    pub(crate) fn call_fact_for_current_path(&self, fact: &Bool<'a>) -> Bool<'a> {
        if self.path_cond_stack.borrow().is_empty() {
            fact.clone()
        } else {
            self.path_cond_conj().implies(fact)
        }
    }

    /// Cached `recursive_scc` lookup for `atom` (None when not on a cycle or
    /// when recursion congruence is disabled).
    pub(crate) fn recursive_scc_of(
        &self,
        atom: &str,
    ) -> Option<std::rc::Rc<super::super::support::RecursiveScc>> {
        if let Some(entry) = self.recursion.scc_cache.borrow().get(atom) {
            return entry.clone();
        }
        let computed =
            super::super::support::recursive_scc(self.module_env, atom).map(std::rc::Rc::new);
        self.recursion
            .scc_cache
            .borrow_mut()
            .insert(atom.to_string(), computed.clone());
        computed
    }

    /// Whether `callee` participates in congruent recursive contracts: the
    /// callee declares `decreases` and sits on an eligible SCC. Callers
    /// pre-filter on `decreases.is_some()` so the SCC analysis only runs for
    /// atoms that could qualify.
    pub(crate) fn callee_congruent(&self, callee: &crate::parser::Atom) -> bool {
        self.recursion.enabled.get()
            && self.recursion.lambda_bind_depth.get() == 0
            && callee.decreases.is_some()
            && self
                .recursive_scc_of(&callee.name)
                .map(|scc| scc.is_eligible())
                .unwrap_or(false)
    }

    /// `rec_fn#<callee>`: the uninterpreted function backing a congruent
    /// recursive call, cached per callee name.
    pub(crate) fn rec_fn(
        &self,
        callee: &crate::parser::Atom,
        domain: &[z3::Sort<'a>],
        range: &z3::Sort<'a>,
    ) -> std::rc::Rc<z3::FuncDecl<'a>> {
        self.rec_fn_named(&format!("rec_fn#{}", callee.name), domain, range)
    }

    /// A `rec_fn#…` uninterpreted function cached per UF name: the callee's
    /// primary result plus the projections a non-scalar result needs
    /// (`#len` for arrays, `#field.<name>` per struct field), all declared
    /// over the same expanded domain.
    pub(crate) fn rec_fn_named(
        &self,
        uf_name: &str,
        domain: &[z3::Sort<'a>],
        range: &z3::Sort<'a>,
    ) -> std::rc::Rc<z3::FuncDecl<'a>> {
        if let Some((decl, cached_domain, cached_range)) =
            self.recursion.rec_fns.borrow().get(uf_name)
        {
            // Call sites and `unfold_constant_calls` must declare every
            // `rec_fn#` over the SAME expanded domain (`rec_fn_args`). A
            // mismatch means a declaration snuck in over a different
            // domain — applying the cached decl would build a wrong-arity
            // application, which is an encoding bug, not a model issue.
            debug_assert!(
                cached_domain.as_slice() == domain && cached_range == range,
                "rec_fn {uf_name} re-registered with a different signature"
            );
            return decl.clone();
        }
        let domain_refs: Vec<&z3::Sort<'a>> = domain.iter().collect();
        let decl = std::rc::Rc::new(z3::FuncDecl::new(
            self.ctx,
            uf_name.to_string(),
            &domain_refs,
            range,
        ));
        self.recursion.rec_fns.borrow_mut().insert(
            uf_name.to_string(),
            (decl.clone(), domain.to_vec(), range.clone()),
        );
        decl
    }

    pub(crate) fn is_instantiating_contract(&self, atom: &str) -> bool {
        self.contracts_in_instantiation
            .borrow()
            .iter()
            .any(|entry| entry == atom)
    }

    pub(crate) fn enter_callback_subsumption(
        &self,
        callee: &str,
        index: usize,
        target: &str,
    ) -> Option<ContractInstantiationGuard<'_, 'a>> {
        // Separate transfer keys from atom names without changing type bindings.
        let key = format!("#callback:{index}:{callee}({target})");
        if self.is_instantiating_contract(&key) {
            return None;
        }
        self.contracts_in_instantiation.borrow_mut().push(key);
        Some(ContractInstantiationGuard {
            vc: self,
            saved: Vec::new(),
            params_pushed: 0,
            _callback_frame: self.callback_frame(CallbackEnv::default()),
        })
    }

    pub(crate) fn enter_contract_instantiation(
        &self,
        atom: &crate::parser::ast::Atom,
    ) -> ContractInstantiationGuard<'_, 'a> {
        self.contracts_in_instantiation
            .borrow_mut()
            .push(atom.name.clone());
        // The callee's contract re-resolves its parameter names — seed its
        // params over the caller's same-named bindings so `.tag`/match owner
        // resolution and field-chain typing use the callee's declared types,
        // not whatever the caller happened to name `h`. Every param shadows:
        // a non-enum callee param must still clear a caller enum entry of the
        // same name, and likewise for structs.
        let mut saved = Vec::new();
        {
            let mut enums = self.local_enum_types.borrow_mut();
            let mut structs = self.local_struct_types.borrow_mut();
            let mut params = self.instantiation_params.borrow_mut();
            for param in &atom.params {
                params.push((param.name.clone(), param.type_name.clone()));
                let base = param
                    .type_name
                    .as_deref()
                    .map(|t| self.module_env.resolve_base_type(t));
                let prev_enum = match base.as_deref() {
                    Some(b) if self.module_env.get_enum(b).is_some() => {
                        enums.insert(param.name.clone(), b.to_string())
                    }
                    _ => enums.remove(&param.name),
                };
                let prev_struct = match base.as_deref() {
                    Some(b) if self.module_env.get_struct(b).is_some() => {
                        structs.insert(param.name.clone(), b.to_string())
                    }
                    _ => structs.remove(&param.name),
                };
                saved.push((param.name.clone(), prev_enum, prev_struct));
            }
        }
        ContractInstantiationGuard {
            vc: self,
            saved,
            params_pushed: atom.params.len(),
            _callback_frame: self.callback_frame(CallbackEnv::for_atom(atom)),
        }
    }

    pub(crate) fn callback_frame(&self, bindings: CallbackEnv) -> CallbackFrame<'_> {
        CallbackFrame {
            saved: self.callback_bindings.replace(bindings),
            bindings: &self.callback_bindings,
        }
    }

    pub(crate) fn isolated_callback_frame(&self) -> CallbackFrame<'_> {
        let bindings = self.callback_bindings.borrow().clone();
        self.callback_frame(bindings)
    }
}

pub(crate) struct CallbackFrame<'a> {
    bindings: &'a std::cell::RefCell<CallbackEnv>,
    saved: CallbackEnv,
}

impl Drop for CallbackFrame<'_> {
    fn drop(&mut self) {
        self.bindings.replace(std::mem::take(&mut self.saved));
    }
}

pub(crate) struct ContractInstantiationGuard<'v, 'a> {
    vc: &'v VCtx<'a>,
    saved: Vec<(String, Option<String>, Option<String>)>,
    params_pushed: usize,
    _callback_frame: CallbackFrame<'v>,
}

impl Drop for ContractInstantiationGuard<'_, '_> {
    fn drop(&mut self) {
        let _ = self.vc.contracts_in_instantiation.borrow_mut().pop();
        {
            let mut params = self.vc.instantiation_params.borrow_mut();
            let keep = params.len().saturating_sub(self.params_pushed);
            params.truncate(keep);
        }
        let mut enums = self.vc.local_enum_types.borrow_mut();
        let mut structs = self.vc.local_struct_types.borrow_mut();
        for (name, old_enum, old_struct) in self.saved.drain(..) {
            match old_enum {
                Some(prev) => {
                    enums.insert(name.clone(), prev);
                }
                None => {
                    enums.remove(&name);
                }
            }
            match old_struct {
                Some(prev) => {
                    structs.insert(name, prev);
                }
                None => {
                    structs.remove(&name);
                }
            }
        }
    }
}

// =============================================================================
// 線形性チェック（Linear Types / Ownership Tracking）
// =============================================================================
//
// NOTE (Plan 19 — Phase 4c complete): The primary ownership/move analysis has
// been migrated to MIR-based MoveAnalysis (mumei-core/src/mir_analysis.rs).  Phase 1h in
// verify() now runs forward dataflow move analysis on the MIR CFG and reports
// UseAfterMove, DoubleMove, and ConflictingMerge as hard errors.
//
// LinearityCtx is retained as a secondary Z3-integrated check for:
// - Borrow tracking at call sites (ref / ref mut parameter handling)
// - Consume tracking within Z3 symbolic execution (ensures __alive_ bools)
// - Violation accumulation for the Phase 5b linearity report
//
// Future: Once MIR borrow tracking is implemented (Phase 5), LinearityCtx
// can be fully removed.
//
pub(crate) fn check_constraint_budget(vc: &VCtx, atom_name: &str) -> MumeiResult<()> {
    if let Some(cell) = vc.constraint_count {
        let new_count = cell.get() + 1;
        cell.set(new_count);
        if new_count > vc.constraint_budget {
            return Err(MumeiError::verification(format!(
                "Constraint budget exceeded for atom '{}': {} constraints (limit: {})",
                atom_name, new_count, vc.constraint_budget
            ))
            .with_verdict(crate::verification::VerdictKind::Inconclusive));
        }
    }
    Ok(())
}

pub(crate) fn profile_solver_assertion(
    vc: &VCtx<'_>,
    constraint_id: &str,
    source_location: Option<String>,
) {
    if let Some(profiler) = vc.profiler {
        profiler
            .borrow_mut()
            .profile_assertion(constraint_id, source_location);
    }
}

pub(crate) fn profiler_checkpoint(vc: &VCtx<'_>) -> Option<usize> {
    vc.profiler
        .map(|profiler| profiler.borrow_mut().begin_check())
}

pub(crate) fn profile_solver_check(vc: &VCtx<'_>, start_index: Option<usize>) {
    if let (Some(profiler), Some(start_index)) = (vc.profiler, start_index) {
        profiler.borrow_mut().end_check(start_index);
    }
}
