use super::{caller_requires_obligation, contract_view, ContractView, ModuleEnv};
use crate::parser::ast::Param;
use crate::parser::lexer::Lexer;
use crate::parser::token::Token;
use crate::parser::{parse_expression_checked, Atom, Expr, Op, Stmt};
use serde::Serialize;
use serde_json::{json, Value};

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
    if let Expr::Variable(name) = expr {
        return match name.as_str() {
            "true" => Some(json!(["bool", true])),
            "false" => Some(json!(["bool", false])),
            _ => None,
        };
    }
    let Expr::BinaryOp(left, op, right) = expr else {
        return None;
    };
    let op = match op {
        Op::Eq => "eq",
        Op::Neq => "ne",
        Op::Lt => "lt",
        Op::Le => "le",
        Op::Gt => "gt",
        Op::Ge => "ge",
        _ => return None,
    };
    let operand = |expr: &Expr| match expr {
        Expr::Number(n) => Some(json!(["i64", n.to_string()])),
        Expr::Variable(name) if name == "result" && output == Some("i64") => {
            Some(json!(["result"]))
        }
        Expr::Variable(name) => {
            let index = slot(name)?;
            (inputs.get(index)?.as_str() == "i64").then(|| json!(["arg", index]))
        }
        _ => None,
    };
    Some(json!(["int", op, operand(left)?, operand(right)?]))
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

fn expected_contract(
    owner: &Atom,
    index: usize,
    param: &Param,
    env: &ModuleEnv,
) -> Option<Contract> {
    if param.fn_contract_requires.is_none() && param.fn_contract_ensures.is_none() {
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
        ownership: vec!["value"; inputs.len()],
        termination: None,
        termination_status: "not_declared",
        cancellation: "not_declared",
        inputs,
        output,
    })
}

fn actual_contract(atom: &Atom, env: &ModuleEnv) -> Contract {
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
    let termination_status = if atom.decreases.is_some() {
        "declared_measure"
    } else if tokens
        .iter()
        .any(|token| matches!(token.token, Token::While | Token::For))
    {
        "unsupported_loop"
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
    Contract {
        owner: atom.name.clone(),
        parameter: None,
        requires: clause(Atom::DECLARED_REQUIRES, &atom.requires, requires),
        ensures: clause(Atom::DECLARED_ENSURES, &atom.ensures, ensures),
        effects: Some(
            atom.effects
                .iter()
                .map(|effect| effect.name.clone())
                .collect(),
        ),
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
    // Do not treat a component that has no representation in the callback type as a guarantee.
    if actual.inputs != expected.inputs || actual.output != expected.output {
        Some("signature mismatch")
    } else if actual.ownership != expected.ownership {
        Some("ownership mismatch")
    } else if actual.termination_status != "not_declared" {
        Some("termination component has no callback type representation")
    } else if actual.cancellation == "unsupported" {
        Some("cancellation/concurrency has no callback type representation")
    } else if !atom.resources.is_empty()
        || !atom.effect_pre.is_empty()
        || !atom.effect_post.is_empty()
        || atom
            .effects
            .iter()
            .any(|effect| effect.negated || !effect.params.is_empty())
    {
        Some("resource or qualified effect has no callback type representation")
    } else {
        let allowed = expected.effects.as_deref().unwrap_or_default();
        let effects = actual.effects.as_deref().unwrap_or_default();
        // The inspection reader can compare flat sets without reconstructing effect definitions.
        for name in allowed.iter().chain(effects) {
            let Some(def) = env.effects.get(name).or_else(|| env.effect_defs.get(name)) else {
                return Some("unresolved effect");
            };
            if !def.includes.is_empty()
                || !def.parent.is_empty()
                || !def.states.is_empty()
                || def.initial_state.is_some()
                || !def.transitions.is_empty()
                || !def.params.is_empty()
                || def.constraint.is_some()
                || def.refinement.is_some()
            {
                return Some("non-flat effect has no callback type representation");
            }
        }
        (!effects.iter().all(|effect| allowed.contains(effect)))
            .then_some("effect set is not contained in the callback type")
    }
}

pub(crate) fn transfer<'a>(
    env: &'a ModuleEnv,
    callee: &Atom,
    index: usize,
    argument: &Expr,
) -> Option<(Transfer, Option<&'a Atom>)> {
    let expected = expected_contract(callee, index, callee.params.get(index)?, env)?;
    let atom = match argument {
        Expr::AtomRef { name } => env.get_atom(name),
        _ => None,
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
                        Some("unresolved effect") => "unresolved",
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

pub(crate) fn inspect(env: &ModuleEnv, body: &Stmt) -> Vec<Transfer> {
    // Inspection is intentionally limited to a root call: no local name resolution is needed.
    let Stmt::Expr(expr, _) = body else {
        return Vec::new();
    };
    let (name, args) = match expr {
        Expr::Call(name, args) => (name, args),
        Expr::CallRef { callee, args } => match callee.as_ref() {
            Expr::AtomRef { name } => (name, args),
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let Some(callee) = env
        .get_atom(name)
        .or_else(|| env.get_atom(&name.replace('.', "::")))
    else {
        return Vec::new();
    };
    args.iter()
        .enumerate()
        .filter_map(|(index, arg)| transfer(env, callee, index, arg).map(|(row, _)| row))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
