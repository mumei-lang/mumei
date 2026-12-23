use super::CanonicalContract;
use crate::hir::{HirBinOp, HirContract, HirExpr};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const SCHEMA: &str = "mumei.obligation-id-poc/v1";

#[derive(Clone, Debug, Serialize)]
struct Path(String, &'static str, &'static str, usize);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Query(&'static str, &'static str, usize, &'static str, String);

#[derive(Clone, Debug, Serialize)]
pub(super) struct Obligation {
    path_id: String,
    query_id: String,
    path: Path,
    query: Query,
}

impl Obligation {
    fn new(path: Path, query: Query) -> Self {
        Self {
            path_id: digest("path", &path),
            query_id: digest("query", &query),
            path,
            query,
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Projection {
    schema: &'static str,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Outcome {
    Ok { obligations: Vec<Obligation> },
    Collision { field: &'static str },
}

fn digest(kind: &str, value: &impl Serialize) -> String {
    digest_domain(SCHEMA, kind, value)
}

pub(super) fn digest_domain(schema: &str, kind: &str, value: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(&(schema, kind, value)).expect("ID tuple serializes");
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn project(canonical: &CanonicalContract, hir: &HirContract) -> Vec<Obligation> {
    if canonical.semantic_mode != "int" {
        return Vec::new();
    }
    canonical
        .clauses
        .iter()
        .zip(&hir.clauses)
        .filter(|(clause, _)| clause.kind == "requires")
        .enumerate()
        .filter_map(|(ordinal, (clause, hir_clause))| {
            if clause.mode != "plain" {
                return None;
            }
            // Use the HIR behind the canonical clause rather than parsing its display text again.
            let HirExpr::BinaryOp(lhs, op, rhs) = hir_clause.expr.as_ref()? else {
                return None;
            };
            let (HirExpr::Variable(name), HirExpr::Number(number)) = (&**lhs, &**rhs) else {
                return None;
            };
            let op = match op {
                HirBinOp::Eq => "eq",
                HirBinOp::Neq => "ne",
                HirBinOp::Lt => "lt",
                HirBinOp::Le => "le",
                HirBinOp::Gt => "gt",
                HirBinOp::Ge => "ge",
                _ => return None,
            };
            let mut bindings = canonical
                .signature
                .params
                .iter()
                .enumerate()
                .filter(|(_, param)| &param.name == name);
            let (position, param) = bindings.next()?;
            if bindings.next().is_some()
                || param.type_name.as_deref() != Some("i64")
                || param.reference != "value"
                || param.fn_contract_requires.is_some()
                || param.fn_contract_ensures.is_some()
            {
                return None;
            }
            // The slot preserves binding identity without making a parameter rename a query edit.
            // Ownership does not change this predicate fragment, regardless of its spelling.
            let query = Query("int", "i64", position, op, number.to_string());
            let path = Path(
                canonical.signature.name.clone(),
                "requires",
                "contract_root",
                ordinal,
            );
            Some(Obligation::new(path, query))
        })
        .collect()
}

pub(super) fn collect<'a>(
    obligations: impl IntoIterator<Item = &'a Obligation>,
) -> Option<Projection> {
    let mut paths = BTreeSet::new();
    let mut queries = BTreeMap::new();
    let mut rows = Vec::new();
    let collision = |field| {
        Some(Projection {
            schema: SCHEMA,
            outcome: Outcome::Collision { field },
        })
    };
    for obligation in obligations {
        if !paths.insert(&obligation.path_id) {
            return collision("path_id");
        }
        // Identical predicates can occur at different paths. Equality is not proof reuse:
        // the existing dependency and freshness checks still apply.
        if queries
            .insert(&obligation.query_id, &obligation.query)
            .is_some_and(|previous| previous != &obligation.query)
        {
            return collision("query_id");
        }
        rows.push(obligation.clone());
    }
    (!rows.is_empty()).then_some(Projection {
        schema: SCHEMA,
        outcome: Outcome::Ok { obligations: rows },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obligation(name: &str, literal: &str) -> Obligation {
        Obligation::new(
            Path(name.into(), "requires", "contract_root", 0),
            Query("int", "i64", 0, "ge", literal.into()),
        )
    }

    #[test]
    fn duplicate_path_rejects_entire_projection_even_if_query_matches() {
        let a = obligation("a", "0");
        let b = obligation("b", "0");
        let rejected = serde_json::to_value(collect([&b, &a, &a]).unwrap()).unwrap();
        assert_eq!(
            rejected,
            serde_json::json!({"schema": SCHEMA, "status": "collision", "field": "path_id"})
        );
    }

    #[test]
    fn distinct_tuples_for_one_digest_are_rejected_in_both_namespaces() {
        let a = obligation("a", "0");
        let b = obligation("b", "1");
        let mut path_collision = b.clone();
        path_collision.path_id.clone_from(&a.path_id);
        let outcome = collect([&a, &path_collision]).unwrap().outcome;
        assert!(matches!(outcome, Outcome::Collision { field: "path_id" }));

        let mut query_collision = b;
        query_collision.query_id.clone_from(&a.query_id);
        let outcome = collect([&a, &query_collision]).unwrap().outcome;
        assert!(matches!(outcome, Outcome::Collision { field: "query_id" }));
    }
}
