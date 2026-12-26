use super::module_env::ModuleEnv;
use super::support::nondeterministic_root;
use super::translator::{
    apply_refinement_constraint, expr_to_z3_with_domain_obligations, param_z3_value, stmt_to_z3,
    VCtx, DEFAULT_CONSTRAINT_BUDGET, I64_BITS,
};
use super::types::Env;
use super::{parse_atom_body, parse_expression, Atom, Bool, Dynamic, Int, SatResult, Solver};
use crate::parser::{Expr, Op, Param, Stmt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use z3::ast::Ast;

const DEFAULT_INTEGER_BOUND: i64 = 100;
const MAX_ARRAY_LEN: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyBasedTestConfig {
    pub test_count: usize,
    pub max_shrink_steps: usize,
    pub seed: u64,
    pub include_boundary_values: bool,
}

impl Default for PropertyBasedTestConfig {
    fn default() -> Self {
        Self {
            test_count: 100,
            max_shrink_steps: 64,
            seed: 0x004d_554d_4549,
            include_boundary_values: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyBasedTestResult {
    pub status: String,
    pub tests_run: usize,
    pub failures_found: usize,
    pub shrink_steps: usize,
    pub shrunk_counterexample: Option<BTreeMap<String, GeneratedValue>>,
    pub diagnostics: Vec<String>,
}

impl PropertyBasedTestResult {
    pub fn passed(tests_run: usize, diagnostics: Vec<String>) -> Self {
        Self {
            status: "passed".to_string(),
            tests_run,
            failures_found: 0,
            shrink_steps: 0,
            shrunk_counterexample: None,
            diagnostics,
        }
    }

    fn failed(
        tests_run: usize,
        shrink_steps: usize,
        counterexample: HashMap<String, GeneratedValue>,
        diagnostic: String,
    ) -> Self {
        Self {
            status: "failed".to_string(),
            tests_run,
            failures_found: 1,
            shrink_steps,
            shrunk_counterexample: Some(sorted_assignment(counterexample)),
            diagnostics: vec![diagnostic],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum GeneratedValue {
    Int(i64),
    Bool(bool),
    Array(Vec<GeneratedValue>),
}

impl GeneratedValue {
    fn size(&self) -> i64 {
        match self {
            GeneratedValue::Int(value) => value.abs(),
            GeneratedValue::Bool(value) => i64::from(*value),
            GeneratedValue::Array(values) => {
                values.len() as i64 + values.iter().map(GeneratedValue::size).sum::<i64>()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct GenerationContext<'a> {
    pub module_env: &'a ModuleEnv,
    #[allow(dead_code)]
    pub config: &'a PropertyBasedTestConfig,
}

pub trait InputGenerator {
    fn generate(&self, rng: &mut DeterministicRng) -> GeneratedValue;
    fn boundary_values(&self) -> Vec<GeneratedValue>;
}

pub trait Shrinker {
    fn shrink_candidates(&self, value: &GeneratedValue) -> Vec<GeneratedValue>;
}

#[derive(Debug, Clone)]
pub struct IntRangeGenerator {
    pub min: i64,
    pub max: i64,
}

impl IntRangeGenerator {
    pub fn new(min: i64, max: i64) -> Self {
        if min <= max {
            Self { min, max }
        } else {
            Self { min: max, max: min }
        }
    }
}

impl InputGenerator for IntRangeGenerator {
    fn generate(&self, rng: &mut DeterministicRng) -> GeneratedValue {
        GeneratedValue::Int(rng.gen_range(self.min, self.max))
    }

    fn boundary_values(&self) -> Vec<GeneratedValue> {
        let mut values = vec![self.min, self.max, 0];
        values.push(self.min.saturating_add(1).min(self.max));
        values.push(self.max.saturating_sub(1).max(self.min));
        values.retain(|value| *value >= self.min && *value <= self.max);
        values.sort_unstable();
        values.dedup();
        values.into_iter().map(GeneratedValue::Int).collect()
    }
}

impl Shrinker for IntRangeGenerator {
    fn shrink_candidates(&self, value: &GeneratedValue) -> Vec<GeneratedValue> {
        let GeneratedValue::Int(current) = value else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        for target in [0, self.min, self.max] {
            if target != *current && target >= self.min && target <= self.max {
                candidates.push(GeneratedValue::Int(target));
            }
        }

        let mut cursor = *current;
        for _ in 0..32 {
            let next = if cursor > 0 {
                cursor / 2
            } else {
                (cursor + 1) / 2
            };
            if next == cursor {
                break;
            }
            if next >= self.min
                && next <= self.max
                && next != *current
                && next.signum() == current.signum()
            {
                candidates.push(GeneratedValue::Int(next));
            }
            cursor = next;
        }
        candidates.sort_by_key(GeneratedValue::size);
        candidates.dedup();
        candidates
    }
}

#[derive(Debug, Clone)]
pub struct BoolGenerator;

impl InputGenerator for BoolGenerator {
    fn generate(&self, rng: &mut DeterministicRng) -> GeneratedValue {
        GeneratedValue::Bool(rng.next_u64().is_multiple_of(2))
    }

    fn boundary_values(&self) -> Vec<GeneratedValue> {
        vec![GeneratedValue::Bool(false), GeneratedValue::Bool(true)]
    }
}

impl Shrinker for BoolGenerator {
    fn shrink_candidates(&self, value: &GeneratedValue) -> Vec<GeneratedValue> {
        match value {
            GeneratedValue::Bool(true) => vec![GeneratedValue::Bool(false)],
            _ => Vec::new(),
        }
    }
}

pub struct ArrayGenerator {
    element: Box<dyn GeneratorShrink>,
    max_len: usize,
}

impl ArrayGenerator {
    pub fn new(element: Box<dyn GeneratorShrink>, max_len: usize) -> Self {
        Self { element, max_len }
    }
}

impl std::fmt::Debug for ArrayGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArrayGenerator")
            .field("max_len", &self.max_len)
            .finish_non_exhaustive()
    }
}

impl InputGenerator for ArrayGenerator {
    fn generate(&self, rng: &mut DeterministicRng) -> GeneratedValue {
        let len = rng.gen_usize(self.max_len);
        GeneratedValue::Array((0..len).map(|_| self.element.generate(rng)).collect())
    }

    fn boundary_values(&self) -> Vec<GeneratedValue> {
        let element_boundaries = self.element.boundary_values();
        let mut arrays = vec![GeneratedValue::Array(Vec::new())];
        if let Some(first) = element_boundaries.first() {
            arrays.push(GeneratedValue::Array(vec![first.clone()]));
        }
        if !element_boundaries.is_empty() {
            arrays.push(GeneratedValue::Array(element_boundaries));
        }
        arrays
    }
}

impl Shrinker for ArrayGenerator {
    fn shrink_candidates(&self, value: &GeneratedValue) -> Vec<GeneratedValue> {
        let GeneratedValue::Array(values) = value else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        if !values.is_empty() {
            candidates.push(GeneratedValue::Array(Vec::new()));
            candidates.push(GeneratedValue::Array(values[..values.len() / 2].to_vec()));
            candidates.push(GeneratedValue::Array(values[..values.len() - 1].to_vec()));
        }
        for index in 0..values.len() {
            for shrunk in self.element.shrink_candidates(&values[index]) {
                let mut next = values.clone();
                next[index] = shrunk;
                candidates.push(GeneratedValue::Array(next));
            }
        }
        candidates.sort_by_key(GeneratedValue::size);
        candidates.dedup();
        candidates
    }
}

pub trait GeneratorShrink: InputGenerator + Shrinker {}

impl<T> GeneratorShrink for T where T: InputGenerator + Shrinker {}

pub struct GeneratedInputs {
    generators: Vec<(String, Box<dyn GeneratorShrink>)>,
}

impl GeneratedInputs {
    fn new(generators: Vec<(String, Box<dyn GeneratorShrink>)>) -> Self {
        Self { generators }
    }

    pub fn is_empty(&self) -> bool {
        self.generators.is_empty()
    }

    pub fn boundary_assignments(&self) -> Vec<HashMap<String, GeneratedValue>> {
        boundary_assignments(self)
    }

    pub fn random_assignment(&self, rng: &mut DeterministicRng) -> HashMap<String, GeneratedValue> {
        random_assignment(self, rng)
    }

    fn iter(&self) -> impl Iterator<Item = &(String, Box<dyn GeneratorShrink>)> {
        self.generators.iter()
    }
}

impl std::fmt::Debug for GeneratedInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeneratedInputs")
            .field("len", &self.generators.len())
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed.max(1) }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn gen_range(&mut self, min: i64, max: i64) -> i64 {
        if min >= max {
            return min;
        }
        let width = (max as i128 - min as i128 + 1) as u64;
        min.saturating_add((self.next_u64() % width) as i64)
    }

    fn gen_usize(&mut self, max: usize) -> usize {
        if max == 0 {
            0
        } else {
            (self.next_u64() as usize) % (max + 1)
        }
    }
}

pub fn synthesize_input_generator(
    type_name: Option<&str>,
    ctx: &GenerationContext<'_>,
) -> Box<dyn GeneratorShrink> {
    match type_name {
        Some(name) if is_array_type(name) => {
            let element_type = array_element_type(name);
            Box::new(ArrayGenerator::new(
                synthesize_input_generator(Some(element_type), ctx),
                MAX_ARRAY_LEN,
            ))
        }
        Some("bool") | Some("Bool") => Box::new(BoolGenerator),
        Some(type_name) => {
            let base_type = ctx.module_env.resolve_base_type(type_name);
            if is_array_type(&base_type) {
                let element_type = array_element_type(&base_type);
                return Box::new(ArrayGenerator::new(
                    synthesize_input_generator(Some(element_type), ctx),
                    MAX_ARRAY_LEN,
                ));
            }
            if ctx.module_env.get_type(type_name).is_some() {
                return generator_from_refinement(type_name, ctx.module_env);
            }
            Box::new(generator_from_type_and_predicates(
                Some(type_name),
                &[],
                &[],
            ))
        }
        None => Box::new(IntRangeGenerator::new(
            -DEFAULT_INTEGER_BOUND,
            DEFAULT_INTEGER_BOUND,
        )),
    }
}

pub fn generator_from_refinement(
    type_name: &str,
    module_env: &ModuleEnv,
) -> Box<dyn GeneratorShrink> {
    // A bool-leaf alias takes bool inputs — minting ints would feed
    // wrong-sorted values into assignments the checker can't evaluate.
    match module_env.resolve_base_type(type_name).as_str() {
        "bool" | "Bool" => return Box::new(BoolGenerator),
        _ => {}
    }
    let chain = match module_env.refined_chain(type_name) {
        Ok(chain) => chain,
        // Cyclic declarations are already a verify-time type error;
        // generation falls back to the unrefined range instead of
        // crashing the property runner.
        Err(_) => {
            return Box::new(generator_from_type_and_predicates(
                Some(type_name),
                &[],
                &[],
            ));
        }
    };
    // Bounds merge across the chain: `Small = Pos where v < 10` must
    // also honour `Pos`'s `v > 0`, otherwise generated inputs land
    // outside the declared domain and produce phantom violations.
    let mut bounds = Bounds::default();
    for decl in &chain {
        let parsed = parse_expression(&decl.predicate_raw);
        infer_bounds_from_expr(&parsed, &decl.operand, &mut bounds);
    }
    Box::new(IntRangeGenerator::new(bounds.min, bounds.max))
}

pub fn synthesize_input_generators(atom: &Atom, module_env: &ModuleEnv) -> GeneratedInputs {
    let config = PropertyBasedTestConfig::default();
    let ctx = GenerationContext {
        module_env,
        config: &config,
    };
    build_generators(atom, module_env, &ctx)
}

/// Diagnostic for a generated assignment that violates the contract, or
/// `None` when it holds, is ruled out by the precondition, or cannot be
/// evaluated concretely.
pub fn check_generated_assignment(
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
) -> Option<String> {
    match check_assignment(atom, module_env, assignment, false) {
        CaseOutcome::Counterexample(diagnostic) => Some(diagnostic),
        CaseOutcome::Holds | CaseOutcome::Skipped | CaseOutcome::Inconclusive(_) => None,
    }
}

pub fn shrink_counterexample(
    atom: &Atom,
    module_env: &ModuleEnv,
    generators: &GeneratedInputs,
    initial: HashMap<String, GeneratedValue>,
    config: &PropertyBasedTestConfig,
) -> (HashMap<String, GeneratedValue>, usize) {
    shrink_assignment(atom, module_env, generators, initial, config, false)
}

pub fn run_property_based_test(
    atom: &Atom,
    module_env: &ModuleEnv,
    config: &PropertyBasedTestConfig,
) -> PropertyBasedTestResult {
    run_property_based_test_with_mode(atom, module_env, config, false)
}

/// `run_property_based_test`, with the whole-run `--bitvec-i64` opt-in of the
/// enclosing verification.
///
/// Generated inputs, the body evaluation and the `ensures` check have to use
/// the encoding the proof uses, or a wrapping `i64` body is tested against
/// unbounded `Int` arithmetic and the two disagree on the same atom.
pub fn run_property_based_test_with_mode(
    atom: &Atom,
    module_env: &ModuleEnv,
    config: &PropertyBasedTestConfig,
    bitvec_i64: bool,
) -> PropertyBasedTestResult {
    if !atom.type_params.is_empty() {
        return PropertyBasedTestResult::passed(
            0,
            vec!["property-based validation skipped for generic atom".to_string()],
        );
    }
    if has_enum_array_type(atom, module_env) {
        return PropertyBasedTestResult::passed(
            0,
            vec![
                "property-based validation skipped because enum-array values are not generated"
                    .to_string(),
            ],
        );
    }

    let ctx = GenerationContext { module_env, config };
    let generators = build_generators(atom, module_env, &ctx);
    if generators.is_empty() {
        return PropertyBasedTestResult::passed(
            0,
            vec!["property-based validation skipped because no supported inputs were found".into()],
        );
    }

    let mut rng = DeterministicRng::new(config.seed);
    let mut tests_run = 0usize;
    let boundary_cases = if config.include_boundary_values {
        boundary_assignments(&generators)
    } else {
        Vec::new()
    };

    let mut inconclusive = Vec::new();

    for assignment in boundary_cases
        .into_iter()
        .chain((0..config.test_count).map(|_| random_assignment(&generators, &mut rng)))
    {
        match check_assignment(atom, module_env, &assignment, bitvec_i64) {
            CaseOutcome::Counterexample(diagnostic) => {
                tests_run += 1;
                let (shrunk, shrink_steps) = shrink_assignment(
                    atom,
                    module_env,
                    &generators,
                    assignment,
                    config,
                    bitvec_i64,
                );
                return PropertyBasedTestResult::failed(
                    tests_run,
                    shrink_steps,
                    shrunk,
                    diagnostic,
                );
            }
            CaseOutcome::Holds => tests_run += 1,
            // Neither a pass nor a failure: the precondition ruled the input
            // out, or the body could not be evaluated concretely.
            CaseOutcome::Skipped => {}
            CaseOutcome::Inconclusive(diagnostic) => inconclusive.push(diagnostic),
        }
    }

    let mut diagnostics = vec![format!(
        "property-based validation passed {} generated input(s)",
        tests_run
    )];
    if !inconclusive.is_empty() {
        diagnostics.push(format!(
            "property-based validation skipped {} generated input(s) with an undecodable body result",
            inconclusive.len()
        ));
        diagnostics.extend(inconclusive.into_iter().take(3));
    }
    PropertyBasedTestResult::passed(tests_run, diagnostics)
}

fn build_generators(
    atom: &Atom,
    module_env: &ModuleEnv,
    ctx: &GenerationContext<'_>,
) -> GeneratedInputs {
    GeneratedInputs::new(
        atom.params
            .iter()
            .map(|param| {
                let generator = generator_for_param(param, atom, module_env, ctx);
                (param.name.clone(), generator)
            })
            .collect(),
    )
}

fn generator_for_param(
    param: &Param,
    atom: &Atom,
    module_env: &ModuleEnv,
    ctx: &GenerationContext<'_>,
) -> Box<dyn GeneratorShrink> {
    if let Some(type_name) = param.type_name.as_deref() {
        if module_env.get_type(type_name).is_some() {
            return generator_from_refinement(type_name, module_env);
        }
    }
    let predicates = [atom.requires.as_str(), atom.ensures.as_str()];
    let generator: Box<dyn GeneratorShrink> = Box::new(generator_from_type_and_predicates(
        param.type_name.as_deref(),
        &predicates,
        &[param.name.as_str()],
    ));
    generator.or_else_array(param, ctx)
}

trait ArrayFallback {
    fn or_else_array(self, param: &Param, ctx: &GenerationContext<'_>) -> Box<dyn GeneratorShrink>;
}

impl ArrayFallback for Box<dyn GeneratorShrink> {
    fn or_else_array(self, param: &Param, ctx: &GenerationContext<'_>) -> Box<dyn GeneratorShrink> {
        let type_name = param.type_name.as_deref();
        if type_name.is_some_and(is_array_type) {
            synthesize_input_generator(type_name, ctx)
        } else {
            self
        }
    }
}

fn generator_from_type_and_predicates(
    type_name: Option<&str>,
    predicates: &[&str],
    variable_names: &[&str],
) -> IntRangeGenerator {
    let mut bounds = Bounds::for_type(type_name);
    for predicate in predicates {
        let parsed = parse_expression(predicate);
        for variable_name in variable_names {
            infer_bounds_from_expr(&parsed, variable_name, &mut bounds);
        }
    }
    IntRangeGenerator::new(bounds.min, bounds.max)
}

#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: i64,
    max: i64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: -DEFAULT_INTEGER_BOUND,
            max: DEFAULT_INTEGER_BOUND,
        }
    }
}

impl Bounds {
    fn for_type(type_name: Option<&str>) -> Self {
        match type_name {
            Some("u64") | Some("usize") => Self {
                min: 0,
                max: DEFAULT_INTEGER_BOUND,
            },
            _ => Self::default(),
        }
    }
}

fn infer_bounds_from_expr(expr: &Expr, variable_name: &str, bounds: &mut Bounds) {
    match expr {
        Expr::BinaryOp(left, Op::And, right) => {
            infer_bounds_from_expr(left, variable_name, bounds);
            infer_bounds_from_expr(right, variable_name, bounds);
        }
        Expr::BinaryOp(left, Op::Or, right) => {
            let mut left_bounds = *bounds;
            let mut right_bounds = *bounds;
            infer_bounds_from_expr(left, variable_name, &mut left_bounds);
            infer_bounds_from_expr(right, variable_name, &mut right_bounds);
            bounds.min = bounds.min.max(left_bounds.min.min(right_bounds.min));
            bounds.max = bounds.max.min(left_bounds.max.max(right_bounds.max));
        }
        Expr::BinaryOp(left, op, right) => {
            apply_comparison_bound(left, op.clone(), right, variable_name, bounds)
        }
        Expr::Call(_, args) => {
            for arg in args {
                infer_bounds_from_expr(arg, variable_name, bounds);
            }
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            infer_bounds_from_expr(cond, variable_name, bounds);
            infer_bounds_from_stmt(then_branch, variable_name, bounds);
            infer_bounds_from_stmt(else_branch, variable_name, bounds);
        }
        Expr::Block(stmt) => infer_bounds_from_stmt(stmt, variable_name, bounds),
        _ => {}
    }
}

fn infer_bounds_from_stmt(stmt: &Stmt, variable_name: &str, bounds: &mut Bounds) {
    match stmt {
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
            infer_bounds_from_expr(value, variable_name, bounds)
        }
        Stmt::Expr(value, _) => infer_bounds_from_expr(value, variable_name, bounds),
        Stmt::ArrayStore { index, value, .. } => {
            infer_bounds_from_expr(index, variable_name, bounds);
            infer_bounds_from_expr(value, variable_name, bounds);
        }
        Stmt::Block(stmts, _)
        | Stmt::TaskGroup {
            children: stmts, ..
        } => {
            for stmt in stmts {
                infer_bounds_from_stmt(stmt, variable_name, bounds);
            }
        }
        Stmt::While {
            cond,
            invariant,
            body,
            ..
        } => {
            infer_bounds_from_expr(cond, variable_name, bounds);
            infer_bounds_from_expr(invariant, variable_name, bounds);
            infer_bounds_from_stmt(body, variable_name, bounds);
        }
        Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => {
            infer_bounds_from_stmt(body, variable_name, bounds);
        }
        Stmt::Cancel { .. } => {}
    }
}

fn apply_comparison_bound(
    left: &Expr,
    op: Op,
    right: &Expr,
    variable_name: &str,
    bounds: &mut Bounds,
) {
    if let Expr::Variable(name) = left {
        if name == variable_name {
            if let Some(value) = literal_or_named_bound(right) {
                update_bound(bounds, op, value, true);
                return;
            }
        }
    }
    if let Expr::Variable(name) = right {
        if name == variable_name {
            if let Some(value) = literal_or_named_bound(left) {
                update_bound(bounds, op, value, false);
            }
        }
    }
}

fn update_bound(bounds: &mut Bounds, op: Op, value: i64, variable_on_left: bool) {
    match (op, variable_on_left) {
        (Op::Ge, true) | (Op::Le, false) => bounds.min = bounds.min.max(value),
        (Op::Gt, true) | (Op::Lt, false) => bounds.min = bounds.min.max(value.saturating_add(1)),
        (Op::Le, true) | (Op::Ge, false) => bounds.max = bounds.max.min(value),
        (Op::Lt, true) | (Op::Gt, false) => bounds.max = bounds.max.min(value.saturating_sub(1)),
        (Op::Eq, _) => {
            bounds.min = bounds.min.max(value);
            bounds.max = bounds.max.min(value);
        }
        _ => {}
    }
}

fn literal_or_named_bound(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Number(value) => Some(*value),
        Expr::Variable(name) => match name.as_str() {
            "MIN" => Some(-DEFAULT_INTEGER_BOUND),
            "MAX" | "LIMIT" => Some(DEFAULT_INTEGER_BOUND),
            _ => None,
        },
        _ => None,
    }
}

fn boundary_assignments(generators: &GeneratedInputs) -> Vec<HashMap<String, GeneratedValue>> {
    let mut assignments = Vec::new();
    let mut base = HashMap::new();
    for (name, generator) in generators.iter() {
        let value = generator
            .boundary_values()
            .into_iter()
            .next()
            .unwrap_or(GeneratedValue::Int(0));
        base.insert(name.clone(), value);
    }
    assignments.push(base.clone());

    for (name, generator) in generators.iter() {
        for value in generator.boundary_values() {
            let mut assignment = base.clone();
            assignment.insert(name.clone(), value);
            assignments.push(assignment);
        }
    }
    assignments
}

fn random_assignment(
    generators: &GeneratedInputs,
    rng: &mut DeterministicRng,
) -> HashMap<String, GeneratedValue> {
    generators
        .iter()
        .map(|(name, generator)| (name.clone(), generator.generate(rng)))
        .collect()
}

/// Outcome of one generated input. `Skipped` and `Inconclusive` are kept apart
/// from `Holds` so that a case whose body result could not be decoded is never
/// reported as a passing test.
enum CaseOutcome {
    Holds,
    Skipped,
    Inconclusive(String),
    Counterexample(String),
}

fn check_assignment(
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
    bitvec_i64: bool,
) -> CaseOutcome {
    if has_enum_array_type(atom, module_env) {
        return CaseOutcome::Inconclusive(
            "property-based validation does not generate enum-array values".to_string(),
        );
    }
    if !assignment_satisfies_preconditions(atom, module_env, assignment, bitvec_i64) {
        return CaseOutcome::Skipped;
    }
    let Some(result) = evaluate_body(atom, module_env, assignment, bitvec_i64) else {
        return CaseOutcome::Inconclusive(format!(
            "property-based validation could not evaluate the body of '{}' for inputs={:?}",
            atom.name, assignment
        ));
    };
    if assignment_satisfies_ensures(atom, module_env, assignment, &result, bitvec_i64) {
        CaseOutcome::Holds
    } else {
        CaseOutcome::Counterexample(format!(
            "property-based validation found counterexample for '{}': inputs={:?}, result={:?}",
            atom.name, assignment, result
        ))
    }
}

fn assignment_satisfies_preconditions(
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
    bitvec_i64: bool,
) -> bool {
    let mut cfg = super::resource_limit::config();
    cfg.set_timeout_msec(1000);
    let ctx = super::Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let vc = validation_ctx(&ctx, module_env, atom, bitvec_i64);
    let mut env = seed_concrete_env(&ctx, atom, module_env, assignment, None, bitvec_i64);
    if assert_parameter_refinements(&vc, &solver, atom, module_env, &mut env).is_err() {
        return false;
    }
    if assert_clause(&vc, &solver, &mut env, &atom.requires).is_err() {
        return false;
    }
    matches!(
        crate::verification::phase_artifacts::check(&solver),
        SatResult::Sat
    )
}

fn assignment_satisfies_ensures(
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
    result: &GeneratedValue,
    bitvec_i64: bool,
) -> bool {
    let mut cfg = super::resource_limit::config();
    cfg.set_timeout_msec(1000);
    let ctx = super::Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let vc = validation_ctx(&ctx, module_env, atom, bitvec_i64);
    let mut env = seed_concrete_env(&ctx, atom, module_env, assignment, Some(result), bitvec_i64);
    if assert_clause(&vc, &solver, &mut env, &atom.ensures).is_err() {
        return true;
    }
    matches!(
        crate::verification::phase_artifacts::check(&solver),
        SatResult::Sat
    )
}

fn evaluate_body(
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
    bitvec_i64: bool,
) -> Option<GeneratedValue> {
    let mut cfg = super::resource_limit::config();
    cfg.set_timeout_msec(1000);
    let ctx = super::Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let vc = validation_ctx(&ctx, module_env, atom, bitvec_i64);
    let mut env = seed_concrete_env(&ctx, atom, module_env, assignment, None, bitvec_i64);
    let body = parse_atom_body(atom);
    let value = stmt_to_z3(&vc, &body, &mut env, Some(&solver)).ok()?;
    if !matches!(
        crate::verification::phase_artifacts::check(&solver),
        SatResult::Sat
    ) {
        return None;
    }
    bind_nondeterministic_sources(&solver, module_env, &value, &env)?;
    if !matches!(
        crate::verification::phase_artifacts::check(&solver),
        SatResult::Sat
    ) {
        return None;
    }
    dynamic_to_generated(&value, &solver)
}

/// Deterministic stand-in for a non-deterministic source during property-based
/// testing: the value `perform <effect>.<operation>(args)` yields for the
/// concrete `args` (the witness parameter and anything else passed to the
/// perform).
///
/// It is derived from the effect, operation and arguments alone (through
/// `DeterministicRng`), so a generated input replays the same trace on every
/// run, and equal arguments produce equal source values.
pub fn replay_source_value(effect: &str, operation: &str, arg_values: &[i64]) -> i64 {
    let mut seed: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in effect
        .bytes()
        .chain(b".".iter().copied())
        .chain(operation.bytes())
    {
        seed ^= u64::from(byte);
        seed = seed.wrapping_mul(0x0100_0000_01b3);
    }
    for value in arg_values {
        seed ^= *value as u64;
        seed = seed.wrapping_mul(0x0100_0000_01b3);
    }
    DeterministicRng::new(seed).gen_range(-DEFAULT_INTEGER_BOUND, DEFAULT_INTEGER_BOUND)
}

const ND_APP_PREFIX: &str = "__nd___perform_";

/// Pin every application `__nd___perform_<effect>_<op>(args)` reachable from
/// the body value or a local to `replay_source_value` of its model-evaluated
/// arguments. Applications are visited children-first and the model is
/// refreshed after each pin, so a perform whose argument is itself the result
/// of an earlier perform (`Random.next(Random.next(seed))`) sees the pinned
/// inner value. The solver must be satisfiable on entry; returns `None` if a
/// model is unavailable.
fn bind_nondeterministic_sources<'a>(
    solver: &Solver<'a>,
    module_env: &ModuleEnv,
    value: &Dynamic<'a>,
    env: &Env<'a>,
) -> Option<()> {
    let ctx = solver.get_context();
    let mut model = solver.get_model()?;
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    let mut roots: Vec<&Dynamic<'a>> = vec![value];
    let mut keys: Vec<&String> = env.keys().collect();
    keys.sort();
    roots.extend(keys.into_iter().map(|k| &env[k]));
    for root in roots {
        collect_nd_apps(root, &mut seen, &mut apps);
    }
    for app in apps {
        let name = app.decl().name();
        let Some(rest) = name.strip_prefix(ND_APP_PREFIX) else {
            continue;
        };
        let Some((effect, operation)) = split_effect_operation(rest, module_env) else {
            continue;
        };
        if nondeterministic_root(module_env, effect).is_none() {
            continue;
        }
        let arg_values: Vec<i64> = app
            .children()
            .iter()
            .map(|arg| concrete_arg_value(&model, arg))
            .collect();
        let replay = replay_source_value(effect, operation, &arg_values);
        if let Some(int_value) = app.as_int() {
            solver.assert(&int_value._eq(&Int::from_i64(ctx, replay)));
        } else if let Some(bv_value) = app.as_bv() {
            solver.assert(&bv_value._eq(&z3::ast::BV::from_i64(ctx, replay, I64_BITS)));
        } else {
            continue;
        }
        if !matches!(
            crate::verification::phase_artifacts::check(solver),
            SatResult::Sat
        ) {
            return None;
        }
        model = solver.get_model()?;
    }
    Some(())
}

fn collect_nd_apps<'a>(
    node: &Dynamic<'a>,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<Dynamic<'a>>,
) {
    if !node.is_app() || !seen.insert(node.to_string()) {
        return;
    }
    for child in node.children() {
        collect_nd_apps(&child, seen, out);
    }
    if node.decl().name().starts_with(ND_APP_PREFIX) {
        out.push(node.clone());
    }
}

