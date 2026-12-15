use super::trust_inventory::{markdown_cell, TrustInventory, TrustKind, TRUST_INVENTORY_SCHEMA};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Component, Path};

const APPROVALS_SCHEMA: &str = "mumei.trust-approvals/v1";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Boundary {
    module: String,
    kind: TrustKind,
    atom: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    module: String,
    kind: TrustKind,
    atom: String,
    detail: Option<String>,
    reason: String,
    approver: String,
    revisit_trigger: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approvals {
    schema: String,
    approvals: Vec<Approval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Addition {
    #[serde(flatten)]
    boundary: Boundary,
    approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustGate {
    pub schema: String,
    pub accepted: bool,
    pub unchanged: usize,
    pub removed: usize,
    added: Vec<Addition>,
}

fn module_key(module: &str) -> String {
    let mut components = Path::new(module).components();
    if components.next() == Some(Component::CurDir) && !components.as_path().as_os_str().is_empty()
    {
        return components.as_path().to_string_lossy().into_owned();
    }
    module.to_owned()
}

fn boundaries(inventory: &TrustInventory) -> BTreeSet<Boundary> {
    inventory
        .entries
        .iter()
        .map(|entry| Boundary {
            module: module_key(&entry.owner.module),
            kind: entry.kind,
            atom: entry.owner.atom.clone(),
            detail: entry.detail.clone(),
        })
        .collect()
}

impl TrustGate {
    pub fn evaluate(
        current: &TrustInventory,
        baseline_json: &[u8],
        approval_json: Option<&[u8]>,
    ) -> Result<Self, &'static str> {
        let baseline: TrustInventory =
            serde_json::from_slice(baseline_json).map_err(|_| "invalid trust baseline JSON")?;
        if baseline.schema != TRUST_INVENTORY_SCHEMA {
            return Err("unsupported trust baseline schema");
        }
        let mut approved = BTreeSet::new();
        if let Some(bytes) = approval_json {
            let document: Approvals =
                serde_json::from_slice(bytes).map_err(|_| "invalid trust approvals JSON")?;
            if document.schema != APPROVALS_SCHEMA {
                return Err("unsupported trust approvals schema");
            }
            for record in document.approvals {
                if [
                    &record.module,
                    &record.atom,
                    &record.reason,
                    &record.approver,
                    &record.revisit_trigger,
                ]
                .iter()
                .any(|value| value.trim().is_empty())
                {
                    return Err("trust approval has a blank required field");
                }
                approved.insert(Boundary {
                    module: module_key(&record.module),
                    kind: record.kind,
                    atom: record.atom,
                    detail: record.detail,
                });
            }
        }
        let current = boundaries(current);
        let baseline = boundaries(&baseline);
        let added: Vec<_> = current
            .difference(&baseline)
            .map(|boundary| Addition {
                approved: approved.contains(boundary),
                boundary: boundary.clone(),
            })
            .collect();
        Ok(Self {
            schema: "mumei.trust-gate/v1".to_owned(),
            accepted: added.iter().all(|addition| addition.approved),
            unchanged: current.intersection(&baseline).count(),
            removed: baseline.difference(&current).count(),
            added,
        })
    }

    pub fn render_summary(&self) -> String {
        let approved = self
            .added
            .iter()
            .filter(|addition| addition.approved)
            .count();
        let mut summary = format!(
            "Trust Gate: {} ({} added, {approved} approved, {} removed, {} unchanged)\n",
            if self.accepted {
                "accepted"
            } else {
                "rejected"
            },
            self.added.len(),
            self.removed,
            self.unchanged,
        );
        if !self.added.is_empty() {
            summary.push_str(
                "\n| Module | Kind | Atom | Detail | Approval |\n|---|---|---|---|---|\n",
            );
            for addition in &self.added {
                let boundary = &addition.boundary;
                writeln!(
                    summary,
                    "| {} | {} | {} | {} | {} |",
                    markdown_cell(&boundary.module),
                    boundary.kind.label(),
                    markdown_cell(&boundary.atom),
                    markdown_cell(boundary.detail.as_deref().unwrap_or_default()),
                    if addition.approved {
                        "approved"
                    } else {
                        "missing"
                    },
                )
                .unwrap();
            }
        }
        summary
    }
}
