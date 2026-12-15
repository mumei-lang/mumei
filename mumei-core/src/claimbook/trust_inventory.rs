use crate::parser::{self, Atom, ClauseKind, ClauseTrustMode, Item, TrustLevel};
use crate::proof_cert::{status, ProofCertificate, VerificationReuse};
use crate::resolver::IMPORT_ALIAS_METADATA_KEY;
use crate::trust_boundary::extern_fn_as_trusted_atom;
use crate::verification::support::{
    collect_call_edges_expr, collect_call_edges_stmt, collect_callees_expr, collect_callees_stmt,
};
use crate::verification::ModuleEnv;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

pub(super) const TRUST_INVENTORY_SCHEMA: &str = "mumei.trust-inventory/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustKind {
    TrustedAtom,
    Assume,
    AssumedClause,
    ExternFfi,
    Skip,
    LeanAxiom,
}

impl TrustKind {
    const ALL: [Self; 6] = [
        Self::TrustedAtom,
        Self::Assume,
        Self::AssumedClause,
        Self::ExternFfi,
        Self::Skip,
        Self::LeanAxiom,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::TrustedAtom => "trusted_atom",
            Self::Assume => "assume",
            Self::AssumedClause => "assumed_clause",
            Self::ExternFfi => "extern_ffi",
            Self::Skip => "skip",
            Self::LeanAxiom => "lean_axiom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InventoryAtom {
    pub module: String,
    pub atom: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEntry {
    pub kind: TrustKind,
    #[serde(flatten)]
    pub owner: InventoryAtom,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub dependent_atoms: BTreeSet<InventoryAtom>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReuseKind {
    ProofStore,
    ProjectCache,
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NonTrustSkip {
    #[serde(flatten)]
    pub owner: InventoryAtom,
    pub reason: ReuseKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustInventory {
    pub schema: String,
    pub by_kind: BTreeMap<TrustKind, usize>,
    pub by_module: BTreeMap<String, BTreeMap<TrustKind, usize>>,
    pub entries: Vec<TrustEntry>,
    pub non_trust_skips: BTreeSet<NonTrustSkip>,
}

struct Declaration {
    atom: Atom,
    extern_abi: Option<String>,
}

fn generic_instance(name: &str) -> Option<crate::ast::TypeRef> {
    if name.contains('<') {
        let ty = parser::parse_type_ref(name);
        if !ty.type_args.is_empty() && ty.display_name() == name {
            return Some(ty);
        }
    }
    None
}

impl TrustInventory {
    pub fn collect(
        sources: &BTreeMap<String, Vec<Item>>,
        certificates: &BTreeMap<String, &ProofCertificate>,
        env: &ModuleEnv,
        relative_to: &Path,
    ) -> Self {
        let module_name = |path: &str| {
            Path::new(path)
                .strip_prefix(relative_to)
                .ok()
                .and_then(Path::to_str)
                .unwrap_or(path)
                .to_owned()
        };
        let mut declarations = BTreeMap::new();
        for (module, items) in sources {
            let mut insert = |atom: Atom, extern_abi| {
                let owner = InventoryAtom {
                    module: module_name(module),
                    atom: atom.name.clone(),
                };
                declarations.insert(owner, Declaration { atom, extern_abi });
            };
            for item in items {
                match item {
                    Item::Atom(atom) => insert(atom.clone(), None),
                    Item::ImplBlock(implementation) => {
                        for method in &implementation.methods {
                            let mut atom = method.clone();
                            atom.name = format!("{}::{}", implementation.struct_name, method.name);
                            insert(atom, None);
                        }
                    }
                    Item::ExternBlock(block) => {
                        for function in &block.functions {
                            insert(
                                extern_fn_as_trusted_atom(function),
                                Some(block.language.clone()),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }

        let find_declaration = |module: &str, name: &str| {
            let mut key = InventoryAtom {
                module: module.to_owned(),
                atom: name.to_owned(),
            };
            declarations.get_key_value(&key).or_else(|| {
                let instance = generic_instance(name)?;
                key.atom = instance.name;
                declarations
                    .get_key_value(&key)
                    .filter(|(_, decl)| decl.atom.type_params.len() == instance.type_args.len())
            })
        };
        let mut bindings = BTreeMap::new();
        let mut imported = BTreeSet::new();
        for (binding, atom) in &env.atoms {
            let source_name = atom
                .spec_metadata
                .get(IMPORT_ALIAS_METADATA_KEY)
                .and_then(|alias| atom.name.strip_prefix(alias)?.strip_prefix("::"))
                .unwrap_or(&atom.name);
            if let Some((owner, _)) = find_declaration(&module_name(&atom.span.file), source_name) {
                if env.is_verified(binding) {
                    imported.insert(owner);
                }
                bindings.insert(binding.as_str(), owner);
            }
        }
        let mut reverse = BTreeMap::<_, BTreeSet<_>>::new();
        for (owner, declaration) in &declarations {
            for name in callees(&declaration.atom) {
                let name = name.replace('.', "::");
                let callee = find_declaration(&owner.module, &name)
                    .map(|(callee, _)| callee)
                    .or_else(|| bindings.get(name.as_str()).copied())
                    .or_else(|| {
                        let instance = generic_instance(&name)?;
                        bindings.get(instance.name.as_str()).copied().filter(|key| {
                            declarations[*key].atom.type_params.len() == instance.type_args.len()
                        })
                    });
                if let Some(callee) = callee {
                    reverse
                        .entry(callee.clone())
                        .or_default()
                        .insert(owner.clone());
                }
            }
        }

        let zero_counts = BTreeMap::from(TrustKind::ALL.map(|kind| (kind, 0)));
        let mut inventory = Self {
            schema: TRUST_INVENTORY_SCHEMA.to_owned(),
            by_kind: zero_counts.clone(),
            by_module: sources
                .keys()
                .map(|module| (module_name(module), zero_counts.clone()))
                .collect(),
            entries: Vec::new(),
            non_trust_skips: BTreeSet::new(),
        };
        let mut evidence = BTreeMap::<_, Vec<_>>::new();
        for (module, cert) in certificates {
            let module = module_name(module);
            for atom in &cert.atoms {
                if let Some((owner, _)) = find_declaration(&module, &atom.name) {
                    evidence.entry(owner).or_default().push(atom);
                }
            }
        }
        for (owner, declaration) in &declarations {
            let mut boundaries = BTreeSet::new();
            let cert = evidence.get(owner).map(Vec::as_slice).unwrap_or_default();
            if let Some(abi) = &declaration.extern_abi {
                boundaries.insert((TrustKind::ExternFfi, Some(abi.clone())));
            } else if declaration.atom.trust_level == TrustLevel::Trusted
                || cert.iter().any(|atom| atom.status == status::TRUSTED)
            {
                boundaries.insert((TrustKind::TrustedAtom, None));
            }
            for mode in &declaration.atom.clause_modes {
                if mode.mode == ClauseTrustMode::Assume {
                    let kind = match mode.kind {
                        ClauseKind::Requires => "requires",
                        ClauseKind::Ensures => "ensures",
                    };
                    boundaries.insert((
                        TrustKind::AssumedClause,
                        Some(format!("{kind}: {}", mode.clause)),
                    ));
                }
            }
            if declaration.atom.trust_level == TrustLevel::Unverified
                && declaration.atom.requires.trim() == "true"
                && declaration.atom.ensures.trim() == "true"
                && declaration.atom.covers.is_empty()
            {
                boundaries.insert((
                    TrustKind::Skip,
                    Some("unverified atom with no contract to verify".to_owned()),
                ));
            }
            let mut reuse_reasons = BTreeSet::new();
            for atom in cert {
                let certificate_reuse = if atom.reused_from_store {
                    Some(ReuseKind::ProofStore)
                } else {
                    atom.verification_reuse.map(|reuse| match reuse {
                        VerificationReuse::ProjectCache => ReuseKind::ProjectCache,
                        VerificationReuse::Import => ReuseKind::Import,
                    })
                };
                reuse_reasons.extend(certificate_reuse);
                for metadata in atom
                    .lean_metadata
                    .iter()
                    .chain(atom.lean_result_metadata.iter())
                    .chain(atom.lean_dual_check.iter())
                {
                    boundaries.extend(
                        metadata
                            .kernel_axioms
                            .iter()
                            .flatten()
                            .filter(|axiom| !axiom.is_empty())
                            .map(|axiom| (TrustKind::LeanAxiom, Some(axiom.clone()))),
                    );
                }
                if !atom.skipped_clause_details.is_empty() {
                    boundaries.extend(
                        atom.skipped_clause_details
                            .iter()
                            .map(|reason| (TrustKind::Skip, Some(reason.clone()))),
                    );
                } else if atom.status == status::UNVERIFIABLE
                    || (atom.status == status::SKIPPED && certificate_reuse.is_none())
                {
                    boundaries.insert((
                        TrustKind::Skip,
                        Some(if atom.status == status::UNVERIFIABLE {
                            status::UNVERIFIABLE.to_owned()
                        } else {
                            "skipped (no reuse provenance)".to_owned()
                        }),
                    ));
                }
            }

            if reuse_reasons.is_empty() && imported.contains(owner) {
                reuse_reasons.insert(ReuseKind::Import);
            }
            inventory
                .non_trust_skips
                .extend(reuse_reasons.into_iter().map(|reason| NonTrustSkip {
                    owner: owner.clone(),
                    reason,
                }));
            if !boundaries.is_empty() {
                let dependent_atoms = transitive_dependents(owner, &reverse);
                for (kind, detail) in boundaries {
                    *inventory.by_kind.entry(kind).or_default() += 1;
                    *inventory
                        .by_module
                        .entry(owner.module.clone())
                        .or_default()
                        .entry(kind)
                        .or_default() += 1;
                    inventory.entries.push(TrustEntry {
                        kind,
                        owner: owner.clone(),
                        detail,
                        dependent_atoms: dependent_atoms.clone(),
                    });
                }
            }
        }
        inventory
    }

    pub fn render_summary(&self) -> String {
        let mut output = String::from(
            "| Module | trusted_atom | assume | assumed_clause | extern_ffi | skip | lean_axiom | Non-trust skips |\n\
             |---|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        let mut reuse_counts = BTreeMap::new();
        for skip in &self.non_trust_skips {
            *reuse_counts.entry(&skip.owner.module).or_insert(0) += 1;
        }
        for (module, counts) in &self.by_module {
            write!(output, "| {} |", markdown_cell(module)).unwrap();
            for kind in TrustKind::ALL {
                write!(output, " {} |", counts.get(&kind).copied().unwrap_or(0)).unwrap();
            }
            writeln!(
                output,
                " {} |",
                reuse_counts.get(module).copied().unwrap_or(0)
            )
            .unwrap();
        }
        output
    }

    pub fn render_markdown(&self) -> String {
        let mut output = format!("\n## Trust Inventory\n\n{}", self.render_summary());
        output.push_str("\nInline `assume` is not a language construct; clause-level assumptions are counted separately.\n");
        if !self.entries.is_empty() {
            output.push_str("\n| Module | Kind | Atom | Detail | Transitively dependent atoms |\n|---|---|---|---|---|\n");
            for entry in &self.entries {
                let dependents = entry
                    .dependent_atoms
                    .iter()
                    .map(|atom| {
                        format!(
                            "{}: {}",
                            markdown_cell(&atom.module),
                            markdown_cell(&atom.atom)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(
                    output,
                    "| {} | {} | {} | {} | {} |",
                    markdown_cell(&entry.owner.module),
                    entry.kind.label(),
                    markdown_cell(&entry.owner.atom),
                    entry
                        .detail
                        .as_deref()
                        .map(markdown_cell)
                        .unwrap_or_default(),
                    dependents,
                )
                .unwrap();
            }
        }
        if !self.non_trust_skips.is_empty() {
            output.push_str("\n### Non-trust skips\n\n| Module | Atom | Reason |\n|---|---|---|\n");
            for skip in &self.non_trust_skips {
                let reason = match skip.reason {
                    ReuseKind::ProofStore => "Proof store",
                    ReuseKind::ProjectCache => "Project cache",
                    ReuseKind::Import => "Import",
                };
                writeln!(
                    output,
                    "| {} | {} | {reason} |",
                    markdown_cell(&skip.owner.module),
                    markdown_cell(&skip.owner.atom),
                )
                .unwrap();
            }
        }
        output
    }
}

fn transitive_dependents(
    owner: &InventoryAtom,
    reverse: &BTreeMap<InventoryAtom, BTreeSet<InventoryAtom>>,
) -> BTreeSet<InventoryAtom> {
    let mut pending = vec![owner];
    let mut visited = BTreeSet::from([owner.clone()]);
    while let Some(current) = pending.pop() {
        for caller in reverse.get(current).into_iter().flatten() {
            if visited.insert(caller.clone()) {
                pending.push(caller);
            }
        }
    }
    visited.remove(owner);
    visited
}

fn callees(atom: &Atom) -> BTreeSet<String> {
    let body = parser::parse_body_expr(&atom.body_expr);
    let mut callees = collect_call_edges_stmt(&body);
    callees.extend(collect_callees_stmt(&body));
    let mut contracts = vec![atom.requires.as_str(), &atom.ensures];
    contracts.extend(atom.invariant.as_deref());
    contracts.extend(atom.decreases.as_deref());
    for quantifier in &atom.forall_constraints {
        contracts.extend([
            quantifier.start.as_str(),
            &quantifier.end,
            &quantifier.condition,
        ]);
    }
    for clause in contracts {
        let expr = parser::parse_expression(clause);
        callees.extend(collect_call_edges_expr(&expr));
        callees.extend(collect_callees_expr(&expr));
    }
    callees.into_iter().collect()
}

pub(super) fn markdown_cell(text: &str) -> String {
    text.replace(char::is_control, " ")
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('<', "\\<")
        .replace('>', "\\>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inventory_cells_do_not_insert_html_or_control_characters() {
        assert_eq!(markdown_cell("<img>|\n\x1b[1m"), r"\<img\>\|  [1m");
    }

    #[test]
    fn legacy_certificate_evidence_and_explicit_reuse_remain_distinct() {
        let sources = BTreeMap::from([(
            "main.mm".to_owned(),
            parser::parse_module_checked(
                r#"
atom leaf(x: i64) -> i64
  requires assume: x > 0;
  ensures assume: true;
  body: { x }
atom legacy_skip() -> i64 body: { 0 }
atom unverifiable() -> i64 body: { 0 }
atom proof_store() -> i64 body: { 0 }
"#,
            )
            .unwrap(),
        )]);
        let cert: ProofCertificate = serde_json::from_value(json!({
            "version": "1.1",
            "timestamp": "",
            "z3_version": "",
            "file": "main.mm",
            "atoms": [
                {"name": "leaf", "status": "trusted", "z3_check_result": "skipped",
                 "content_hash": "", "assumed_clauses": ["requires: x > 0", "ensures: true"],
                 "lean_metadata": {"kernel_axioms": ["propext"]},
                 "lean_dual_check": {"kernel_axioms": ["propext", "Quot.sound"]}},
                {"name": "legacy_skip", "status": "skipped", "z3_check_result": "skipped", "content_hash": ""},
                {"name": "unverifiable", "status": "unverifiable", "z3_check_result": "skipped", "content_hash": ""},
                {"name": "proof_store", "status": "skipped", "z3_check_result": "skipped",
                 "content_hash": "", "reused_from_store": true},
                {"name": "orphan", "status": "trusted", "z3_check_result": "skipped", "content_hash": ""}
            ]
        })).unwrap();
        let inventory = TrustInventory::collect(
            &sources,
            &BTreeMap::from([("main.mm".to_owned(), &cert)]),
            &ModuleEnv::new(),
            Path::new("."),
        );
        assert_eq!(inventory.by_kind[&TrustKind::TrustedAtom], 1);
        assert_eq!(inventory.by_kind[&TrustKind::AssumedClause], 2);
        assert_eq!(inventory.by_kind[&TrustKind::LeanAxiom], 2);
        assert_eq!(inventory.by_kind[&TrustKind::Skip], 2);
        assert_eq!(inventory.by_kind[&TrustKind::Assume], 0);
        assert_eq!(inventory.non_trust_skips.len(), 1);
        let reuse = inventory.non_trust_skips.first().unwrap();
        assert_eq!(reuse.reason, ReuseKind::ProofStore);
        assert_eq!(reuse.owner.atom, "proof_store");
        assert_eq!(
            inventory
                .entries
                .iter()
                .filter(|entry| entry.kind == TrustKind::Skip)
                .filter_map(|entry| entry.detail.as_deref())
                .collect::<Vec<_>>(),
            ["skipped (no reuse provenance)", "unverifiable"],
        );
    }

    #[test]
    fn dependency_cycles_exclude_the_boundary_owner_and_string_literals() {
        let sources = BTreeMap::from([(
            "main.mm".to_owned(),
            parser::parse_module_checked(
                r#"
trusted atom leaf() -> i64 body: { caller() }
atom caller() -> i64 ensures: result == leaf(); body: { 0 }
atom unrelated() -> Str body: { "leaf()" }
"#,
            )
            .unwrap(),
        )]);
        let inventory = TrustInventory::collect(
            &sources,
            &BTreeMap::new(),
            &ModuleEnv::new(),
            Path::new("."),
        );
        assert_eq!(inventory.entries.len(), 1);
        assert_eq!(
            inventory.entries[0].dependent_atoms,
            BTreeSet::from([InventoryAtom {
                module: "main.mm".to_owned(),
                atom: "caller".to_owned()
            }]),
        );
    }
}
