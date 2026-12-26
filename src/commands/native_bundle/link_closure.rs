use super::{
    bounded_source_text, collect_multifile_sources, components, evaluate_rechecked_object,
    link_units, object_symbol_surface, read_regular, recheck_artifact_loaded,
    recheck_object_artifacts, recheck_snapshot_inputs, record_family, source_members,
    ObjectAcceptance, ObjectRecheckPipeline, RecordFamily, SnapshotInputs, SnapshotRecheck,
    SnapshotSource,
};
use mumei_core::native_bundle::{
    link_closure::{
        LinkCheck, LinkClosureReport, LinkOutcome, LinkProviderContract, ProviderKind,
        RegionIsolationPolicy, PROFILE_INDEPENDENT_UNITS, PROFILE_PROVIDED_EFFECTS,
    },
    link_units::UNIT_LINK_RECORD_FILE,
    load_pinned_multifile_record, member_name, multifile_refined_admission,
    prepare_multifile_source, BundleError, BundleFile, ContentIdentity, SourceRecheck, RECORD_FILE,
};
use mumei_core::parser::Atom;
use object::{
    Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionFlags, SectionKind, SymbolKind,
    SymbolSection,
};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::Path,
};

pub(super) fn run(
    bundle: &Path,
    source: &Path,
    build_id: &str,
    provider_contract: Option<&Path>,
) -> Result<(), BundleError> {
    let contract = provider_contract.map(read_provider_contract).transpose()?;
    let mut report = LinkClosureReport::new(build_id);
    if contract.is_some() {
        report.profile = PROFILE_PROVIDED_EFFECTS;
    }
    let units = !bundle.join(RECORD_FILE).exists() && bundle.join(UNIT_LINK_RECORD_FILE).exists();
    let (outcome, reason) = if units {
        if contract.is_some() {
            return Err(BundleError(
                "independently built units admit no provider contract",
            ));
        }
        report.profile = PROFILE_INDEPENDENT_UNITS;
        link_units::evaluate(bundle, source, &mut report)?
    } else {
        evaluate(bundle, source, contract.as_ref(), &mut report)?
    };
    report.outcome = outcome;
    report.linked_verified = outcome == LinkOutcome::Accepted;
    report.reason = reason;
    let bytes = serde_json::to_vec_pretty(&report)
        .map_err(|_| BundleError("cannot encode native link closure report"))?;
    {
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&bytes)
            .and_then(|()| stdout.write_all(b"\n"))
            .and_then(|()| stdout.flush())
            .map_err(|_| BundleError("cannot write native link closure report"))?;
    }
    match outcome {
        LinkOutcome::Accepted => Ok(()),
        LinkOutcome::Rejected => std::process::exit(1),
        LinkOutcome::Inconclusive => std::process::exit(3),
    }
}

fn read_provider_contract(path: &Path) -> Result<LinkProviderContract, BundleError> {
    let bytes = read_regular(path, 1024 * 1024)
        .map_err(|_| BundleError("cannot read native link provider contract"))?;
    LinkProviderContract::decode(&bytes)
}

fn source_requirements_provided(
    atoms: &[Atom],
    runtime_digest: Option<&str>,
    contract: Option<&LinkProviderContract>,
) -> bool {
    let Some(contract) = contract else {
        return runtime_digest.is_none()
            && atoms.iter().all(|atom| {
                atom.effects.is_empty()
                    && atom.effect_pre.is_empty()
                    && atom.effect_post.is_empty()
                    && atom.resources.is_empty()
            });
    };
    if runtime_digest.is_some() && contract.runtime_source_sha256.as_deref() != runtime_digest {
        return false;
    }
    let effects: HashMap<_, _> = contract
        .provided_effects
        .iter()
        .map(|provider| (provider.effect.as_str(), provider.provider_kind))
        .collect();
    let resources: HashSet<_> = contract
        .provided_resources
        .iter()
        .map(String::as_str)
        .collect();
    atoms.iter().all(|atom| {
        atom.effects
            .iter()
            .map(|effect| &effect.name)
            .chain(atom.effect_pre.keys())
            .chain(atom.effect_post.keys())
            .all(|effect| match effects.get(effect.as_str()) {
                Some(ProviderKind::Host) => true,
                Some(ProviderKind::EmbeddedRuntime) => runtime_digest.is_some(),
                None => false,
            })
            && atom
                .resources
                .iter()
                .all(|resource| resources.contains(resource.as_str()))
    })
}

