use super::module_env::ModuleEnv;
use super::property_based::{
    run_property_based_test_with_mode, PropertyBasedTestConfig, PropertyBasedTestResult,
};
use super::support::datatype::param_z3_value_for_vc;
use super::translator::{
    apply_refinement_constraint, assume_struct_contract, expr_to_z3_with_domain_obligations,
    seed_struct_fields, seed_tuple_result_components, struct_fields_of_value,
    tuple_component_types, VCtx, DEFAULT_CONSTRAINT_BUDGET, UNSUPPORTED_TUPLE_RESULT_INDEXING,
};
use super::types::Env;
use super::SpecContradiction;
use super::{Atom, Bool, Context, HashMap, SatResult, Solver};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use z3::ast::{Ast, Dynamic, Int};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecValidationResult {
    pub status: String,
    #[serde(default = "default_is_satisfiable")]
    pub is_satisfiable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contradiction_details: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contradiction_kind: Option<String>,
    pub trace_id: Option<String>,
    pub spec_metadata: HashMap<String, String>,
    pub traceability_hash: String,
    pub traceability_coverage: f64,
    pub checked_requires: bool,
    pub checked_ensures: usize,
    pub checked_refinements: usize,
    pub ensures_implication_checks: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property_based_test: Option<PropertyBasedTestResult>,
    pub diagnostics: Vec<String>,
}

fn default_is_satisfiable() -> bool {
    true
}

fn new_spec_solver<'ctx>(ctx: &'ctx Context, nlsat_first: bool) -> Solver<'ctx> {
    let solver = Solver::new(ctx);
    if nlsat_first {
        super::executor::configure_nlsat_first_params(ctx, &solver);
    }
    solver
}

impl SpecValidationResult {
    pub fn from_contradiction(atom: &Atom, contradiction: &SpecContradiction) -> Self {
        let trace_id = effective_trace_id(atom);
        let spec_metadata = effective_spec_metadata(atom);
        let contradiction_details = format!(
            "{}: {} (constraints: {:?})",
            contradiction.kind, contradiction.message, contradiction.constraints
        );
        Self {
            status: "unsatisfiable".to_string(),
            is_satisfiable: false,
            contradiction_details: Some(contradiction_details.clone()),
            contradiction_kind: Some(contradiction.kind.clone()),
            trace_id: trace_id.clone(),
            spec_metadata: spec_metadata.clone(),
            traceability_hash: calculate_traceability_hash(atom),
            traceability_coverage: traceability_coverage(atom, trace_id.as_ref(), &spec_metadata),
            checked_requires: !contradiction.kind.starts_with("refinement_"),
            checked_ensures: 0,
            checked_refinements: 0,
            ensures_implication_checks: 0,
            property_based_test: None,
            diagnostics: vec![
                contradiction_details,
                contradiction.natural_language_explanation.clone(),
                format!("Suggested fix: {}", contradiction.suggested_fix),
            ],
        }
    }
}

pub fn calculate_traceability_hash(atom: &Atom) -> String {
    let trace_id = effective_trace_id(atom);
    let spec_metadata = effective_spec_metadata(atom);
    let mut hasher = Sha256::new();
    hasher.update(trace_id.as_deref().unwrap_or("").as_bytes());

    let mut metadata: Vec<(&String, &String)> = spec_metadata.iter().collect();
    metadata.sort_by_key(|(key, _)| *key);
    for (key, value) in metadata {
        hasher.update(key.as_bytes());
        hasher.update(b"=");
        hasher.update(value.as_bytes());
        hasher.update(b";");
    }

    hasher.update(atom.requires.as_bytes());
    hasher.update(atom.ensures.as_bytes());
    hex::encode(hasher.finalize())
}

/// Default per-solver-call budget for spec validation when the caller does not
/// supply one.
pub const DEFAULT_SPEC_VALIDATION_TIMEOUT_MS: u64 = 5000;
// Z3's soft timeout gets first chance; interrupt is fallback for goals that never reach a decision point.
const SOLVER_INTERRUPT_GRACE_MS: u64 = 500;

/// Lowest linked libz3 that honours `ContextHandle::interrupt()`, which is what makes
/// `--solver-timeout` a hard bound on spec-health checks.
pub const MIN_HARD_TIMEOUT_Z3_VERSION: (u32, u32) = (4, 14);

/// Return the linked libz3 version as `(major, minor, build, revision)`.
pub fn linked_z3_version() -> (u32, u32, u32, u32) {
    let mut major = 0;
    let mut minor = 0;
    let mut build = 0;
    let mut revision = 0;
    unsafe {
        z3_sys::Z3_get_version(&mut major, &mut minor, &mut build, &mut revision);
    }
    (major, minor, build, revision)
}

pub fn linked_z3_version_string() -> String {
    let (major, minor, build, revision) = linked_z3_version();
    format!("{major}.{minor}.{build}.{revision}")
}

pub const MACHINE_TV_TESTED_Z3: &[(u32, u32)] = &[(4, 14)];

pub fn z3_version_is_tested_for_machine_tv(version: (u32, u32, u32)) -> bool {
    MACHINE_TV_TESTED_Z3.contains(&(version.0, version.1))
}

pub fn allow_untested_z3_from(value: Option<&str>) -> bool {
    matches!(value, Some("1")) || value.is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

fn warn_untested_z3_override_once(version: &str) {
    static WARN_ONCE: std::sync::Once = std::sync::Once::new();
    WARN_ONCE.call_once(|| {
        eprintln!(
            "warning: MUMEI_ALLOW_UNTESTED_Z3 allows machine-code TV equivalence proved with untested Z3 {version}"
        );
    });
}

fn apply_untested_z3_override(reason: String, version: &str) -> Option<String> {
    if allow_untested_z3_from(std::env::var("MUMEI_ALLOW_UNTESTED_Z3").ok().as_deref()) {
        warn_untested_z3_override_once(version);
        None
    } else {
        Some(reason)
    }
}

pub fn machine_tv_untested_z3_reason() -> Option<String> {
    let (major, minor, build, _) = linked_z3_version();
    if z3_version_is_tested_for_machine_tv((major, minor, build)) {
        return None;
    }

    let linked = linked_z3_version_string();
    apply_untested_z3_override(
        format!(
            "machine-code TV requires a tested Z3 (4.14.x); this verifier links Z3 {linked}. Set MUMEI_ALLOW_UNTESTED_Z3=1 to accept anyway"
        ),
        &linked,
    )
}

pub fn machine_tv_producer_z3_tested(producer: Option<&str>) -> bool {
    producer
        .and_then(parse_z3_version)
        .is_some_and(z3_version_is_tested_for_machine_tv)
}

fn machine_tv_untested_producer_reason(producer: Option<&str>) -> Option<String> {
    if machine_tv_producer_z3_tested(producer) {
        return None;
    }

    Some(match producer {
        None => "object acceptance descriptor has no producer Z3 provenance (schema v1); re-run accept-object to produce a v2 descriptor, or set MUMEI_ALLOW_UNTESTED_Z3=1".to_owned(),
        Some(version) => format!(
            "object acceptance descriptor was produced with untested Z3 {version} (machine-code TV requires 4.14.x); set MUMEI_ALLOW_UNTESTED_Z3=1 to accept anyway"
        ),
    })
}

#[cfg(test)]
fn machine_tv_untested_producer_reason_with_override(
    producer: Option<&str>,
    allow_override: bool,
) -> Option<String> {
    let reason = machine_tv_untested_producer_reason(producer)?;
    (!allow_override).then_some(reason)
}

pub fn machine_tv_untested_producer_z3_reason(producer: Option<&str>) -> Option<String> {
    let reason = machine_tv_untested_producer_reason(producer)?;
    apply_untested_z3_override(reason, producer.unwrap_or("unknown"))
}

pub fn parse_z3_version(version: &str) -> Option<(u32, u32, u32)> {
    let token = Regex::new(r"[0-9]+(?:\.[0-9]+){2,}")
        .ok()?
        .find(version)?
        .as_str();
    let mut parts = token.split('.').map(str::parse::<u32>);
    Some((
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ))
}

/// Whether the linked libz3 reliably enforces the interrupt-backed deadline.
pub fn solver_timeout_is_hard() -> bool {
    let (major, minor, _, _) = linked_z3_version();
    (major, minor) >= MIN_HARD_TIMEOUT_Z3_VERSION
}

/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn check_spec_satisfiability(
    atom: &Atom,
    module_env: &ModuleEnv,
) -> Result<SpecValidationResult, SpecContradiction> {
    check_spec_satisfiability_with_property_based(atom, module_env, None, false, false)
}

/// Runs the original timed check and retries `unknown` only to prove `Unsat`.
///
/// A `Sat` result must come from the original solver so callers can read its
/// model; a `Sat` retry has no model available on that solver.
pub(crate) fn check_with_deadline<'ctx>(
    solver: &Solver<'ctx>,
    ctx: &Context,
    tracked: &[Bool<'ctx>],
    timeout_ms: u64,
) -> SatResult {
    let assertions = solver.get_assertions();
    let result = check_with_deadline_once(solver, ctx, timeout_ms, None);
    if result != SatResult::Unknown {
        return result;
    }

    let retry_budget_ms =
        crate::verification::unknown_fallback::unknown_fallback_budget_ms(timeout_ms);
    let (retry_solver, limit) = crate::verification::unknown_fallback::smt_tactic_solver(
        ctx,
        &assertions,
        tracked,
        retry_budget_ms,
    );
    let retry_result = check_with_deadline_once(&retry_solver, ctx, retry_budget_ms, Some(limit));
    accept_retry_result(result, retry_result)
}

fn accept_retry_result(original: SatResult, retry: SatResult) -> SatResult {
    match (original, retry) {
        (SatResult::Unknown, SatResult::Unsat) => SatResult::Unsat,
        (original, _) => original,
    }
}

fn check_with_deadline_once(
    solver: &Solver<'_>,
    ctx: &Context,
    timeout_ms: u64,
    retry_limit: Option<u32>,
) -> SatResult {
    let query = crate::verification::phase_artifacts::capture(solver);
    let handle = ctx.handle();
    let done = Mutex::new(false);
    let wake = Condvar::new();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = Instant::now()
                + Duration::from_millis(timeout_ms.saturating_add(SOLVER_INTERRUPT_GRACE_MS));
            let mut done_guard = done.lock().expect("solver watchdog mutex poisoned");
            while !*done_guard {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    drop(done_guard);
                    handle.interrupt();
                    return;
                }
                let (guard, wait_result) = wake
                    .wait_timeout_while(done_guard, remaining, |finished| !*finished)
                    .expect("solver watchdog condvar poisoned");
                done_guard = guard;
                if wait_result.timed_out() && !*done_guard {
                    drop(done_guard);
                    handle.interrupt();
                    return;
                }
            }
        });
        let result = match retry_limit {
            Some(limit) => super::resource_limit::check_retry(solver, limit),
            None => super::resource_limit::check(solver),
        };
        *done.lock().expect("solver watchdog mutex poisoned") = true;
        wake.notify_one();
        result
    });
    query.record(result);
    result
}