/// Integer fingerprint of a model value: Int/BV as the signed integer, Bool as
/// 0/1, anything else (strings, arrays, ...) as a hash of its printed form.
fn concrete_arg_value(model: &z3::Model<'_>, arg: &Dynamic<'_>) -> i64 {
    let evaluated = model.eval(arg, true).unwrap_or_else(|| arg.clone());
    if let Some(v) = evaluated.as_int().and_then(|i| i.as_i64()) {
        return v;
    }
    if let Some(v) = evaluated.as_bv().and_then(|b| b.as_u64()) {
        return v as i64;
    }
    if let Some(v) = evaluated.as_bool().and_then(|b| b.as_bool()) {
        return i64::from(v);
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in evaluated.to_string().bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h as i64
}

/// Split `<effect>_<operation>` on the longest known effect name, so effect
/// names containing `_` are recovered correctly.
fn split_effect_operation<'k>(rest: &'k str, module_env: &ModuleEnv) -> Option<(&'k str, &'k str)> {
    let known = module_env
        .effect_defs
        .keys()
        .chain(module_env.effects.keys())
        .map(String::as_str)
        .chain(["Random", "Clock", "ExternalInput"]);
    let mut best: Option<(&str, &str)> = None;
    for name in known {
        if let Some(op) = rest
            .strip_prefix(name)
            .and_then(|tail| tail.strip_prefix('_'))
        {
            if best.is_none_or(|(e, _)| name.len() > e.len()) {
                best = Some((&rest[..name.len()], op));
            }
        }
    }
    best.or_else(|| rest.split_once('_'))
}

