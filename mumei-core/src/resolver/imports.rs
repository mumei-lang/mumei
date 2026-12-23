use crate::parser::{self, Item};
use crate::proof_cert::{self, CertificateAtomCheck};
use crate::verification::{ModuleEnv, MumeiError, MumeiResult, UnprovenImport};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::cache::{compute_hash, load_cache, save_cache, CacheEntry, VerificationCache};
use super::metrics::LeanEscalationMetrics;

pub(crate) struct ResolverContext {
    /// ロード中のモジュールパス集合（循環参照検出用）
    loading: HashSet<PathBuf>,
    /// 完全にロード済みのモジュール（キャッシュ）
    loaded: HashMap<PathBuf, Vec<Item>>,
    /// P5-C: When true, missing/invalid certificates cause hard errors instead of warnings
    pub(crate) strict_imports: bool,
    defer_prelude_import_checks: bool,
    /// PR 2: When true, certificates carrying `z3_check_result == "lean_verified"`
    /// (emitted by mumei-lean) are accepted as `"proven"`. Default `false`
    /// preserves the strict Z3-only contract.
    pub(crate) allow_lean_verified: bool,
}
impl ResolverContext {
    pub(crate) fn new() -> Self {
        Self {
            loading: HashSet::new(),
            loaded: HashMap::new(),
            strict_imports: false,
            defer_prelude_import_checks: false,
            allow_lean_verified: false,
        }
    }

    fn record_import_contract(
        &self,
        module_env: &mut ModuleEnv,
        results: Option<&CertificateResults>,
        name: &str,
        registered_name: &str,
    ) {
        if self.defer_prelude_import_checks {
            if !results
                .is_some_and(|results| check_cert_for_atom(results, name, self.strict_imports))
            {
                module_env
                    .unproven_imports
                    .insert(registered_name.to_string(), UnprovenImport::Prelude);
            }
        } else {
            record_import_contract(module_env, results, name, registered_name);
        }
    }
}
/// items 内の Import 宣言を処理し、依存モジュールの定義を ModuleEnv に登録する。
/// base_dir はインポート元ファイルの親ディレクトリ。
/// キャッシュファイルが存在し、ソースハッシュが一致する場合は再パースをスキップする。
pub fn resolve_imports(
    items: &[Item],
    base_dir: &Path,
    module_env: &mut ModuleEnv,
) -> MumeiResult<()> {
    resolve_imports_with_options(items, base_dir, module_env, false)
}

/// P5-C: resolve_imports with strict_imports option.
/// When strict_imports is true, missing or invalid certificates cause hard errors.
pub fn resolve_imports_with_options(
    items: &[Item],
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    strict_imports: bool,
) -> MumeiResult<()> {
    resolve_imports_with_full_options(items, base_dir, module_env, strict_imports, false)
}

/// PR 2: `resolve_imports` with both `strict_imports` and `allow_lean_verified`
/// opt-ins. `allow_lean_verified == true` widens the resolver so it accepts
/// mumei-lean-emitted certificates (`z3_check_result == "lean_verified"`) as
/// `"proven"`. Off by default.
pub fn resolve_imports_with_full_options(
    items: &[Item],
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    strict_imports: bool,
    allow_lean_verified: bool,
) -> MumeiResult<()> {
    resolve_imports_with_full_options_and_persistence(
        items,
        base_dir,
        module_env,
        strict_imports,
        allow_lean_verified,
        true,
    )
}

pub fn resolve_imports_with_full_options_and_persistence(
    items: &[Item],
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    strict_imports: bool,
    allow_lean_verified: bool,
    persist_cache: bool,
) -> MumeiResult<()> {
    resolve_imports_with_full_options_persistence_and_source(
        items,
        base_dir,
        module_env,
        strict_imports,
        allow_lean_verified,
        persist_cache,
        None,
    )
}

/// Same as [`resolve_imports_with_full_options_and_persistence`] but records
/// `source_file` as the root entry of [`ModuleEnv::import_closure`] so atoms
/// parsed from this file get a tracked (possibly empty) import closure.
pub fn resolve_imports_with_full_options_persistence_and_source(
    items: &[Item],
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    strict_imports: bool,
    allow_lean_verified: bool,
    persist_cache: bool,
    source_file: Option<&str>,
) -> MumeiResult<()> {
    let cache_path = base_dir.join(".mumei_cache");
    let mut cache = load_cache(&cache_path);
    let mut ctx = ResolverContext::new();
    ctx.strict_imports = strict_imports;
    ctx.allow_lean_verified = allow_lean_verified;
    resolve_imports_recursive(
        items,
        base_dir,
        &mut ctx,
        &mut cache,
        module_env,
        source_file,
    )?;
    if persist_cache {
        save_cache(&cache_path, &cache);
    }
    Ok(())
}

const PRELUDE_IMPORT: &str = "std/prelude";

/// std/prelude.mm を自動的にロードし、ModuleEnv に登録する。
/// ユーザーが `import "std/prelude"` を書かなくても、
/// Eq, Ord, Numeric, Option<T>, Result<T, E> 等が利用可能になる。
///
/// prelude の定義はトレイト・ADT のみを登録し、atom は検証済みとしてマークする。
/// prelude が見つからない場合はスキップする（組み込みトレイトがフォールバックとして機能）。
pub fn resolve_prelude(base_dir: &Path, module_env: &mut ModuleEnv) -> MumeiResult<()> {
    resolve_prelude_with_persistence(base_dir, module_env, true)
}

pub fn resolve_prelude_with_persistence(
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    persist_cache: bool,
) -> MumeiResult<()> {
    resolve_prelude_with_options(base_dir, module_env, persist_cache, false, false)
}

pub fn resolve_prelude_with_options(
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    persist_cache: bool,
    strict_imports: bool,
    allow_lean_verified: bool,
) -> MumeiResult<()> {
    resolve_prelude_inner(
        base_dir,
        module_env,
        persist_cache,
        strict_imports,
        allow_lean_verified,
        false,
    )
}