/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn check_spec_satisfiability_with_property_based(
    atom: &Atom,
    module_env: &ModuleEnv,
    property_based_config: Option<&PropertyBasedTestConfig>,
    ieee754_f64: bool,
    bitvec_i64: bool,
) -> Result<SpecValidationResult, SpecContradiction> {
    check_spec_satisfiability_with_timeout(
        atom,
        module_env,
        property_based_config,
        ieee754_f64,
        bitvec_i64,
        DEFAULT_SPEC_VALIDATION_TIMEOUT_MS,
    )
}

/// A param/return type name is *known* when the verifier can give it a real
/// encoding: a primitive leaf, an array/tuple of known types, a `chan`
/// payload, a refined type, a struct/enum (including generic instantiations
/// whose base is declared), a type parameter of the atom, or `Self`.
/// Anything else would silently fall through to the integer sort — a
/// misspelled type then verifies as an integer with no error, which is the
/// same silent-corruption class as a comment-eaten clause.
pub(crate) fn type_name_is_known(
    type_name: &str,
    module_env: &ModuleEnv,
    type_params: &[String],
) -> bool {
    let name = type_name.trim();
    if name.is_empty() {
        return false;
    }
    if name.starts_with('[') && name.ends_with(']') {
        return type_name_is_known(&name[1..name.len() - 1], module_env, type_params);
    }
    if let Some(components) = tuple_component_types(Some(name)) {
        return components
            .iter()
            .all(|component| type_name_is_known(component, module_env, type_params));
    }
    if let Some(payload) = crate::lowering::chan_payload_type(name) {
        return type_name_is_known(&payload, module_env, type_params);
    }
    if let Some(open) = name.find('<') {
        if name.ends_with('>') {
            let base = name[..open].trim();
            // The full display name matches monomorphized instances
            // (`Pair<i64>` after generic-struct specialization); the bare
            // base matches the unspecialized generic declaration.
            let base_known = module_env.get_struct(name).is_some()
                || module_env.get_enum(name).is_some()
                || module_env.types.contains_key(name)
                || module_env.get_struct(base).is_some()
                || module_env.get_enum(base).is_some()
                || module_env.types.contains_key(base);
            if !base_known {
                return false;
            }
            // Generic arguments must themselves be known: `Option<string>`
            // would otherwise pass on the strength of `Option` alone while
            // the element type has no encoding.
            let inner = &name[open + 1..name.len() - 1];
            let mut depth = 0i32;
            let mut args = Vec::new();
            let mut current = String::new();
            for ch in inner.chars() {
                match ch {
                    '<' => {
                        depth += 1;
                        current.push(ch);
                    }
                    '>' => {
                        depth -= 1;
                        current.push(ch);
                    }
                    ',' if depth == 0 => {
                        args.push(current.trim().to_string());
                        current.clear();
                    }
                    _ => current.push(ch),
                }
            }
            if !current.trim().is_empty() {
                args.push(current.trim().to_string());
            }
            return args
                .iter()
                .all(|arg| type_name_is_known(arg, module_env, type_params));
        }
    }
    if !matches!(
        crate::lowering::lower(name),
        crate::lowering::LoweredType::Other(_)
    ) {
        return true;
    }
    if module_env.get_struct(name).is_some()
        || module_env.get_enum(name).is_some()
        || module_env.get_capability(name).is_some()
    {
        return true;
    }
    // Fixed-width integer types carry real range semantics in the verifier
    // (domain constraints in the expression translator) even though `lower()`
    // does not mint a dedicated leaf for them. `Int` is a long-standing alias
    // for the mathematical integer sort — the integer encoding is the correct
    // one there, unlike `Bool`/`Float` whose capitalized spellings would
    // silently verify at the wrong sort and therefore stay errors.
    if matches!(name, "i8" | "i16" | "i128" | "u8" | "u16" | "u128" | "Int") {
        return true;
    }
    if module_env.types.contains_key(name) {
        // A refined type is only as real as its leaf base: `type X = Bogus`
        // resolves to `Bogus`, which must itself be a known type or the
        // parameter mints at the integer sort.
        let leaf = module_env.resolve_base_type(name);
        return leaf == name || type_name_is_known(&leaf, module_env, type_params);
    }
    if name == "Self" || type_params.iter().any(|param| param == name) {
        return true;
    }
    // Function-typed parameters (`fn(...) -> ...`, `atom_ref(...) -> ...`) and
    // effect-row types are accepted structurally; they never reach the integer
    // fallthrough.
    if name.starts_with("fn") || name.starts_with('(') || name.contains("->") {
        return true;
    }
    false
}

pub(crate) fn unknown_type_error(
    atom_name: &str,
    what: &str,
    type_name: &str,
    span: crate::parser::ast::Span,
) -> SpecContradiction {
    SpecContradiction::new(
        atom_name,
        "unknown_type",
        format!(
            "unknown type annotation '{type_name}' on {what}: the verifier has no encoding for this type (previously it silently verified as an integer); check the spelling — the string type is `Str`"
        ),
        Vec::new(),
        span,
    )
}