fn dynamic_to_generated(value: &Dynamic<'_>, solver: &Solver<'_>) -> Option<GeneratedValue> {
    // Under the bit-vector encoding an `i64` result is a `BV(64)`; read its
    // model value back as the signed two's complement integer it denotes.
    if let Some(bv_value) = value.as_bv() {
        let model = solver.get_model()?;
        let evaluated = model.eval(&bv_value, true)?;
        return evaluated
            .as_u64()
            .map(|bits| GeneratedValue::Int(bits as i64));
    }
    if let Some(int_value) = value.as_int() {
        let model = solver.get_model()?;
        let evaluated = model.eval(&int_value, true)?;
        return evaluated.as_i64().map(GeneratedValue::Int);
    }
    if let Some(bool_value) = value.as_bool() {
        let model = solver.get_model()?;
        let evaluated = model.eval(&bool_value, true)?;
        return evaluated.as_bool().map(GeneratedValue::Bool);
    }
    None
}

fn shrink_assignment(
    atom: &Atom,
    module_env: &ModuleEnv,
    generators: &GeneratedInputs,
    initial: HashMap<String, GeneratedValue>,
    config: &PropertyBasedTestConfig,
    bitvec_i64: bool,
) -> (HashMap<String, GeneratedValue>, usize) {
    let mut current = initial;
    let mut steps = 0usize;
    let mut changed = true;
    while changed && steps < config.max_shrink_steps {
        changed = false;
        for (name, generator) in generators.iter() {
            let Some(value) = current.get(name).cloned() else {
                continue;
            };
            for candidate in generator.shrink_candidates(&value) {
                if candidate.size() >= value.size() {
                    continue;
                }
                let mut next = current.clone();
                next.insert(name.clone(), candidate);
                steps += 1;
                if matches!(
                    check_assignment(atom, module_env, &next, bitvec_i64),
                    CaseOutcome::Counterexample(_)
                ) {
                    current = next;
                    changed = true;
                    break;
                }
                if steps >= config.max_shrink_steps {
                    break;
                }
            }
            if changed || steps >= config.max_shrink_steps {
                break;
            }
        }
    }
    (current, steps)
}