pub fn resolve_prelude_for_verify(
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    persist_cache: bool,
    strict_imports: bool,
    allow_lean_verified: bool,
) -> MumeiResult<()> {
    resolve_prelude_inner(
        base_dir,
        module_env,
        persist_cache,
        strict_imports,
        allow_lean_verified,
        true,
    )
}

fn resolve_prelude_inner(
    base_dir: &Path,
    module_env: &mut ModuleEnv,
    persist_cache: bool,
    strict_imports: bool,
    allow_lean_verified: bool,
    defer_prelude_import_checks: bool,
) -> MumeiResult<()> {
    // prelude のパスを解決（見つからなければスキップ）
    let prelude_path = match resolve_path(PRELUDE_IMPORT, base_dir) {
        Ok(path) => path,
        Err(_) => {
            // prelude が見つからない場合は静かにスキップ
            // （組み込みトレイト register_builtin_traits が代替として機能）
            return Ok(());
        }
    };

    // prelude が存在するのに読み込めない場合は、定義を落として検証を継続しない
    let source = fs::read_to_string(&prelude_path).map_err(|error| {
        MumeiError::verification(format!(
            "Failed to read prelude module '{}': {}",
            prelude_path.display(),
            error
        ))
    })?;

    let prelude_items = parser::parse_module_checked(&source).map_err(|failures| {
        MumeiError::verification(format!(
            "Prelude module '{}' has syntax errors: {}",
            prelude_path.display(),
            failures.join("; ")
        ))
    })?;

    // prelude 内の import を再帰的に解決（prelude 自身が他モジュールに依存する場合）
    let prelude_base_dir = prelude_path.parent().unwrap_or(Path::new("."));
    let cache_path = prelude_base_dir.join(".mumei_cache");
    let mut cache = load_cache(&cache_path);
    let mut ctx = ResolverContext {
        strict_imports,
        allow_lean_verified,
        defer_prelude_import_checks,
        ..ResolverContext::new()
    };
    ctx.loading.insert(prelude_path.clone());
    resolve_imports_recursive(
        &prelude_items,
        prelude_base_dir,
        &mut ctx,
        &mut cache,
        module_env,
        prelude_path.to_str(),
    )?;
    if persist_cache {
        save_cache(&cache_path, &cache);
    }

    // prelude の定義を ModuleEnv に登録（alias なし = グローバルスコープ）
    register_imported_items_with_source(&prelude_items, None, module_env, prelude_path.to_str());
    let cert_results = verify_import_certificate(
        prelude_base_dir,
        &prelude_path,
        &prelude_items,
        allow_lean_verified,
        module_env,
        strict_imports,
    );

    // prelude の atom を検証済みとしてマークし、cross-file 解析から
    // 除外するための prelude マーカーを刻む
    let mark_prelude = |module_env: &mut ModuleEnv, name: &str| {
        module_env.mark_verified(name);
        if !cert_results
            .as_ref()
            .is_some_and(|results| check_cert_for_atom(results, name, strict_imports))
        {
            module_env.unproven_imports.insert(
                name.to_string(),
                crate::verification::UnprovenImport::Prelude,
            );
        }
        if let Some(registered) = module_env.atoms.get_mut(name) {
            registered
                .spec_metadata
                .insert(PRELUDE_METADATA_KEY.to_string(), "true".to_string());
        }
    };
    for item in &prelude_items {
        match item {
            Item::Atom(atom) => {
                mark_prelude(module_env, &atom.name);
            }
            Item::ImplBlock(ib) => {
                for method in &ib.methods {
                    let qualified_name = format!("{}::{}", ib.struct_name, method.name);
                    mark_prelude(module_env, &qualified_name);
                }
            }
            _ => {}
        }
    }

    Ok(())
}
/// P5-C: Check if an atom passed certificate verification for a given module.
/// Returns true if the atom is "proven" or "trusted" according to the certificate.
pub(crate) type CertificateResults = HashMap<String, CertificateAtomCheck>;

fn record_import_contract(
    module_env: &mut ModuleEnv,
    results: Option<&CertificateResults>,
    name: &str,
    registered_name: &str,
) {
    if !results.is_some_and(|results| check_cert_for_atom(results, name, false)) {
        module_env.unproven_imports.insert(
            registered_name.to_string(),
            crate::verification::UnprovenImport::Dependency,
        );
    }
}

pub(crate) fn check_cert_for_atom(
    cert_results: &CertificateResults,
    atom_name: &str,
    strict_imports: bool,
) -> bool {
    cert_results.get(atom_name).is_some_and(|check| {
        check.status == proof_cert::status::CERTIFICATE_PROVEN
            || check.status == proof_cert::status::CERTIFICATE_TRUSTED
            || (!strict_imports
                && check.status == proof_cert::status::CERTIFICATE_DEPENDENCY_UNCHECKED)
    })
}

pub(crate) fn unproven_cert_results(atom_refs: &[&parser::Atom]) -> CertificateResults {
    atom_refs
        .iter()
        .map(|atom| {
            (
                atom.name.clone(),
                CertificateAtomCheck {
                    name: atom.name.clone(),
                    status: "unproven".to_string(),
                    changed_dependencies: Vec::new(),
                    unchecked_dependencies: Vec::new(),
                },
            )
        })
        .collect()
}

fn dependency_status_detail(check: &CertificateAtomCheck) -> Option<String> {
    match check.status.as_str() {
        proof_cert::status::CERTIFICATE_DEPENDENCY_CHANGED => Some(format!(
            "certificate is stale: dependency_changed; dependency contract changed ({})",
            check.changed_dependencies.join(", ")
        )),
        proof_cert::status::CERTIFICATE_DEPENDENCY_UNCHECKED => Some(format!(
            "certificate dependency freshness is dependency_unchecked ({})",
            check.unchecked_dependencies.join(", ")
        )),
        _ => None,
    }
}

