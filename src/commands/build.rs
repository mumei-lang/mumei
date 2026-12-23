use crate::cli::Command;
use crate::codegen::*;
use crate::commands::verify::{save_cross_spec_report, save_decidable_fragment_metrics};
use crate::feedback::*;
use crate::linker;
use crate::pipeline::*;
use mumei_core::hir::lower_atom_to_hir_with_env;
use mumei_core::parser::Item;
use mumei_core::{
    emitter, manifest, mir, mir_analysis, parser, proof_cert, resolver, verification,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) fn cmd_build_command(command: Command) {
    let Command::Build {
        input,
        output,
        emit,
        semantic_contract,
        strict_imports,
        allow_lean_verified,
        proof_store,
    } = command
    else {
        unreachable!("cmd_build_command called with non-build command");
    };
    let emit_target = emit_target_from_cli(&emit);
    cmd_build(
        &input,
        &output,
        &emit_target,
        strict_imports,
        allow_lean_verified,
        proof_store,
        semantic_contract,
    );
}

pub(crate) fn cmd_build_default(input: &str, output: &str) {
    cmd_build(
        input,
        output,
        &emitter::EmitTarget::LlvmIr,
        false,
        false,
        false,
        false,
    );
}

fn emit_target_from_cli(emit: &str) -> emitter::EmitTarget {
    emitter::EmitTarget::from_cli(emit)
}

/// Flags that change the verification outcome and therefore have to be part of
/// the incremental-cache key, otherwise a mode switch reuses a stale proof.
///
/// The bit-vector flag records the mode the atom is *effectively* verified in:
/// an atom whose contract only has a meaning under two's complement wrapping
/// gets the `BV(64)` encoding even without `--bitvec-i64`.
fn build_proof_flags(
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    config: &verification::VerificationConfig,
) -> Vec<&'static str> {
    let mut flags = Vec::new();
    if config.enable_vacuity_check {
        flags.push("enable_vacuity_check");
    }
    if config.ieee754_f64 {
        flags.push("ieee754_f64");
    }
    if config.check_i64_overflow {
        flags.push("check_i64_overflow");
    }
    if config.bitvec_i64
        || verification::atom_requires_bitvector_semantics_in_module(atom, module_env)
    {
        flags.push("bitvec_i64");
    }
    flags
}

fn lookup_proof_store(
    store: Option<&resolver::ProofStore>,
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    proof_hash: &str,
) -> Option<resolver::VerificationCacheEntry> {
    if matches!(
        atom.trust_level,
        parser::TrustLevel::Trusted | parser::TrustLevel::Unverified
    ) || verification::classify_atom_for_lean_escalation(
        atom,
        module_env,
        proof_cert::status::Z3_UNSAT,
        proof_cert::status::VERIFIED,
    )
    .should_escalate
    {
        return None;
    }
    let store = store?;
    let z3_version = proof_cert::get_z3_version();
    let key = resolver::ProofStore::key(proof_hash, &z3_version);
    match store.lookup(&key, proof_hash, &z3_version) {
        resolver::StoreLookup::Hit(entry) => Some(*entry),
        resolver::StoreLookup::Invalid(reason) => {
            eprintln!("proof store entry for '{}' ignored: {reason}", atom.name);
            None
        }
        resolver::StoreLookup::Miss => None,
    }
}

/// Artifacts touched by the current `mumei build` invocation.
///
/// A source file is accepted or rejected as a whole: an atom rejected after
/// earlier atoms compiled must not leave their LLVM IR / headers / verified
/// JSON on disk as if the build had succeeded. Every destination is claimed
/// *before* it is written, remembering what was there, so aborting can put a
/// previous build's output back and delete only files this build created.
#[derive(Default)]
struct ArtifactJournal {
    entries: Vec<(std::path::PathBuf, Option<Vec<u8>>)>,
}

impl ArtifactJournal {
    /// Record `path` as a destination of this build (snapshotting any prior
    /// content). Idempotent per path.
    fn claim(&mut self, path: &Path) {
        if self.entries.iter().any(|(p, _)| p == path) {
            return;
        }
        self.entries.push((path.to_path_buf(), fs::read(path).ok()));
    }

    fn write(&mut self, path: &Path, data: &[u8]) -> std::io::Result<()> {
        self.claim(path);
        fs::write(path, data)
    }

    /// Undo everything this build wrote, then exit 1.
    fn abort(&self) -> ! {
        for (path, prior) in self.entries.iter().rev() {
            let result = match prior {
                Some(bytes) => fs::write(path, bytes),
                None => match fs::remove_file(path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    other => other,
                },
            };
            if let Err(e) = result {
                eprintln!(
                    "  \u{26a0}\u{fe0f}  Failed to roll back partial artifact '{}': {}",
                    path.display(),
                    e
                );
            }
        }
        std::process::exit(1);
    }
}