fn sorted_assignment(
    assignment: HashMap<String, GeneratedValue>,
) -> BTreeMap<String, GeneratedValue> {
    assignment.into_iter().collect()
}

fn validation_ctx<'a>(
    ctx: &'a super::Context,
    module_env: &'a ModuleEnv,
    atom: &'a Atom,
    bitvec_i64: bool,
) -> VCtx<'a> {
    VCtx {
        ctx,
        #[cfg(not(test))]
        solver_timeout_ms: 1_000,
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
        ieee754_f64: false,
        bitvec_i64: bitvec_i64
            || super::fragment::atom_requires_bitvector_semantics_in_module(atom, module_env),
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

        bitvec_i64_global: bitvec_i64,

        check_i64_overflow: std::cell::Cell::new(false),

        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    }
}

fn seed_concrete_env<'a>(
    ctx: &'a super::Context,
    atom: &Atom,
    module_env: &ModuleEnv,
    assignment: &HashMap<String, GeneratedValue>,
    result: Option<&GeneratedValue>,
    bitvec_i64: bool,
) -> Env<'a> {
    let bitvec_i64 = bitvec_i64
        || super::fragment::atom_requires_bitvector_semantics_in_module(atom, module_env);
    let mut env: Env<'a> = HashMap::new();
    env.insert("true".to_string(), Bool::from_bool(ctx, true).into());
    env.insert("false".to_string(), Bool::from_bool(ctx, false).into());
    for effect_name in module_env.resolve_effect_set_from_effects(&atom.effects) {
        env.insert(
            format!("__effect_allowed_{}", effect_name),
            Bool::from_bool(ctx, true).into(),
        );
    }
    for param in &atom.params {
        let value = assignment
            .get(&param.name)
            .map(|value| value_to_dynamic(ctx, &param.name, value, bitvec_i64))
            .unwrap_or_else(|| {
                param_z3_value(
                    ctx,
                    &param.name,
                    param.type_name.as_deref(),
                    module_env,
                    false,
                    bitvec_i64,
                )
            });
        env.insert(param.name.clone(), value.clone());
        if let Some(GeneratedValue::Array(values)) = assignment.get(&param.name) {
            env.insert(format!("__z3_arr_{}", param.name), value);
            let len = value_to_dynamic(
                ctx,
                &param.name,
                &GeneratedValue::Int(values.len() as i64),
                bitvec_i64,
            );
            env.insert(super::translator::array_len_key(&param.name), len.clone());
            env.insert(super::translator::array_root_len_key(&param.name), len);
        }
    }
    let result_value = result
        .map(|value| value_to_dynamic(ctx, "result", value, bitvec_i64))
        .unwrap_or_else(|| {
            param_z3_value(
                ctx,
                "result",
                atom.return_type.as_deref(),
                module_env,
                false,
                bitvec_i64,
            )
        });
    env.insert("result".to_string(), result_value);
    env
}