fn report_unchecked_dependencies(results: &[CertificateAtomCheck], module: &Path, strict: bool) {
    if strict {
        return;
    }
    let count = results
        .iter()
        .filter(|check| check.status == proof_cert::status::CERTIFICATE_DEPENDENCY_UNCHECKED)
        .count();
    if count > 0 {
        eprintln!(
            "  ⚠️  Import '{}': accepted {} atom(s) with unchecked dependency freshness; regenerate the certificate",
            module.display(),
            count
        );
    }
}

/// Collect atom references (including ImplBlock methods with qualified names)
/// from a parsed module. Shared between local certificate verification and
/// SI-5 Phase 3-C bundle-fallback verification so both paths recognise
/// methods like `Stack::push`.
pub(crate) fn collect_atom_refs_with_methods<'a>(
    items: &'a [Item],
    qualified_methods: &'a mut Vec<parser::Atom>,
) -> Vec<&'a parser::Atom> {
    let mut atom_refs: Vec<&parser::Atom> = items
        .iter()
        .filter_map(|item| match item {
            Item::Atom(a) => Some(a),
            _ => None,
        })
        .collect();

    for item in items {
        if let Item::ImplBlock(ib) = item {
            for method in &ib.methods {
                let mut qualified = method.clone();
                qualified.name = format!("{}::{}", ib.struct_name, method.name);
                qualified_methods.push(qualified);
            }
        }
    }
    for qm in qualified_methods.iter() {
        atom_refs.push(qm);
    }
    atom_refs
}

/// Task 1-B: Audit-log every atom that was accepted as `"proven"` solely
/// because of the `--allow-lean-verified` opt-in (i.e. its
/// `z3_check_result` is `"lean_verified"` rather than `"unsat"`).
///
/// This is a no-op when `allow_lean_verified == false`, when the
/// certificate has no `lean_verified` atoms, or when those atoms did not
/// end up `"proven"` (e.g. content_hash mismatch ⇒ `"changed"`).
pub(crate) fn log_lean_verified_acceptance(
    cert: &proof_cert::ProofCertificate,
    results: &[(String, String)],
    allow_lean_verified: bool,
) -> LeanEscalationMetrics {
    let mut metrics = LeanEscalationMetrics::default();
    if !allow_lean_verified {
        return metrics;
    }
    let proven: HashMap<&str, &str> = results
        .iter()
        .map(|(name, status)| (name.as_str(), status.as_str()))
        .collect();
    for atom in &cert.atoms {
        metrics.record_atom_certificate(atom);
        let lean_status = atom
            .lean_metadata
            .as_ref()
            .map(|metadata| metadata.status.as_str())
            .unwrap_or(atom.z3_check_result.as_str());
        if atom.z3_check_result == "lean_verified"
            && proven.get(atom.name.as_str()).copied() == Some("proven")
        {
            metrics.record_lean_verified_acceptance(atom);
            eprintln!(
                "  Lean-verified atom '{}' accepted as proven (--allow-lean-verified)",
                atom.name,
            );
        } else if lean_status == "partial_translation" {
            metrics.partial_translation += 1;
        } else if atom.escalation_reason.is_some() {
            metrics.manual_required += 1;
        }
    }
    if metrics.has_activity() {
        eprintln!(
            "  Lean escalation metrics: attempts={}, successes={}, partial_translation={}, manual_required={}",
            metrics.escalation_attempts,
            metrics.lean_successes,
            metrics.partial_translation,
            metrics.manual_required,
        );
    }
    metrics
}