/// Same as [`check_spec_satisfiability_with_property_based`], but bounds every
/// solver call by `timeout_ms` so that `--solver-timeout` also applies to the
/// spec-health phase instead of only to the proof phase.
///
/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn check_spec_satisfiability_with_timeout(
    atom: &Atom,
    module_env: &ModuleEnv,
    property_based_config: Option<&PropertyBasedTestConfig>,
    ieee754_f64: bool,
    bitvec_i64: bool,
    timeout_ms: u64,
) -> Result<SpecValidationResult, SpecContradiction> {
    let timeout_ms = if timeout_ms == 0 {
        DEFAULT_SPEC_VALIDATION_TIMEOUT_MS
    } else {
        timeout_ms.min(DEFAULT_SPEC_VALIDATION_TIMEOUT_MS)
    };
    // Callers without an explicit mode (certificate generation, tooling) still
    // have to encode a bit-vector contract as `BV(64)`; otherwise a healthy
    // spec is reported as unlowerable or contradictory.
    let bitvec_i64_global = bitvec_i64;
    let bitvec_i64 = bitvec_i64
        || super::fragment::atom_requires_bitvector_semantics_in_module(atom, module_env);
    // Fail closed on unknown type annotations: anything without a real
    // encoding historically fell through to the integer sort, so a misspelled
    // type silently verified as an integer.
    for param in &atom.params {
        if let Some(type_name) = param.type_name.as_deref() {
            if !type_name_is_known(type_name, module_env, &atom.type_params) {
                return Err(unknown_type_error(
                    &atom.name,
                    &format!("param '{}'", param.name),
                    type_name,
                    atom.span.clone(),
                ));
            }
        }
    }
    if let Some(return_type) = atom.return_type.as_deref() {
        if !type_name_is_known(return_type, module_env, &atom.type_params) {
            return Err(unknown_type_error(
                &atom.name,
                "the return type",
                return_type,
                atom.span.clone(),
            ));
        }
    }
    let mut diagnostics = Vec::new();
    let checked_refinements = check_standalone_refinements(
        atom,
        module_env,
        timeout_ms,
        ieee754_f64,
        bitvec_i64,
        bitvec_i64_global,
    )?;

    let logic_fragment_tags = super::detect_logic_fragment_tags(atom, module_env);
    let nlsat_first = super::fragment::is_nlsat_first_candidate(&logic_fragment_tags);

    let mut cfg = super::resource_limit::config();
    cfg.set_timeout_msec(timeout_ms);
    let ctx = super::Context::new(&cfg);
    let solver = new_spec_solver(&ctx, nlsat_first);
    let vc = validation_ctx(
        &ctx,
        module_env,
        atom,
        ieee754_f64,
        bitvec_i64,
        bitvec_i64_global,
    );
    let mut env = seed_env(&vc, atom);
    super::support::datatype::assert_enum_value_domains(&vc, &solver, &env);
    let mut had_clause_skips = false;
    assert_parameter_refinements(&vc, &solver, atom, module_env, &mut env)?;
    let checked_requires =
        match assert_clause(&vc, &solver, &mut env, atom, &atom.requires, "requires")? {
            ClauseLoweringOutcome::Applied => true,
            ClauseLoweringOutcome::Skipped(warning) => {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
                false
            }
        };

    let requires_check =
        check_with_deadline(&solver, &ctx, &vc.tracked_literals.borrow(), timeout_ms);
    if requires_check == SatResult::Unsat {
        return Err(SpecContradiction::new(
            &atom.name,
            "requires_unsat",
            "requires clause is unsatisfiable before proof attempt",
            vec![atom.requires.clone()],
            atom.span.clone(),
        ));
    }

    // Capture a requires-region SAT witness when — and only when — the solver
    // definitively returned sat with the requires clause fully lowered. The
    // witness is scaffolding evidence for requires-region non-emptiness; it is
    // attached to a later ensures contradiction so consumers can replay it
    // independently. Unknown or timeout results capture nothing, and a missing
    // witness is never treated as evidence of anything.
    let requires_witness = if requires_check == SatResult::Sat && checked_requires {
        solver.get_model().map(|model| {
            let raised =
                super::raising::raise_atom_counterexample(&model, atom, &env, module_env, false);
            (raised.to_counterexample_json(), raised.provenance_json())
        })
    } else {
        None
    };

    if logic_fragment_tags.iter().any(|tag| tag == "finite_field") {
        let trace_id = effective_trace_id(atom);
        let spec_metadata = effective_spec_metadata(atom);
        return Ok(SpecValidationResult {
            status: "unknown_fragment".to_string(),
            is_satisfiable: true,
            contradiction_details: None,
            contradiction_kind: None,
            trace_id: trace_id.clone(),
            spec_metadata: spec_metadata.clone(),
            traceability_hash: calculate_traceability_hash(atom),
            traceability_coverage: traceability_coverage(atom, trace_id.as_ref(), &spec_metadata),
            checked_requires: true,
            checked_ensures: 0,
            checked_refinements,
            ensures_implication_checks: 0,
            property_based_test: None,
            diagnostics: vec![
                "finite_field helpers are checked by the Lean bridge after Z3 unknown routing"
                    .to_string(),
            ],
        });
    }

    // `ensures` reads post-write fields for struct params the body
    // rebinds (`q.f = v`), so contradiction checking must havoc those
    // slots — an input formal would make a post-state clause like
    // `q.f == 1` look contradictory to `requires q.f == 0`.
    let body_stmt = crate::parser::parse_atom_body_checked(atom).ok();
    let ensure_clauses = split_top_level_conjunctions(&atom.ensures);
    let mut checked_ensures = 0usize;
    for (index, clause) in ensure_clauses.iter().enumerate() {
        let local_solver = new_spec_solver(&ctx, nlsat_first);
        let mut local_env = seed_env(&vc, atom);
        assert_parameter_refinements(&vc, &local_solver, atom, module_env, &mut local_env)?;
        if let ClauseLoweringOutcome::Skipped(warning) = assert_clause(
            &vc,
            &local_solver,
            &mut local_env,
            atom,
            &atom.requires,
            "requires",
        )? {
            had_clause_skips = true;
            push_skip_warning(&mut diagnostics, warning);
        }
        if let Some(body) = &body_stmt {
            havoc_written_struct_fields(&vc, atom, body, &mut local_env);
            havoc_written_struct_array_fields(&vc, atom, body, &mut local_env);
            super::support::datatype::assert_enum_value_domains(&vc, &local_solver, &local_env);
        }
        match assert_clause(&vc, &local_solver, &mut local_env, atom, clause, "ensures")? {
            ClauseLoweringOutcome::Applied => {
                checked_ensures += 1;
            }
            ClauseLoweringOutcome::Skipped(warning) => {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
            }
        }
        if check_with_deadline(
            &local_solver,
            &ctx,
            &vc.tracked_literals.borrow(),
            timeout_ms,
        ) == SatResult::Unsat
        {
            let contradiction = SpecContradiction::new(
                &atom.name,
                "ensures_unsat",
                format!("ensures clause {} is inconsistent with requires", index + 1),
                vec![atom.requires.clone(), clause.clone()],
                atom.span.clone(),
            );
            return Err(match requires_witness {
                Some((witness, provenance)) => {
                    contradiction.with_requires_witness(witness, provenance)
                }
                None => contradiction,
            });
        }
    }

    if !ensure_clauses.is_empty() {
        let combined_solver = new_spec_solver(&ctx, nlsat_first);
        let mut combined_env = seed_env(&vc, atom);
        assert_parameter_refinements(&vc, &combined_solver, atom, module_env, &mut combined_env)?;
        if let ClauseLoweringOutcome::Skipped(warning) = assert_clause(
            &vc,
            &combined_solver,
            &mut combined_env,
            atom,
            &atom.requires,
            "requires",
        )? {
            had_clause_skips = true;
            push_skip_warning(&mut diagnostics, warning);
        }
        if let Some(body) = &body_stmt {
            havoc_written_struct_fields(&vc, atom, body, &mut combined_env);
            havoc_written_struct_array_fields(&vc, atom, body, &mut combined_env);
            super::support::datatype::assert_enum_value_domains(
                &vc,
                &combined_solver,
                &combined_env,
            );
        }
        for clause in &ensure_clauses {
            if let ClauseLoweringOutcome::Skipped(warning) = assert_clause(
                &vc,
                &combined_solver,
                &mut combined_env,
                atom,
                clause,
                "ensures",
            )? {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
            }
        }
        if check_with_deadline(
            &combined_solver,
            &ctx,
            &vc.tracked_literals.borrow(),
            timeout_ms,
        ) == SatResult::Unsat
        {
            let mut constraints = Vec::with_capacity(ensure_clauses.len() + 1);
            constraints.push(atom.requires.clone());
            constraints.extend(ensure_clauses.clone());
            return Err(SpecContradiction::new(
                &atom.name,
                "ensures_conflict",
                "ensures clauses are mutually inconsistent under requires",
                constraints,
                atom.span.clone(),
            ));
        }
    }

    let mut implication_checks = 0usize;
    for (left_index, left) in ensure_clauses.iter().enumerate() {
        for (right_index, right) in ensure_clauses.iter().enumerate() {
            if left_index == right_index {
                continue;
            }
            let local_solver = new_spec_solver(&ctx, nlsat_first);
            let mut local_env = seed_env(&vc, atom);
            super::support::datatype::assert_enum_value_domains(&vc, &local_solver, &local_env);
            assert_parameter_refinements(&vc, &local_solver, atom, module_env, &mut local_env)?;
            if let ClauseLoweringOutcome::Skipped(warning) = assert_clause(
                &vc,
                &local_solver,
                &mut local_env,
                atom,
                &atom.requires,
                "requires",
            )? {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
                continue;
            }
            if let ClauseLoweringOutcome::Skipped(warning) =
                assert_clause(&vc, &local_solver, &mut local_env, atom, left, "ensures")?
            {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
                continue;
            }
            if let ClauseLoweringOutcome::Skipped(warning) =
                assert_negated_clause(&vc, &local_solver, &mut local_env, atom, right, "ensures")?
            {
                had_clause_skips = true;
                push_skip_warning(&mut diagnostics, warning);
                continue;
            }
            implication_checks += 1;
            if check_with_deadline(
                &local_solver,
                &ctx,
                &vc.tracked_literals.borrow(),
                timeout_ms,
            ) == SatResult::Unsat
            {
                diagnostics.push(format!(
                    "ensures clause {} implies clause {} under requires",
                    left_index + 1,
                    right_index + 1
                ));
            }
        }
    }

    // Shift amounts in the contract are lowered without a solver, so their
    // `0 <= n < 64` range is only decidable here, where the requires clause is
    // asserted. A spec whose shifts are unbounded is rejected by verification,
    // and must not be reported healthy. Every clause solver above shares `vc`,
    // so this discharges the obligations collected in all of them against the
    // requires-only assumption the proof itself uses.
    match super::translator::shift_range_status(&vc, &solver) {
        super::translator::ShiftRangeStatus::Bounded => {}
        super::translator::ShiftRangeStatus::OutOfRange => {
            return Err(SpecContradiction::new(
                &atom.name,
                "shift_out_of_range",
                "shift amount may be outside 0..64 under requires",
                vec![atom.requires.clone(), atom.ensures.clone()],
                atom.span.clone(),
            ));
        }
        super::translator::ShiftRangeStatus::Undecided => {
            return Err(SpecContradiction::new(
                &atom.name,
                "shift_range_unknown",
                "Z3 returned unknown for the 0..64 shift range under requires",
                vec![atom.requires.clone(), atom.ensures.clone()],
                atom.span.clone(),
            ));
        }
    }

    // Divisions lowered in contract clauses without a solver carry the
    // same deferred-safety contract as shifts: `divisor != 0` and the
    // `i64::MIN / -1` pair are only decidable here, where the requires
    // clause is asserted.
    match super::translator::div_safety_status(&vc, &solver) {
        super::translator::DivSafetyStatus::Safe => {}
        super::translator::DivSafetyStatus::DivisionByZero => {
            return Err(SpecContradiction::new(
                &atom.name,
                "division_by_zero",
                "divisor may be zero under requires",
                vec![atom.requires.clone(), atom.ensures.clone()],
                atom.span.clone(),
            ));
        }
        super::translator::DivSafetyStatus::Overflow => {
            return Err(SpecContradiction::new(
                &atom.name,
                "division_overflow",
                "division may hit i64::MIN / -1 under requires",
                vec![atom.requires.clone(), atom.ensures.clone()],
                atom.span.clone(),
            ));
        }
        super::translator::DivSafetyStatus::Undecided => {
            return Err(SpecContradiction::new(
                &atom.name,
                "division_safety_unknown",
                "Z3 returned unknown for division safety under requires",
                vec![atom.requires.clone(), atom.ensures.clone()],
                atom.span.clone(),
            ));
        }
    }

    let trace_id = effective_trace_id(atom);
    let spec_metadata = effective_spec_metadata(atom);

    let property_based_test = property_based_config.map(|config| {
        let result = run_property_based_test_with_mode(atom, module_env, config, bitvec_i64);
        diagnostics.extend(
            result
                .diagnostics
                .iter()
                .map(|diagnostic| format!("property-based: {diagnostic}")),
        );
        result
    });

    Ok(SpecValidationResult {
        status: if had_clause_skips {
            "satisfiable_with_skips".to_string()
        } else {
            "satisfiable".to_string()
        },
        is_satisfiable: true,
        contradiction_details: None,
        contradiction_kind: None,
        trace_id: trace_id.clone(),
        spec_metadata: spec_metadata.clone(),
        traceability_hash: calculate_traceability_hash(atom),
        traceability_coverage: traceability_coverage(atom, trace_id.as_ref(), &spec_metadata),
        checked_requires,
        checked_ensures,
        checked_refinements,
        ensures_implication_checks: implication_checks,
        property_based_test,
        diagnostics,
    })
}