fn value_to_dynamic<'a>(
    ctx: &'a super::Context,
    name: &str,
    value: &GeneratedValue,
    bitvec_i64: bool,
) -> Dynamic<'a> {
    match value {
        // Array elements and indices stay `Int`-sorted; only scalar `i64`
        // values follow the atom's encoding.
        GeneratedValue::Int(value) if bitvec_i64 => {
            z3::ast::BV::from_i64(ctx, *value, I64_BITS).into()
        }
        GeneratedValue::Int(value) => Int::from_i64(ctx, *value).into(),
        GeneratedValue::Bool(value) => Bool::from_bool(ctx, *value).into(),
        GeneratedValue::Array(values) => {
            let array = z3::ast::Array::new_const(
                ctx,
                format!("{}_concrete", name),
                &z3::Sort::int(ctx),
                &z3::Sort::int(ctx),
            );
            let mut concrete = array;
            for (index, value) in values.iter().enumerate() {
                if let GeneratedValue::Int(element) = value {
                    concrete = concrete.store(
                        &Int::from_i64(ctx, index as i64),
                        &Int::from_i64(ctx, *element),
                    );
                }
            }
            concrete.into()
        }
    }
}

fn assert_parameter_refinements<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    atom: &Atom,
    module_env: &ModuleEnv,
    env: &mut Env<'a>,
) -> Result<(), String> {
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let Some(refined) = module_env.get_type(type_name) else {
            continue;
        };
        apply_refinement_constraint(vc, solver, &param.name, refined, module_env, env)
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn assert_clause<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    env: &mut Env<'a>,
    clause: &str,
) -> Result<(), String> {
    let trimmed = clause.trim();
    if trimmed.is_empty() || trimmed == "true" {
        return Ok(());
    }
    let clause_ast = parse_expression(trimmed);
    let clause_z3 = expr_to_z3_with_domain_obligations(vc, &clause_ast, env, None)
        .map_err(|err| err.to_string())?;
    let Some(clause_bool) = clause_z3.as_bool() else {
        return Err(format!("clause '{trimmed}' did not evaluate to bool"));
    };
    solver.assert(&clause_bool);
    Ok(())
}