/// P5-C: Attempt to verify a proof certificate for an imported module directory.
/// Returns a map of atom_name -> status ("proven", "trusted", "changed", "unproven", "missing").
/// Returns None if no certificate exists or a local certificate cannot be parsed.
///
/// Search order:
///   1. `module_dir/.proof-cert.json`
///   2. `module_dir/proof_certificate.json`
///   3. `<source>.proof.json` beside the imported source (the default output
///      of `mumei verify --proof-cert`)
///   4. SI-5 Phase 3-C fallback: the bundle JSON referenced by the
///      `MUMEI_PROOF_BUNDLE` environment variable. The bundle is produced
///      by `scripts/bundle_std_certs.py` and distributed via
///      `homebrew-mumei`, so downstream projects can verify `std/*`
///      imports without shipping per-module `.proof-cert.json` files.
pub(crate) fn verify_import_certificate(
    module_dir: &Path,
    source_file: &Path,
    items: &[Item],
    allow_lean_verified: bool,
    module_env: &ModuleEnv,
    strict_imports: bool,
) -> Option<CertificateResults> {
    let mut attributed_items = items.to_vec();
    if let Some(source_file) = source_file.to_str() {
        for item in &mut attributed_items {
            match item {
                Item::Atom(atom) => *atom = with_source_file(atom, source_file),
                Item::ImplBlock(impl_block) => {
                    for method in &mut impl_block.methods {
                        *method = with_source_file(method, source_file);
                    }
                }
                _ => {}
            }
        }
    }
    let mut qualified_methods: Vec<parser::Atom> = Vec::new();
    let atom_refs = collect_atom_refs_with_methods(&attributed_items, &mut qualified_methods);

    // Preserve the established directory-level precedence, then fall back to
    // source-specific siblings. `<source>.proof.json` is the default path
    // written by `mumei verify --proof-cert`.
    let cert_candidates = [
        module_dir.join(".proof-cert.json"),
        module_dir.join("proof_certificate.json"),
        source_file.with_extension("proof.json"),
    ];
    for cert_path in cert_candidates.iter().filter(|p| p.exists()) {
        match proof_cert::load_certificate_unvalidated(cert_path) {
            Ok(cert) => {
                // Check if the certificate matches this source file.
                let cert_file_path = Path::new(&cert.file);
                let source_matches = source_file.ends_with(cert_file_path)
                    || cert_file_path.ends_with(source_file.file_name().unwrap_or_default());
                if source_matches || cert.file.is_empty() {
                    if let Err(err) = proof_cert::validate_certificate_translator_versions(&cert) {
                        eprintln!(
                            "  ⚠️  Local certificate {} has invalid Lean translator metadata: {}",
                            cert_path.display(),
                            err,
                        );
                        return Some(unproven_cert_results(&atom_refs));
                    }
                    let checks = proof_cert::verify_certificate_in_env(
                        &cert,
                        &atom_refs,
                        allow_lean_verified,
                        Some(module_env),
                    );
                    report_unchecked_dependencies(&checks, source_file, strict_imports);
                    let results = checks
                        .iter()
                        .map(|check| (check.name.clone(), check.status.clone()))
                        .collect::<Vec<_>>();
                    let mut metrics = LeanEscalationMetrics::default();
                    metrics.merge(log_lean_verified_acceptance(
                        &cert,
                        &results,
                        allow_lean_verified,
                    ));
                    return Some(checks.into_iter().map(|c| (c.name.clone(), c)).collect());
                }
                // This certificate is for a different file; try the next candidate.
            }
            Err(err) => {
                // Local cert exists but is corrupted/unparseable — do NOT
                // fall through to the bundle, because that would silently
                // paper over the problem (especially dangerous under
                // strict_imports).
                eprintln!(
                    "  ⚠️  Local certificate {} could not be parsed: {}",
                    cert_path.display(),
                    err,
                );
                return None;
            }
        }
    }

    // 4. SI-5 Phase 3-C: MUMEI_PROOF_BUNDLE fallback.
    if let Ok(bundle_path_str) = std::env::var("MUMEI_PROOF_BUNDLE") {
        let bundle_path = Path::new(&bundle_path_str);
        if bundle_path.exists() {
            match proof_cert::load_bundle(bundle_path) {
                Ok(bundle) => {
                    if let Some(cert) = proof_cert::lookup_bundle_certificate(&bundle, source_file)
                    {
                        if let Err(err) = proof_cert::validate_certificate_translator_versions(cert)
                        {
                            eprintln!(
                                "  ⚠️  MUMEI_PROOF_BUNDLE certificate for {} has invalid Lean translator metadata: {}",
                                source_file.display(),
                                err,
                            );
                            return Some(unproven_cert_results(&atom_refs));
                        }
                        let checks = proof_cert::verify_certificate_in_env(
                            cert,
                            &atom_refs,
                            allow_lean_verified,
                            Some(module_env),
                        );
                        report_unchecked_dependencies(&checks, source_file, strict_imports);
                        let results = checks
                            .iter()
                            .map(|check| (check.name.clone(), check.status.clone()))
                            .collect::<Vec<_>>();
                        let mut metrics = LeanEscalationMetrics::default();
                        metrics.merge(log_lean_verified_acceptance(
                            cert,
                            &results,
                            allow_lean_verified,
                        ));
                        return Some(checks.into_iter().map(|c| (c.name.clone(), c)).collect());
                    }
                }
                Err(err) => {
                    eprintln!(
                        "  ⚠️  MUMEI_PROOF_BUNDLE at {} could not be parsed: {}",
                        bundle_path.display(),
                        err,
                    );
                }
            }
        } else {
            eprintln!(
                "  ⚠️  MUMEI_PROOF_BUNDLE points to missing file: {}",
                bundle_path.display(),
            );
        }
    }

    None
}

