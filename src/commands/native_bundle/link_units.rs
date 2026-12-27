use super::{
    bounded_source_text, collect_multifile_sources, ensure_module_loop_exit_domains,
    evaluate_rechecked_object, linked_llvm_ir, object_call_edges_correspond,
    object_link_corresponds_with_providers, object_symbol_surface, object_symbols_correspond,
    print_source_verification_failure, publish, read_regular, write, ObjectAcceptance,
    ObjectRecheckData, RecordFamily, MAX_COMPONENT_BYTES,
};
use crate::linker;
use mumei_core::native_bundle::{
    check_qualified_calls,
    link_closure::{LinkCheck, LinkClosureReport, LinkOutcome},
    link_units::{
        check_link_edges, unit_stem, AtomInterface, LinkUnitRecord, LinkedUnit, PinnedExport,
        PinnedImport, UnitLinkRecord, UNITS_DIR, UNIT_LINK_RECORD_FILE, UNIT_LINK_SCHEMA,
        UNIT_RECORD_FILE, UNIT_SCHEMA,
    },
    member_name, merge_unit_closure, prepare_unit_source, recheck_merged_source, sha256,
    BuildSettings, BundleError, BundleFile, LinkBuild, ObjectBuild, SourceRecheck,
};
use mumei_core::semantic_contract::RefinedAdmission;
use mumei_core::{hir, parser, verification};
use mumei_emit_llvm::translation_validation as tv;
use object::{
    BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSymbol, SectionFlags, SectionKind,
    SymbolFlags, SymbolSection,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const OBJECT_FILE: &str = "program.o";
const EXECUTABLE_FILE: &str = "program";
const MAX_RECORD_BYTES: u64 = 1024 * 1024;
const ADMISSION: RefinedAdmission = RefinedAdmission::Reject;

/// Codegen emits `atom main` as `__mumei_user_main` beside the C wrapper.
fn atom_name(symbol: &str) -> &str {
    if symbol == "__mumei_user_main" {
        "main"
    } else {
        symbol
    }
}

struct CompiledUnit {
    record_bytes: Vec<u8>,
    merged_source: String,
    llvm: Vec<u8>,
    object: Vec<u8>,
    object_build: ObjectBuild,
}

fn parent_dir(output: &Path) -> &Path {
    output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn staging(output: &Path) -> Result<tempfile::TempDir, BundleError> {
    tempfile::Builder::new()
        .prefix(".mumei-native-")
        .tempdir_in(parent_dir(output))
        .map_err(|_| BundleError("cannot stage bundle"))
}

fn declared_atoms(source: &str) -> impl Iterator<Item = String> {
    parser::parse_module(source)
        .into_iter()
        .filter_map(|item| match item {
            parser::Item::Atom(atom) => Some(atom.name),
            _ => None,
        })
}

/// Verify and compile one member of `members` on its own. Imported atoms are
/// assumed by contract here; each is discharged by its own unit's build, and
/// link admission checks that both builds saw the same contract.
fn compile_unit(
    unit: &str,
    members: &BTreeMap<String, String>,
    stage: &Path,
) -> Result<CompiledUnit, BundleError> {
    unit_stem(unit)?;
    let (merged_source, graph) = merge_unit_closure(unit, members, ADMISSION)?;
    let (binding, atoms, ..) = prepare_unit_source(&merged_source)?;
    ensure_module_loop_exit_domains(&merged_source, ADMISSION, &binding.source_profile)?;

    let mut owners = BTreeMap::new();
    for member in graph.keys() {
        unit_stem(member)?;
        check_qualified_calls(member, members, ADMISSION)?;
        for name in declared_atoms(&members[member]) {
            if owners.insert(name, member.as_str()).is_some() {
                return Err(BundleError("atom is defined by more than one unit"));
            }
        }
    }

    let mut env = verification::ModuleEnv::default();
    for atom in &atoms {
        env.register_atom(atom);
    }
    let (own, imported): (Vec<_>, Vec<_>) = atoms
        .iter()
        .partition(|atom| owners.get(&atom.name) == Some(&unit));
    if own.is_empty() {
        return Err(BundleError("link unit defines no atom"));
    }
    for atom in &imported {
        env.mark_verified(&atom.name);
    }
    let proof_work = tempfile::Builder::new()
        .prefix(".mumei-proof-")
        .tempdir_in(stage)
        .map_err(|_| BundleError("cannot stage proof"))?;
    let mut exports = BTreeMap::new();
    let mut lowered = Vec::with_capacity(own.len());
    for atom in &own {
        let interface = AtomInterface::of(atom)?;
        let hir_atom = hir::lower_atom_to_hir_with_env(atom, Some(&env));
        verification::verify_with_verification_config(
            &hir_atom,
            proof_work.path(),
            &env,
            &verification::VerificationConfig {
                timeout_ms: BuildSettings::default().solver_timeout_ms,
                ignore_ambient_verification_timeout: true,
                ..Default::default()
            },
        )
        .map_err(|error| {
            print_source_verification_failure(&atom.name, &error);
            BundleError("source verification failed")
        })?;
        env.mark_verified(&atom.name);
        lowered.push(hir_atom);
        exports.insert(
            atom.name.clone(),
            PinnedExport {
                interface_sha256: interface.sha256(),
                interface,
            },
        );
    }

    let ir_path = stage.join(BundleFile::LlvmIr.file_name());
    let object_path = stage.join(OBJECT_FILE);
    mumei_emit_llvm::binary::compile_atoms_to_unit_ll(&lowered, &env, &ir_path)
        .map_err(|_| BundleError("native IR emission failed"))?;
    let object_build =
        mumei_emit_llvm::codegen::compile_llvm_ir_to_object_recorded(&ir_path, &object_path)
            .map_err(|_| BundleError("native object emission failed"))?;
    let llvm = read_regular(&ir_path, MAX_COMPONENT_BYTES)?;
    let object = read_regular(&object_path, MAX_COMPONENT_BYTES)?;

    // Imports are what the loader will actually have to bind.
    let surface = object_symbol_surface(&object)
        .map_err(|_| BundleError("native object symbol parsing failed"))?;
    let mut imports = BTreeMap::new();
    for symbol in &surface.undefined {
        // The bare `main` symbol is the C wrapper, not an atom.
        let atom = imported
            .iter()
            .find(|atom| symbol != "main" && atom.name == atom_name(symbol))
            .ok_or(BundleError(
                "unit references a symbol outside its imported atoms",
            ))?;
        let interface = AtomInterface::of(atom)?;
        imports.insert(
            atom.name.clone(),
            PinnedImport {
                unit: owners[&atom.name].to_owned(),
                interface_sha256: interface.sha256(),
                interface,
            },
        );
    }

    let record = LinkUnitRecord {
        schema_version: UNIT_SCHEMA.into(),
        unit: unit.into(),
        source_sha256: sha256(members[unit].as_bytes()),
        exports,
        imports,
        object_build: object_build.clone(),
        llvm_sha256: sha256(&llvm),
        object_sha256: sha256(&object),
    };
    let record_bytes =
        serde_json::to_vec_pretty(&record).map_err(|_| BundleError("record encoding failed"))?;
    Ok(CompiledUnit {
        record_bytes,
        merged_source,
        llvm,
        object,
        object_build,
    })
}

pub(super) fn build_unit(input: &Path, output: &Path) -> Result<String, BundleError> {
    if fs::symlink_metadata(output).is_ok() {
        return Err(BundleError("output already exists"));
    }
    let source = bounded_source_text(input)?;
    let sources = collect_multifile_sources(&source, input)?;
    let work = staging(output)?;
    let unit = compile_unit(&sources.root, &sources.members, work.path())?;
    for (member, path) in &sources.resolved_paths {
        if member != &sources.root && bounded_source_text(path)? != sources.members[member] {
            return Err(BundleError("source changed during build"));
        }
    }
    if bounded_source_text(input)? != source {
        return Err(BundleError("source changed during build"));
    }
    let stage = staging(output)?;
    write(&stage.path().join(OBJECT_FILE), &unit.object)?;
    write(&stage.path().join(UNIT_RECORD_FILE), &unit.record_bytes)?;
    publish(stage.path(), output)?;
    let _ = stage.keep();
    Ok(sha256(&unit.record_bytes))
}

struct PinnedUnit {
    record: LinkUnitRecord,
    record_bytes: Vec<u8>,
    object: Vec<u8>,
}

fn load_unit(dir: &Path, expected_id: Option<&str>) -> Result<PinnedUnit, BundleError> {
    let record_bytes = read_regular(&dir.join(UNIT_RECORD_FILE), MAX_RECORD_BYTES)?;
    let actual = sha256(&record_bytes);
    let record = LinkUnitRecord::load_pinned(&record_bytes, expected_id.unwrap_or(&actual))?;
    let object = read_regular(&dir.join(OBJECT_FILE), MAX_COMPONENT_BYTES)?;
    if sha256(&object) != record.object_sha256 {
        return Err(BundleError("link unit object differs from its record"));
    }
    Ok(PinnedUnit {
        record,
        record_bytes,
        object,
    })
}

fn object_path(root: &Path, unit: &str) -> Result<PathBuf, BundleError> {
    Ok(root
        .join(UNITS_DIR)
        .join(unit_stem(unit)?)
        .join(OBJECT_FILE))
}

/// Link pinned units in unit-name order. The linker is deliberately not asked
/// to judge coherence: that is `accept-link`'s job on the pinned records.
pub(super) fn link_units(units: &[PathBuf], output: &Path) -> Result<String, BundleError> {
    if fs::symlink_metadata(output).is_ok() {
        return Err(BundleError("output already exists"));
    }
    if units.len() > mumei_core::native_bundle::MAX_SOURCE_FILES {
        return Err(BundleError("too many link units"));
    }
    let mut loaded = BTreeMap::new();
    for dir in units {
        let unit = load_unit(dir, None)?;
        // The linker reads anything else as a script, which can name more inputs.
        if !object::File::parse(&*unit.object).is_ok_and(|file| {
            file.format() == BinaryFormat::Elf && file.kind() == ObjectKind::Relocatable
        }) {
            return Err(BundleError(
                "link unit object is not a relocatable ELF file",
            ));
        }
        if loaded.insert(unit.record.unit.clone(), unit).is_some() {
            return Err(BundleError("duplicate link unit name"));
        }
    }
    let stage = staging(output)?;
    let mut linked = Vec::new();
    let mut objects = Vec::new();
    for (name, unit) in &loaded {
        let object = object_path(stage.path(), name)?;
        let dir = object.parent().expect("unit object has a directory");
        fs::create_dir_all(dir).map_err(|_| BundleError("cannot stage link unit"))?;
        write(&object, &unit.object)?;
        write(&dir.join(UNIT_RECORD_FILE), &unit.record_bytes)?;
        objects.push(object);
        linked.push(LinkedUnit {
            unit: name.clone(),
            build_id: sha256(&unit.record_bytes),
        });
    }
    let executable = stage.path().join(EXECUTABLE_FILE);
    let link_build = link(&objects, &executable)?;
    let record = UnitLinkRecord {
        schema_version: UNIT_LINK_SCHEMA.into(),
        units: linked,
        link_build,
        executable_sha256: sha256(&read_regular(&executable, MAX_COMPONENT_BYTES)?),
    };
    let bytes =
        serde_json::to_vec_pretty(&record).map_err(|_| BundleError("record encoding failed"))?;
    let id = sha256(&bytes);
    UnitLinkRecord::load_pinned(&bytes, &id)?;
    write(&stage.path().join(UNIT_LINK_RECORD_FILE), &bytes)?;
    publish(stage.path(), output)?;
    let _ = stage.keep();
    Ok(id)
}

fn link(objects: &[PathBuf], executable: &Path) -> Result<LinkBuild, BundleError> {
    let mut link_build = linker::link_recorded(objects, executable)
        .map_err(|_| BundleError("native link or toolchain observation failed"))?;
    // The raw vector hashes staging paths; the canonical one is compared.
    link_build.arguments_sha256 = None;
    Ok(link_build)
}

#[derive(Debug, Default)]
struct LoaderSurface {
    defined: BTreeSet<String>,
    undefined: BTreeSet<String>,
}

/// The modeled loader binds each strong undefined symbol to exactly one strong
/// definition at static link time and runs nothing before `main`. Anything
/// that would let the loader choose a definition or run unit code on its own
/// (weak, unique, common, ifunc, COMDAT, TLS, constructor sections) is outside
/// the model.
fn loader_surface(object: &[u8]) -> Result<Option<LoaderSurface>, object::Error> {
    let file = object::File::parse(object)?;
    for section in file.sections() {
        let name = section.name()?;
        if [
            ".preinit_array",
            ".init_array",
            ".fini_array",
            ".ctors",
            ".dtors",
            ".init",
            ".fini",
        ]
        .iter()
        .any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        }) || matches!(
            section.flags(),
            SectionFlags::Elf { sh_type, .. } if [
                object::elf::SHT_PREINIT_ARRAY,
                object::elf::SHT_INIT_ARRAY,
                object::elf::SHT_FINI_ARRAY,
                object::elf::SHT_GROUP,
            ]
            .contains(&sh_type)
        ) || matches!(
            section.kind(),
            SectionKind::Tls | SectionKind::UninitializedTls | SectionKind::TlsVariables
        ) {
            return Ok(None);
        }
    }
    let mut surface = LoaderSurface::default();
    for symbol in file.symbols() {
        let loader_chosen = matches!(
            symbol.flags(),
            SymbolFlags::Elf { st_info, .. }
                if st_info.st_type() == object::elf::STT_GNU_IFUNC
                    || st_info.st_bind() == object::elf::STB_GNU_UNIQUE
        );
        if symbol.is_weak() || symbol.section() == SymbolSection::Common || loader_chosen {
            return Ok(None);
        }
        if symbol.is_undefined() {
            let name = symbol.name()?;
            if !name.is_empty() {
                surface.undefined.insert(name.to_owned());
            }
        } else if symbol.is_global() && symbol.is_definition() {
            surface.defined.insert(symbol.name()?.to_owned());
        }
    }
    Ok(Some(surface))
}