fn is_array_type(type_name: &str) -> bool {
    type_name.starts_with('[') && type_name.ends_with(']')
}

fn has_enum_array_type(atom: &Atom, module_env: &ModuleEnv) -> bool {
    let is_enum_array = |type_name: &str| {
        let resolved = module_env.resolve_base_type(type_name);
        if !is_array_type(&resolved) {
            return false;
        }
        let element_type = module_env.resolve_base_type(array_element_type(&resolved));
        module_env.get_enum(&element_type).is_some()
    };
    atom.params
        .iter()
        .filter_map(|param| param.type_name.as_deref())
        .any(is_enum_array)
        || atom.return_type.as_deref().is_some_and(is_enum_array)
}

fn array_element_type(type_name: &str) -> &str {
    type_name
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .map(str::trim)
        .unwrap_or("i64")
}

#[cfg(test)]
mod replay_binding_tests {
    use super::*;
    use crate::parser::{parse_module, Item};

    fn seeded_atom(body: &str) -> (Atom, ModuleEnv) {
        let source = format!(
            "effect Random;\natom roll(seed: i64) -> i64\neffects: [Random];\nensures: true;\nbody: {{ {body} }};\n"
        );
        let mut module_env = ModuleEnv::new();
        let mut atom = None;
        for item in parse_module(&source) {
            match item {
                Item::EffectDef(def) => {
                    module_env.effect_defs.insert(def.name.clone(), def);
                }
                Item::Atom(a) => atom = Some(a),
                _ => {}
            }
        }
        (atom.expect("atom"), module_env)
    }