pub(crate) fn validation_ctx<'a>(
    ctx: &'a super::Context,
    module_env: &'a ModuleEnv,
    atom: &'a Atom,
    ieee754_f64: bool,
    bitvec_i64: bool,
    bitvec_i64_global: bool,
) -> VCtx<'a> {
    VCtx {
        ctx,
        #[cfg(not(test))]
        solver_timeout_ms: crate::verification::unknown_fallback::UNKNOWN_FALLBACK_MAX_TIMEOUT_MS,
        module_env,
        current_atom: Some(atom),
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64,
        bitvec_i64,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_lambdas: std::cell::RefCell::new(std::collections::HashMap::new()),
        callback_bindings: super::higher_order::CallbackEnv::for_atom(atom).into(),
        call_result_lens: std::cell::RefCell::new(std::collections::HashMap::new()),
        call_result_fields: Default::default(),
        contracts_in_instantiation: std::cell::RefCell::new(Vec::new()),
        instantiation_params: std::cell::RefCell::new(Vec::new()),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),

        bitvec_i64_global,

        check_i64_overflow: std::cell::Cell::new(false),

        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    }
}

/// `ensures` reads post-write fields for struct params the body rebinds
/// (`q.f = v`): the verifier evaluates those clauses on the mutated env
/// and the emitted code reads post-write slots, so input formal values
/// must not be asserted here either — otherwise `requires q.f == 0` /
/// `ensures q.f == 1` reads as a contradiction when it is a normal
/// post-state spec. Only *written* fields lose their input facts —
/// havocing `q.y` for a `q.x` write would drop `requires q.y == 1` and
/// falsely refuse `ensures result == 10 / q.y`. A whole-aggregate
/// `q = …` rebind updates every field.
fn havoc_written_struct_fields<'a>(
    vc: &VCtx<'a>,
    atom: &Atom,
    body: &crate::parser::ast::Stmt,
    env: &mut Env<'a>,
) {
    let ctx = vc.ctx;
    for param in &atom.params {
        if !body.binds_name(&param.name) {
            continue;
        }
        let Some(sdef) = param
            .type_name
            .as_deref()
            .and_then(|type_name| vc.module_env.get_struct(type_name))
        else {
            continue;
        };
        let mut written = std::collections::HashSet::new();
        body.written_fields(&param.name, &mut written);
        let rebinds = body.rebinds_name(&param.name);
        for field in &sdef.fields {
            if !rebinds && !written.contains(&field.name) {
                continue;
            }
            for key in [
                format!("{}_{}", param.name, field.name),
                format!("__struct_{}_{}", param.name, field.name),
            ] {
                let Some(old) = env.get(&key) else {
                    continue;
                };
                let fresh: Dynamic = match old.get_sort().kind() {
                    z3::SortKind::Int => Int::fresh_const(ctx, &format!("__post_{key}")).into(),
                    z3::SortKind::Bool => Bool::fresh_const(ctx, &format!("__post_{key}")).into(),
                    // Enum-typed fields seed as the enum's datatype
                    // (`pure-i64-composite/v17`): without the fresh
                    // post-view, a `requires` referencing the written
                    // field evaluates against the post-write ctor and
                    // reads as a contradiction.
                    z3::SortKind::Datatype => z3::ast::Datatype::new_const(
                        ctx,
                        format!("__post_{key}").as_str(),
                        &old.get_sort(),
                    )
                    .into(),
                    // Non-scalar field slots keep the input view; no
                    // admitted field-write profile reaches them.
                    _ => continue,
                };
                env.insert(key, fresh);
            }
        }
    }
}

