use super::{
    bounded_source_text, collect_multifile_sources, components, evaluate_rechecked_object,
    object_symbol_surface, read_regular, recheck_artifact_loaded, recheck_object_artifacts,
    recheck_snapshot_inputs, record_family, source_members, ObjectAcceptance,
    ObjectRecheckPipeline, RecordFamily, SnapshotInputs, SnapshotRecheck, SnapshotSource,
};
use mumei_core::native_bundle::{
    link_closure::{LinkCheck, LinkClosureReport, LinkOutcome},
    load_pinned_multifile_record, member_name, multifile_refined_admission,
    prepare_multifile_source, BundleError, BundleFile, ContentIdentity, SourceRecheck, RECORD_FILE,
};
use std::{io::Write, path::Path};

pub(super) fn run(bundle: &Path, source: &Path, build_id: &str) -> Result<(), BundleError> {
    let mut report = LinkClosureReport::new(build_id);
    let (outcome, reason) = evaluate(bundle, source, &mut report)?;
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

fn evaluate(
    bundle: &Path,
    source: &Path,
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

    // A declaration or a generated perform stub is not a provider. In v1
    // there are no external providers, including the embedded runtime.
    if prepared.atoms.iter().any(|atom| {
        !atom.effects.is_empty()
            || !atom.effect_pre.is_empty()
            || !atom.effect_post.is_empty()
            || !atom.resources.is_empty()
    }) || record.link_build.runtime_source_sha256.is_some()
    {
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
        if !surface.undefined.is_empty() {
            report.effect_closure = LinkCheck::Inconsistent;
            return Ok((LinkOutcome::Rejected, Some("unprovided_effect".into())));
        }
        report.effect_closure = LinkCheck::Checked;
    }
    // Object-only acceptance is insufficient for a linked claim.
    match recheck_object_artifacts(artifact, false)? {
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