fn region_isolated(bytes: &[u8], policy: &RegionIsolationPolicy) -> Result<bool, object::Error> {
    let file = object::File::parse(bytes)?;
    let owned_sections: HashSet<_> = policy
        .runtime_owned_sections
        .iter()
        .map(String::as_str)
        .collect();
    let owned_symbols: HashSet<_> = policy
        .runtime_owned_symbols
        .iter()
        .map(String::as_str)
        .collect();
    let reserved_symbol = |name: &str| {
        owned_symbols.contains(name)
            || policy
                .forbidden_symbol_prefixes
                .iter()
                .any(|prefix| name.starts_with(prefix))
    };
    let writable_storage = |section: &object::Section<'_, '_>| match section.flags() {
        SectionFlags::Elf { sh_flags, .. } => {
            sh_flags.contains(object::elf::SHF_WRITE | object::elf::SHF_ALLOC)
        }
        _ => matches!(
            section.kind(),
            SectionKind::Data
                | SectionKind::UninitializedData
                | SectionKind::Tls
                | SectionKind::UninitializedTls
                | SectionKind::TlsVariables
        ),
    };
    let relocation_symbol_is_reserved = |index| -> Result<bool, object::Error> {
        let symbol = file.symbol_by_index(index)?;
        if reserved_symbol(symbol.name()?) {
            return Ok(true);
        }
        if let Some(index) = symbol.section_index() {
            return Ok(owned_sections.contains(file.section_by_index(index)?.name()?));
        }
        Ok(false)
    };

    for section in file.sections() {
        if owned_sections.contains(section.name()?)
            || (!policy.allow_module_writable_data
                && writable_storage(&section)
                && section.size() > 0)
        {
            return Ok(false);
        }
        if section.kind() == SectionKind::Text {
            for (_, relocation) in section.relocations() {
                let reserved = match relocation.target() {
                    RelocationTarget::Symbol(index) => relocation_symbol_is_reserved(index)?,
                    RelocationTarget::Section(index) => {
                        owned_sections.contains(file.section_by_index(index)?.name()?)
                    }
                    RelocationTarget::Absolute => false,
                    _ => return Ok(false),
                };
                if reserved
                    || relocation
                        .subtractor()
                        .map(relocation_symbol_is_reserved)
                        .transpose()?
                        .unwrap_or(false)
                {
                    return Ok(false);
                }
            }
        }
    }
    for symbol in file.symbols() {
        if !(symbol.is_definition()
            || matches!(
                symbol.section(),
                SymbolSection::Absolute | SymbolSection::Common
            )
            || (symbol.section_index().is_some() && symbol.kind() != SymbolKind::Section))
            || symbol.kind() == SymbolKind::File
        {
            continue;
        }
        if reserved_symbol(symbol.name()?) {
            return Ok(false);
        }
        if !policy.allow_module_writable_data {
            if symbol.section() == SymbolSection::Common {
                return Ok(false);
            }
            if symbol.kind() == SymbolKind::Data {
                if let Some(index) = symbol.section_index() {
                    if writable_storage(&file.section_by_index(index)?) {
                        return Ok(false);
                    }
                }
            }
        }
    }
    Ok(true)
}