fn havoc_written_struct_array_fields<'a>(
    vc: &VCtx<'a>,
    atom: &Atom,
    body: &crate::parser::ast::Stmt,
    env: &mut Env<'a>,
) {
    static ARRAY_HAVOC_UID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let element_type =
            crate::verification::translator::z3_types::array_element_type_from_annotation(
                Some(type_name),
                vc.module_env,
            );
        let Some(leaves) = crate::verification::translator::z3_types::struct_array_leaf_types(
            &element_type,
            vc.module_env,
        ) else {
            continue;
        };
        if body.rebinds_name(&param.name)
            || crate::verification::translator::may_write::stmt_may_write_array(
                vc,
                body,
                &param.name,
                env,
            )
        {
            crate::verification::translator::z3_types::havoc_array_name(vc, &param.name, env);
            continue;
        }
        for write in body.array_store_targets(&param.name) {
            let paths: Vec<String> = if let Some(path) = &write.field_path {
                vec![path.join("_")]
            } else {
                leaves
                    .iter()
                    .map(|(leaf_path, _)| leaf_path.clone())
                    .collect()
            };
            for path in paths {
                let key = crate::verification::translator::z3_types::struct_array_leaf_key(
                    &param.name,
                    &path,
                );
                let Some(old) = env.get(&key).cloned() else {
                    continue;
                };
                let Some(old_array) = old.as_array() else {
                    continue;
                };
                let root = crate::verification::translator::z3_types::array_root_ast(&old_array);
                let uid = ARRAY_HAVOC_UID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let fresh = if !write.may_repeat {
                    if let crate::parser::ast::Expr::Number(index) = &write.index {
                        let index = Int::from_i64(vc.ctx, *index);
                        let previous = old_array.select(&index);
                        let replacement =
                            crate::verification::translator::z3_types::z3_fresh_const_like(
                                vc.ctx,
                                &format!("__post_struct_array_{uid}"),
                                &previous,
                            );
                        old_array.store(&index, &replacement).into()
                    } else {
                        crate::verification::translator::z3_types::z3_fresh_const_like(
                            vc.ctx,
                            &format!("__post_struct_array_{uid}"),
                            &old,
                        )
                    }
                } else {
                    crate::verification::translator::z3_types::z3_fresh_const_like(
                        vc.ctx,
                        &format!("__post_struct_array_{uid}"),
                        &old,
                    )
                };
                let aliases: Vec<String> = env
                    .iter()
                    .filter(|(_, value)| {
                        value.as_array().is_some_and(|array| {
                            crate::verification::translator::z3_types::array_root_ast(&array)
                                == root
                        })
                    })
                    .map(|(name, _)| name.clone())
                    .collect();
                for alias in aliases {
                    env.insert(alias, fresh.clone());
                }
            }
        }
    }
}

pub(crate) fn seed_env<'a>(vc: &VCtx<'a>, atom: &Atom) -> Env<'a> {
    let ctx = vc.ctx;
    let module_env = vc.module_env;
    let mut env: Env<'a> = HashMap::new();
    env.insert("true".to_string(), Bool::from_bool(ctx, true).into());
    env.insert("false".to_string(), Bool::from_bool(ctx, false).into());
    for param in &atom.params {
        env.insert(
            param.name.clone(),
            param_z3_value_for_vc(vc, &param.name, param.type_name.as_deref()),
        );
        crate::verification::translator::z3_types::seed_struct_array_param_leaves(
            vc,
            &param.name,
            param.type_name.as_deref(),
            &mut env,
        );
        if let Some(sdef) = param
            .type_name
            .as_deref()
            .and_then(|type_name| module_env.get_struct(type_name))
        {
            seed_struct_fields(vc, &mut env, &param.name, sdef);
        }
    }
    if tuple_component_types(atom.return_type.as_deref()).is_none() {
        env.insert(
            "result".to_string(),
            param_z3_value_for_vc(vc, "result", atom.return_type.as_deref()),
        );
    }
    seed_tuple_result_components(vc, &mut env, "result", atom.return_type.as_deref());
    // 構造体を返す atom: `result.<field>` を param と対称にシンボル化する
    if let Some(sdef) = atom
        .return_type
        .as_deref()
        .and_then(|type_name| module_env.get_struct(type_name))
    {
        seed_struct_fields(vc, &mut env, "result", sdef);
    }
    env
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClauseLoweringOutcome {
    Applied,
    Skipped(String),
}

pub(crate) const SKIPPED_CLAUSE_PREFIX: &str = "Skipped unsupported Z3 clause:";

pub(crate) fn unsupported_clause_warning(
    label: &str,
    clause: &str,
    err: &impl std::fmt::Display,
) -> String {
    format!(
        "{SKIPPED_CLAUSE_PREFIX} {} clause '{}': {}",
        label, clause, err
    )
}

pub(crate) fn push_skip_warning(diagnostics: &mut Vec<String>, warning: String) {
    if warning.starts_with(SKIPPED_CLAUSE_PREFIX) && diagnostics.contains(&warning) {
        return;
    }
    diagnostics.push(warning);
}

pub(crate) fn is_unsupported_clause_error(err: &impl std::fmt::Display) -> bool {
    let message = err.to_string();
    message.contains("Unknown function:")
        || message.contains("sum/count are only supported in the Int encoding")
        || message.contains("requires exactly 4 arguments")
        || message.contains("first argument must be a variable name")
        || message.contains("start must be integer")
        || message.contains("end must be integer")
        || message.contains("condition must be boolean")
        || message.contains(
            "Unsupported exponentiation: exponent must be a non-negative integer constant",
        )
        || message.contains(UNSUPPORTED_TUPLE_RESULT_INDEXING)
        || message.contains(crate::verification::QUANTIFIER_DEPENDENT_CALL_UNSUPPORTED)
}

pub(crate) fn assert_parameter_refinements<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    atom: &Atom,
    module_env: &ModuleEnv,
    env: &mut Env<'a>,
) -> Result<(), SpecContradiction> {
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        if let Some(sdef) = module_env.get_struct(type_name) {
            let fields = env
                .get(&param.name)
                .cloned()
                .and_then(|handle| struct_fields_of_value(env, &handle, sdef))
                .unwrap_or_default();
            assume_struct_contract(vc, solver, sdef, &param.name, &fields, env, None).map_err(
                |err| {
                    SpecContradiction::new(
                        &atom.name,
                        "struct_invariant_invalid",
                        format!(
                            "failed to lower struct '{}' contract for parameter '{}': {}",
                            sdef.name, param.name, err
                        ),
                        sdef.invariants.clone(),
                        sdef.span.clone(),
                    )
                },
            )?;
            continue;
        }
        let Some(refined) = module_env.get_type(type_name) else {
            continue;
        };
        apply_refinement_constraint(vc, solver, &param.name, refined, module_env, env).map_err(
            |err| {
                SpecContradiction::new(
                    &atom.name,
                    "refinement_invalid",
                    format!(
                        "failed to lower refinement type '{}': {}",
                        refined.name, err
                    ),
                    vec![refined.predicate_raw.clone()],
                    refined.span.clone(),
                )
            },
        )?;
    }
    Ok(())
}

fn normalize_foreign_boolean_literals(clause: &str) -> String {
    lazy_static::lazy_static! {
        static ref TRUE_RE: Regex = Regex::new(r"\bTrue\b").unwrap();
        static ref FALSE_RE: Regex = Regex::new(r"\bFalse\b").unwrap();
    }
    let normalized = TRUE_RE.replace_all(clause, "true");
    FALSE_RE.replace_all(&normalized, "false").into_owned()
}

pub(crate) fn assert_clause<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    env: &mut Env<'a>,
    atom: &Atom,
    clause: &str,
    label: &str,
) -> Result<ClauseLoweringOutcome, SpecContradiction> {
    let clause = normalize_foreign_boolean_literals(clause);
    let trimmed = clause.trim();
    if trimmed.is_empty() || trimmed == "true" {
        return Ok(ClauseLoweringOutcome::Applied);
    }
    let marks = super::translator::obligation_marks(vc);
    let clause_ast = match crate::parser::parse_expression_checked(trimmed) {
        Ok(ast) => ast,
        Err(failures) => {
            super::translator::discard_obligations_since(vc, marks);
            return Ok(ClauseLoweringOutcome::Skipped(unsupported_clause_warning(
                label,
                trimmed,
                &failures.join("; "),
            )));
        }
    };
    let clause_z3 = match expr_to_z3_with_domain_obligations(vc, &clause_ast, env, None) {
        Ok(value) => value,
        Err(err) if is_unsupported_clause_error(&err) => {
            super::translator::discard_obligations_since(vc, marks);
            return Ok(ClauseLoweringOutcome::Skipped(unsupported_clause_warning(
                label, trimmed, &err,
            )));
        }
        Err(err) => {
            return Err(SpecContradiction::new(
                &atom.name,
                "spec_lowering_failed",
                format!("failed to lower {} clause '{}': {}", label, trimmed, err),
                vec![trimmed.to_string()],
                atom.span.clone(),
            ));
        }
    };
    let Some(clause_bool) = clause_z3.as_bool() else {
        return Err(SpecContradiction::new(
            &atom.name,
            "spec_not_boolean",
            format!("{} clause '{}' must lower to boolean", label, trimmed),
            vec![trimmed.to_string()],
            atom.span.clone(),
        ));
    };
    // The clause's shifts/divisions are only evaluated where the clause
    // itself and the clauses already asserted hold, so their bounds
    // (`result <= 62`) may discharge range obligations recorded while
    // lowering this one. Only allocate the domain AST when this lowering
    // actually recorded obligations — building it unconditionally perturbs
    // the shared context's AST table and can flip borderline nlsat queries.
    if super::translator::has_new_obligations(vc, marks) {
        let mut domain = vc.clause_context.borrow().clone();
        domain.push(clause_bool.clone());
        let domain_bool = Bool::and(vc.ctx, &domain.iter().collect::<Vec<_>>());
        super::translator::rebind_deferred_obligations(vc, marks, &domain_bool);
    }
    solver.assert(&clause_bool);
    vc.clause_context.borrow_mut().push(clause_bool);
    Ok(ClauseLoweringOutcome::Applied)
}

