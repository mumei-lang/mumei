//! Pinned records for independently built native objects (#2124).
//!
//! Each unit is compiled on its own and pins the interface (signature and
//! contract text) of every atom it exports, plus the interface it was verified
//! against for every atom it imports. Link admission compares the two sides of
//! each edge; matching symbols alone would let a rebuilt exporter change its
//! contract under an importer that still relies on the old one.
//!
//! Interfaces are compared for exact equality. A weaker precondition or a
//! stronger postcondition is also rejected: deciding subsumption would need a
//! solver obligation per edge, while rebuilding the importer is always sound.

use super::{is_digest, sha256, BundleError, LinkBuild, ObjectBuild};
use crate::parser::Atom;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const UNIT_SCHEMA: &str = "mumei.native-link-unit/v1";
pub const UNIT_LINK_SCHEMA: &str = "mumei.native-unit-link/v1";
pub const UNIT_RECORD_FILE: &str = "native-unit.json";
pub const UNIT_LINK_RECORD_FILE: &str = "native-unit-link.json";
pub const UNITS_DIR: &str = "units";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceParam {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AtomInterface {
    pub params: Vec<InterfaceParam>,
    pub return_type: String,
    pub requires: String,
    pub ensures: String,
}

impl AtomInterface {
    /// The unit profile is scalar `i64` only, so two units cannot disagree
    /// about the layout behind a type name.
    pub fn of(atom: &Atom) -> Result<Self, BundleError> {
        const UNSUPPORTED: BundleError = BundleError("atom is outside the link unit profile");
        if !atom.type_params.is_empty()
            || !atom.effects.is_empty()
            || !atom.effect_pre.is_empty()
            || !atom.effect_post.is_empty()
            || !atom.resources.is_empty()
            || !atom.consumed_params.is_empty()
            || !atom.forall_constraints.is_empty()
            || atom.is_async
            || atom.trust_level != crate::parser::TrustLevel::Verified
            || atom.return_type.as_deref() != Some("i64")
        {
            return Err(UNSUPPORTED);
        }
        let params = atom
            .params
            .iter()
            .map(|param| match param.type_name.as_deref() {
                Some("i64") if !param.is_ref && !param.is_ref_mut => Ok(InterfaceParam {
                    name: param.name.clone(),
                    type_name: "i64".into(),
                }),
                _ => Err(UNSUPPORTED),
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            params,
            return_type: "i64".into(),
            requires: atom.requires.trim().to_owned(),
            ensures: atom.ensures.trim().to_owned(),
        })
    }

    pub fn sha256(&self) -> String {
        sha256(&serde_json::to_vec(self).expect("interface fields serialize"))
    }

    fn same_types(&self, other: &Self) -> bool {
        self.return_type == other.return_type
            && self.params.len() == other.params.len()
            && self
                .params
                .iter()
                .zip(&other.params)
                .all(|(left, right)| left.type_name == right.type_name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedExport {
    pub interface_sha256: String,
    pub interface: AtomInterface,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedImport {
    pub unit: String,
    pub interface_sha256: String,
    pub interface: AtomInterface,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LinkUnitRecord {
    pub schema_version: String,
    /// Member file name, e.g. `helper.mm`.
    pub unit: String,
    pub source_sha256: String,
    pub exports: BTreeMap<String, PinnedExport>,
    pub imports: BTreeMap<String, PinnedImport>,
    pub object_build: ObjectBuild,
    pub llvm_sha256: String,
    pub object_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LinkedUnit {
    pub unit: String,
    pub build_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnitLinkRecord {
    pub schema_version: String,
    /// Sorted by unit name; also the order of the objects on the link line.
    pub units: Vec<LinkedUnit>,
    pub link_build: LinkBuild,
    pub executable_sha256: String,
}

/// Unit names are flat `.mm` file names, so they are safe directory stems.
pub fn unit_stem(unit: &str) -> Result<&str, BundleError> {
    match unit.strip_suffix(".mm") {
        Some(stem) if !unit.contains('/') && super::member_name(unit)? == unit => Ok(stem),
        _ => Err(BundleError("link units require flat .mm member names")),
    }
}

impl LinkUnitRecord {
    pub fn load_pinned(bytes: &[u8], expected_id: &str) -> Result<Self, BundleError> {
        if sha256(bytes) != expected_id {
            return Err(BundleError("link unit identity mismatch"));
        }
        let record: Self = serde_json::from_slice(bytes)
            .map_err(|_| BundleError("invalid native link unit record"))?;
        let pinned = |interface: &AtomInterface, digest: &str| interface.sha256() == digest;
        if record.schema_version != UNIT_SCHEMA
            || !is_digest(&record.source_sha256)
            || !is_digest(&record.llvm_sha256)
            || !is_digest(&record.object_sha256)
            || record.exports.is_empty()
            || !record
                .exports
                .values()
                .all(|export| pinned(&export.interface, &export.interface_sha256))
            || !record
                .imports
                .values()
                .all(|import| pinned(&import.interface, &import.interface_sha256))
        {
            return Err(BundleError("invalid native link unit record"));
        }
        unit_stem(&record.unit)?;
        Ok(record)
    }
}

impl UnitLinkRecord {
    pub fn load_pinned(bytes: &[u8], expected_id: &str) -> Result<Self, BundleError> {
        if sha256(bytes) != expected_id {
            return Err(BundleError("unit link identity mismatch"));
        }
        let record: Self = serde_json::from_slice(bytes)
            .map_err(|_| BundleError("invalid native unit link record"))?;
        if record.schema_version != UNIT_LINK_SCHEMA
            || !is_digest(&record.executable_sha256)
            || record.units.is_empty()
            || record.units.len() > super::MAX_SOURCE_FILES
            || !record.units.windows(2).all(|w| w[0].unit < w[1].unit)
            || !record.units.iter().all(|unit| is_digest(&unit.build_id))
        {
            return Err(BundleError("invalid native unit link record"));
        }
        for linked in &record.units {
            unit_stem(&linked.unit)?;
        }
        Ok(record)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incoherence {
    MissingExport,
    Types,
    Contract,
}

impl Incoherence {
    pub fn reason(self) -> &'static str {
        match self {
            Self::MissingExport => "missing_link_export",
            Self::Types => "interface_type_mismatch",
            Self::Contract => "contract_incoherence",
        }
    }
}

/// Check every import edge against what the linked exporter pins today.
pub fn check_link_edges(units: &BTreeMap<String, LinkUnitRecord>) -> Result<(), Incoherence> {
    for importer in units.values() {
        for (symbol, import) in &importer.imports {
            let export = units
                .get(&import.unit)
                .and_then(|exporter| exporter.exports.get(symbol))
                .ok_or(Incoherence::MissingExport)?;
            if !import.interface.same_types(&export.interface) {
                return Err(Incoherence::Types);
            }
            if import.interface != export.interface {
                return Err(Incoherence::Contract);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_atom;

    fn interface(source: &str) -> Result<AtomInterface, BundleError> {
        AtomInterface::of(&parse_atom(source))
    }

    fn inc() -> AtomInterface {
        interface("atom inc(x: i64) -> i64 requires: x >= 0; ensures: result > x; body: { x + 1 };")
            .unwrap()
    }

    fn record(unit: &str) -> LinkUnitRecord {
        LinkUnitRecord {
            schema_version: UNIT_SCHEMA.into(),
            unit: unit.into(),
            source_sha256: "a".repeat(64),
            exports: BTreeMap::new(),
            imports: BTreeMap::new(),
            object_build: ObjectBuild {
                target_triple: String::new(),
                data_layout: String::new(),
                llvm_version: String::new(),
            },
            llvm_sha256: "b".repeat(64),
            object_sha256: "c".repeat(64),
        }
    }

    fn linked(
        export: Option<AtomInterface>,
        import: AtomInterface,
    ) -> BTreeMap<String, LinkUnitRecord> {
        let mut app = record("app.mm");
        app.imports.insert(
            "inc".into(),
            PinnedImport {
                unit: "helper.mm".into(),
                interface_sha256: import.sha256(),
                interface: import,
            },
        );
        let mut helper = record("helper.mm");
        if let Some(interface) = export {
            helper.exports.insert(
                "inc".into(),
                PinnedExport {
                    interface_sha256: interface.sha256(),
                    interface,
                },
            );
        }
        BTreeMap::from([("app.mm".into(), app), ("helper.mm".into(), helper)])
    }

    #[test]
    fn link_edges_require_the_exact_exported_interface() {
        assert_eq!(check_link_edges(&linked(Some(inc()), inc())), Ok(()));
        type Change = fn(&mut AtomInterface);
        let cases: [(Change, Incoherence); 6] = [
            (|i| i.requires = "true".into(), Incoherence::Contract),
            (|i| i.ensures = "result >= x".into(), Incoherence::Contract),
            (|i| i.params[0].name = "y".into(), Incoherence::Contract),
            (|i| i.params.clear(), Incoherence::Types),
            (|i| i.params[0].type_name = "u64".into(), Incoherence::Types),
            (|i| i.return_type = "bool".into(), Incoherence::Types),
        ];
        for (change, expected) in cases {
            let mut export = inc();
            change(&mut export);
            assert_eq!(
                check_link_edges(&linked(Some(export), inc())),
                Err(expected)
            );
        }
        assert_eq!(
            check_link_edges(&linked(None, inc())),
            Err(Incoherence::MissingExport)
        );
        let mut units = linked(Some(inc()), inc());
        units.remove("helper.mm");
        assert_eq!(check_link_edges(&units), Err(Incoherence::MissingExport));
    }

    #[test]
    fn unit_profile_admits_only_verified_scalar_i64_atoms() {
        for source in [
            "atom f(x: u64) -> i64 requires: true; ensures: true; body: { 0 };",
            "atom f(x: i64) -> bool requires: true; ensures: true; body: { true };",
            "trusted atom f(x: i64) -> i64 requires: true; ensures: true; body: { x };",
            "async atom f(x: i64) -> i64 requires: true; ensures: true; body: { x };",
        ] {
            assert!(interface(source).is_err(), "{source}");
        }
    }

    #[test]
    fn records_are_pinned_and_reject_forged_interface_digests() {
        let units = linked(Some(inc()), inc());
        for name in ["app.mm", "helper.mm"] {
            let mut unit = units[name].clone();
            if unit.exports.is_empty() {
                unit.exports.insert(
                    "main".into(),
                    PinnedExport {
                        interface_sha256: inc().sha256(),
                        interface: inc(),
                    },
                );
            }
            let bytes = serde_json::to_vec(&unit).unwrap();
            assert!(LinkUnitRecord::load_pinned(&bytes, &sha256(&bytes)).is_ok());
            assert!(LinkUnitRecord::load_pinned(&bytes, &"0".repeat(64)).is_err());
            for export in unit.exports.values_mut() {
                export.interface.ensures = "true".into();
            }
            let bytes = serde_json::to_vec(&unit).unwrap();
            assert!(LinkUnitRecord::load_pinned(&bytes, &sha256(&bytes)).is_err());
        }
    }

    #[test]
    fn unit_names_are_flat_members() {
        assert_eq!(unit_stem("app.mm").unwrap(), "app");
        for name in ["app", "sub/app.mm", "../app.mm", ".app.mm", ".mm", ""] {
            assert!(unit_stem(name).is_err(), "{name}");
        }
    }
}