pub(crate) fn cmd_build(
    input: &str,
    output: &str,
    emit_target: &emitter::EmitTarget,
    strict_imports: bool,
    allow_lean_verified: bool,
    proof_store_flag: bool,
    semantic_contract_sidecar: bool,
) {
    if semantic_contract_sidecar && !matches!(emit_target, emitter::EmitTarget::LlvmIr) {
        eprintln!("❌ --semantic-contract is supported only with --emit llvm-ir.");
        std::process::exit(1);
    }

    let external_emitter = match emit_target {
        emitter::EmitTarget::External(name) => match emitter::load_external_emitter(name) {
            Ok(emitter) => Some(emitter),
            Err(err) => {
                eprintln!(
                    "\u{274c} Error: Unknown emit target '{}'. Valid built-in values: {}.",
                    name,
                    emitter::EmitTarget::builtin_cli_names()
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                eprintln!("  External plugin lookup failed: {}", err);
                std::process::exit(1);
            }
        },
        _ => None,
    };

    check_z3_available();
    println!("🗡️  Mumei: Forging the blade (Type System 2.0 + Generics enabled)...");

    // mumei.toml の自動検出と設定適用
    let manifest_config = manifest::find_and_load();
    let (build_cfg, proof_cfg) = if let Some((ref _proj_dir, ref m)) = manifest_config {
        println!(
            "  📄 Using mumei.toml: {} v{}",
            m.package.name, m.package.version
        );
        (m.build.clone(), m.proof.clone())
    } else {
        (
            manifest::BuildConfig::default(),
            manifest::ProofConfig::default(),
        )
    };
    if proof_store_flag && !proof_cfg.cache {
        eprintln!("⚠️  --proof-store ignored because proof cache is disabled.");
    }
    let proof_store = if proof_cfg.cache && (proof_store_flag || proof_cfg.store) {
        match resolver::ProofStore::open(None) {
            Ok(store) => Some(store),
            Err(error) => {
                eprintln!("⚠️  proof store unavailable: {error}");
                None
            }
        }
    } else {
        None
    };

    let (items, mut module_env, _imports, source) =
        load_and_prepare_with_full_options(input, strict_imports, allow_lean_verified);

    let output_path = Path::new(output);
    let output_dir = output_path.parent().unwrap_or(Path::new("."));
    let file_stem = output_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(output);
    let input_path = Path::new(input);
    let build_base_dir = input_path.parent().unwrap_or(Path::new("."));

    // Feature 2: Register dependencies for all atoms before verification
    for item in &items {
        match item {
            Item::Atom(atom) => {
                let callees = resolver::collect_callees_from_atom(atom);
                module_env.register_dependencies(&atom.name, callees);
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    let callees = resolver::collect_callees_from_atom(method);
                    module_env.register_dependencies(&qualified_name, callees);
                }
            }
            _ => {}
        }
    }

    // Feature 2: Migrate old cache and load enhanced verification cache
    resolver::migrate_old_cache(build_base_dir);
    let verification_cache = if proof_cfg.cache {
        resolver::load_verification_cache(build_base_dir)
    } else {
        std::collections::HashMap::new()
    };
    let mut verification_cache_new = verification_cache.clone();

    let skip_verify = !build_cfg.verify;
    let verification_config = verification::VerificationConfig {
        timeout_ms: proof_cfg.timeout_ms,
        global_max_unroll: build_cfg.max_unroll,
        enable_cross_spec_verification: proof_cfg.cross_spec_verify,
        collect_decidable_fragment_metrics: matches!(
            emit_target,
            emitter::EmitTarget::DecidableMetrics
        ),
        enable_spurious_detection: true,
        enable_vacuity_check: std::env::var("MUMEI_ENABLE_VACUITY_CHECK").unwrap_or_default()
            == "1",
        detect_loops: false,
        suggest_cegis: false,
        ieee754_f64: false,
        bitvec_i64: false,
        check_i64_overflow: false,
        property_based_test: None,
        ignore_ambient_verification_timeout: false,
    };
    let mut escalation_cert_results: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    let mut reused_store_atoms = std::collections::HashSet::new();
    let mut import_reused_atoms = std::collections::HashSet::new();
    let mut project_cache_reused_atoms = std::collections::HashSet::new();

    let mut atom_count = 0;
    let mut artifacts_journal = ArtifactJournal::default();
    let mut emitted_llvm_paths = Vec::new();
    // Extern functions are emitted as trusted atoms by the runtime monitor; an
    // atom declared in the file already covers that name, and the same extern
    // block may be reachable more than once.
    let mut monitored_extern_fns: std::collections::HashSet<String> = items
        .iter()
        .filter_map(|item| match item {
            Item::Atom(atom) => Some(atom.name.clone()),
            _ => None,
        })
        .collect();

    for item in &items {
        match item {
            // --- import 宣言（resolver で処理済み） ---
            Item::Import(import_decl) => {
                let alias_str = import_decl.alias.as_deref().unwrap_or("(none)");
                println!("  📦 Import: '{}' as '{}'", import_decl.path, alias_str);
            }

            // --- 精緻型の登録 ---
            Item::TypeDef(refined_type) => {
                println!(
                    "  ✨ Registered Refined Type: '{}' ({})",
                    refined_type.name, refined_type._base_type
                );
            }

            // --- 構造体定義の登録 ---
            Item::StructDef(struct_def) => {
                let field_names: Vec<&str> =
                    struct_def.fields.iter().map(|f| f.name.as_str()).collect();
                println!(
                    "  🏗️  Registered Struct: '{}' (fields: {})",
                    struct_def.name,
                    field_names.join(", ")
                );
            }

            // --- Enum 定義の登録 ---
            Item::EnumDef(enum_def) => {
                let variant_names: Vec<&str> =
                    enum_def.variants.iter().map(|v| v.name.as_str()).collect();
                println!(
                    "  🔷 Registered Enum: '{}' (variants: {})",
                    enum_def.name,
                    variant_names.join(", ")
                );
            }

            // --- トレイト定義 ---
            Item::TraitDef(trait_def) => {
                let method_names: Vec<&str> =
                    trait_def.methods.iter().map(|m| m.name.as_str()).collect();
                let law_names: Vec<&str> = trait_def.laws.iter().map(|(n, _)| n.as_str()).collect();
                println!(
                    "  📜 Registered Trait: '{}' (methods: {}, laws: {})",
                    trait_def.name,
                    method_names.join(", "),
                    law_names.join(", ")
                );
            }

            // --- トレイト実装の登録 + 法則検証 ---
            Item::ImplDef(impl_def) => {
                println!(
                    "  🔧 Registered Impl: {} for {}",
                    impl_def.trait_name, impl_def.target_type
                );
                // impl が trait の全 law を満たしているか Z3 で検証
                if skip_verify {
                    println!("    ⚖️  Laws verification skipped (verify=false in mumei.toml)");
                } else {
                    match verification::verify_impl_with_options(
                        impl_def,
                        &module_env,
                        output_dir,
                        verification_config.ieee754_f64,
                        verification_config.bitvec_i64,
                    ) {
                        Ok(_) => println!(
                            "    ✅ Laws verified for impl {} for {}",
                            impl_def.trait_name, impl_def.target_type
                        ),
                        Err(e) => {
                            let resolved = resolve_source_for_span(&source, &impl_def.span);
                            let e = e.with_source(&resolved, &impl_def.span);
                            eprintln!("{:?}", miette::Report::new(e));
                            artifacts_journal.abort();
                        }
                    }
                }
            }

            // --- リソース定義の登録 ---
            Item::ResourceDef(resource_def) => {
                let mode_str = match resource_def.mode {
                    parser::ResourceMode::Exclusive => "exclusive",
                    parser::ResourceMode::Shared => "shared",
                };
                println!(
                    "  🔒 Registered Resource: '{}' (priority={}, mode={})",
                    resource_def.name, resource_def.priority, mode_str
                );
            }

            // --- extern ブロック ---
            Item::ExternBlock(eb) => {
                println!(
                    "  🔗 Extern \"{}\" ({} function(s))",
                    eb.language,
                    eb.functions.len()
                );
                // An extern declaration has no body to compile, but it is a
                // trust boundary: the runtime monitor is the one target that
                // has something to emit for it.
                if matches!(emit_target, emitter::EmitTarget::RuntimeMonitor) {
                    let extern_blocks = collect_extern_blocks(&module_env);
                    for ext_fn in &eb.functions {
                        if !monitored_extern_fns.insert(ext_fn.name.clone()) {
                            continue;
                        }
                        let atom = mumei_core::trust_boundary::extern_fn_as_trusted_atom(ext_fn);
                        let hir_atom = lower_atom_to_hir_with_env(&atom, Some(&module_env));
                        let atom_output_path =
                            output_dir.join(format!("{}_{}", file_stem, atom.name));
                        if matches!(emit_target, emitter::EmitTarget::LlvmIr) {
                            artifacts_journal.claim(&atom_output_path.with_extension("ll"));
                        }
                        match dispatch_emit(
                            emit_target,
                            external_emitter.as_deref(),
                            &hir_atom,
                            &atom_output_path,
                            &module_env,
                            &extern_blocks,
                        ) {
                            Ok(artifacts) => {
                                for artifact in &artifacts {
                                    if let Err(e) =
                                        artifacts_journal.write(&artifact.name, &artifact.data)
                                    {
                                        eprintln!(
                                            "Failed to write artifact '{}': {}",
                                            artifact.name.display(),
                                            e
                                        );
                                        artifacts_journal.abort();
                                    }
                                    artifacts_journal.claim(&artifact.name);
                                }
                                println!(
                                    "  ⚙️  Tempering: Done. Compiled extern '{}' to {}.",
                                    atom.name,
                                    emit_target.label()
                                );
                            }
                            Err(e) => {
                                let resolved = resolve_source_for_span(&source, &ext_fn.span);
                                let e = e.with_source(&resolved, &ext_fn.span);
                                eprintln!("{:?}", miette::Report::new(e));
                                artifacts_journal.abort();
                            }
                        }
                    }
                }
            }

            // --- エフェクト定義 ---
            Item::EffectDef(effect_def) => {
                println!("  ⚡ Effect: '{}'", effect_def.name);
            }

            // --- capability 宣言 ---
            Item::CapabilityDef(capability_def) => {
                println!(
                    "  🔑 Capability: '{}' (effect: {})",
                    capability_def.name, capability_def.effect_name
                );
            }

            // --- impl ブロック (struct method) ---
            Item::ImplBlock(ib) => {
                println!(
                    "  🔧 ImplBlock: {} ({} method(s))",
                    ib.struct_name,
                    ib.methods.len()
                );
                for method in &ib.methods {
                    atom_count += 1;
                    let qualified_name = format!("{}::{}", ib.struct_name, method.name);
                    println!(
                        "  ✨ [1/3] Polishing Syntax: Atom '{}' identified.",
                        qualified_name
                    );

                    // Clone method with qualified name for consistent naming
                    // throughout HIR lowering, codegen, proof hash, and cache
                    let mut qualified_method = method.clone();
                    qualified_method.name = qualified_name.clone();

                    emit_decidable_fragment_warning(&qualified_method, &module_env, false);
                    let hir_atom = lower_atom_to_hir_with_env(&qualified_method, Some(&module_env));

                    let mir_body = mir::lower_hir_to_mir(&hir_atom);
                    match mir_body.check_analysis_budget() {
                        Ok(()) => {
                            let liveness = mir_analysis::compute_liveness(&mir_body);
                            let mut mir_body_mut = mir_body;
                            mir_analysis::insert_drops(&mut mir_body_mut, &liveness);
                        }
                        Err(msg) => {
                            eprintln!("  ⚠️  {}", msg);
                        }
                    }

                    if skip_verify {
                        println!("  ⚖️  [2/3] Verification: Skipped (verify=false in mumei.toml).");
                        module_env.mark_verified(&qualified_name);
                    } else if module_env.is_verified(&qualified_name) {
                        println!("  ⚖️  [2/3] Verification: Skipped (imported, contract-trusted).");
                        import_reused_atoms.insert(qualified_name.clone());
                    } else {
                        let proof_flags =
                            build_proof_flags(&qualified_method, &module_env, &verification_config);
                        let proof_hash = resolver::compute_proof_hash_with_flags(
                            &qualified_method,
                            &module_env,
                            &proof_flags,
                        );

                        let project_cache_hit = verification_cache
                            .get(&qualified_name)
                            .is_some_and(|entry| entry.reusable_for(&proof_hash));
                        if project_cache_hit {
                            project_cache_reused_atoms.insert(qualified_name.clone());
                        }
                        let store_entry = if project_cache_hit {
                            None
                        } else {
                            lookup_proof_store(
                                proof_store.as_ref(),
                                &qualified_method,
                                &module_env,
                                &proof_hash,
                            )
                        };
                        let cache_hit = project_cache_hit || store_entry.is_some();
                        if let Some(entry) = &store_entry {
                            verification_cache_new.insert(qualified_name.clone(), entry.clone());
                            reused_store_atoms.insert(qualified_name.clone());
                        }

                        if cache_hit {
                            if store_entry.is_some() {
                                println!("  ⚖️  [2/3] Verification: Skipped (reused from proof store) ⏩");
                            } else {
                                println!(
                                    "  ⚖️  [2/3] Verification: Skipped (unchanged, cached) ⏩"
                                );
                            }
                            module_env.mark_verified(&qualified_name);
                        } else {
                            match verification::verify_with_verification_config(
                                &hir_atom,
                                output_dir,
                                &module_env,
                                &verification_config,
                            ) {
                                Ok((_, cover_results, assurance_metadata)) => {
                                    println!(
                                        "  ⚖️  [2/3] Verification: Passed. Logic verified with Z3."
                                    );
                                    module_env.mark_verified(&qualified_name);
                                    let deps: Vec<String> = module_env
                                        .dependency_graph
                                        .get(&qualified_name)
                                        .map(|s| s.iter().cloned().collect())
                                        .unwrap_or_default();
                                    let type_deps: Vec<String> = method
                                        .params
                                        .iter()
                                        .filter_map(|p| {
                                            p.type_ref.as_ref().map(|tr| tr.name.clone())
                                        })
                                        .filter(|tn| module_env.get_type(tn).is_some())
                                        .collect();
                                    verification_cache_new.insert(
                                        qualified_name.clone(),
                                        resolver::VerificationCacheEntry {
                                            proof_hash,
                                            z3_version:
                                                mumei_core::verification::linked_z3_version_string(),
                                            result: "verified".to_string(),
                                            dependencies: deps,
                                            type_deps,
                                            timestamp: format!(
                                                "{}s",
                                                std::time::SystemTime::now()
                                                    .duration_since(std::time::UNIX_EPOCH)
                                                    .unwrap_or_default()
                                                    .as_secs()
                                            ),
                                            skipped_clauses: 0,
                                            inferred_invariants: Vec::new(),
                                            cover_results,
                                            assurance: Some(assurance_metadata),
                                        },
                                    );
                                    if !matches!(
                                        qualified_method.trust_level,
                                        parser::TrustLevel::Trusted
                                            | parser::TrustLevel::Unverified
                                    ) && !verification::classify_atom_for_lean_escalation(
                                        &qualified_method,
                                        &module_env,
                                        proof_cert::status::Z3_UNSAT,
                                        proof_cert::status::VERIFIED,
                                    )
                                    .should_escalate
                                    {
                                        if let (Some(store), Some(entry)) = (
                                            proof_store.as_ref(),
                                            verification_cache_new.get(&qualified_name),
                                        ) {
                                            let z3_version = proof_cert::get_z3_version();
                                            if let Err(error) = store.record(
                                                &qualified_name,
                                                &entry.proof_hash,
                                                &z3_version,
                                                entry,
                                            ) {
                                                eprintln!(
                                                    "proof store write for '{qualified_name}' failed: {error}"
                                                );
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    let error_text = format!("{e}");
                                    let z3_result = if e.is_encoding_error() {
                                        "skipped"
                                    } else {
                                        verification::z3_result_from_error_message(&error_text)
                                            .unwrap_or("sat")
                                    }
                                    .to_string();
                                    let classification =
                                        verification::classify_atom_for_lean_escalation(
                                            &qualified_method,
                                            &module_env,
                                            &z3_result,
                                            "failed",
                                        );
                                    let resolved = resolve_source_for_span(&source, &method.span);
                                    let e = e.with_source(&resolved, &method.span);
                                    eprintln!("{:?}", miette::Report::new(e));
                                    verification_cache_new.remove(&qualified_name);
                                    if matches!(emit_target, emitter::EmitTarget::EscalationBundle)
                                        && classification.should_escalate
                                    {
                                        println!(
                                            "  ⚖️  [2/3] Verification: Deferred to Lean ({})",
                                            classification
                                                .escalation_reason
                                                .map(|reason| reason.as_str())
                                                .unwrap_or("lean_escalation")
                                        );
                                        escalation_cert_results.insert(
                                            qualified_name.clone(),
                                            (z3_result, "escalation_candidate".to_string()),
                                        );
                                        continue;
                                    }
                                    artifacts_journal.abort();
                                }
                            }
                        }
                    }

                    let safe_name = qualified_name.replace("::", "__");
                    let atom_output_path = output_dir.join(format!("{}_{}", file_stem, safe_name));
                    let extern_blocks = collect_extern_blocks(&module_env);
                    if matches!(emit_target, emitter::EmitTarget::LlvmIr) {
                        artifacts_journal.claim(&atom_output_path.with_extension("ll"));
                    }
                    match dispatch_emit(
                        emit_target,
                        external_emitter.as_deref(),
                        &hir_atom,
                        &atom_output_path,
                        &module_env,
                        &extern_blocks,
                    ) {
                        Ok(artifacts) => {
                            for artifact in &artifacts {
                                let should_write = match emit_target {
                                    emitter::EmitTarget::LlvmIr => {
                                        artifact.kind != emitter::ArtifactKind::Source
                                    }
                                    // Phase 3 plugins are responsible for their
                                    // own ArtifactKind selection; we trust them
                                    // and write everything they emit.
                                    emitter::EmitTarget::External(_) => true,
                                    _ => true,
                                };
                                if should_write {
                                    if let Err(e) =
                                        artifacts_journal.write(&artifact.name, &artifact.data)
                                    {
                                        eprintln!(
                                            "Failed to write artifact '{}': {}",
                                            artifact.name.display(),
                                            e
                                        );
                                        artifacts_journal.abort();
                                    }
                                }
                                if semantic_contract_sidecar
                                    && artifact
                                        .name
                                        .extension()
                                        .and_then(|extension| extension.to_str())
                                        == Some("ll")
                                {
                                    emitted_llvm_paths.push(artifact.name.clone());
                                }
                                artifacts_journal.claim(&artifact.name);
                            }
                            if !matches!(emit_target, emitter::EmitTarget::DecidableMetrics) {
                                let target_desc = emit_target.label();
                                println!(
                                    "  ⚙️  [3/3] Tempering: Done. Compiled '{}' to {}.",
                                    qualified_name, target_desc
                                );
                            }
                        }
                        Err(e) => {
                            let resolved = resolve_source_for_span(&source, &method.span);
                            let e = e.with_source(&resolved, &method.span);
                            eprintln!("{:?}", miette::Report::new(e));
                            artifacts_journal.abort();
                        }
                    }
                }
            }

            // --- Atom の処理 ---
            Item::Atom(atom) => {
                atom_count += 1;
                let async_marker = if atom.is_async { " (async)" } else { "" };
                let res_marker = if !atom.resources.is_empty() {
                    format!(" [resources: {}]", atom.resources.join(", "))
                } else {
                    String::new()
                };
                println!(
                    "  ✨ [1/3] Polishing Syntax: Atom '{}'{}{} identified.",
                    atom.name, async_marker, res_marker
                );

                emit_decidable_fragment_warning(atom, &module_env, false);

                // HIR lowering: body_expr を1回だけパースして全ステージで再利用する
                let hir_atom = lower_atom_to_hir_with_env(atom, Some(&module_env));

                // MIR pipeline: lower to MIR and run analyses
                let mir_body = mir::lower_hir_to_mir(&hir_atom);
                match mir_body.check_analysis_budget() {
                    Ok(()) => {
                        let liveness = mir_analysis::compute_liveness(&mir_body);
                        let mut mir_body_mut = mir_body;
                        mir_analysis::insert_drops(&mut mir_body_mut, &liveness);
                    }
                    Err(msg) => {
                        eprintln!("  ⚠️  {}", msg);
                    }
                }

                // --- 2. Verification (形式検証: Z3 + StdLib) ---
                if skip_verify {
                    println!("  ⚖️  [2/3] Verification: Skipped (verify=false in mumei.toml).");
                    module_env.mark_verified(&atom.name);
                } else if module_env.is_verified(&atom.name) {
                    // インポートされた atom は検証済み（契約のみ信頼）なのでスキップ
                    println!("  ⚖️  [2/3] Verification: Skipped (imported, contract-trusted).");
                    import_reused_atoms.insert(atom.name.clone());
                } else {
                    // Feature 2: Use compute_proof_hash with dependency-aware hashing
                    let proof_flags = build_proof_flags(atom, &module_env, &verification_config);
                    let proof_hash =
                        resolver::compute_proof_hash_with_flags(atom, &module_env, &proof_flags);

                    let project_cache_hit = verification_cache
                        .get(&atom.name)
                        .is_some_and(|entry| entry.reusable_for(&proof_hash));
                    if project_cache_hit {
                        project_cache_reused_atoms.insert(atom.name.clone());
                    }
                    let store_entry = if project_cache_hit {
                        None
                    } else {
                        lookup_proof_store(proof_store.as_ref(), atom, &module_env, &proof_hash)
                    };
                    let cache_hit = project_cache_hit || store_entry.is_some();
                    if let Some(entry) = &store_entry {
                        verification_cache_new.insert(atom.name.clone(), entry.clone());
                        reused_store_atoms.insert(atom.name.clone());
                    }

                    if cache_hit {
                        if store_entry.is_some() {
                            println!(
                                "  ⚖️  [2/3] Verification: Skipped (reused from proof store) ⏩"
                            );
                        } else {
                            println!("  ⚖️  [2/3] Verification: Skipped (unchanged, cached) ⏩");
                        }
                        module_env.mark_verified(&atom.name);
                    } else {
                        match verification::verify_with_verification_config(
                            &hir_atom,
                            output_dir,
                            &module_env,
                            &verification_config,
                        ) {
                            Ok((_, cover_results, assurance_metadata)) => {
                                println!(
                                    "  ⚖️  [2/3] Verification: Passed. Logic verified with Z3."
                                );
                                module_env.mark_verified(&atom.name);
                                // Collect dependency info for cache entry
                                let deps: Vec<String> = module_env
                                    .dependency_graph
                                    .get(&atom.name)
                                    .map(|s| s.iter().cloned().collect())
                                    .unwrap_or_default();
                                let type_deps: Vec<String> = atom
                                    .params
                                    .iter()
                                    .filter_map(|p| p.type_ref.as_ref().map(|tr| tr.name.clone()))
                                    .filter(|tn| module_env.get_type(tn).is_some())
                                    .collect();
                                verification_cache_new.insert(
                                    atom.name.clone(),
                                    resolver::VerificationCacheEntry {
                                        proof_hash,
                                        z3_version:
                                            mumei_core::verification::linked_z3_version_string(),
                                        result: "verified".to_string(),
                                        dependencies: deps,
                                        type_deps,
                                        timestamp: format!(
                                            "{}s",
                                            std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .unwrap_or_default()
                                                .as_secs()
                                        ),
                                        skipped_clauses: 0,
                                        inferred_invariants: Vec::new(),
                                        cover_results,
                                        assurance: Some(assurance_metadata),
                                    },
                                );
                                if !matches!(
                                    atom.trust_level,
                                    parser::TrustLevel::Trusted | parser::TrustLevel::Unverified
                                ) && !verification::classify_atom_for_lean_escalation(
                                    atom,
                                    &module_env,
                                    proof_cert::status::Z3_UNSAT,
                                    proof_cert::status::VERIFIED,
                                )
                                .should_escalate
                                {
                                    if let (Some(store), Some(entry)) = (
                                        proof_store.as_ref(),
                                        verification_cache_new.get(&atom.name),
                                    ) {
                                        let z3_version = proof_cert::get_z3_version();
                                        if let Err(error) = store.record(
                                            &atom.name,
                                            &entry.proof_hash,
                                            &z3_version,
                                            entry,
                                        ) {
                                            eprintln!(
                                                "proof store write for '{}' failed: {error}",
                                                atom.name
                                            );
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                let error_text = format!("{e}");
                                let z3_result = if e.is_encoding_error() {
                                    "skipped"
                                } else {
                                    verification::z3_result_from_error_message(&error_text)
                                        .unwrap_or("sat")
                                }
                                .to_string();
                                let classification =
                                    verification::classify_atom_for_lean_escalation(
                                        atom,
                                        &module_env,
                                        &z3_result,
                                        "failed",
                                    );
                                let resolved = resolve_source_for_span(&source, &atom.span);
                                let e = e.with_source(&resolved, &atom.span);
                                eprintln!("{:?}", miette::Report::new(e));
                                verification_cache_new.remove(&atom.name);
                                if matches!(emit_target, emitter::EmitTarget::EscalationBundle)
                                    && classification.should_escalate
                                {
                                    println!(
                                        "  ⚖️  [2/3] Verification: Deferred to Lean ({})",
                                        classification
                                            .escalation_reason
                                            .map(|reason| reason.as_str())
                                            .unwrap_or("lean_escalation")
                                    );
                                    escalation_cert_results.insert(
                                        atom.name.clone(),
                                        (z3_result, "escalation_candidate".to_string()),
                                    );
                                    continue;
                                }
                                artifacts_journal.abort();
                            }
                        }
                    }
                }

                // --- 3. Codegen / Emit ---
                // 各 Atom ごとにターゲット形式のファイルを生成
                let atom_output_path = output_dir.join(format!("{}_{}", file_stem, atom.name));
                let extern_blocks = collect_extern_blocks(&module_env);
                if matches!(emit_target, emitter::EmitTarget::LlvmIr) {
                    artifacts_journal.claim(&atom_output_path.with_extension("ll"));
                }
                match dispatch_emit(
                    emit_target,
                    external_emitter.as_deref(),
                    &hir_atom,
                    &atom_output_path,
                    &module_env,
                    &extern_blocks,
                ) {
                    Ok(artifacts) => {
                        for artifact in &artifacts {
                            let should_write = match emit_target {
                                emitter::EmitTarget::LlvmIr => {
                                    artifact.kind != emitter::ArtifactKind::Source
                                }
                                emitter::EmitTarget::External(_) => true,
                                _ => true,
                            };
                            if should_write {
                                if let Err(e) =
                                    artifacts_journal.write(&artifact.name, &artifact.data)
                                {
                                    eprintln!(
                                        "Failed to write artifact '{}': {}",
                                        artifact.name.display(),
                                        e
                                    );
                                    artifacts_journal.abort();
                                }
                            }
                            if semantic_contract_sidecar
                                && artifact
                                    .name
                                    .extension()
                                    .and_then(|extension| extension.to_str())
                                    == Some("ll")
                            {
                                emitted_llvm_paths.push(artifact.name.clone());
                            }
                            artifacts_journal.claim(&artifact.name);
                        }
                        if !matches!(emit_target, emitter::EmitTarget::DecidableMetrics) {
                            let target_desc = emit_target.label();
                            println!(
                                "  ⚙️  [3/3] Tempering: Done. Compiled '{}' to {}.",
                                atom.name, target_desc
                            );
                        }
                    }
                    Err(e) => {
                        let resolved = resolve_source_for_span(&source, &atom.span);
                        let e = e.with_source(&resolved, &atom.span);
                        eprintln!("{:?}", miette::Report::new(e));
                        artifacts_journal.abort();
                    }
                }
            }
        }
    }

    // P7-B: When --emit binary is requested, merge all atoms into a single
    // LLVM module with a C-compatible main wrapper and link to a native binary.
    if matches!(emit_target, emitter::EmitTarget::Binary) && atom_count > 0 {
        let extern_blocks = collect_extern_blocks(&module_env);
        let hir_atoms = collect_binary_hir_atoms(&items, &module_env);

        let ll_path = output_dir.join(format!("{}_merged.ll", file_stem));
        let object_path = output_dir.join(format!("{}_merged.o", file_stem));
        if let Err(e) = mumei_emit_llvm::binary::compile_atoms_to_binary_ll(
            &hir_atoms,
            &module_env,
            &extern_blocks,
            &ll_path,
        ) {
            eprintln!("❌ Binary codegen failed: {}", e);
            std::process::exit(1);
        }
        // Bind the host triple + data layout into the staged IR (the same
        // rewrite the native-bundle snapshot path performs), then validate
        // the exact bytes the object emitter consumed. When the bound
        // module fails verify (the emitter can still produce invalid SSA
        // for constructs the validation profile never promised to cover),
        // fall back to the pre-binding emit path and skip the report —
        // the build outcome stays exactly as permissive as before.
        let bound_emit =
            mumei_emit_llvm::codegen::compile_llvm_ir_to_object_recorded(&ll_path, &object_path);
        if let Err(e) = &bound_emit {
            if let Err(e) =
                mumei_emit_llvm::codegen::compile_llvm_ir_to_object(&ll_path, &object_path)
            {
                eprintln!("❌ Binary codegen failed: {}", e);
                std::process::exit(1);
            }
            eprintln!("  ⚠️  bound IR failed verify; fell back to unbound emit ({e})");
        }
        let report_path = output_dir.join(format!("{file_stem}.translation-validation.json"));
        if bound_emit.is_ok() {
            run_translation_validation_check(&source, &ll_path, Some(&report_path));
        } else {
            // The skipped check must not leave an earlier report beside
            // the new unvalidated binary.
            let _ = fs::remove_file(&report_path);
        }
        let _ = fs::remove_file(&ll_path);

        let binary_output = output_dir.join(file_stem);
        println!(
            "  🔗 Linking {} atom(s) to native binary...",
            hir_atoms.len()
        );
        let runtime_path = output_dir.join(format!("{}_mumei_runtime.c", file_stem));
        if let Err(e) = fs::write(&runtime_path, MUMEI_RUNTIME_C) {
            eprintln!("❌ Failed to stage runtime library: {}", e);
            std::process::exit(1);
        }
        let runtime_stubs_path = output_dir.join(format!("{}_runtime_stubs.c", file_stem));
        if let Err(e) = write_effect_and_resource_runtime_stubs(&module_env, &runtime_stubs_path) {
            eprintln!("❌ Runtime stub generation failed: {}", e);
            std::process::exit(1);
        }
        let mut link_inputs = vec![object_path.clone(), runtime_stubs_path.clone()];
        let rust_ffi_lib = if uses_rust_ffi(&extern_blocks) {
            match generate_rust_ffi_staticlib(output_dir) {
                Ok(path) => Some(path),
                Err(e) => {
                    eprintln!("❌ Rust FFI runtime build failed: {}", e);
                    std::process::exit(1);
                }
            }
        } else {
            None
        };
        if let Some(path) = &rust_ffi_lib {
            link_inputs.push(path.clone());
        }
        if let Err(e) = linker::link_to_binary(&link_inputs, &binary_output, Some(&runtime_path)) {
            eprintln!("❌ Linking failed: {}", e);
            std::process::exit(1);
        }
        println!("  ✅ Binary written to: {}", binary_output.display());
        // Clean up intermediate files
        let _ = fs::remove_file(&object_path);
        let _ = fs::remove_file(&runtime_path);
        let _ = fs::remove_file(&runtime_stubs_path);
    }

    // P5-A: Generate proof certificate or Lean escalation bundle when requested
    if matches!(emit_target, emitter::EmitTarget::DecidableMetrics) {
        let metrics_path = output_dir.join(format!("{}.decidable-metrics.json", file_stem));
        match save_decidable_fragment_metrics(&module_env, &metrics_path, true) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("❌ {err}");
                std::process::exit(1);
            }
        }
    }

    if matches!(
        emit_target,
        emitter::EmitTarget::ProofCert | emitter::EmitTarget::EscalationBundle
    ) && atom_count > 0
    {
        let mut cert_atoms: Vec<&parser::Atom> = items
            .iter()
            .filter_map(|item| {
                if let Item::Atom(a) = item {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        let mut qualified_methods: Vec<parser::Atom> = Vec::new();
        for item in &items {
            if let Item::ImplBlock(ib) = item {
                for method in &ib.methods {
                    let mut qualified = method.clone();
                    qualified.name = format!("{}::{}", ib.struct_name, method.name);
                    qualified_methods.push(qualified);
                }
            }
        }
        for qm in &qualified_methods {
            cert_atoms.push(qm);
        }

        // Collect verification results, preserving Lean escalation candidates.
        let mut cert_results = escalation_cert_results;
        for atom_ref in &cert_atoms {
            if module_env.is_verified(&atom_ref.name) {
                if atom_ref.trust_level == parser::TrustLevel::Trusted {
                    cert_results.insert(
                        atom_ref.name.clone(),
                        (
                            proof_cert::status::Z3_SKIPPED.to_string(),
                            proof_cert::status::TRUSTED.to_string(),
                        ),
                    );
                } else if skip_verify {
                    cert_results
                        .entry(atom_ref.name.clone())
                        .or_insert_with(|| {
                            (
                                proof_cert::status::Z3_SKIPPED.to_string(),
                                proof_cert::status::SKIPPED.to_string(),
                            )
                        });
                } else {
                    cert_results
                        .entry(atom_ref.name.clone())
                        .or_insert_with(|| {
                            (
                                proof_cert::status::Z3_UNSAT.to_string(),
                                proof_cert::status::VERIFIED.to_string(),
                            )
                        });
                }
            }
        }

        let (pkg_name, pkg_version) = if let Some((ref _proj_dir, ref m)) = manifest_config {
            (
                Some(m.package.name.as_str()),
                Some(m.package.version.as_str()),
            )
        } else {
            (None, None)
        };

        let reuse_policy =
            proof_cert::ReusePolicy::new(proof_cfg.cache, proof_store.is_some(), true, true);
        let mut acceptance_permits = std::collections::HashMap::with_capacity(cert_atoms.len());
        for atom in &cert_atoms {
            let (z3_result, status) = cert_results
                .get(&atom.name)
                .map(|(z, s)| (z.as_str(), s.as_str()))
                .unwrap_or((proof_cert::status::Z3_SKIPPED, proof_cert::status::SKIPPED));
            let reuse = if import_reused_atoms.contains(&atom.name) {
                Some(proof_cert::VerificationReuse::Import)
            } else if project_cache_reused_atoms.contains(&atom.name) {
                Some(proof_cert::VerificationReuse::ProjectCache)
            } else {
                None
            };
            let permit = proof_cert::AcceptancePermit::from_verification_outcome(
                atom,
                z3_result,
                status,
                reused_store_atoms.contains(&atom.name),
                reuse,
                &reuse_policy,
            )
            .unwrap_or_else(|err| panic!("internal error: invalid build acceptance permit: {err}"));
            acceptance_permits.insert(atom.name.clone(), permit);
        }
        let mint_authority = proof_cert::CertificateMintAuthority::for_policy(reuse_policy);
        let mut cert = mint_authority
            .mint_certificate(
                input,
                &cert_atoms,
                &acceptance_permits,
                &module_env,
                pkg_name,
                pkg_version,
                Some(proof_cert::HarnessCertificateMetadata {
                    harness_contract: proof_cert::harness_contract_from_env(),
                    intent_fidelity: proof_cert::intent_fidelity_from_env(),
                    artifact_paths: proof_cert::artifact_paths_from_env(),
                    budget_policy_fingerprint: proof_cert::budget_policy_fingerprint_from_env(),
                }),
                None,
            )
            .unwrap_or_else(|err| {
                panic!("internal error: build certificate minting rejected by authority: {err}")
            });
        if !skip_verify {
            proof_cert::apply_evidence_generation_metadata(
                &mut cert,
                verification_config.ieee754_f64,
                verification_config.check_i64_overflow,
                verification_config.enable_vacuity_check,
            );
        }
        // Import reuse contract-trusts evidence produced by another certificate.
        // That certificate's generation metadata is not propagated through
        // ModuleEnv, so this run must not relabel it with its own solver modes.
        for atom in &mut cert.atoms {
            if import_reused_atoms.contains(&atom.name) {
                atom.evidence_generation = None;
            }
        }
        super::source_cert_identity::record(&mut cert, input);
        proof_cert::refresh_certificate_integrity(&mut cert);

        let cert_path = output_dir.join(format!("{}.proof-cert.json", file_stem));
        if matches!(emit_target, emitter::EmitTarget::ProofCert) {
            match proof_cert::save_certificate(&cert, &cert_path) {
                Ok(()) => {
                    println!("  📜 Proof certificate written to: {}", cert_path.display());
                }
                Err(e) => {
                    eprintln!("  ⚠️  Failed to write proof certificate: {}", e);
                }
            }
        } else {
            let bundle = proof_cert::generate_escalation_bundle(&cert);
            let bundle_path = output_dir.join(format!("{}.escalation-bundle.json", file_stem));
            match proof_cert::save_escalation_bundle(&bundle, &bundle_path) {
                Ok(()) => {
                    println!(
                        "  Lean escalation bundle written to: {} ({} candidate(s))",
                        bundle_path.display(),
                        bundle.summary.candidate_count
                    );
                }
                Err(e) => {
                    eprintln!("  ⚠️  Failed to write escalation bundle: {}", e);
                }
            }
        }
    }

    if atom_count > 0 {
        println!("🎉 Blade forged successfully with {} atoms.", atom_count);
    } else {
        println!("⚠️  Warning: No atoms found in the source file.");
    }

    // Feature 2: Save enhanced verification cache
    if proof_cfg.cache {
        resolver::save_verification_cache(build_base_dir, &verification_cache_new);
    }

    if proof_cfg.cross_spec_verify {
        match save_cross_spec_report(&module_env, output_dir, true) {
            Ok(cross_spec_result) => {
                if cross_spec_result.summary.inconsistent_calls > 0 {
                    eprintln!(
                        "Warning: {} inconsistent contract calls detected",
                        cross_spec_result.summary.inconsistent_calls
                    );
                }
                if cross_spec_result.summary.circular_dependency_count > 0 {
                    eprintln!(
                        "Warning: {} circular dependencies detected",
                        cross_spec_result.summary.circular_dependency_count
                    );
                }
                if cross_spec_result.summary.global_invariant_conflict_count > 0 {
                    eprintln!(
                        "Warning: {} global invariant conflicts detected",
                        cross_spec_result.summary.global_invariant_conflict_count
                    );
                }
                for skip in &cross_spec_result.session_analysis_skips {
                    eprintln!("Warning: session protocol not checked: {}", skip.message);
                }
                if !cross_spec_result.session_protocol_violations.is_empty() {
                    for violation in &cross_spec_result.session_protocol_violations {
                        eprintln!(
                            "  ❌ Session protocol violation ({}): {}\n     Suggested fix: {}",
                            violation.kind, violation.message, violation.suggested_fix
                        );
                    }
                    artifacts_journal.abort();
                }
            }
            Err(e) => {
                eprintln!("  ⚠️  Failed to write cross-spec report: {}", e);
                artifacts_journal.abort();
            }
        }
    }

    if semantic_contract_sidecar {
        emit_semantic_contract_sidecars(input, &source, &emitted_llvm_paths);
    }
}

fn emit_semantic_contract_sidecars(input: &str, source: &str, llvm_paths: &[PathBuf]) {
    let sidecar_paths: Vec<PathBuf> = llvm_paths
        .iter()
        .map(|path| path.with_extension("semantic-contract.json"))
        .collect();
    let result = (|| -> Result<(), String> {
        if llvm_paths.is_empty() {
            return Err("no LLVM IR artifact was emitted".to_string());
        }

        let input_basename = Path::new(input)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "input path has no UTF-8 basename".to_string())?;
        let contracts = mumei_core::semantic_contract::extract_pure_i64_module_contracts(
            source,
            input_basename,
            None,
            mumei_core::semantic_contract::RefinedAdmission::CompositeV29,
        )
        .map_err(|error| error.to_string())?;
        let contracts = serde_json::to_value(contracts)
            .map_err(|error| format!("failed to serialize contracts: {error}"))?;

        let mut sidecars = Vec::with_capacity(llvm_paths.len());
        for (llvm_path, sidecar_path) in llvm_paths.iter().zip(&sidecar_paths) {
            let file_name = llvm_path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "LLVM IR path has no UTF-8 basename".to_string())?;
            let llvm_bytes = fs::read(llvm_path)
                .map_err(|error| format!("failed to read emitted LLVM IR: {error}"))?;
            let sidecar = serde_json::json!({
                "schema_version": super::SEMANTIC_CONTRACT_SIDECAR_SCHEMA_VERSION,
                "semantic_contract_version":
                    mumei_core::semantic_contract::SEMANTIC_CONTRACT_VERSION,
                "artifact": {
                    "kind": "llvm-ir",
                    "file_name": file_name,
                    "sha256": hex::encode(Sha256::digest(&llvm_bytes)),
                },
                "artifact_binding": "sha256_of_emitted_file_not_correspondence",
                "correspondence": "unchecked",
                "contracts": contracts.clone(),
            });
            let bytes = serde_json::to_vec_pretty(&sidecar)
                .map_err(|error| format!("failed to serialize sidecar: {error}"))?;
            sidecars.push((sidecar_path, bytes));
        }

        for (sidecar_path, bytes) in sidecars {
            write_sidecar_atomically(sidecar_path, &bytes)
                .map_err(|error| format!("failed to write sidecar: {error}"))?;
        }
        Ok(())
    })();

    if let Err(error) = result {
        let cleanup_errors: Vec<String> = sidecar_paths
            .iter()
            .filter_map(|path| match fs::remove_file(path) {
                Ok(()) => None,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => Some(error.to_string()),
            })
            .collect();
        if cleanup_errors.is_empty() {
            eprintln!("❌ semantic contract sidecar not emitted: {error}");
        } else {
            eprintln!(
                "❌ semantic contract sidecar not emitted: {error}; failed to remove stale sidecar(s): {}",
                cleanup_errors.join("; ")
            );
        }
        std::process::exit(1);
    }
}

fn write_sidecar_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.flush()?;
    temporary
        .persist(path)
        .map(|_| ())
        .map_err(|error| error.error)
}

// =============================================================================
// P7-B: mumei run — build and execute a native binary
// =============================================================================