/// The error flag is true for a loader violation and false for a symbol that no
/// unit provides, which is an effect closure failure.
fn loader_closure(units: &BTreeMap<String, PinnedUnit>) -> Result<(), (bool, &'static str)> {
    const LOADER: bool = true;
    const EFFECT: bool = false;
    let mut surfaces = BTreeMap::new();
    let mut definitions = BTreeSet::new();
    for (name, unit) in units {
        let surface = loader_surface(&unit.object)
            .ok()
            .flatten()
            .ok_or((LOADER, "unsupported_loader_feature"))?;
        for symbol in &surface.defined {
            if !definitions.insert(symbol.clone()) {
                return Err((LOADER, "duplicate_definition"));
            }
        }
        surfaces.insert(name, surface);
    }
    if !definitions.contains("main") {
        return Err((LOADER, "entry_point_violation"));
    }
    for (name, surface) in &surfaces {
        if surface
            .undefined
            .iter()
            .any(|symbol| !definitions.contains(symbol))
        {
            return Err((EFFECT, "unprovided_effect"));
        }
        let undefined: BTreeSet<_> = surface.undefined.iter().map(|s| atom_name(s)).collect();
        if !undefined
            .into_iter()
            .eq(units[*name].record.imports.keys().map(String::as_str))
        {
            return Err((LOADER, "undeclared_import"));
        }
    }
    Ok(())
}