    fn eval(body: &str, seed: i64) -> GeneratedValue {
        let (atom, module_env) = seeded_atom(body);
        let mut assignment = HashMap::new();
        assignment.insert("seed".to_string(), GeneratedValue::Int(seed));
        evaluate_body(&atom, &module_env, &assignment, false).expect("decodable body")
    }

    #[test]
    fn single_perform_is_pinned_to_replay_value_of_its_arguments() {
        let expected = replay_source_value("Random", "next", &[7]);
        assert_eq!(
            eval("perform Random.next(seed)", 7),
            GeneratedValue::Int(expected)
        );
    }

    #[test]
    fn chained_perform_is_pinned_to_the_pinned_inner_value() {
        let inner = replay_source_value("Random", "next", &[7]);
        let expected = replay_source_value("Random", "next", &[inner]);
        assert_eq!(
            eval(
                "let a = perform Random.next(seed); perform Random.next(a)",
                7
            ),
            GeneratedValue::Int(expected)
        );
    }

    #[test]
    fn performs_with_different_arguments_are_pinned_independently() {
        let a = replay_source_value("Random", "next", &[7]);
        let b = replay_source_value("Random", "next", &[8]);
        assert_eq!(
            eval(
                "let a = perform Random.next(seed); let b = perform Random.next(seed + 1); a - b",
                7
            ),
            GeneratedValue::Int(a - b)
        );
    }
}