/// P5-C: Mark dependency atoms as verified or unverified based on cert verification results.
/// Used by resolve_manifest_dependencies() for all dependency types.
/// When strict_imports is true and no cert exists or cert verification fails, returns an error.
pub(crate) fn mark_dependency_atoms_with_cert(
    items: &[Item],
    dep_name: &str,
    additional_aliases: &[&str],
    cert_results: &Option<CertificateResults>,
    module_env: &mut ModuleEnv,
    strict_imports: bool,
) -> MumeiResult<()> {
    // P5-C: In strict mode, missing certificates are hard errors
    if strict_imports && cert_results.is_none() {
        return Err(MumeiError::verification(format!(
            "Strict imports: dependency '{}' has no proof certificate. \
             Provide a source-specific .proof.json or a package .proof-cert.json/proof_certificate.json.",
            dep_name
        )));
    }

    for item in items {
        match item {
            Item::Atom(atom) => {
                record_import_contract(module_env, cert_results.as_ref(), &atom.name, &atom.name);
                for alias in std::iter::once(dep_name).chain(additional_aliases.iter().copied()) {
                    record_import_contract(
                        module_env,
                        cert_results.as_ref(),
                        &atom.name,
                        &format!("{alias}::{}", atom.name),
                    );
                }
                let should_verify = match cert_results {
                    Some(results) => check_cert_for_atom(results, &atom.name, strict_imports),
                    None => true, // No cert = legacy behavior (only reachable when !strict_imports)
                };
                if should_verify {
                    module_env.mark_verified(&atom.name);
                    for alias in std::iter::once(dep_name).chain(additional_aliases.iter().copied())
                    {
                        module_env.mark_verified(&format!("{alias}::{}", atom.name));
                    }
                } else {
                    if strict_imports {
                        return Err(MumeiError::verification(format!(
                            "Strict imports: dependency '{}': atom '{}' {}",
                            dep_name,
                            atom.name,
                            cert_results
                                .as_ref()
                                .and_then(|results| results.get(&atom.name))
                                .and_then(dependency_status_detail)
                                .unwrap_or_else(|| "failed certificate verification".to_string())
                        )));
                    }
                    eprintln!(
                        "  ⚠️  Dependency '{}': atom '{}' {}",
                        dep_name,
                        atom.name,
                        cert_results
                            .as_ref()
                            .and_then(|results| results.get(&atom.name))
                            .and_then(dependency_status_detail)
                            .unwrap_or_else(|| "failed certificate verification".to_string())
                    );
                    module_env.set_trust_level(&atom.name, crate::parser::TrustLevel::Unverified);
                    for alias in std::iter::once(dep_name).chain(additional_aliases.iter().copied())
                    {
                        module_env.set_trust_level(
                            &format!("{alias}::{}", atom.name),
                            crate::parser::TrustLevel::Unverified,
                        );
                    }
                }
            }
            Item::ImplBlock(ib) => {
                for method in &ib.methods {
                    let qualified = format!("{}::{}", ib.struct_name, method.name);
                    record_import_contract(
                        module_env,
                        cert_results.as_ref(),
                        &qualified,
                        &qualified,
                    );
                    for alias in std::iter::once(dep_name).chain(additional_aliases.iter().copied())
                    {
                        record_import_contract(
                            module_env,
                            cert_results.as_ref(),
                            &qualified,
                            &format!("{alias}::{qualified}"),
                        );
                    }
                    let should_verify = match cert_results {
                        Some(results) => check_cert_for_atom(results, &qualified, strict_imports),
                        None => true,
                    };
                    if should_verify {
                        module_env.mark_verified(&qualified);
                        for alias in
                            std::iter::once(dep_name).chain(additional_aliases.iter().copied())
                        {
                            module_env.mark_verified(&format!(
                                "{alias}::{}::{}",
                                ib.struct_name, method.name
                            ));
                        }
                    } else {
                        if strict_imports {
                            return Err(MumeiError::verification(format!(
                                "Strict imports: dependency '{}': method '{}' {}",
                                dep_name,
                                qualified,
                                cert_results
                                    .as_ref()
                                    .and_then(|results| results.get(&qualified))
                                    .and_then(dependency_status_detail)
                                    .unwrap_or_else(
                                        || "failed certificate verification".to_string()
                                    )
                            )));
                        }
                        eprintln!(
                            "  ⚠️  Dependency '{}': method '{}' {}",
                            dep_name,
                            qualified,
                            cert_results
                                .as_ref()
                                .and_then(|results| results.get(&qualified))
                                .and_then(dependency_status_detail)
                                .unwrap_or_else(|| "failed certificate verification".to_string())
                        );
                        module_env
                            .set_trust_level(&qualified, crate::parser::TrustLevel::Unverified);
                        for alias in
                            std::iter::once(dep_name).chain(additional_aliases.iter().copied())
                        {
                            module_env.set_trust_level(
                                &format!("{alias}::{}::{}", ib.struct_name, method.name),
                                crate::parser::TrustLevel::Unverified,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// 再帰的にインポートを解決する内部関数
pub(crate) fn resolve_imports_recursive(
    items: &[Item],
    base_dir: &Path,
    ctx: &mut ResolverContext,
    cache: &mut VerificationCache,
    module_env: &mut ModuleEnv,
    source_file: Option<&str>,
) -> MumeiResult<()> {
    if let Some(source_file) = source_file {
        module_env
            .import_closure
            .entry(source_file.to_string())
            .or_default();
    }

    for item in items {
        if let Item::Import(import_decl) = item {
            let resolved_path = resolve_path(&import_decl.path, base_dir)?;
            // 循環参照チェック
            if ctx.loading.contains(&resolved_path) {
                return Err(MumeiError::verification_at(
                    format!("Circular import detected: '{}'", resolved_path.display()),
                    import_decl.span.clone(),
                ));
            }
            let imported_source_file = resolved_path.to_str();
            // 既にロード済みならスキップ
            if ctx.loaded.contains_key(&resolved_path) {
                record_import_closure(module_env, source_file, imported_source_file);
                continue;
            }
            // ロード中としてマーク
            ctx.loading.insert(resolved_path.clone());
            // ファイルを読み込みパース
            let source = fs::read_to_string(&resolved_path).map_err(|e| {
                MumeiError::verification_at(
                    format!(
                        "Failed to read imported module '{}': {}",
                        import_decl.path, e
                    ),
                    import_decl.span.clone(),
                )
            })?;

            let path_key = resolved_path.to_string_lossy().to_string();
            let source_hash = compute_hash(&source);

            // キャッシュヒット判定: ソースハッシュが一致すれば再パース不要
            if let Some(entry) = cache.entries.get(&path_key) {
                if entry.source_hash == source_hash {
                    // キャッシュから atom を検証済みとしてマーク（body 再検証スキップ）
                    // ただし型・構造体・atom の登録は必要なので、パースは行う
                }
            }

            let imported_items = parser::parse_module_checked(&source).map_err(|failures| {
                MumeiError::verification_at(
                    format!(
                        "Imported module '{}' has syntax errors: {}",
                        resolved_path.display(),
                        failures.join("; ")
                    ),
                    import_decl.span.clone(),
                )
            })?;
            let import_base_dir = resolved_path.parent().unwrap_or(Path::new("."));
            // 再帰的にインポートを解決（インポートされたモジュール内の import も処理）
            resolve_imports_recursive(
                &imported_items,
                import_base_dir,
                ctx,
                cache,
                module_env,
                imported_source_file,
            )?;
            record_import_closure(module_env, source_file, imported_source_file);
            // インポートされたモジュールの定義を ModuleEnv に登録
            let alias_prefix = import_decl.alias.as_deref();
            register_imported_items_with_source(
                &imported_items,
                alias_prefix,
                module_env,
                resolved_path.to_str(),
            );

            // P5-C: Check for proof certificate before marking atoms as verified
            let cert_results = verify_import_certificate(
                import_base_dir,
                &resolved_path,
                &imported_items,
                ctx.allow_lean_verified,
                module_env,
                ctx.strict_imports,
            );

            // P5-C: In strict mode, missing certificates are hard errors
            let reject_unproven = ctx.strict_imports && !ctx.defer_prelude_import_checks;
            if reject_unproven && cert_results.is_none() {
                return Err(MumeiError::verification(format!(
                    "Strict imports: imported module '{}' has no proof certificate. \
                     Provide a source-specific .proof.json or a module .proof-cert.json/proof_certificate.json.",
                    resolved_path.display()
                )));
            }

            // インポートされた atom を検証済みとしてマーク
            // P5-C: Only mark as verified if cert check passes (or no cert exists = legacy behavior)
            let mut verified_atoms = Vec::new();
            let mut type_names = Vec::new();
            let mut struct_names = Vec::new();
            for imported_item in &imported_items {
                match imported_item {
                    Item::Atom(atom) => {
                        ctx.record_import_contract(
                            module_env,
                            cert_results.as_ref(),
                            &atom.name,
                            &atom.name,
                        );
                        if let Some(prefix) = alias_prefix {
                            ctx.record_import_contract(
                                module_env,
                                cert_results.as_ref(),
                                &atom.name,
                                &format!("{prefix}::{}", atom.name),
                            );
                        }
                        let should_verify = match &cert_results {
                            Some(results) => {
                                check_cert_for_atom(results, &atom.name, ctx.strict_imports)
                            }
                            None => true, // No cert = legacy behavior, trust imported atoms
                        };
                        if should_verify || (ctx.strict_imports && ctx.defer_prelude_import_checks)
                        {
                            module_env.mark_verified(&atom.name);
                            verified_atoms.push(atom.name.clone());
                            if let Some(prefix) = alias_prefix {
                                let fqn = format!("{}::{}", prefix, atom.name);
                                module_env.mark_verified(&fqn);
                                verified_atoms.push(fqn);
                            }
                        } else {
                            if reject_unproven {
                                return Err(MumeiError::verification(format!(
                                    "Strict imports: import '{}': atom '{}' {}",
                                    resolved_path.display(),
                                    atom.name,
                                    cert_results
                                        .as_ref()
                                        .and_then(|results| results.get(&atom.name))
                                        .and_then(dependency_status_detail)
                                        .unwrap_or_else(
                                            || "failed certificate verification".to_string()
                                        )
                                )));
                            }
                            eprintln!(
                                "  ⚠️  Import '{}': atom '{}' {}",
                                resolved_path.display(),
                                atom.name,
                                cert_results
                                    .as_ref()
                                    .and_then(|results| results.get(&atom.name))
                                    .and_then(dependency_status_detail)
                                    .unwrap_or_else(
                                        || "failed certificate verification".to_string()
                                    )
                            );
                            // P5-C: Register as unverified for taint analysis
                            module_env
                                .set_trust_level(&atom.name, crate::parser::TrustLevel::Unverified);
                            if let Some(prefix) = alias_prefix {
                                let fqn = format!("{}::{}", prefix, atom.name);
                                module_env
                                    .set_trust_level(&fqn, crate::parser::TrustLevel::Unverified);
                            }
                        }
                    }
                    Item::TypeDef(t) => type_names.push(t.name.clone()),
                    Item::StructDef(s) => struct_names.push(s.name.clone()),
                    Item::EnumDef(_) => {}
                    Item::TraitDef(_) => {}
                    Item::ImplDef(_) => {}
                    Item::ResourceDef(_) => {}
                    Item::Import(_) => {}
                    Item::ExternBlock(_) => {}
                    Item::EffectDef(_) => {}
                    Item::CapabilityDef(_) => {}
                    Item::ImplBlock(ib) => {
                        for method in &ib.methods {
                            let qualified_name = format!("{}::{}", ib.struct_name, method.name);
                            ctx.record_import_contract(
                                module_env,
                                cert_results.as_ref(),
                                &qualified_name,
                                &qualified_name,
                            );
                            if let Some(prefix) = alias_prefix {
                                ctx.record_import_contract(
                                    module_env,
                                    cert_results.as_ref(),
                                    &qualified_name,
                                    &format!("{prefix}::{qualified_name}"),
                                );
                            }
                            let should_verify = match &cert_results {
                                Some(results) => check_cert_for_atom(
                                    results,
                                    &qualified_name,
                                    ctx.strict_imports,
                                ),
                                None => true,
                            };
                            if should_verify
                                || (ctx.strict_imports && ctx.defer_prelude_import_checks)
                            {
                                module_env.mark_verified(&qualified_name);
                                verified_atoms.push(qualified_name.clone());
                                if let Some(prefix) = alias_prefix {
                                    let fqn =
                                        format!("{}::{}::{}", prefix, ib.struct_name, method.name);
                                    module_env.mark_verified(&fqn);
                                    verified_atoms.push(fqn);
                                }
                            } else {
                                if reject_unproven {
                                    return Err(MumeiError::verification(format!(
                                        "Strict imports: import '{}': method '{}' {}",
                                        resolved_path.display(),
                                        qualified_name,
                                        cert_results
                                            .as_ref()
                                            .and_then(|results| results.get(&qualified_name))
                                            .and_then(dependency_status_detail)
                                            .unwrap_or_else(
                                                || "failed certificate verification".to_string()
                                            )
                                    )));
                                }
                                eprintln!(
                                    "  ⚠️  Import '{}': method '{}' {}",
                                    resolved_path.display(),
                                    qualified_name,
                                    cert_results
                                        .as_ref()
                                        .and_then(|results| results.get(&qualified_name))
                                        .and_then(dependency_status_detail)
                                        .unwrap_or_else(
                                            || "failed certificate verification".to_string()
                                        )
                                );
                                module_env.set_trust_level(
                                    &qualified_name,
                                    crate::parser::TrustLevel::Unverified,
                                );
                                if let Some(prefix) = alias_prefix {
                                    let fqn =
                                        format!("{}::{}::{}", prefix, ib.struct_name, method.name);
                                    module_env.set_trust_level(
                                        &fqn,
                                        crate::parser::TrustLevel::Unverified,
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // キャッシュを更新
            cache.entries.insert(
                path_key,
                CacheEntry {
                    source_hash,
                    verified_atoms,
                    type_names,
                    struct_names,
                    atom_hashes: HashMap::new(),
                },
            );

            // ロード完了
            ctx.loading.remove(&resolved_path);
            ctx.loaded.insert(resolved_path, imported_items);
        }
    }
    Ok(())
}

pub(crate) fn record_import_closure(
    module_env: &mut ModuleEnv,
    source_file: Option<&str>,
    imported_file: Option<&str>,
) {
    let (Some(source_file), Some(imported_file)) = (source_file, imported_file) else {
        return;
    };
    let transitive_imports = module_env
        .import_closure
        .get(imported_file)
        .cloned()
        .unwrap_or_default();
    let imports = module_env
        .import_closure
        .entry(source_file.to_string())
        .or_default();
    imports.insert(imported_file.to_string());
    imports.extend(transitive_imports);
}

/// `spec_metadata` key recording the import alias an `alias::name` registration
/// was prefixed with, so consumers can recover the name the defining module
/// (and its certificate) uses without guessing which `::` segments are the
/// alias and which are a `Struct::method` qualifier.
pub const IMPORT_ALIAS_METADATA_KEY: &str = "import_alias";

/// `spec_metadata` key stamped on atoms the automatic std/prelude load
/// registers. Cross-file analyses (global invariant conflicts) treat
/// postcondition bounds as a shared surface between *user-authored*
/// modules; prelude atoms are implicit infrastructure every file gets,
/// not a spec surface the user wrote, so their bounds must not join the
/// comparison.
pub const PRELUDE_METADATA_KEY: &str = "auto_prelude";

/// Attribute an atom to the module file it was loaded from, unless it already
/// carries an attribution (a re-exported atom keeps its defining file).
fn with_source_file(atom: &parser::Atom, file: &str) -> parser::Atom {
    let mut attributed = atom.clone();

    if attributed.span.file.is_empty() {
        attributed.span.file = file.to_string();
    }

    attributed
        .spec_metadata
        .entry("source_file".to_string())
        .or_insert_with(|| file.to_string());

    attributed
}

/// インポートされたモジュールの Item を ModuleEnv に登録する。
/// alias が指定されている場合、FQN（alias::name）でも登録する。
///
/// 本番経路は `register_imported_items_with_source` を使い、登録元ファイルを
/// 帰属させる（cross-file 解析が `source_file` を必要とするため）。
#[cfg(test)]
pub(crate) fn register_imported_items(
    items: &[Item],
    alias: Option<&str>,
    module_env: &mut ModuleEnv,
) {
    register_imported_items_with_source(items, alias, module_env, None);
}

/// `register_imported_items` variant that attributes the registered atoms to the
/// module file they were loaded from. Cross-file analyses (Session Types) rely on
/// `spec_metadata["source_file"]` to tell communicating roles apart.
pub(crate) fn register_imported_items_with_source(
    items: &[Item],
    alias: Option<&str>,
    module_env: &mut ModuleEnv,
    source_file: Option<&str>,
) {
    let register_atom = |module_env: &mut ModuleEnv, atom: &parser::Atom| {
        match source_file {
            Some(file) => module_env.register_atom(&with_source_file(atom, file)),
            None => module_env.register_atom(atom),
        };
    };

    for item in items {
        match item {
            Item::TypeDef(refined_type) => {
                module_env.register_type_with_origin(refined_type, source_file)
            }
            Item::StructDef(struct_def) => {
                module_env.register_struct_with_origin(struct_def, source_file)
            }
            Item::Atom(atom) => register_atom(module_env, atom),
            Item::EnumDef(enum_def) => module_env.register_enum(enum_def),
            Item::TraitDef(trait_def) => {
                module_env.register_trait(trait_def);
                // トレイトは FQN 登録不要（トレイト名はグローバルに一意と仮定）
            }
            Item::ImplDef(impl_def) => module_env.register_impl(impl_def),
            Item::ResourceDef(resource_def) => {
                module_env.register_resource_with_origin(resource_def, source_file)
            }
            Item::Import(_) => {
                // 再帰的に処理済み
            }
            Item::EffectDef(effect_def) => module_env.register_effect(effect_def),
            Item::CapabilityDef(capability_def) => module_env.register_capability(capability_def),
            Item::ExternBlock(extern_block) => {
                module_env.register_extern_block(extern_block);
                // ExternBlock 内の関数を trusted atom として ModuleEnv に登録
                for ext_fn in &extern_block.functions {
                    let atom = crate::trust_boundary::extern_fn_as_trusted_atom(ext_fn);
                    register_atom(module_env, &atom);
                }
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let mut qualified = method.clone();
                    qualified.name = format!("{}::{}", impl_block.struct_name, method.name);
                    register_atom(module_env, &qualified);
                }
            }
        }
    }

    if let Some(prefix) = alias {
        register_imported_alias_names(items, prefix, module_env, source_file);
    }
}

pub(crate) fn register_imported_alias_names(
    items: &[Item],
    alias: &str,
    module_env: &mut ModuleEnv,
    source_file: Option<&str>,
) {
    let register_atom = |module_env: &mut ModuleEnv, atom: &parser::Atom| {
        match source_file {
            Some(file) => module_env.register_atom(&with_source_file(atom, file)),
            None => module_env.register_atom(atom),
        };
    };
    let register_aliased_atom = |module_env: &mut ModuleEnv, atom: &parser::Atom, fqn: String| {
        let mut fqn_atom = atom.clone();
        fqn_atom.name = fqn;
        fqn_atom
            .spec_metadata
            .insert(IMPORT_ALIAS_METADATA_KEY.to_string(), alias.to_string());
        register_atom(module_env, &fqn_atom);
    };

    for item in items {
        match item {
            Item::TypeDef(refined_type) => {
                let mut fqn_type = refined_type.clone();
                fqn_type.name = format!("{}::{}", alias, refined_type.name);
                module_env.register_type_with_origin(&fqn_type, None);
            }
            Item::StructDef(struct_def) => {
                let mut fqn_struct = struct_def.clone();
                fqn_struct.name = format!("{}::{}", alias, struct_def.name);
                module_env.register_struct_with_origin(&fqn_struct, None);
            }
            Item::Atom(atom) => {
                register_aliased_atom(module_env, atom, format!("{}::{}", alias, atom.name));
            }
            Item::EnumDef(enum_def) => {
                let mut fqn_enum = enum_def.clone();
                fqn_enum.name = format!("{}::{}", alias, enum_def.name);
                module_env.register_enum(&fqn_enum);
            }
            Item::ResourceDef(resource_def) => {
                let mut fqn_resource = resource_def.clone();
                fqn_resource.name = format!("{}::{}", alias, resource_def.name);
                module_env.register_resource_with_origin(&fqn_resource, None);
            }
            Item::EffectDef(effect_def) => {
                let mut fqn_effect = effect_def.clone();
                fqn_effect.name = format!("{}::{}", alias, effect_def.name);
                module_env.register_effect(&fqn_effect);
            }
            Item::CapabilityDef(capability_def) => {
                let mut fqn_capability = capability_def.clone();
                fqn_capability.name = format!("{}::{}", alias, capability_def.name);
                module_env.register_capability(&fqn_capability);
            }
            Item::ExternBlock(extern_block) => {
                for ext_fn in &extern_block.functions {
                    let atom = crate::trust_boundary::extern_fn_as_trusted_atom(ext_fn);
                    register_aliased_atom(module_env, &atom, format!("{}::{}", alias, ext_fn.name));
                }
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    register_aliased_atom(
                        module_env,
                        method,
                        format!("{}::{}::{}", alias, impl_block.struct_name, method.name),
                    );
                }
            }
            Item::TraitDef(_) | Item::ImplDef(_) | Item::Import(_) => {}
        }
    }
}
/// インポートパスを絶対パスに解決する。
/// 拡張子 .mm が省略されている場合は自動補完する。
///
/// 解決順序:
/// 1. base_dir（インポート元ファイルのディレクトリ）からの相対パス
/// 2. 標準ライブラリパス（コンパイラバイナリの隣、実行ディレクトリ、または実行時の `CARGO_MANIFEST_DIR`）
/// 3. MUMEI_STD_PATH 環境変数で指定されたパス
/// 4. コンパイル時のワークスペース標準ライブラリパス
///
/// これにより `import "std/option";` のようなインポートが、
/// プロジェクト内に `std/` ディレクトリがなくても解決できる。
/// Resolve `import_path` for a file living in `base_dir` using the
/// language's full chain (importer-relative, then the `std/` fallbacks
/// documented above). Public so producers that must mirror the
/// language's file resolution (e.g. native-bundle member collection)
/// share it instead of duplicating the chain.
pub fn resolve_path(import_path: &str, base_dir: &Path) -> MumeiResult<PathBuf> {
    resolve_path_with_candidate(import_path, base_dir).map(|(_, canonical)| canonical)
}

/// Return the selected prelude's directory before canonicalization, so
/// consumers can reject symlinks without changing the resolver's search order.
pub fn resolve_prelude_root(base_dir: &Path) -> Option<PathBuf> {
    let (candidate, _) = resolve_path_with_candidate(PRELUDE_IMPORT, base_dir).ok()?;
    Some(candidate.parent()?.to_path_buf())
}

fn resolve_path_with_candidate(
    import_path: &str,
    base_dir: &Path,
) -> MumeiResult<(PathBuf, PathBuf)> {
    let mut path = PathBuf::from(import_path);
    if path.extension().is_none() {
        path.set_extension("mm");
    }

    // 1. base_dir からの相対パス解決を試行
    if path.is_relative() {
        let candidate = base_dir.join(&path);
        if let Ok(canonical) = candidate.canonicalize() {
            return Ok((candidate, canonical));
        }
    } else {
        // 絶対パスの場合はそのまま解決
        if let Ok(canonical) = path.canonicalize() {
            return Ok((path, canonical));
        }
    }

    // 2. "std/" プレフィックスの場合、標準ライブラリディレクトリから解決
    let import_str = import_path.trim_start_matches("./");
    if import_str.starts_with("std/") || import_str.starts_with("std\\") {
        // 2a. コンパイラバイナリの隣の std/ を探す
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                let std_candidate = exe_dir.join(&path);
                if let Ok(canonical) = std_candidate.canonicalize() {
                    return Ok((std_candidate, canonical));
                }
            }
        }

        // 2b. カレントディレクトリの std/ を探す
        if let Ok(cwd) = std::env::current_dir() {
            let std_candidate = cwd.join(&path);
            if let Ok(canonical) = std_candidate.canonicalize() {
                return Ok((std_candidate, canonical));
            }
        }

        // 2c. Cargo マニフェストディレクトリ（開発時用）
        if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
            let std_candidate = Path::new(&manifest_dir).join(&path);
            if let Ok(canonical) = std_candidate.canonicalize() {
                return Ok((std_candidate, canonical));
            }
        }
    }

    // 3. MUMEI_STD_PATH 環境変数からの解決
    if let Ok(std_path) = std::env::var("MUMEI_STD_PATH") {
        let std_base = Path::new(&std_path);
        // "std/option" → std_base/option.mm として解決
        let relative = import_str
            .strip_prefix("std/")
            .or_else(|| import_str.strip_prefix("std\\"))
            .unwrap_or(import_str);
        let mut rel_path = PathBuf::from(relative);
        if rel_path.extension().is_none() {
            rel_path.set_extension("mm");
        }
        let std_candidate = std_base.join(&rel_path);
        if let Ok(canonical) = std_candidate.canonicalize() {
            return Ok((std_candidate, canonical));
        }
    }

    // Keep the workspace prelude available without cwd/std so proof hashes stay cwd-independent.
    let workspace_std_candidate = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(&path);
    if import_str.starts_with("std/") || import_str.starts_with("std\\") {
        if let Ok(canonical) = workspace_std_candidate.canonicalize() {
            return Ok((workspace_std_candidate, canonical));
        }
    }

    // すべて失敗した場合はエラー
    Err(MumeiError::verification(
        format!(
            "Cannot resolve import path '{}'\n  Searched:\n    - {}\n    - compiler binary directory\n    - current working directory\n    - CARGO_MANIFEST_DIR environment variable\n    - MUMEI_STD_PATH environment variable\n    - compile-time workspace std fallback ({})",
            import_path,
            base_dir.join(&path).display(),
            workspace_std_candidate.display()
        )
    ))
}