pub(super) fn evaluate(
    bundle: &Path,
    source: &Path,
    report: &mut LinkClosureReport<'_>,
) -> Result<(LinkOutcome, Option<String>), BundleError> {
    let rejected = |reason: &str| Ok((LinkOutcome::Rejected, Some(reason.to_owned())));
    let inconclusive = |reason: &str| Ok((LinkOutcome::Inconclusive, Some(reason.to_owned())));
    report.loader_closure = Some(LinkCheck::Unchecked);

    let record_bytes = read_regular(&bundle.join(UNIT_LINK_RECORD_FILE), MAX_RECORD_BYTES)?;
    let record = UnitLinkRecord::load_pinned(&record_bytes, report.build_id)?;
    let mut units = BTreeMap::new();
    for linked in &record.units {
        let dir = bundle.join(UNITS_DIR).join(unit_stem(&linked.unit)?);
        let unit = load_unit(&dir, Some(&linked.build_id))?;
        if unit.record.unit != linked.unit {
            return Err(BundleError("link unit name differs from the link record"));
        }
        units.insert(linked.unit.clone(), unit);
    }
    let executable = read_regular(&bundle.join(EXECUTABLE_FILE), MAX_COMPONENT_BYTES)?;
    if sha256(&executable) != record.executable_sha256 {
        return Err(BundleError(
            "linked executable differs from the link record",
        ));
    }

    let text = match bounded_source_text(source) {
        Ok(text) => text,
        Err(error) => return inconclusive(error.0),
    };
    // A changed root is already stale, even if its new imports cannot be resolved.
    let root_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(BundleError("invalid source member name"))
        .and_then(member_name);
    let root_name = match root_name {
        Ok(name) => name,
        Err(error) => return inconclusive(error.0),
    };
    if units
        .get(&root_name)
        .is_none_or(|unit| unit.record.source_sha256 != sha256(text.as_bytes()))
    {
        report.dependency_freshness = LinkCheck::Inconsistent;
        return rejected("stale_dependency");
    }
    let current = match collect_multifile_sources(&text, source) {
        Ok(current) => current,
        Err(error) => return inconclusive(error.0),
    };
    if !current.members.keys().eq(units.keys())
        || units.iter().any(|(name, unit)| {
            unit.record.source_sha256 != sha256(current.members[name].as_bytes())
        })
    {
        report.dependency_freshness = LinkCheck::Inconsistent;
        return rejected("stale_dependency");
    }
    report.dependency_freshness = LinkCheck::Checked;

    let records: BTreeMap<_, _> = units
        .iter()
        .map(|(name, unit)| (name.clone(), unit.record.clone()))
        .collect();
    if let Err(incoherence) = check_link_edges(&records) {
        report.contract_coherence = LinkCheck::Inconsistent;
        return rejected(incoherence.reason());
    }
    if let Err((loader, reason)) = loader_closure(&units) {
        if loader {
            report.loader_closure = Some(LinkCheck::Inconsistent);
        } else {
            report.effect_closure = LinkCheck::Inconsistent;
        }
        return rejected(reason);
    }

    // Pinned interfaces are only the producer's claim until each unit is
    // rebuilt, and so re-verified, from the current sources.
    let mut rebuilt = Vec::new();
    for (name, unit) in &units {
        let stage = tempfile::tempdir().map_err(|_| BundleError("cannot stage recheck"))?;
        let compiled = match compile_unit(name, &current.members, stage.path()) {
            Ok(compiled) => compiled,
            Err(error) => return inconclusive(error.0),
        };
        if compiled.object_build != unit.record.object_build {
            return inconclusive("unit toolchain not reproduced");
        }
        if compiled.record_bytes != unit.record_bytes || compiled.object != unit.object {
            return rejected("unit_not_reproduced");
        }
        rebuilt.push((stage, compiled));
    }
    report.contract_coherence = LinkCheck::Checked;

    // The root's closure holds every unit's atoms, so it gets the same
    // wrapping-i64 source and LLVM rechecks as a merged multifile bundle.
    let root = units
        .keys()
        .position(|name| *name == current.root)
        .ok_or(BundleError("root source member mismatch"))?;
    let merged = &rebuilt[root].1.merged_source;
    match recheck_merged_source(merged, ADMISSION) {
        Ok(SourceRecheck::RecheckedWithinProfile) => report.module_verified = true,
        Ok(SourceRecheck::Refuted) => return rejected("source postcondition refuted"),
        Ok(SourceRecheck::Inconclusive) => return inconclusive("source recheck inconclusive"),
        Err(error) => return inconclusive(error.0),
    }
    let unit_ir: Vec<_> = rebuilt
        .iter()
        .map(|(_, compiled)| compiled.llvm.clone())
        .collect();
    let others = |index: usize| -> Vec<Vec<u8>> {
        unit_ir
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, ir)| ir.clone())
            .collect()
    };
    let Some(linked_ir) = linked_llvm_ir(&unit_ir[root], &others(root)) else {
        return inconclusive("LLVM IR or object parsing failed");
    };
    match tv::validate_native_module(merged, &linked_ir, tv::Options::default(), ADMISSION) {
        Ok(translation) => match translation.outcome {
            tv::Outcome::EquivalentWithinProfile => {}
            tv::Outcome::Different | tv::Outcome::UndefinedBehavior => {
                return rejected("LLVM IR differs from source")
            }
            tv::Outcome::Inconclusive => return inconclusive("LLVM recheck inconclusive"),
        },
        Err(_) => return inconclusive("native LLVM snapshot outside bounded module profile"),
    }

    let relink = tempfile::tempdir().map_err(|_| BundleError("cannot stage recheck"))?;
    let mut objects = Vec::new();
    for (name, unit) in &units {
        let object = object_path(relink.path(), name)?;
        fs::create_dir_all(object.parent().expect("unit object has a directory"))
            .map_err(|_| BundleError("cannot stage recheck"))?;
        write(&object, &unit.object)?;
        objects.push(object);
    }
    let relinked = relink.path().join(EXECUTABLE_FILE);
    let link_build = link(&objects, &relinked)?;
    if link_build != record.link_build {
        return inconclusive("linked toolchain or arguments not reproduced");
    }
    if read_regular(&relinked, MAX_COMPONENT_BYTES)? != executable {
        return rejected("link_not_reproduced");
    }
    report.effect_closure = LinkCheck::Checked;
    report.loader_closure = Some(LinkCheck::Checked);

    for (index, (stage, compiled)) in rebuilt.into_iter().enumerate() {
        let (Ok(ir_surface), Ok(object_surface)) = (
            tv::ir_function_surface(&compiled.llvm),
            object_symbol_surface(&compiled.object),
        ) else {
            return inconclusive("LLVM IR or object parsing failed");
        };
        if !object_symbols_correspond(&ir_surface, &object_surface)
            || object_call_edges_correspond(&ir_surface, &object_surface) == Some(false)
        {
            return rejected("native object differs from LLVM IR");
        }
        if object_call_edges_correspond(&ir_surface, &object_surface).is_none() {
            return inconclusive("direct call edges are not checkable");
        }
        let Ok(Some((corresponds, resolved_call_sites, object_translation))) =
            object_link_corresponds_with_providers(&compiled.object, &executable, None)
        else {
            return inconclusive("object link correspondence is not checkable");
        };
        if !corresponds {
            return rejected("linked executable differs from a unit object");
        }
        let data = ObjectRecheckData {
            stage,
            family: RecordFamily::Multifile,
            canonical_argv_hash: record.link_build.canonical_arguments_sha256.clone(),
            admission: ADMISSION,
            ir_surface,
            object_surface,
            object_link_correspondence: true,
            llvm_bytes: compiled.llvm,
            object_bytes: compiled.object,
            executable_bytes: executable.clone(),
            object_translation: Some(object_translation),
            resolved_call_sites,
            source_text: Some(compiled.merged_source),
            imported_ir: others(index),
        };
        match evaluate_rechecked_object(data) {
            Ok(ObjectAcceptance::Accepted(_)) => {}
            Ok(ObjectAcceptance::Inconclusive(reason)) => return inconclusive(&reason),
            Err(error) => return rejected(error.0),
        }
    }
    Ok((LinkOutcome::Accepted, None))
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use std::process::Command;

    fn assembled(assembly: &str) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let (input, output) = (dir.path().join("a.s"), dir.path().join("a.o"));
        fs::write(&input, assembly).unwrap();
        assert!(Command::new("cc")
            .arg("-c")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .status()
            .unwrap()
            .success());
        fs::read(output).unwrap()
    }

    fn function(name: &str, callee: Option<&str>) -> String {
        let call = callee.map_or(String::new(), |callee| format!("call {callee}\n"));
        format!(".text\n.globl {name}\n.type {name},@function\n{name}:\n{call}ret\n")
    }

    fn unit(assembly: &str, imports: &[&str]) -> PinnedUnit {
        let interface = AtomInterface {
            params: Vec::new(),
            return_type: "i64".into(),
            requires: "true".into(),
            ensures: "true".into(),
        };
        let record = LinkUnitRecord {
            schema_version: UNIT_SCHEMA.into(),
            unit: "unit.mm".into(),
            source_sha256: String::new(),
            exports: BTreeMap::new(),
            imports: imports
                .iter()
                .map(|name| {
                    (
                        (*name).to_owned(),
                        PinnedImport {
                            unit: "helper.mm".into(),
                            interface_sha256: interface.sha256(),
                            interface: interface.clone(),
                        },
                    )
                })
                .collect(),
            object_build: mumei_core::native_bundle::ObjectBuild {
                target_triple: String::new(),
                data_layout: String::new(),
                llvm_version: String::new(),
            },
            llvm_sha256: String::new(),
            object_sha256: String::new(),
        };
        PinnedUnit {
            record,
            record_bytes: Vec::new(),
            object: assembled(assembly),
        }
    }

    fn closure(units: Vec<(&str, PinnedUnit)>) -> Result<(), (bool, &'static str)> {
        loader_closure(
            &units
                .into_iter()
                .map(|(name, unit)| (name.to_owned(), unit))
                .collect(),
        )
    }

    #[test]
    fn loader_model_binds_each_import_to_one_static_definition() {
        let app = || unit(&function("main", Some("inc")), &["inc"]);
        let helper = || unit(&function("inc", None), &[]);
        assert_eq!(closure(vec![("a", app()), ("h", helper())]), Ok(()));
        assert_eq!(
            closure(vec![("a", app()), ("h", helper()), ("i", helper())]),
            Err((true, "duplicate_definition"))
        );
        assert_eq!(
            closure(vec![("h", helper())]),
            Err((true, "entry_point_violation"))
        );
        assert_eq!(
            closure(vec![("a", app())]),
            Err((false, "unprovided_effect"))
        );
        for imports in [&[][..], &["inc", "other"][..]] {
            let app = unit(&function("main", Some("inc")), imports);
            assert_eq!(
                closure(vec![("a", app), ("h", helper())]),
                Err((true, "undeclared_import"))
            );
        }
    }

    #[test]
    fn loader_model_rejects_loader_chosen_or_loader_run_code() {
        let base = function("main", None);
        for extra in [
            ".weak other\nother:\nret\n",
            ".weak absent\n.text\ncall absent\n",
            ".comm shared,8,8\n",
            ".type chosen,@gnu_indirect_function\n.globl chosen\nchosen:\nret\n",
            ".section .init_array,\"aw\"\n.quad main\n",
            ".section .init_array.00100,\"aw\"\n.quad main\n",
            ".section .preinit_array,\"aw\"\n.quad main\n",
            ".section .fini_array,\"aw\"\n.quad main\n",
            ".section .ctors,\"aw\"\n.quad main\n",
            ".section .init,\"ax\"\nnop\n",
            ".section .tbss,\"awT\",@nobits\n.zero 8\n",
            ".section renamed,\"aw\",@init_array\n.quad main\n",
            ".section renamed,\"aw\",@fini_array\n.quad main\n",
            ".section renamed,\"aw\",@preinit_array\n.quad main\n",
            ".section .text.g,\"axG\",@progbits,g,comdat\n.globl g\ng:\nret\n",
            ".data\n.globl one\n.type one,@gnu_unique_object\none:\n.quad 0\n",
        ] {
            let object = assembled(&format!("{base}{extra}"));
            assert!(loader_surface(&object).unwrap().is_none(), "{extra}");
        }
        let plain = assembled(&format!("{base}.section .initialised,\"a\"\n.quad 0\n"));
        assert!(loader_surface(&plain).unwrap().is_some());
    }
}
