use crate::parser::{parse_atom_body_checked, parse_expression_checked, Atom, Expr, Op, Stmt};
use crate::structured_feedback::OutcomeClass;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const EPISTEMIC_BOUNDARY: &str = "Finite counterexample replay checks whether the recorded concrete input reproduces the violation under the recorded model profile. It is not a deductive proof: a passing replay never proves absence of bugs, and bounded or approximate evidence remains bounded or approximate.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayFidelity {
    Exact,
    Bounded,
    Approximate,
    Partial,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ReplayModelProfile {
    pub bitvec_i64: bool,
    pub ieee754_f64: bool,
}

#[derive(Debug, Serialize)]
pub struct CounterexampleRepro {
    pub schema: &'static str,
    pub atom_name: String,
    pub violated_clause: String,
    pub minimized_inputs: BTreeMap<String, String>,
    pub evaluated_path: Value,
    pub branch_info: Value,
    pub fidelity: ReplayFidelity,
    pub recorded_fidelity: Option<ReplayFidelity>,
    pub model_profile: ReplayModelProfile,
    pub epistemic_boundary: &'static str,
}

impl CounterexampleRepro {
    pub fn from_refutation(
        atom: &Atom,
        outcome: OutcomeClass,
        report: &Value,
        model_profile: ReplayModelProfile,
    ) -> Option<(Self, Option<String>)> {
        if outcome != OutcomeClass::Refuted || atom.params.is_empty() {
            return None;
        }
        let model = report.get("counterexample")?.as_object()?;
        let violated_clause = report
            .get("failed_clause")?
            .as_str()
            .filter(|clause| !clause.trim().is_empty())?;
        if atom.params.iter().any(|param| {
            !matches!(
                param.type_name.as_deref().unwrap_or("i64"),
                "i64" | "bool" | "f64"
            ) || param.is_ref
                || param.is_ref_mut
                || param.consume
        }) {
            return None;
        }
        let provenance = report.get("counterexample_provenance");
        let minimized_inputs: BTreeMap<_, _> = atom
            .params
            .iter()
            .filter_map(|param| {
                if provenance
                    .and_then(|p| p["values"][&param.name]["status"].as_str())
                    .is_some_and(|status| status != "raised")
                {
                    return None;
                }
                let literal = scalar_literal(
                    param.type_name.as_deref().unwrap_or("i64"),
                    model.get(&param.name)?,
                )?;
                Some((param.name.clone(), literal))
            })
            .collect();
        if minimized_inputs.is_empty() {
            return None;
        }
        let fixture = (minimized_inputs.len() == atom.params.len())
            .then(|| render_fixture(atom, violated_clause, &minimized_inputs, model_profile))
            .flatten();
        let recorded_fidelity = match report["counterexample_fidelity"].as_str() {
            Some("exact") => Some(ReplayFidelity::Exact),
            Some("bounded") => Some(ReplayFidelity::Bounded),
            Some("approximate") => Some(ReplayFidelity::Approximate),
            Some("partial") => Some(ReplayFidelity::Partial),
            _ => None,
        };
        let uses_real = !model_profile.ieee754_f64
            && (atom.return_type.as_deref() == Some("f64")
                || atom
                    .params
                    .iter()
                    .any(|param| param.type_name.as_deref() == Some("f64"))
                || provenance.is_some_and(|p| {
                    p["values"].as_object().is_some_and(|values| {
                        values.values().any(|v| {
                            matches!(v["lowering"].as_str(), Some("real_f64" | "real_f32"))
                        })
                    })
                }));
        let fidelity = if fixture.is_none()
            || provenance.and_then(|p| p["complete"].as_bool()) != Some(true)
        {
            ReplayFidelity::Partial
        } else {
            match recorded_fidelity {
                Some(ReplayFidelity::Exact) if uses_real => ReplayFidelity::Approximate,
                Some(fidelity) => fidelity,
                None => ReplayFidelity::Partial,
            }
        };
        Some((
            Self {
                schema: "mumei.counterexample_repro/v1",
                atom_name: atom.name.clone(),
                violated_clause: violated_clause.to_string(),
                minimized_inputs,
                evaluated_path: report
                    .get("evaluated_path")
                    .filter(|value| !value.is_null())
                    .or_else(|| {
                        report
                            .pointer("/data_flow_trace/execution_path")
                            .filter(|value| !value.is_null())
                    })
                    .cloned()
                    .unwrap_or_else(|| Value::from("not_recorded")),
                branch_info: report
                    .get("branch_info")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or_else(|| Value::from("not_recorded")),
                fidelity,
                recorded_fidelity,
                model_profile,
                epistemic_boundary: EPISTEMIC_BOUNDARY,
            },
            fixture,
        ))
    }
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "(-9223372036854775807 - 1)".to_string()
    } else {
        value.to_string()
    }
}