pub(crate) fn assert_negated_clause<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    env: &mut Env<'a>,
    atom: &Atom,
    clause: &str,
    label: &str,
) -> Result<ClauseLoweringOutcome, SpecContradiction> {
    let clause = normalize_foreign_boolean_literals(clause);
    let trimmed = clause.trim();
    if trimmed.is_empty() || trimmed == "true" {
        solver.assert(&Bool::from_bool(vc.ctx, false));
        return Ok(ClauseLoweringOutcome::Applied);
    }
    let marks = super::translator::obligation_marks(vc);
    let clause_ast = match crate::parser::parse_expression_checked(trimmed) {
        Ok(ast) => ast,
        Err(failures) => {
            return Ok(ClauseLoweringOutcome::Skipped(unsupported_clause_warning(
                label,
                trimmed,
                &failures.join("; "),
            )));
        }
    };
    let clause_z3 = match expr_to_z3_with_domain_obligations(vc, &clause_ast, env, None) {
        Ok(value) => value,
        Err(err) if is_unsupported_clause_error(&err) => {
            return Ok(ClauseLoweringOutcome::Skipped(unsupported_clause_warning(
                label, trimmed, &err,
            )));
        }
        Err(err) => {
            return Err(SpecContradiction::new(
                &atom.name,
                "spec_lowering_failed",
                format!(
                    "failed to lower negated {} clause '{}': {}",
                    label, trimmed, err
                ),
                vec![trimmed.to_string()],
                atom.span.clone(),
            ));
        }
    };
    let Some(clause_bool) = clause_z3.as_bool() else {
        return Err(SpecContradiction::new(
            &atom.name,
            "spec_not_boolean",
            format!("{} clause '{}' must lower to boolean", label, trimmed),
            vec![trimmed.to_string()],
            atom.span.clone(),
        ));
    };
    if super::translator::has_new_obligations(vc, marks) {
        let mut domain = vc.clause_context.borrow().clone();
        domain.push(clause_bool.clone());
        let domain_bool = Bool::and(vc.ctx, &domain.iter().collect::<Vec<_>>());
        super::translator::rebind_deferred_obligations(vc, marks, &domain_bool);
    }
    solver.assert(&clause_bool.not());
    Ok(ClauseLoweringOutcome::Applied)
}

/// Refinement predicates are lowered in the same semantic mode as the atom
/// whose spec is being checked: a refined `i64` whose predicate only holds
/// under two's complement wrapping (or names a bitwise operator) is
/// unlowerable, or spuriously unsatisfiable, in the unbounded `Int` encoding.
fn check_standalone_refinements(
    atom: &Atom,
    module_env: &ModuleEnv,
    timeout_ms: u64,
    ieee754_f64: bool,
    bitvec_i64: bool,
    bitvec_i64_global: bool,
) -> Result<usize, SpecContradiction> {
    let mut checked = 0usize;
    for refined in module_env.types.values() {
        checked += 1;
        let mut cfg = super::resource_limit::config();
        cfg.set_timeout_msec(timeout_ms);
        let ctx = super::Context::new(&cfg);
        let solver = Solver::new(&ctx);
        let vc = validation_ctx(
            &ctx,
            module_env,
            atom,
            ieee754_f64,
            bitvec_i64,
            bitvec_i64_global,
        );
        let mut env: Env<'_> = HashMap::new();
        env.insert("true".to_string(), Bool::from_bool(&ctx, true).into());
        env.insert("false".to_string(), Bool::from_bool(&ctx, false).into());
        apply_refinement_constraint(
            &vc,
            &solver,
            &refined.operand,
            refined,
            module_env,
            &mut env,
        )
        .map_err(|err| {
            SpecContradiction::new(
                &atom.name,
                "refinement_invalid",
                format!(
                    "failed to lower refinement type '{}': {}",
                    refined.name, err
                ),
                vec![refined.predicate_raw.clone()],
                refined.span.clone(),
            )
        })?;
        if check_with_deadline(&solver, &ctx, &vc.tracked_literals.borrow(), timeout_ms)
            == SatResult::Unsat
        {
            return Err(SpecContradiction::new(
                &atom.name,
                "refinement_unsat",
                format!("refinement type '{}' is unsatisfiable", refined.name),
                vec![refined.predicate_raw.clone()],
                refined.span.clone(),
            ));
        }
    }
    Ok(checked)
}

pub(crate) fn split_top_level_conjunctions(input: &str) -> Vec<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed == "true" {
        return Vec::new();
    }

    let mut clauses = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let (byte_index, ch) = chars[index];
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '&' if depth == 0 && index + 1 < chars.len() && chars[index + 1].1 == '&' => {
                let clause = trimmed[start..byte_index].trim();
                if !clause.is_empty() {
                    clauses.push(strip_wrapping_parens(clause).to_string());
                }
                start = chars[index + 1].0 + chars[index + 1].1.len_utf8();
                index += 1;
            }
            _ => {}
        }
        index += 1;
    }

    let clause = trimmed[start..].trim();
    if !clause.is_empty() {
        clauses.push(strip_wrapping_parens(clause).to_string());
    }
    clauses
}

