use super::*;
use mumei_core::claimbook::{ChainCoverageReference, TransformationCellSummary};
use mumei_core::transformation_edge::{
    project_chain_coverage_cell, ChainCoverageCell, ChainCoverageContext, ChainCoverageLegacyStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCHEMA: &str = "mumei.chain-coverage/v1";
const MAX_MATRIX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Verified,
    Unknown,
    Unchecked,
    NotApplicable,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cell {
    status: Status,
    reason: String,
    evidence: Option<EvidenceRef>,
    profile: Option<String>,
    domain: Option<Value>,
    z3_version: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceRef {
    kind: String,
    sha256: String,
    entry: String,
}

impl Cell {
    fn absent(reason: &str) -> Self {
        Self {
            status: Status::Unchecked,
            reason: reason.into(),
            evidence: None,
            profile: None,
            domain: None,
            z3_version: None,
        }
    }

    fn recorded(mut self, kind: &str, digest: &str, entry: &str) -> Self {
        self.evidence = Some(EvidenceRef {
            kind: kind.into(),
            sha256: digest.into(),
            entry: entry.into(),
        });
        self
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    requires: String,
    hir_sha256: Option<String>,
    mir_sha256: Option<String>,
    source: Cell,
    hir_mir: Cell,
    llvm_tv: Cell,
    machine_lift: Cell,
    independent_semantics: Cell,
    native_acceptance: Cell,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Matrix {
    schema_version: String,
    native_bundle_build_id: String,
    source_sha256: String,
    source_inputs: BTreeMap<String, String>,
    bundle_profile: String,
    source_profile: String,
    llvm_version: String,
    target_triple: String,
    atoms: BTreeMap<String, Row>,
}

fn projection_status(status: Status) -> ChainCoverageLegacyStatus {
    match status {
        Status::Verified => ChainCoverageLegacyStatus::Verified,
        Status::Unknown => ChainCoverageLegacyStatus::Unknown,
        Status::Unchecked => ChainCoverageLegacyStatus::Unchecked,
        Status::NotApplicable => ChainCoverageLegacyStatus::NotApplicable,
    }
}

fn projection_cell(cell: &Cell) -> ChainCoverageCell {
    ChainCoverageCell {
        status: projection_status(cell.status),
        reason: cell.reason.clone(),
        evidence: cell.evidence.as_ref().map(|evidence| {
            mumei_core::transformation_edge::EvidenceReference {
                kind: evidence.kind.clone(),
                sha256: evidence.sha256.clone(),
                entry: evidence.entry.clone(),
            }
        }),
        profile: cell.profile.clone(),
        domain: cell.domain.clone(),
        z3_version: cell.z3_version.clone(),
    }
}

fn project_transformation_rows(matrix: &Matrix) -> Vec<TransformationCellSummary> {
    let mut projections = Vec::new();
    for (row_key, row) in &matrix.atoms {
        let context = ChainCoverageContext {
            matrix_schema_version: matrix.schema_version.clone(),
            llvm_version: matrix.llvm_version.clone(),
            target_triple: matrix.target_triple.clone(),
            native_bundle_build_id: matrix.native_bundle_build_id.clone(),
            source_closure_sha256: matrix.source_sha256.clone(),
            source_inputs: matrix.source_inputs.clone(),
            matrix_row_key: row_key.clone(),
            bundle_profile: matrix.bundle_profile.clone(),
        };
        for (cell_name, cell) in [
            ("hir_mir", &row.hir_mir),
            ("llvm_tv", &row.llvm_tv),
            ("machine_lift", &row.machine_lift),
            ("independent_semantics", &row.independent_semantics),
            ("native_acceptance", &row.native_acceptance),
        ] {
            let projection =
                project_chain_coverage_cell(cell_name, &projection_cell(cell), &context);
            projections.push(match projection {
                Ok(edge) => TransformationCellSummary::from_chain_edge(row_key, cell_name, edge),
                Err(error) => {
                    TransformationCellSummary::projection_error(row_key, cell_name, error)
                }
            });
        }
    }
    projections
}

struct BundleBinding {
    source_sha256: String,
    source_inputs: BTreeMap<String, String>,
    bundle_profile: String,
    source_profile: String,
    object: ObjectBuild,
    atoms: BTreeMap<String, ModuleAtomBinding>,
    files: BTreeMap<BundleFile, Vec<u8>>,
    family: Option<RecordFamily>,
}

fn load_binding(
    bundle: &Path,
    source: &Path,
    id: &str,
    bounded: bool,
    loan: bool,
) -> Result<BundleBinding, BundleError> {
    if loan {
        if bounded {
            return Err(BundleError(
                "loan and bounded aggregates cannot be combined",
            ));
        }
        let loaded = load_single_writable_loan(bundle, source, id)?;
        return Ok(BundleBinding {
            source_sha256: loaded.record.source.sha256,
            source_inputs: BTreeMap::new(),
            bundle_profile: loaded.record.profile.clone(),
            source_profile: loaded.record.profile,
            object: loaded.record.object_build,
            atoms: BTreeMap::new(),
            files: loaded.files,
            family: None,
        });
    }
    let SnapshotInputs {
        record,
        files,
        family,
        source,
    } = read_snapshot_inputs_with_options(bundle, source, id, bounded)?;
    let (source, bundle_profile, object, source_inputs) = match (family, source) {
        (RecordFamily::Single, SnapshotSource::Text(text)) => {
            check_identity(&record, id, &text, &files)?;
            let pinned = load_pinned_record(&record, id)?;
            let single = pinned.source;
            (
                ModuleSourceBinding {
                    source_sha256: single.source_sha256,
                    source_profile: single.source_profile,
                    atoms: BTreeMap::from([(
                        "main".into(),
                        ModuleAtomBinding {
                            atom_content_hash: single.atom_content_hash,
                            specification_sha256: single.specification_sha256,
                            implementation_sha256: single.implementation_sha256,
                            hir_sha256: single.hir_sha256,
                            mir_sha256: single.mir_sha256,
                            translator_ir_sha256: single.translator_ir_sha256,
                        },
                    )]),
                    hir_encoding: single.hir_encoding,
                    mir_encoding: single.mir_encoding,
                    translator_version: single.translator_version,
                    bridge_lemma_hash: single.bridge_lemma_hash,
                    compiler_version: single.compiler_version,
                    source_dependencies_sha256: single.source_dependencies_sha256,
                },
                pinned.profile,
                pinned.object_build,
                BTreeMap::new(),
            )
        }
        (RecordFamily::Module, SnapshotSource::Text(text)) => {
            check_module_identity_with_options(&record, id, &text, &files, bounded)?;
            let pinned = load_pinned_module_record_with_options(&record, id, bounded)?;
            (
                pinned.source,
                pinned.profile,
                pinned.object_build,
                BTreeMap::new(),
            )
        }
        (RecordFamily::Multifile, SnapshotSource::Multifile { root, members }) => {
            check_multifile_identity_with_options(&record, id, &root, &members, &files, bounded)?;
            let pinned = load_pinned_multifile_record_with_options(&record, id, bounded)?;
            (
                pinned.source,
                pinned.profile,
                pinned.object_build,
                pinned
                    .sources
                    .into_iter()
                    .map(|(name, pin)| (name, pin.sha256))
                    .collect(),
            )
        }
        _ => return Err(BundleError("invalid bundle record/source family")),
    };
    Ok(BundleBinding {
        source_sha256: source.source_sha256,
        source_inputs,
        bundle_profile,
        source_profile: source.source_profile,
        object,
        atoms: source.atoms,
        files,
        family: Some(family),
    })
}

fn read_pin(args: &[String], limit: u64) -> Result<Option<(Vec<u8>, &str)>, BundleError> {
    match args {
        [] => Ok(None),
        [path, expected] if is_digest(expected) => {
            let bytes = read_regular(Path::new(path), limit)?;
            if sha256(&bytes) != *expected {
                return Err(BundleError("chain coverage evidence digest mismatch"));
            }
            Ok(Some((bytes, expected)))
        }
        _ => Err(BundleError(
            "chain coverage evidence requires a path and SHA-256 pin",
        )),
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, BundleError> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(BundleError("invalid chain coverage evidence field"))
}

fn report_cell(value: &Value, status: Status, reason: &str) -> Result<Cell, BundleError> {
    let mut cell = Cell::absent(reason);
    cell.status = status;
    cell.profile = Some(str_field(value, "scope")?.into());
    cell.domain = Some(Value::String(str_field(value, "input_domain")?.into()));
    cell.z3_version = value["z3_version"].as_str().map(str::to_owned);
    Ok(cell)
}

fn machine_cells(report: &Value, digest: &str, symbol: &str) -> Result<(Cell, Cell), BundleError> {
    let raw = &report["functions"][symbol];
    let machine = match raw["outcome"].as_str() {
        None => Cell::absent("no per-function machine TV outcome"),
        Some(outcome) => {
            let status = match outcome {
                "equivalent_within_profile" if report["solver_policy"] == "admitted" => {
                    Status::Verified
                }
                "equivalent_within_profile" => Status::Unchecked,
                "unknown" => Status::Unknown,
                "outside_profile"
                    if raw["reason"]
                        .as_str()
                        .is_some_and(is_independent_semantics_rejection) =>
                {
                    Status::Unchecked
                }
                "outside_profile" => Status::NotApplicable,
                "different" => Status::Unchecked,
                _ => return Err(BundleError("unrecognized machine TV outcome")),
            };
            let reason = if outcome == "equivalent_within_profile" && status == Status::Unchecked {
                "machine TV solver admission was not established by this report"
            } else {
                raw["reason"].as_str().unwrap_or(outcome)
            };
            report_cell(report, status, reason)?.recorded("machine_tv", digest, symbol)
        }
    };
    let independent = &report["independent_semantics"]["functions"][symbol];
    let independent = match independent["status"].as_str() {
        None => Cell::absent("no per-function independent instruction evidence"),
        Some(status) => {
            let verified = independent["checked_instruction_count"]
                .as_u64()
                .is_some_and(|n| n > 0)
                && independent["unchecked_instruction_count"].as_u64() == Some(0)
                && independent["mismatch_count"].as_u64() == Some(0)
                && status == "checked_all";
            let mut cell = report_cell(
                report,
                if verified {
                    Status::Verified
                } else {
                    Status::Unchecked
                },
                status,
            )?
            .recorded("independent_semantics", digest, symbol);
            cell.profile = report["independent_semantics"]["mode"]
                .as_str()
                .map(str::to_owned);
            cell.domain = Some(serde_json::json!("lifted_instruction_observables_only"));
            cell
        }
    };
    Ok((machine, independent))
}

pub(super) fn write_matrix(
    bundle: &Path,
    source: &Path,
    id: &str,
    [llvm_args, machine_args, acceptance_args]: [&[String]; 3],
    bounded: bool,
    loan: bool,
) -> Result<(), BundleError> {
    let matrix = build_matrix(
        bundle,
        source,
        id,
        [llvm_args, machine_args, acceptance_args],
        bounded,
        loan,
    )?;
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, &matrix)
        .map_err(|_| BundleError("cannot write chain coverage matrix"))?;
    output
        .write_all(b"\n")
        .map_err(|_| BundleError("cannot write chain coverage matrix"))
}

fn build_matrix(
    bundle: &Path,
    source: &Path,
    id: &str,
    [llvm_args, machine_args, acceptance_args]: [&[String]; 3],
    bounded: bool,
    loan: bool,
) -> Result<Matrix, BundleError> {
    let binding = load_binding(bundle, source, id, bounded, loan)?;
    if let Some(family) = binding
        .family
        .filter(|_| !machine_args.is_empty() || !acceptance_args.is_empty())
    {
        machine_tv_admission_for_record(family, Some(&binding.bundle_profile))?;
    }
    if loan && (!llvm_args.is_empty() || !machine_args.is_empty() || !acceptance_args.is_empty()) {
        return Err(BundleError(
            "loan evidence has a different scope from the ordinary native reports",
        ));
    }
    let llvm = read_pin(llvm_args, MAX_EVIDENCE_BYTES)?
        .map(|(bytes, digest)| {
            object_acceptance::decode_unique(&bytes)?;
            let report = evidence::decode(&bytes)?;
            if report.coverage_inputs().0 != id {
                return Err(BundleError("LLVM evidence build identity mismatch"));
            }
            Ok((report, digest))
        })
        .transpose()?;
    let machine = read_pin(machine_args, MAX_EVIDENCE_BYTES)?
        .map(|(bytes, digest)| {
            let report = object_acceptance::decode_unique(&bytes)?;
            if report["schema_version"] != "mumei.machine-code-tv/v1"
                || report["build_id"] != id
                || !report["functions"].is_object()
            {
                return Err(BundleError("invalid or unbound machine TV evidence"));
            }
            Ok((report, digest))
        })
        .transpose()?;
    let acceptance = read_pin(acceptance_args, MAX_EVIDENCE_BYTES)?
        .map(|(bytes, digest)| {
            let report = object_acceptance::decode(&bytes)?;
            if report["build_id"] != id
                || report["llvm_sha256"] != sha256(&binding.files[&BundleFile::LlvmIr])
                || report["object_sha256"] != sha256(&binding.files[&BundleFile::Object])
            {
                return Err(BundleError("object acceptance artifact identity mismatch"));
            }
            Ok((report, digest))
        })
        .transpose()?;
    let cert_bytes = &binding.files[&BundleFile::Certificate];
    let cert: proof_cert::ProofCertificate = serde_json::from_slice(cert_bytes)
        .map_err(|_| BundleError("invalid chain coverage certificate"))?;
    let cert_digest = sha256(cert_bytes);
    let llvm_digest = sha256(&binding.files[&BundleFile::LlvmIr]);
    let mut rows = BTreeMap::new();
    for atom in cert.atoms {
        let name = &atom.name;
        let symbol = if name == "main" {
            "__mumei_user_main"
        } else {
            name
        };
        let mut row = Row {
            requires: atom.requires,
            hir_sha256: None,
            mir_sha256: None,
            source: Cell::absent("no scoped source verdict"),
            hir_mir: Cell::absent("no pinned HIR/MIR identities"),
            llvm_tv: Cell::absent("no pinned LLVM TV evidence"),
            machine_lift: Cell::absent("no pinned machine TV evidence"),
            independent_semantics: Cell::absent("no pinned independent instruction evidence"),
            native_acceptance: Cell::absent("no pinned object acceptance evidence"),
        };
        if let Some(pin) = binding.atoms.get(name) {
            row.source = Cell {
                status: Status::Verified,
                reason: "producer certificate records verified / unsat; not replayed".into(),
                profile: Some(binding.source_profile.clone()),
                domain: Some(serde_json::json!({"requires": row.requires})),
                z3_version: Some(cert.z3_version.clone()),
                evidence: None,
            }
            .recorded("proof-cert.json", &cert_digest, name);
            row.hir_sha256 = Some(pin.hir_sha256.clone());
            row.mir_sha256 = Some(pin.mir_sha256.clone());
            row.hir_mir = Cell {
                status: Status::Unchecked,
                reason:
                    "HIR/MIR fingerprints match rebuilt identities; no semantic equivalence check"
                        .into(),
                profile: Some(binding.source_profile.clone()),
                domain: Some(serde_json::json!("compiler_local_identity_only")),
                ..Cell::absent("")
            }
            .recorded(RECORD_FILE, id, name);
        }
        if let Some((report, digest)) = &llvm {
            let obligation = format!("{name}_source_to_llvm_user_body");
            let specification = format!("native-source.mm#{name}.body");
            let mut matched = report
                .coverage_inputs()
                .1
                .iter()
                .filter(|entry| entry.obligation_id == obligation);
            if let Some(entry) = matched.next() {
                if matched.next().is_some()
                    || entry.subject.sha256 != llvm_digest
                    || entry.specification.id != specification
                    || entry.specification.sha256 != binding.source_sha256
                    || entry.semantics.target_triple.as_deref()
                        != Some(&binding.object.target_triple)
                    || entry.method != "deductive_proof"
                    || entry.execution != "completed"
                    || entry.result != "established"
                    || entry.correspondence.status != "validated"
                {
                    return Err(BundleError("invalid or unbound per-atom LLVM TV evidence"));
                }
                row.llvm_tv = Cell {
                    status: Status::Verified,
                    reason: "source-to-LLVM user-body correspondence within recorded profile"
                        .into(),
                    profile: Some(entry.semantics.profile.clone()),
                    domain: Some(
                        serde_json::json!({"requires": row.requires, "scope": entry.scope}),
                    ),
                    z3_version: Some(entry.provenance.tool.version.clone()),
                    evidence: None,
                }
                .recorded("llvm_tv", digest, &obligation);
            }
        }
        if let Some((report, digest)) = &machine {
            (row.machine_lift, row.independent_semantics) = machine_cells(report, digest, symbol)?;
        }
        if let Some((report, digest)) = &acceptance {
            if report["accepted"] == true
                && report["acceptance"] == "evaluated"
                && report["functions"][symbol]["outcome"] == "equivalent_within_profile"
            {
                row.native_acceptance = report_cell(
                    report,
                    Status::Verified,
                    "accepted within the descriptor's object scope",
                )?
                .recorded("object_acceptance", digest, symbol);
                if row.machine_lift.status != Status::Verified {
                    row.machine_lift =
                        report_cell(report, Status::Verified, "equivalent_within_profile")?
                            .recorded("object_acceptance", digest, symbol);
                }
            }
        }
        if loan {
            row.llvm_tv = Cell {
                status: Status::NotApplicable,
                ..Cell::absent("ordinary LLVM TV does not cover the single writable loan profile")
            };
            row.machine_lift = Cell {
                status: Status::NotApplicable,
                ..Cell::absent(
                    "ordinary machine TV does not cover the single writable loan profile",
                )
            };
            row.independent_semantics = Cell { status: Status::NotApplicable, ..Cell::absent("ordinary independent instruction semantics does not cover the single writable loan profile") };
        }
        rows.insert(atom.name, row);
    }
    Ok(Matrix {
        schema_version: SCHEMA.into(),
        native_bundle_build_id: id.into(),
        source_sha256: binding.source_sha256,
        source_inputs: binding.source_inputs,
        bundle_profile: binding.bundle_profile,
        source_profile: binding.source_profile,
        llvm_version: binding.object.llvm_version,
        target_triple: binding.object.target_triple,
        atoms: rows,
    })
}

#[cfg(test)]
pub(super) fn bounded_coverage(
    bundle: &Path,
    source: &Path,
    id: &str,
    report: &[String],
) -> Result<Value, BundleError> {
    serde_json::to_value(build_matrix(
        bundle,
        source,
        id,
        [report, &[], &[]],
        true,
        false,
    )?)
    .map_err(|_| BundleError("cannot encode chain coverage matrix"))
}

pub(crate) fn claim_reference(
    args: &[String],
    input: &Path,
    source: &str,
) -> Result<
    Option<(
        ChainCoverageReference,
        Vec<TransformationCellSummary>,
        String,
    )>,
    BundleError,
> {
    let Some((matrix, reference)) = matrix_reference(args)? else {
        return Ok(None);
    };
    let mismatch =
        || BundleError("chain coverage matrix does not bind this Claim Book source closure");
    if matrix.source_inputs.is_empty() {
        if sha256(source.as_bytes()) != matrix.source_sha256
            || parser::parse_module(source)
                .iter()
                .any(|item| matches!(item, parser::Item::Import(_)))
        {
            return Err(mismatch());
        }
    } else {
        let sources = collect_multifile_sources(source, input).map_err(|_| mismatch())?;
        if sources.members.len() != matrix.source_inputs.len()
            || !sources.members.iter().all(|(name, text)| {
                matrix.source_inputs.get(name) == Some(&sha256(text.as_bytes()))
            })
        {
            return Err(mismatch());
        }
        let admission = multifile_refined_admission_with_options(
            &matrix.bundle_profile,
            matrix.bundle_profile.ends_with("/v31"),
        )
        .map_err(|_| mismatch())?;
        let prepared = prepare_multifile_source(&sources.root, &sources.members, admission)
            .map_err(|_| mismatch())?;
        if sha256(prepared.merged.as_bytes()) != matrix.source_sha256 {
            return Err(mismatch());
        }
    }
    Ok(Some((
        reference,
        project_transformation_rows(&matrix),
        matrix.native_bundle_build_id,
    )))
}

pub(super) fn bundle_reference(
    args: &[String],
    id: &str,
) -> Result<Option<ChainCoverageReference>, BundleError> {
    let Some((matrix, reference)) = matrix_reference(args)? else {
        return Ok(None);
    };
    if matrix.native_bundle_build_id != id {
        return Err(BundleError(
            "chain coverage matrix does not bind this native bundle",
        ));
    }
    Ok(Some(reference))
}

fn matrix_reference(
    args: &[String],
) -> Result<Option<(Matrix, ChainCoverageReference)>, BundleError> {
    let Some((bytes, digest)) = read_pin(args, MAX_MATRIX_BYTES)? else {
        return Ok(None);
    };
    object_acceptance::decode_unique(&bytes)?;
    let matrix: Matrix =
        serde_json::from_slice(&bytes).map_err(|_| BundleError("invalid chain coverage matrix"))?;
    if matrix.schema_version != SCHEMA || !is_digest(&matrix.native_bundle_build_id) {
        return Err(BundleError("invalid chain coverage matrix identity"));
    }
    let reference = ChainCoverageReference {
        schema_version: matrix.schema_version.clone(),
        path: args[0].clone(),
        sha256: digest.into(),
        native_bundle_build_id: matrix.native_bundle_build_id.clone(),
    };
    Ok(Some((matrix, reference)))
}