fn float_literal(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let mut literal = value.to_string();
    if !literal.contains('.') {
        literal.push_str(".0");
    }
    Some(literal)
}

fn scalar_literal(ty: &str, value: &Value) -> Option<String> {
    match ty {
        "i64" => value
            .as_i64()
            .or_else(|| value.as_str()?.parse().ok())
            .map(int_literal),
        "bool" => match value.as_str() {
            Some("true" | "false") => value.as_str().map(str::to_string),
            _ => value.as_bool().map(|value| value.to_string()),
        },
        "f64" => float_literal(value.as_f64().or_else(|| value.as_str()?.parse().ok())?),
        _ => None,
    }
}

fn render_fixture(
    atom: &Atom,
    clause: &str,
    inputs: &BTreeMap<String, String>,
    profile: ReplayModelProfile,
) -> Option<String> {
    if !atom.type_params.is_empty()
        || !atom.effects.is_empty()
        || !atom.resources.is_empty()
        || !atom.forall_constraints.is_empty()
        || atom.invariant.is_some()
        || atom.is_async
        || !atom.consumed_params.is_empty()
        || !atom.effect_pre.is_empty()
        || !atom.effect_post.is_empty()
        || !matches!(
            atom.return_type.as_deref(),
            None | Some("i64" | "bool" | "f64")
        )
    {
        return None;
    }
    let name = atom.name.as_str();
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }
    let requires = if atom.requires.trim().is_empty() {
        "true".to_string()
    } else {
        expression(
            &parse_expression_checked(&atom.requires).ok()?,
            inputs,
            false,
        )?
    };
    let ensures_expr = parse_expression_checked(clause).ok()?;
    let mut ensures = expression(&ensures_expr, inputs, true)?;
    if matches!(ensures_expr, Expr::BinaryOp(..)) {
        ensures.remove(0);
        ensures.pop();
    }
    let mut body = statement(&parse_atom_body_checked(atom).ok()?, inputs)?;
    let mut return_type = atom.return_type.as_deref().unwrap_or("i64");
    if expression(&ensures_expr, &BTreeMap::new(), true).is_none() {
        // Pinning a parameter can make the substituted ensures contradictory
        // before the body runs. Test the original predicate as a body result.
        body = format!("{{\n        let result = {body};\n        {ensures}\n    }}");
        ensures = "result == true".to_string();
        return_type = "bool";
    }
    let bitvec = if profile.bitvec_i64 {
        " --bitvec-i64"
    } else {
        ""
    };
    let ieee = if profile.ieee754_f64 {
        " --ieee754-f64"
    } else {
        ""
    };
    Some(format!(
        "// Replay: mumei verify <fixture>{bitvec}{ieee}\n\
         atom repro_{name}() -> {return_type}\n    requires: {requires};\n    ensures: {ensures};\n    body: {body};\n"
    ))
}

