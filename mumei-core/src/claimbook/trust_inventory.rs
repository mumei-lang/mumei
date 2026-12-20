use crate::parser::{self, Atom, ClauseKind, ClauseTrustMode, ExternFn, Item, TrustLevel};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Verified,
    Unverified,
    Missing,
}

impl CheckStatus {
    fn for_clause(clause: Option<&str>) -> Self {
        if clause.is_some() {
            Self::Unverified
        } else {
            Self::Missing
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Unverified => "unverified",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternAxiomRecord {
    #[serde(flatten)]
    pub owner: InventoryAtom,
    pub abi: String,
    pub backing_symbol: String,
    pub backing_symbol_origin: String,
    pub backing_symbol_status: CheckStatus,
    pub requires: Option<String>,
    pub requires_status: CheckStatus,
    pub ensures: Option<String>,
    pub ensures_status: CheckStatus,
    pub runtime_premise: String,
    pub runtime_premise_status: CheckStatus,
    pub satisfaction_witness: CheckStatus,
    pub concurrency_soundness: CheckStatus,
    pub axiom_count: usize,
    pub dependent_atoms: BTreeSet<InventoryAtom>,
}

impl ExternAxiomRecord {
    fn from_declaration(
        owner: &InventoryAtom,
        abi: &str,
        function: &ExternFn,
        dependent_atoms: &BTreeSet<InventoryAtom>,
    ) -> Self {
        let normalize_clause = |clause: &Option<String>| {
            clause
                .as_ref()
                .filter(|text| !text.trim().is_empty())
                .cloned()
        };
        let requires = normalize_clause(&function.requires);
        let ensures = normalize_clause(&function.ensures);
        // One record per (module, atom) and at most one text per kind yields
        // unique (module, atom, kind, text) axioms without counting caller edges.
        let axiom_count = 2 + usize::from(requires.is_some()) + usize::from(ensures.is_some());
        Self {
            owner: owner.clone(),
            abi: abi.to_owned(),
            backing_symbol: function.name.clone(),
            backing_symbol_origin: "extern_declaration".to_owned(),
            backing_symbol_status: CheckStatus::Unverified,
            requires_status: CheckStatus::for_clause(requires.as_deref()),
            requires,
            ensures_status: CheckStatus::for_clause(ensures.as_deref()),
            ensures,
            runtime_premise: format!(
                "foreign implementation conforms to {abi} ABI and language runtime invariants"
            ),
            runtime_premise_status: CheckStatus::Unverified,
            satisfaction_witness: CheckStatus::Unverified,
            concurrency_soundness: CheckStatus::Unverified,
            axiom_count,
            dependent_atoms: dependent_atoms.clone(),
        }
    }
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
    #[serde(default)]
    pub extern_axiom_count: usize,
    #[serde(default)]
    pub extern_axioms: Vec<ExternAxiomRecord>,
}

struct Declaration<'source> {
    atom: Atom,
    extern_fn: Option<(&'source str, &'source ExternFn)>,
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
            let mut insert = |atom: Atom, extern_fn| {
                let owner = InventoryAtom {
                    module: module_name(module),
                    atom: atom.name.clone(),
                };
                declarations.insert(owner, Declaration { atom, extern_fn });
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
                                Some((block.language.as_str(), function)),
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
            extern_axiom_count: 0,
            extern_axioms: Vec::new(),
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
            if let Some((abi, _)) = declaration.extern_fn {
                boundaries.insert((TrustKind::ExternFfi, Some(abi.to_owned())));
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
                if let Some((abi, function)) = declaration.extern_fn {
                    let record =
                        ExternAxiomRecord::from_declaration(owner, abi, function, &dependent_atoms);
                    inventory.extern_axiom_count += record.axiom_count;
                    inventory.extern_axioms.push(record);
                }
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
        if !self.extern_axioms.is_empty() {
            writeln!(output, "\nExtern axioms: {}", self.extern_axiom_count).unwrap();
        }
        output
    }

    pub fn render_markdown(&self) -> String {
        let mut output = format!("\n## Trust Inventory\n\n{}", self.render_summary());
        output.push_str("\nInline `assume` is not a language construct; clause-level assumptions are counted separately.\n");
        if !self.entries.is_empty() {
            output.push_str("\n| Module | Kind | Atom | Detail | Transitively dependent atoms |\n|---|---|---|---|---|\n");
            for entry in &self.entries {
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
                    dependent_atoms_cell(&entry.dependent_atoms),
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
        if !self.extern_axioms.is_empty() {
            output.push_str(
                "\n### Extern Axiom Inventory\n\n\
                 | Module | Atom | ABI | Backing symbol (origin; status) | Requires (status) | Ensures (status) | Runtime premise (status) | Satisfaction witness | Concurrency soundness | Axioms | Transitively dependent atoms |\n\
                 |---|---|---|---|---|---|---|---|---|---:|---|\n",
            );
            for record in &self.extern_axioms {
                writeln!(
                    output,
                    "| {} | {} | {} | {} ({}; {}) | {} | {} | {} | {} | {} | {} | {} |",
                    markdown_cell(&record.owner.module),
                    markdown_cell(&record.owner.atom),
                    markdown_cell(&record.abi),
                    markdown_cell(&record.backing_symbol),
                    markdown_cell(&record.backing_symbol_origin),
                    record.backing_symbol_status.label(),
                    status_cell(record.requires.as_deref(), record.requires_status),
                    status_cell(record.ensures.as_deref(), record.ensures_status),
                    status_cell(Some(&record.runtime_premise), record.runtime_premise_status),
                    record.satisfaction_witness.label(),
                    record.concurrency_soundness.label(),
                    record.axiom_count,
                    dependent_atoms_cell(&record.dependent_atoms),
                )
                .unwrap();
            }
        }
        output
    }
}

fn status_cell(text: Option<&str>, status: CheckStatus) -> String {
    match text {
        Some(text) => format!("{} ({})", markdown_cell(text), status.label()),
        None => status.label().to_owned(),
    }
}

fn dependent_atoms_cell(atoms: &BTreeSet<InventoryAtom>) -> String {
    atoms
        .iter()
        .map(|atom| {
            format!(
                "{}: {}",
                markdown_cell(&atom.module),
                markdown_cell(&atom.atom)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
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
    fn blank_extern_contracts_are_missing_and_do_not_count_as_axioms() {
        let function = ExternFn {
            name: "native".into(),
            param_names: vec![],
            param_types: vec![],
            return_type: "i64".into(),
            requires: Some("   ".into()),
            ensures: Some("".into()),
            span: parser::Span::default(),
        };
        let owner = InventoryAtom {
            module: "main.mm".into(),
            atom: function.name.clone(),
        };
        let record = ExternAxiomRecord::from_declaration(&owner, "C", &function, &BTreeSet::new());
        assert_eq!(record.requires, None);
        assert_eq!(record.ensures, None);
        assert_eq!(record.requires_status, CheckStatus::Missing);
        assert_eq!(record.ensures_status, CheckStatus::Missing);
        assert_eq!(record.axiom_count, 2);
    }

    #[test]
    fn extern_axioms_are_separate_from_trusted_atoms_and_counted_once_per_kind() {
        let sources = BTreeMap::from([
            (
                "main|ffi.mm".to_owned(),
                parser::parse_module_checked(
                    r#"
extern "C" {
    fn native(x: i64) -> i64 requires: true; ensures: true;
    fn native(x: i64) -> i64 requires: true; ensures: true;
    fn no_contract() -> i64;
    fn upper(x: i64) -> i64 requires: x < 10;
}
trusted atom trusted_leaf() -> i64 body: { 1 }
atom wrapper(x: i64) -> i64 body: { native(x) }
atom top(x: i64) -> i64 body: { wrapper(x) }
"#,
                )
                .unwrap(),
            ),
            (
                "other.mm".to_owned(),
                parser::parse_module_checked(
                    r#"extern "C" { fn native(x: i64) -> i64 requires: true; ensures: true; }"#,
                )
                .unwrap(),
            ),
        ]);
        let inventory = TrustInventory::collect(
            &sources,
            &BTreeMap::new(),
            &ModuleEnv::new(),
            Path::new("."),
        );
        assert_eq!(inventory.by_kind[&TrustKind::TrustedAtom], 1);
        assert_eq!(inventory.by_kind[&TrustKind::ExternFfi], 4);
        assert_eq!(inventory.extern_axiom_count, 13);
        let [native, missing, upper, other] = inventory.extern_axioms.as_slice() else {
            panic!("expected four externs, got {:?}", inventory.extern_axioms);
        };
        assert_eq!(native.owner.atom, "native");
        assert_eq!(native.backing_symbol, "native");
        assert_eq!(native.backing_symbol_origin, "extern_declaration");
        assert_eq!(native.abi, "C");
        assert_eq!(native.axiom_count, 4);
        assert_eq!(native.requires.as_deref(), Some("true"));
        assert_eq!(native.ensures.as_deref(), Some("true"));
        assert_eq!(native.requires_status, CheckStatus::Unverified);
        assert_eq!(native.ensures_status, CheckStatus::Unverified);
        assert_eq!(
            native.dependent_atoms,
            BTreeSet::from(["top", "wrapper"].map(|name| InventoryAtom {
                module: "main|ffi.mm".to_owned(),
                atom: name.to_owned(),
            }))
        );
        assert_eq!(missing.owner.atom, "no_contract");
        assert_eq!(missing.axiom_count, 2);
        assert_eq!(missing.requires, None);
        assert_eq!(missing.ensures, None);
        assert_eq!(missing.requires_status, CheckStatus::Missing);
        assert_eq!(missing.ensures_status, CheckStatus::Missing);
        assert_eq!(missing.backing_symbol_status, CheckStatus::Unverified);
        assert_eq!(missing.runtime_premise_status, CheckStatus::Unverified);
        assert_eq!(missing.satisfaction_witness, CheckStatus::Unverified);
        assert_eq!(missing.concurrency_soundness, CheckStatus::Unverified);
        assert!(missing.dependent_atoms.is_empty());
        assert_eq!(upper.axiom_count, 3);
        assert_eq!(other.owner.module, "other.mm");
        assert_eq!(other.axiom_count, 4);
        assert!(other.dependent_atoms.is_empty());

        let markdown = inventory.render_markdown();
        assert!(markdown.contains("### Extern Axiom Inventory"));
        assert!(markdown.contains(r"| main\|ffi.mm | upper | C | upper (extern_declaration; unverified) | x \< 10 (unverified) | missing |"));
        assert!(markdown.contains(r"| main\|ffi.mm: top, main\|ffi.mm: wrapper |"));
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