pub(crate) fn strip_wrapping_parens(input: &str) -> &str {
    let trimmed = input.trim();
    if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
        return trimmed;
    }

    let mut depth = 0i32;
    let mut chars = trimmed.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && chars.peek().is_some() {
                    return trimmed;
                }
                if depth < 0 {
                    return trimmed;
                }
                if depth == 0 && idx + ch.len_utf8() != trimmed.len() {
                    return trimmed;
                }
            }
            _ => {}
        }
    }

    if depth == 0 {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

fn effective_trace_id(atom: &Atom) -> Option<String> {
    atom.trace_id
        .clone()
        .filter(|trace_id| !trace_id.trim().is_empty())
        .or_else(|| {
            std::env::var("MUMEI_TRACE_ID")
                .ok()
                .filter(|trace_id| !trace_id.trim().is_empty())
        })
}

fn effective_spec_metadata(atom: &Atom) -> HashMap<String, String> {
    // A written clause is inspection provenance, not a traceability override.
    let metadata: HashMap<_, _> = atom
        .spec_metadata
        .iter()
        .filter(|(key, _)| !Atom::is_clause_provenance_key(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !metadata.is_empty() {
        return metadata;
    }

    std::env::var("MUMEI_SPEC_METADATA")
        .ok()
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

fn traceability_coverage(
    atom: &Atom,
    trace_id: Option<&String>,
    spec_metadata: &HashMap<String, String>,
) -> f64 {
    let mut covered = 0usize;
    if trace_id
        .map(|trace_id| !trace_id.trim().is_empty())
        .unwrap_or(false)
    {
        covered += 1;
    }
    if !spec_metadata.is_empty() {
        covered += 1;
    }
    if !atom.requires.trim().is_empty() && atom.requires.trim() != "true" {
        covered += 1;
    }
    if !atom.ensures.trim().is_empty() && atom.ensures.trim() != "true" {
        covered += 1;
    }
    covered as f64 / 4.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_atom;
    use z3::ast::Int;

    #[test]
    fn parses_z3_version_strings() {
        assert_eq!(parse_z3_version("4.14.1.0"), Some((4, 14, 1)));
        assert_eq!(parse_z3_version("z3 4.12.2"), Some((4, 12, 2)));
        assert_eq!(parse_z3_version("4.8.12"), Some((4, 8, 12)));
        assert_eq!(parse_z3_version(""), None);
        assert_eq!(parse_z3_version("garbage"), None);
        let (major, minor, build, revision) = linked_z3_version();
        assert_eq!(
            linked_z3_version_string(),
            format!("{major}.{minor}.{build}.{revision}")
        );
    }

    #[test]
    fn machine_tv_tested_z3_versions_match_the_tested_minor_set() {
        for version in [(4, 14, 0), (4, 14, 1)] {
            assert!(z3_version_is_tested_for_machine_tv(version));
        }
        for version in [(4, 12, 1), (4, 8, 12), (4, 15, 0), (5, 1, 0)] {
            assert!(!z3_version_is_tested_for_machine_tv(version));
        }
    }

    #[test]
    fn producer_z3_gate_requires_tested_provenance_unless_overridden() {
        assert!(machine_tv_producer_z3_tested(Some("4.14.1.0")));
        assert!(!machine_tv_producer_z3_tested(Some("4.12.1.0")));
        assert!(!machine_tv_producer_z3_tested(None));

        assert_eq!(
            machine_tv_untested_producer_reason_with_override(Some("4.14.1.0"), false),
            None
        );
        assert_eq!(
            machine_tv_untested_producer_reason_with_override(Some("4.12.1.0"), false),
            Some("object acceptance descriptor was produced with untested Z3 4.12.1.0 (machine-code TV requires 4.14.x); set MUMEI_ALLOW_UNTESTED_Z3=1 to accept anyway".to_owned())
        );
        assert_eq!(
            machine_tv_untested_producer_reason_with_override(None, false),
            Some("object acceptance descriptor has no producer Z3 provenance (schema v1); re-run accept-object to produce a v2 descriptor, or set MUMEI_ALLOW_UNTESTED_Z3=1".to_owned())
        );
        assert_eq!(
            machine_tv_untested_producer_reason_with_override(Some("4.12.1.0"), true),
            None
        );
        assert_eq!(
            machine_tv_untested_producer_reason_with_override(None, true),
            None
        );
    }

    #[test]
    fn untested_z3_override_requires_an_exact_supported_value() {
        for value in [None, Some(""), Some("0"), Some(" 1"), Some("yes")] {
            assert!(!allow_untested_z3_from(value), "{value:?}");
        }
        for value in [Some("1"), Some("true"), Some("TRUE")] {
            assert!(allow_untested_z3_from(value), "{value:?}");
        }
    }

    #[test]
    fn unknown_param_type_fails_closed() {
        // `string` is not the mumei string type (`Str` is): before the
        // fail-closed validation, the parameter silently minted at the
        // integer sort and the spec verified as an integer.
        let atom = parse_atom(
            r#"
atom misspelled(name: string) -> i64
  requires: true;
  ensures: result == 1;
  body: 1;
"#,
        );
        let module_env = ModuleEnv::new();
        let err = check_spec_satisfiability(&atom, &module_env).unwrap_err();
        assert_eq!(err.kind, "unknown_type");
        assert!(err.message.contains("'string'"));
        assert!(err.message.contains("param 'name'"));
    }

    #[test]
    fn unknown_type_without_clause_use_fails_closed() {
        // Even when no clause mentions the parameter, the integer fallthrough
        // must not silently verify the atom.
        let atom = parse_atom(
            r#"
atom misspelled_int(n: int) -> i64
  requires: n != 0;
  ensures: result == n;
  body: n;
"#,
        );
        let module_env = ModuleEnv::new();
        let err = check_spec_satisfiability(&atom, &module_env).unwrap_err();
        assert_eq!(err.kind, "unknown_type");
    }

    #[test]
    fn unknown_return_type_fails_closed() {
        let atom = parse_atom(
            r#"
atom bad_return(x: i64) -> boolean
  requires: true;
  ensures: result == x;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();
        let err = check_spec_satisfiability(&atom, &module_env).unwrap_err();
        assert_eq!(err.kind, "unknown_type");
        assert!(err.message.contains("return type"));
    }

    #[test]
    fn known_types_pass_validation() {
        for ty in [
            "i64", "i32", "u64", "u32", "usize", "isize", "f64", "f32", "bool", "Str", "String",
        ] {
            let atom = parse_atom(&format!(
                r#"
atom known(x: {ty}) -> i64
  requires: true;
  ensures: result == 1;
  body: 1;
"#,
            ));
            let module_env = ModuleEnv::new();
            let err = check_spec_satisfiability(&atom, &module_env);
            assert!(
                err.as_ref()
                    .err()
                    .map_or(true, |e| e.kind != "unknown_type"),
                "{ty} must be a known type, got: {err:?}"
            );
        }
    }

    #[test]
    fn atom_ref_function_types_pass_validation() {
        // std/iter.mm declares higher-order params as
        // `atom_ref(i64, i64) -> i64`; these never reach the integer
        // fallthrough and must stay valid.
        let atom = parse_atom(
            r#"
atom foldy(f: atom_ref(i64, i64) -> i64) -> i64
  requires: true;
  ensures: result == 1;
  body: 1;
"#,
        );
        let module_env = ModuleEnv::new();
        let err = check_spec_satisfiability(&atom, &module_env);
        assert!(
            err.as_ref()
                .err()
                .map_or(true, |e| e.kind != "unknown_type"),
            "atom_ref function types must stay valid, got: {err:?}"
        );
    }

    #[test]
    fn type_params_pass_validation() {
        let atom = parse_atom(
            r#"
atom identity<T>(x: T) -> T
  requires: true;
  ensures: result == x;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();
        assert!(type_name_is_known("T", &module_env, &atom.type_params));
        assert!(!type_name_is_known("T", &module_env, &[]));
    }

    #[test]
    fn array_of_unknown_element_fails_closed() {
        let module_env = ModuleEnv::new();
        assert!(type_name_is_known("[i64]", &module_env, &[]));
        assert!(!type_name_is_known("[string]", &module_env, &[]));
    }

    #[test]
    fn contradictory_requires_are_rejected() {
        let atom = parse_atom(
            r#"
atom impossible(x: i64) -> i64
  requires: x > 0 && x <= 0;
  ensures: true;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let err = check_spec_satisfiability(&atom, &module_env).unwrap_err();
        assert_eq!(err.kind, "requires_unsat");

        let result = SpecValidationResult::from_contradiction(&atom, &err);
        assert!(!result.is_satisfiable);
        assert_eq!(result.status, "unsatisfiable");
        assert!(result.contradiction_details.is_some());
    }

    #[test]
    fn traceability_env_metadata_reaches_full_coverage() {
        let atom = parse_atom(
            r#"
atom increment(x: i64) -> i64
  requires: x >= 0;
  ensures: result > x;
  body: x + 1;
"#,
        );
        std::env::set_var("MUMEI_TRACE_ID", "REQ-42");
        std::env::set_var(
            "MUMEI_SPEC_METADATA",
            r#"{"source":"forge_task","requirement_id":"REQ-42"}"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();
        std::env::remove_var("MUMEI_TRACE_ID");
        std::env::remove_var("MUMEI_SPEC_METADATA");

        assert!(result.is_satisfiable);
        assert!(result.contradiction_details.is_none());
        assert_eq!(result.trace_id.as_deref(), Some("REQ-42"));
        assert_eq!(result.traceability_hash.len(), 64);
        assert_eq!(result.traceability_coverage, 1.0);
    }

    #[test]
    fn unsupported_function_clause_is_skipped_without_failing_verification() {
        let atom = parse_atom(
            r#"
atom passthrough(x: i64) -> i64
  requires: x >= 0;
  ensures: result == x && is_hex_digit(x);
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable_with_skips");
        assert!(result.checked_requires);
        assert_eq!(result.checked_ensures, 1);
        let warning_prefix =
            "Skipped unsupported Z3 clause: ensures clause 'is_hex_digit(x)': Verification Error: Unknown function: is_hex_digit";
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|diag| diag.starts_with(warning_prefix))
                .count(),
            1,
            "expected skipped-clause warning exactly once in diagnostics: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn malformed_quantifier_clause_is_skipped_without_failing_verification() {
        let atom = parse_atom(
            r#"
atom passthrough_with_quantifier(x: i64) -> i64
  requires: x >= 0;
  ensures: result == x && forall(i, 0, x);
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable_with_skips");
        assert!(result.checked_requires);
        assert_eq!(result.checked_ensures, 1);
        let warning_prefix = "Skipped unsupported Z3 clause: ensures clause 'forall(i, 0, x)': Verification Error: forall() requires exactly 4 arguments: (var, start, end, condition)";
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|diag| diag.starts_with(warning_prefix))
                .count(),
            1,
            "expected skipped-clause warning exactly once in diagnostics: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn symbolic_exponent_clause_is_skipped_without_failing_verification() {
        let atom = parse_atom(
            r#"
atom passthrough_pow(x: i64, y: i64) -> i64
  requires: x >= 0;
  ensures: result == x**y && result == x;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable_with_skips");
        assert!(result.checked_requires);
        assert_eq!(result.checked_ensures, 1);
        let warning_prefix =
            "Skipped unsupported Z3 clause: ensures clause 'result == x ** y': Verification Error: Unsupported exponentiation: exponent must be a non-negative integer constant";
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|diag| diag.starts_with(warning_prefix))
                .count(),
            1,
            "expected skipped-clause warning exactly once in diagnostics: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn unsupported_clause_whitelist_includes_symbolic_exponent_errors() {
        let err = crate::verification::MumeiError::verification(
            "Unsupported exponentiation: exponent must be a non-negative integer constant",
        );

        assert!(is_unsupported_clause_error(&err));
    }

    #[test]
    fn strip_wrapping_parens_only_removes_enclosing_pairs() {
        assert_eq!(strip_wrapping_parens("(a == b)"), "a == b");
        assert_eq!(
            split_top_level_conjunctions("(a && b) || (c && d)"),
            vec!["(a && b) || (c && d)".to_string()]
        );
    }

    #[test]
    fn skipped_requires_clause_marks_requires_unchecked() {
        let atom = parse_atom(
            r#"
atom passthrough_requires(x: i64) -> i64
  requires: is_hex_digit(x);
  ensures: result == x;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable_with_skips");
        assert!(!result.checked_requires);
        assert_eq!(result.checked_ensures, 1);
        let warning_prefix =
            "Skipped unsupported Z3 clause: requires clause 'is_hex_digit(x)': Verification Error: Unknown function: is_hex_digit";
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|diag| diag.starts_with(warning_prefix))
                .count(),
            1,
            "expected skipped-clause warning exactly once in diagnostics: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn lowerable_clauses_keep_satisfiable_status() {
        let atom = parse_atom(
            r#"
atom passthrough_clean(x: i64) -> i64
  requires: x >= 0;
  ensures: result == x;
  body: x;
"#,
        );
        let module_env = ModuleEnv::new();

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable");
        assert!(result.checked_requires);
        assert_eq!(result.checked_ensures, 1);
    }

    #[test]
    fn bounded_nonnegative_product_proves_ensures_implication() {
        let source = include_str!("../../../benchmarks/arithmetic/nonlinear_polynomial.mm");
        let atom = crate::parser::parse_module(source)
            .into_iter()
            .find_map(|item| match item {
                crate::parser::Item::Atom(atom) if atom.name == "product_of_nonnegatives" => {
                    Some(atom)
                }
                _ => None,
            })
            .expect("benchmark should contain product_of_nonnegatives");

        let result = check_spec_satisfiability(&atom, &ModuleEnv::new()).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.ensures_implication_checks, 2);
        assert!(
            result
                .diagnostics
                .contains(&"ensures clause 1 implies clause 2 under requires".to_string()),
            "expected the product non-negativity implication to be proved: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn bounded_product_spec_validation_remains_satisfiable() {
        let atom = parse_atom(
            r#"
atom bounded_product(a: i64, b: i64) -> i64
  requires: a >= 0 && a <= 100 && b >= 0 && b <= 100;
  ensures: result >= 0;
  body: a * b;
"#,
        );
        let module_env = ModuleEnv::new();
        let tags = super::super::detect_logic_fragment_tags(&atom, &module_env);
        assert!(super::super::fragment::is_nlsat_first_candidate(&tags));

        let result = check_spec_satisfiability(&atom, &module_env).unwrap();

        assert!(result.is_satisfiable);
        assert_eq!(result.status, "satisfiable");
    }

    #[test]
    fn bounded_nonlinear_contradictory_requires_are_rejected() {
        let atom = parse_atom(
            r#"
atom impossible_product(a: i64, b: i64) -> i64
  requires: a >= 0 && a <= 10 && b >= 0 && b <= 10 && a * b > 100;
  ensures: true;
  body: a * b;
"#,
        );
        let module_env = ModuleEnv::new();
        let tags = super::super::detect_logic_fragment_tags(&atom, &module_env);
        assert!(super::super::fragment::is_nlsat_first_candidate(&tags));

        let err = check_spec_satisfiability(&atom, &module_env).unwrap_err();
        assert_eq!(err.kind, "requires_unsat");
    }

    #[test]
    fn unbounded_nonlinear_atom_does_not_select_nlsat_first_params() {
        let atom = parse_atom(
            r#"
atom unbounded_product(a: i64, b: i64) -> i64
  requires: a >= 0 && b >= 0;
  ensures: result == a * b;
  body: a * b;
"#,
        );
        let module_env = ModuleEnv::new();
        let tags = super::super::detect_logic_fragment_tags(&atom, &module_env);

        assert!(tags.iter().any(|tag| tag == "nonlinear_arithmetic"));
        assert!(!super::super::fragment::is_nlsat_first_candidate(&tags));
    }

    #[test]
    fn retry_result_is_accepted_only_when_unknown_becomes_unsat() {
        assert_eq!(
            accept_retry_result(SatResult::Unknown, SatResult::Unsat),
            SatResult::Unsat
        );
        assert_eq!(
            accept_retry_result(SatResult::Unknown, SatResult::Sat),
            SatResult::Unknown
        );
        assert_eq!(
            accept_retry_result(SatResult::Unknown, SatResult::Unknown),
            SatResult::Unknown
        );
        assert_eq!(
            accept_retry_result(SatResult::Sat, SatResult::Unsat),
            SatResult::Sat
        );
    }

    #[test]
    fn interrupted_solver_context_remains_usable() {
        use z3::ast::Ast;

        let cfg = z3::Config::new();
        let ctx = Context::new(&cfg);
        let solver = Solver::new(&ctx);
        let a = Int::new_const(&ctx, "interrupt_a");
        let b = Int::new_const(&ctx, "interrupt_b");
        let c = Int::new_const(&ctx, "interrupt_c");
        let n = Int::new_const(&ctx, "interrupt_n");
        let result = Int::new_const(&ctx, "interrupt_result");
        let lhs = &a * &a * &a + &b * &b * &b * &c;
        let rhs = &c * &c * &c * &a * &b + &n * &n * &n * &a;
        solver.assert(&a.gt(&Int::from_i64(&ctx, 0)));
        solver.assert(&b.gt(&Int::from_i64(&ctx, 0)));
        solver.assert(&c.gt(&Int::from_i64(&ctx, 0)));
        solver.assert(&n.gt(&Int::from_i64(&ctx, 2)));
        solver.assert(&n.lt(&Int::from_i64(&ctx, 10)));
        solver.assert(&result.ge(&Int::from_i64(&ctx, 0)));
        solver.assert(&lhs._eq(&rhs).not());
        solver.assert(&a.gt(&Int::from_i64(&ctx, 1)));
        solver.assert(&b.gt(&Int::from_i64(&ctx, 1)));
        solver.assert(&(&a * &b)._eq(&Int::from_i64(&ctx, 2_305_843_009_213_693_951)));

        assert_eq!(
            check_with_deadline(&solver, &ctx, &[], 1),
            SatResult::Unknown,
            "hard nonlinear check should be interrupted"
        );

        let recovery_solver = Solver::new(&ctx);
        recovery_solver.assert(&Int::from_i64(&ctx, 0)._eq(&Int::from_i64(&ctx, 1)));
        assert_eq!(
            check_with_deadline(&recovery_solver, &ctx, &[], 1000),
            SatResult::Unsat,
            "the context should remain usable after an interrupt"
        );
    }

    #[test]
    fn hard_nonlinear_spec_validation_respects_timeout() {
        // Guards the pre-#523 escalation_candidate_diagnostic_carries_reason hang;
        // Z3 versions below 4.14 ignore the interrupt used by this regression.
        const HARD_NONLINEAR_CHECK_COUNT: usize = 6;
        const HARD_NONLINEAR_REGRESSION_BOUND_SECS: u64 = 5;
        let (major, minor, build, revision) = linked_z3_version();
        if !solver_timeout_is_hard() {
            eprintln!(
                "skipping hard nonlinear timeout regression on Z3 {major}.{minor}.{build}.{revision}: \
                 Z3 < 4.14 ignores ContextHandle::interrupt"
            );
            return;
        }

        let atom = parse_atom(
            r#"
atom hard_nonlinear(a: i64, b: i64, c: i64, n: i64) -> i64
  requires: a > 0 && b > 0 && c > 0 && n > 2 && n < 10;
  ensures: result >= 0 && a * a * a + b * b * b * c != c * c * c * a * b + n * n * n * a;
  body: a + b + c;
"#,
        );
        let started = Instant::now();
        let result =
            check_spec_satisfiability_with_timeout(&atom, &ModuleEnv::new(), None, false, false, 1);
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_secs(HARD_NONLINEAR_REGRESSION_BOUND_SECS),
            "hard nonlinear spec validation exceeded the timeout bound for the \
             pre-#523 escalation_candidate_diagnostic_carries_reason hang: {:?} \
             (observed across {HARD_NONLINEAR_CHECK_COUNT} sequential checks; bound: {}s)",
            elapsed,
            HARD_NONLINEAR_REGRESSION_BOUND_SECS
        );
        assert!(
            result.is_ok(),
            "an interrupted nonlinear check should not report a contradiction: {result:?}"
        );
    }
}