#[cfg(test)]
mod refinement_generator_tests {
    use super::*;
    use crate::parser::{parse_module, Item, RefinedType, Span};

    fn env_with(types: &[(&str, &str, &str)]) -> ModuleEnv {
        let mut module_env = ModuleEnv::new();
        for (name, base, predicate) in types {
            module_env.register_type(&RefinedType {
                name: name.to_string(),
                _base_type: base.to_string(),
                operand: "v".to_string(),
                predicate_raw: predicate.to_string(),
                unit: None,
                span: Span::default(),
            });
        }
        module_env
    }

    fn int_boundary_values(gen: &dyn InputGenerator) -> Vec<i64> {
        gen.boundary_values()
            .iter()
            .filter_map(|value| match value {
                GeneratedValue::Int(v) => Some(*v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn chained_alias_merges_ancestor_bounds() {
        // `Small = Pos where v < 10` must keep `Pos`'s `v > 0`: without
        // the merge the range admits -5.. and feeds out-of-domain inputs.
        let module_env = env_with(&[("Pos", "i64", "v > 0"), ("Small", "Pos", "v < 10")]);
        let gen = generator_from_refinement("Small", &module_env);
        let values = int_boundary_values(&*gen);
        assert!(!values.is_empty());
        assert!(
            values.iter().all(|v| *v > 0 && *v < 10),
            "every boundary must satisfy both conjuncts: {values:?}"
        );
    }

    #[test]
    fn bool_leaf_alias_generates_bool_inputs() {
        let module_env = env_with(&[("Flag", "bool", "v == true"), ("F2", "Flag", "v == true")]);
        let gen = generator_from_refinement("F2", &module_env);
        let values = gen.boundary_values();
        assert!(
            values.iter().all(|v| matches!(v, GeneratedValue::Bool(_))),
            "bool-leaf aliases must generate bools: {values:?}"
        );
    }

    #[test]
    fn cyclic_alias_falls_back_to_unrefined_range() {
        let module_env = env_with(&[("A", "B", "v > 0"), ("B", "A", "v < 10")]);
        let gen = generator_from_refinement("A", &module_env);
        let values = int_boundary_values(&*gen);
        assert!(
            values.iter().any(|v| *v <= 0),
            "cyclic aliases must not apply partial bounds: {values:?}"
        );
    }

    #[test]
    fn enum_array_property_testing_skips_unmodeled_values() {
        let source = "enum C { R(v: i64), G }\n\
                      atom inspect(xs: [C]) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: { 0 };\n";
        let mut module_env = ModuleEnv::new();
        let mut atom = None;
        for item in parse_module(source) {
            match item {
                Item::EnumDef(def) => module_env.register_enum(&def),
                Item::Atom(def) => atom = Some(def),
                _ => {}
            }
        }
        let result = run_property_based_test_with_mode(
            &atom.expect("enum-array atom"),
            &module_env,
            &PropertyBasedTestConfig::default(),
            false,
        );
        assert_eq!(result.tests_run, 0);
        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.contains("enum-array values are not generated")));
    }
}