fn evaluate(
    bundle: &Path,
    source: &Path,
    contract: Option<&LinkProviderContract>,
    report: &mut LinkClosureReport<'_>,
) -> Result<(LinkOutcome, Option<String>), BundleError> {
    let record_bytes = read_regular(&bundle.join(RECORD_FILE), 1024 * 1024)?;
    if record_family(&record_bytes)? != RecordFamily::Multifile {
        return Err(BundleError(
            "link closure requires a multifile native bundle",
        ));
    }
    let record = load_pinned_multifile_record(&record_bytes, report.build_id)?;
    let pinned_members = source_members(bundle)?;
    for (name, text) in &pinned_members {
        if record.sources.get(name) != Some(&ContentIdentity::of(text.as_bytes())) {
            return Err(BundleError("missing or replaced pinned source member"));
        }
    }
    if pinned_members.len() != record.sources.len() {
        return Err(BundleError("missing or replaced pinned source member"));
    }

    // Offline replay checks archived members. Link admission must also resolve
    // the current tree, then recheck exactly the same bytes it compared.
    let root_text = match bounded_source_text(source) {
        Ok(text) => text,
        Err(error) => return Ok((LinkOutcome::Inconclusive, Some(error.0.into()))),
    };
    // A changed root is already stale, even if its new imports cannot be resolved.
    let root_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(BundleError("invalid source member name"))
        .and_then(member_name);
    let root_name = match root_name {
        Ok(name) => name,
        Err(error) => return Ok((LinkOutcome::Inconclusive, Some(error.0.into()))),
    };
    if root_name != record.source_files.root
        || pinned_members.get(&record.source_files.root) != Some(&root_text)
    {
        report.dependency_freshness = LinkCheck::Inconsistent;
        return Ok((LinkOutcome::Rejected, Some("stale_dependency".into())));
    }
    let current = collect_multifile_sources(&root_text, source);
    let current = match current {
        Ok(current) => current,
        Err(error) => return Ok((LinkOutcome::Inconclusive, Some(error.0.into()))),
    };
    if current.members != pinned_members {
        report.dependency_freshness = LinkCheck::Inconsistent;
        return Ok((LinkOutcome::Rejected, Some("stale_dependency".into())));
    }
    let admission = multifile_refined_admission(&record.profile)?;
    let prepared = prepare_multifile_source(&current.root, &current.members, admission)?;
    if prepared.import_graph_sha256 != record.source_files.import_graph_sha256 {
        report.dependency_freshness = LinkCheck::Inconsistent;
        return Ok((LinkOutcome::Rejected, Some("stale_dependency".into())));
    }
    report.dependency_freshness = LinkCheck::Checked;

    // Declarations and perform stubs don't establish a provider: only an
    // explicit caller-supplied contract can authorize external requirements.
    if !source_requirements_provided(
        &prepared.atoms,
        record.link_build.runtime_source_sha256.as_deref(),
        contract,
    ) {
        report.effect_closure = LinkCheck::Inconsistent;
        return Ok((LinkOutcome::Rejected, Some("unprovided_effect".into())));
    }

    let SnapshotRecheck {
        source,
        llvm,
        loaded,
        family,
    } = recheck_snapshot_inputs(
        SnapshotInputs {
            record: record_bytes,
            files: components(bundle)?,
            family: RecordFamily::Multifile,
            source: SnapshotSource::Multifile {
                members: current.members,
                root: current.root,
            },
        },
        report.build_id,
    )?;
    if source == SourceRecheck::Refuted {
        return Ok((
            LinkOutcome::Rejected,
            Some("source postcondition refuted".into()),
        ));
    }
    report.module_verified = source == SourceRecheck::RecheckedWithinProfile;
    let artifact = recheck_artifact_loaded(bundle, llvm?, loaded, family)?;
    let mut provided_undefined = None;
    if let Some(stage) = &artifact.stage {
        let object = read_regular(
            &stage.path().join(BundleFile::Object.file_name()),
            super::MAX_COMPONENT_BYTES,
        )?;
        let Ok(surface) = object_symbol_surface(&object) else {
            return Ok((
                LinkOutcome::Inconclusive,
                Some("cannot inspect reproduced object".into()),
            ));
        };
        // Check the reproduced object's boundary, not only the source claims.
        let provided_symbols: HashSet<_> = contract
            .into_iter()
            .flat_map(|contract| {
                contract
                    .provided_symbols
                    .iter()
                    .chain(
                        contract
                            .provided_effects
                            .iter()
                            .filter(|provider| {
                                provider.provider_kind == ProviderKind::Host
                                    || record.link_build.runtime_source_sha256.is_some()
                            })
                            .flat_map(|provider| &provider.symbols),
                    )
                    .map(String::as_str)
            })
            .collect();
        if surface
            .undefined
            .iter()
            .any(|symbol| !provided_symbols.contains(symbol.as_str()))
        {
            report.effect_closure = LinkCheck::Inconsistent;
            return Ok((LinkOutcome::Rejected, Some("unprovided_effect".into())));
        }
        report.effect_closure = LinkCheck::Checked;
        if contract.is_some() {
            provided_undefined = Some(surface.undefined);
        }
        if let Some(policy) = contract.and_then(|contract| contract.region_isolation.as_ref()) {
            // Reproduced sections, symbols and relocations include storage and
            // references introduced after source analysis; inspect them directly.
            match region_isolated(&object, policy) {
                Ok(true) => report.runtime_region_isolation = LinkCheck::Checked,
                Ok(false) => {
                    report.runtime_region_isolation = LinkCheck::Inconsistent;
                    return Ok((
                        LinkOutcome::Rejected,
                        Some("region_isolation_violation".into()),
                    ));
                }
                Err(_) => {
                    return Ok((
                        LinkOutcome::Inconclusive,
                        Some("cannot inspect reproduced object regions".into()),
                    ));
                }
            }
        }
    }
    // Object-only acceptance is insufficient for a linked claim.
    match recheck_object_artifacts(artifact, false, provided_undefined.as_ref())? {
        ObjectRecheckPipeline::Different(reason) => {
            Ok((LinkOutcome::Rejected, Some(reason.into())))
        }
        ObjectRecheckPipeline::Inconclusive(reason) => {
            Ok((LinkOutcome::Inconclusive, Some(reason.into())))
        }
        ObjectRecheckPipeline::Rechecked(data) => match evaluate_rechecked_object(*data) {
            Ok(ObjectAcceptance::Accepted(_)) => Ok((LinkOutcome::Accepted, None)),
            Ok(ObjectAcceptance::Inconclusive(reason)) => {
                Ok((LinkOutcome::Inconclusive, Some(reason)))
            }
            Err(error) => Ok((LinkOutcome::Rejected, Some(error.0.into()))),
        },
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use mumei_core::{native_bundle::link_closure::PROVIDER_CONTRACT_SCHEMA, parser::parse_atom};
    use serde_json::json;
    use std::{fs, process::Command};

    #[test]
    fn source_requirements_cover_effect_state_keys_resources_and_the_runtime_pin() {
        let digest = "a".repeat(64);
        let contract: LinkProviderContract = serde_json::from_value(json!({
            "schema_version": PROVIDER_CONTRACT_SCHEMA,
            "provided_effects": [
                {"effect": "Before", "provider_kind": "host", "symbols": ["host_before"]},
                {"effect": "After", "provider_kind": "embedded_runtime", "symbols": []},
            ],
            "provided_resources": ["Handle"],
            "runtime_source_sha256": digest,
        }))
        .unwrap();
        contract.validate().unwrap();
        let mut atoms = [parse_atom("atom main() -> i64 ensures: true; body: { 0 };")];
        assert!(source_requirements_provided(&atoms, None, None));
        assert!(source_requirements_provided(&atoms, None, Some(&contract)));
        atoms[0].effect_pre.insert("Before".into(), "Idle".into());
        atoms[0].effect_post.insert("After".into(), "Done".into());
        atoms[0].resources.push("Handle".into());
        assert!(source_requirements_provided(
            &atoms,
            Some(&digest),
            Some(&contract)
        ));
        assert!(!source_requirements_provided(&atoms, Some(&digest), None));
        assert!(!source_requirements_provided(&atoms, None, Some(&contract)));
        assert!(!source_requirements_provided(
            &atoms,
            Some(&"b".repeat(64)),
            Some(&contract)
        ));
        atoms[0].resources.push("Missing".into());
        assert!(!source_requirements_provided(
            &atoms,
            Some(&digest),
            Some(&contract)
        ));
        atoms[0].resources.pop();
        atoms[0].effect_pre.insert("Missing".into(), "Idle".into());
        assert!(!source_requirements_provided(
            &atoms,
            Some(&digest),
            Some(&contract)
        ));
        atoms[0].effect_pre.remove("Missing");
        atoms[0].effect_post.insert("Missing".into(), "Done".into());
        assert!(!source_requirements_provided(
            &atoms,
            Some(&digest),
            Some(&contract)
        ));
    }

    fn assembled(source: &str) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let asm = dir.path().join("regions.s");
        let obj = dir.path().join("regions.o");
        fs::write(&asm, format!("{source}\n")).unwrap();
        let status = Command::new("cc")
            .arg("-c")
            .arg(asm)
            .arg("-o")
            .arg(&obj)
            .status()
            .unwrap();
        assert!(status.success());
        fs::read(obj).unwrap()
    }

    #[test]
    fn region_isolation_rechecks_section_symbol_and_text_relocation_names() {
        let obj = assembled(
            ".text\n.globl module_fun\n.type module_fun,@function\nmodule_fun:\ncall runtime_fun\nret\n.section .reserved,\"a\"\n.byte 0",
        );
        assert!(region_isolated(&obj, &RegionIsolationPolicy::default()).unwrap());
        for policy in [
            RegionIsolationPolicy {
                runtime_owned_sections: vec![".reserved".into()],
                ..Default::default()
            },
            RegionIsolationPolicy {
                runtime_owned_symbols: vec!["module_fun".into()],
                ..Default::default()
            },
            RegionIsolationPolicy {
                runtime_owned_symbols: vec!["runtime_fun".into()],
                ..Default::default()
            },
            RegionIsolationPolicy {
                forbidden_symbol_prefixes: vec!["module_".into()],
                ..Default::default()
            },
            RegionIsolationPolicy {
                forbidden_symbol_prefixes: vec!["runtime_".into()],
                ..Default::default()
            },
        ] {
            assert!(!region_isolated(&obj, &policy).unwrap(), "{policy:?}");
        }
        let no_text_relocation = assembled(".data\n.quad runtime_fun");
        let policy = RegionIsolationPolicy {
            forbidden_symbol_prefixes: vec!["runtime_".into()],
            allow_module_writable_data: true,
            ..Default::default()
        };
        assert!(region_isolated(&no_text_relocation, &policy).unwrap());
        assert!(region_isolated(b"not an object", &policy).is_err());
    }

    #[test]
    fn region_isolation_checks_data_and_bss_even_for_zero_sized_data_symbols() {
        for source in [
            ".data\n.byte 1",
            ".bss\n.space 1",
            ".section .tdata,\"awT\",@progbits\n.byte 1",
            ".section .tbss,\"awT\",@nobits\n.space 1",
            ".comm storage,8,8",
            ".data\n.globl storage\n.type storage,@object\nstorage:",
        ] {
            let obj = assembled(source);
            assert!(!region_isolated(&obj, &RegionIsolationPolicy::default()).unwrap());
            let allow_data = RegionIsolationPolicy {
                allow_module_writable_data: true,
                ..Default::default()
            };
            assert!(region_isolated(&obj, &allow_data).unwrap());
        }
        let rodata = assembled(".section .rodata\n.byte 1");
        assert!(region_isolated(&rodata, &RegionIsolationPolicy::default()).unwrap());
    }
}