fn statement(stmt: &Stmt, inputs: &BTreeMap<String, String>) -> Option<String> {
    match stmt {
        Stmt::Expr(expr, _) => expression(expr, inputs, false),
        Stmt::Block(stmts, _) => match stmts.as_slice() {
            [stmt] => statement(stmt, inputs),
            _ => None,
        },
        _ => None,
    }
}

fn expression(
    expr: &Expr,
    inputs: &BTreeMap<String, String>,
    allows_result: bool,
) -> Option<String> {
    let render = |expr: &Expr| expression(expr, inputs, allows_result);
    match expr {
        Expr::Number(value) => Some(int_literal(*value)),
        Expr::Float(value) => float_literal(*value),
        Expr::Variable(name) if matches!(name.as_str(), "true" | "false") => Some(name.clone()),
        Expr::Variable(name) if allows_result && name == "result" => Some(name.clone()),
        Expr::Variable(name) => inputs.get(name).cloned(),
        Expr::Paren(inner) => render(inner).map(|inner| format!("({inner})")),
        Expr::BinaryOp(left, op, right) => {
            let op = match op {
                Op::Add => "+",
                Op::Sub => "-",
                Op::Mul => "*",
                Op::Pow => "**",
                Op::Div => "/",
                Op::Rem => "%",
                Op::Eq => "==",
                Op::Neq => "!=",
                Op::Gt => ">",
                Op::Lt => "<",
                Op::Ge => ">=",
                Op::Le => "<=",
                Op::And => "&&",
                Op::Or => "||",
                Op::Implies => "==>",
                Op::BitAnd => "&",
                Op::BitOr => "|",
                Op::BitXor => "^",
                Op::Shl => "<<",
                Op::Shr => ">>",
            };
            Some(format!("({} {op} {})", render(left)?, render(right)?))
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => Some(format!(
            "(if {} {{ {} }} else {{ {} }})",
            render(cond)?,
            statement(then_branch, inputs)?,
            statement(else_branch, inputs)?,
        )),
        Expr::Block(stmt) if !allows_result => statement(stmt, inputs),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_atom, parse_module_checked, Item};
    use serde_json::json;

    const WITHDRAW: &str = "atom withdraw(balance: i64, amount: i64) -> i64
        requires: balance >= 0 && amount >= 0;
        ensures: result >= 0;
        body: balance - amount;";

    const PROFILE: ReplayModelProfile = ReplayModelProfile {
        bitvec_i64: false,
        ieee754_f64: false,
    };

    fn report() -> Value {
        json!({
            "counterexample": {"balance": "0", "amount": "1", "len#unused": "15"},
            "failed_clause": "result >= 0",
            "counterexample_provenance": {"complete": true},
            "counterexample_fidelity": "exact",
            "data_flow_trace": {"execution_path": [{"expression": "balance - amount"}]}
        })
    }

    #[test]
    fn withdraw_fixture_pins_sorted_scalar_inputs_and_preserves_the_clause() {
        let (repro, fixture) = CounterexampleRepro::from_refutation(
            &parse_atom(WITHDRAW),
            OutcomeClass::Refuted,
            &report(),
            PROFILE,
        )
        .expect("concrete withdraw refutation");
        assert_eq!(repro.schema, "mumei.counterexample_repro/v1");
        assert_eq!(repro.fidelity, ReplayFidelity::Exact);
        assert_eq!(repro.violated_clause, "result >= 0");
        assert_eq!(
            repro.minimized_inputs.keys().collect::<Vec<_>>(),
            ["amount", "balance"]
        );
        assert_eq!(
            repro.evaluated_path,
            report()["data_flow_trace"]["execution_path"]
        );
        assert_eq!(repro.branch_info, "not_recorded");
        for text in [
            "recorded model profile",
            "not a deductive proof",
            "never proves absence of bugs",
            "bounded or approximate evidence remains bounded or approximate",
        ] {
            assert!(repro.epistemic_boundary.contains(text));
        }
        let items = parse_module_checked(&fixture.expect("self-contained fixture"))
            .expect("valid fixture syntax");
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected one atom");
        };
        assert_eq!(atom.name, "repro_withdraw");
        assert!(atom.params.is_empty());
        assert!(atom.body_expr.contains("0 - 1"));
        assert!(atom.ensures.contains("result >= 0"));
    }

    #[test]
    fn respects_recorded_fidelity_and_marks_incomplete_inputs_partial() {
        let atom = parse_atom(WITHDRAW);
        let mut report = report();
        for (recorded, expected) in [
            ("bounded", ReplayFidelity::Bounded),
            ("approximate", ReplayFidelity::Approximate),
        ] {
            report["counterexample_fidelity"] = json!(recorded);
            let (repro, fixture) = CounterexampleRepro::from_refutation(
                &atom,
                OutcomeClass::Refuted,
                &report,
                PROFILE,
            )
            .unwrap();
            assert_eq!(repro.fidelity, expected);
            assert!(fixture.is_some());
        }
        report["counterexample"]["amount"] = json!("?");
        report["counterexample_provenance"]["complete"] = json!(false);
        report["branch_info"] = json!([{"taken": false}]);
        let (repro, fixture) =
            CounterexampleRepro::from_refutation(&atom, OutcomeClass::Refuted, &report, PROFILE)
                .unwrap();
        assert_eq!(repro.fidelity, ReplayFidelity::Partial);
        assert_eq!(repro.recorded_fidelity, Some(ReplayFidelity::Approximate));
        assert_eq!(repro.branch_info, report["branch_info"]);
        assert_eq!(repro.minimized_inputs.len(), 1);
        assert!(fixture.is_none());
    }

    #[test]
    fn records_the_semantic_profile_and_distinguishes_real_from_ieee() {
        let atom = parse_atom("atom f(x: f64) -> f64 ensures: result > 0.0; body: x;");
        let report = json!({
            "counterexample": {"x": "-0.0"},
            "counterexample_provenance": {"complete": true},
            "counterexample_fidelity": "exact",
            "failed_clause": "result > 0.0",
        });
        for (profile, fidelity) in [
            (PROFILE, ReplayFidelity::Approximate),
            (
                ReplayModelProfile {
                    bitvec_i64: true,
                    ieee754_f64: true,
                },
                ReplayFidelity::Exact,
            ),
        ] {
            let (repro, fixture) = CounterexampleRepro::from_refutation(
                &atom,
                OutcomeClass::Refuted,
                &report,
                profile,
            )
            .unwrap();
            assert_eq!(repro.fidelity, fidelity);
            assert_eq!(repro.evaluated_path, "not_recorded");
            let fixture = fixture.unwrap();
            assert_eq!(fixture.contains("--bitvec-i64"), profile.bitvec_i64);
            assert_eq!(fixture.contains("--ieee754-f64"), profile.ieee754_f64);
            assert!(fixture.contains("body: -0.0;"));
        }
    }

    #[test]
    fn non_refutations_and_empty_models_do_not_emit() {
        let atom = parse_atom(WITHDRAW);
        for outcome in [
            OutcomeClass::Passed,
            OutcomeClass::Unknown,
            OutcomeClass::Timeout,
            OutcomeClass::ResourceLimit,
            OutcomeClass::UnsupportedFragment,
            OutcomeClass::ContradictorySpec,
            OutcomeClass::Vacuous,
            OutcomeClass::EncodingError,
        ] {
            assert!(
                CounterexampleRepro::from_refutation(&atom, outcome, &report(), PROFILE).is_none()
            );
        }
        let mut report = report();
        report["counterexample"] = json!({"len#unused": "15"});
        assert!(CounterexampleRepro::from_refutation(
            &atom,
            OutcomeClass::Refuted,
            &report,
            PROFILE
        )
        .is_none());
    }
}
