use mumei_core::resolver::{ProofStore, VerificationCacheEntry};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "mumei-proof-store-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn project(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("main.mm"), source).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(project: &Path, store: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify")
        .args(args)
        .arg("main.mm")
        .current_dir(project)
        .env("MUMEI_PROOF_STORE", store);
    command.output().unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn basic_module(ensures: &str) -> String {
    format!(
        "atom add(a: i64, b: i64) -> i64\n    requires: true;\n    ensures: {ensures};\n    body: a + b;\n"
    )
}

fn assert_not_reused(name: &str, baseline: &str, changed: &str, extra: &[&str]) {
    let scratch = Scratch::new(name);
    let store = scratch.0.join("store");
    let first = scratch.project("first", baseline);
    let second = scratch.project("second", changed);
    let initial = run(&first, &store, &["--proof-store"]);
    assert!(initial.status.success(), "{}\n{}", name, text(&initial));
    let mut args = vec!["--proof-store"];
    args.extend_from_slice(extra);
    let candidate = run(&second, &store, &args);
    assert!(
        !text(&candidate).contains("reused from proof store"),
        "{name}\n{}",
        text(&candidate)
    );
}

fn json_files(root: &Path) -> Vec<PathBuf> {
    fn visit(path: &Path, result: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, result);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                result.push(path);
            }
        }
    }
    let mut result = Vec::new();
    visit(root, &mut result);
    result
}

#[test]
fn independently_regenerated_proof_store_entry_matches() {
    let scratch = Scratch::new("identity");
    let source = basic_module("result == a + b");
    for name in ["loaded", "fresh"] {
        let project = scratch.project(name, &source);
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(&project)
            .env("MUMEI_PROOF_STORE", project.join("store"))
            .env("MUMEI_QUERY_CACHE", "off")
            .args(["verify", "--proof-store", "--proof-cert", "main.mm"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", text(&output));
        let cert: Value =
            serde_json::from_slice(&fs::read(project.join("main.proof.json")).unwrap()).unwrap();
        assert_eq!(
            cert["runtime_effective_configuration"]["atoms"][0]["solver_execution"]
                ["fresh_solver_invocation"],
            true,
        );
    }
    let mut fresh_files = json_files(&scratch.0.join("fresh/store"));
    assert_eq!(fresh_files.len(), 1);
    let fresh: Value =
        serde_json::from_slice(&fs::read(fresh_files.pop().unwrap()).unwrap()).unwrap();
    let entry: VerificationCacheEntry = serde_json::from_value(fresh["entry"].clone()).unwrap();
    let store = ProofStore::open(Some(&scratch.0.join("loaded/store"))).unwrap();
    store
        .compare_fresh_entry(
            "add",
            &entry.proof_hash,
            fresh["key_inputs"]["z3_version"].as_str().unwrap(),
            &entry,
        )
        .unwrap();
}

#[test]
fn identical_modules_reuse_proof_and_certificate_provenance() {
    let scratch = Scratch::new("reuse");
    let store = scratch.0.join("store");
    let source = basic_module("result == a + b");
    let first = scratch.project("first", &source);
    let second = scratch.project("second", &source);

    let verified = run(&first, &store, &["--proof-store", "--proof-cert"]);
    assert!(verified.status.success(), "{}", text(&verified));
    assert!(
        text(&verified).contains("'add': verified"),
        "{}",
        text(&verified)
    );

    let reused = run(&second, &store, &["--proof-store", "--proof-cert"]);
    assert!(reused.status.success(), "{}", text(&reused));
    assert!(
        text(&reused).contains("skipped (reused from proof store)"),
        "{}",
        text(&reused)
    );
    let cert: Value =
        serde_json::from_slice(&fs::read(second.join("main.proof.json")).unwrap()).unwrap();
    assert_eq!(cert["atoms"][0]["reused_from_store"], true);
    assert_eq!(cert["atoms"][0]["z3_check_result"], "unsat");
    assert_eq!(cert["atoms"][0]["status"], "verified");

    let project_hit = run(&second, &store, &["--proof-store"]);
    assert!(project_hit.status.success(), "{}", text(&project_hit));
    assert!(
        text(&project_hit).contains("skipped (unchanged, cached)"),
        "{}",
        text(&project_hit)
    );
    assert!(
        !text(&project_hit).contains("ignored:"),
        "{}",
        text(&project_hit)
    );
}

#[test]
fn certificate_observations_distinguish_reuse_from_a_fresh_check() {
    let scratch = Scratch::new("acceptance-paths");
    fs::write(
        scratch.0.join("mumei.toml"),
        "[package]\nname = \"acceptance-paths\"\nversion = \"0.1.0\"\n[proof]\nstore = false\n",
    )
    .unwrap();
    let store = scratch.0.join("store");
    let source = basic_module("result == a + b");
    let producer = scratch.project("producer", &source);
    let consumer = scratch.project("consumer", &source);
    let changed = scratch.project("changed", &basic_module("result == a + b + 0"));
    let isolated = scratch.project("isolated", &source);

    // Only the second consumer run starts with a populated project cache.
    for (index, (project, enable_store, expected_reuse, expected_store_outcome)) in [
        (&producer, true, "none", "miss"),
        (&consumer, true, "proof_store", "reused"),
        (&consumer, true, "project_cache", "unknown"),
        (&changed, true, "none", "miss"),
        (&isolated, false, "none", "disabled"),
    ]
    .into_iter()
    .enumerate()
    {
        let cert_path = project.join(format!("run-{index}.proof.json"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command
            .args(["verify", "--proof-cert", "--cache-scope", "module"])
            .arg("--output")
            .arg(&cert_path)
            .current_dir(project)
            .env("MUMEI_PROOF_STORE", &store)
            .env("MUMEI_QUERY_CACHE", "off");
        if enable_store {
            command.arg("--proof-store");
        }
        let output = command.arg("main.mm").output().unwrap();
        assert!(output.status.success(), "{project:?}: {}", text(&output));

        let cert: Value = serde_json::from_slice(&fs::read(cert_path).unwrap()).unwrap();
        let atom = &cert["atoms"][0];
        let observation = &cert["runtime_effective_configuration"]["atoms"][0];
        assert_eq!(atom["status"], "verified");
        assert_eq!(atom["z3_check_result"], "unsat");
        if expected_reuse == "proof_store" {
            assert_eq!(atom["reused_from_store"], true);
        } else {
            assert!(atom.get("reused_from_store").is_none());
        }
        if expected_reuse == "project_cache" {
            assert_eq!(atom["verification_reuse"], "project_cache");
        } else {
            assert!(atom.get("verification_reuse").is_none());
        }
        assert_eq!(
            observation["solver_execution"]["reuse_kind"],
            expected_reuse
        );
        assert_eq!(
            observation["solver_execution"]["fresh_solver_invocation"],
            expected_reuse == "none"
        );
        assert_eq!(
            observation["cache_reuse"]["proof_store"]["outcome"],
            expected_store_outcome
        );
        assert_eq!(
            observation["cache_reuse"]["query_cache"]["outcome"],
            "disabled"
        );
    }
}

#[test]
fn the_environment_path_does_not_enable_the_store_by_default() {
    let scratch = Scratch::new("disabled");
    let store = scratch.0.join("store");
    let project = scratch.project("project", &basic_module("result == a + b"));
    let output = run(&project, &store, &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(!store.exists());
}

#[test]
fn manifest_enables_store_for_verify_and_build() {
    let scratch = Scratch::new("manifest");
    let store = scratch.0.join("store");
    let verify_project = scratch.project("verify", &basic_module("result == a + b"));
    fs::write(
        verify_project.join("mumei.toml"),
        "[package]\nname = \"store-test\"\nversion = \"0.1.0\"\n[proof]\nstore = true\n",
    )
    .unwrap();
    let verified = run(&verify_project, &store, &[]);
    assert!(verified.status.success(), "{}", text(&verified));
    assert!(!json_files(&store).is_empty());

    let build_project = scratch.project("build", &basic_module("result == a + b + 0"));
    fs::write(
        build_project.join("mumei.toml"),
        "[package]\nname = \"store-build-test\"\nversion = \"0.1.0\"\n[proof]\nstore = true\n",
    )
    .unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["build", "main.mm", "--emit", "proof-cert"])
        .current_dir(&build_project)
        .env("MUMEI_PROOF_STORE", &store)
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", text(&built));
    assert!(json_files(&store).len() >= 2);
}

#[test]
fn cache_disabled_build_warns_and_does_not_access_store() {
    let scratch = Scratch::new("build-cache-off");
    let store = scratch.0.join("store");
    let project = scratch.project("project", &basic_module("result == a + b"));
    fs::write(
        project.join("mumei.toml"),
        "[package]\nname = \"store-test\"\nversion = \"0.1.0\"\n[proof]\ncache = false\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["build", "main.mm", "--emit", "proof-cert", "--proof-store"])
        .current_dir(&project)
        .env("MUMEI_PROOF_STORE", &store)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("proof cache is disabled"));
    assert!(!store.exists());
}

#[test]
fn changed_contract_does_not_reuse_another_projects_proof() {
    let scratch = Scratch::new("changed-contract");
    let store = scratch.0.join("store");
    let first = scratch.project("first", &basic_module("result == a + b"));
    let second = scratch.project("second", &basic_module("result == a + b + 0"));
    let initial = run(&first, &store, &["--proof-store"]);
    assert!(initial.status.success(), "{}", text(&initial));
    let changed = run(&second, &store, &["--proof-store"]);
    assert!(changed.status.success(), "{}", text(&changed));
    assert!(
        !text(&changed).contains("reused from proof store"),
        "{}",
        text(&changed)
    );
}

#[test]
fn callee_contract_refined_type_effect_and_bitvector_changes_do_not_reuse() {
    let callee = "atom f(a: i64) -> i64\n    requires: true;\n    ensures: result == a;\n    body: a;\natom g(a: i64) -> i64\n    requires: true;\n    ensures: result == a;\n    body: f(a);\n";
    let changed_callee = callee.replacen("ensures: result == a;", "ensures: result == a + 0;", 1);
    assert_not_reused("callee-ensures", callee, &changed_callee, &[]);

    let refined = "type Positive = i64 where v >= 0;\natom positive(x: Positive) -> Positive\n    requires: true;\n    ensures: result >= 0;\n    body: x;\n";
    let changed_refinement = refined.replace("v >= 0", "v > 0");
    assert_not_reused("refined-type", refined, &changed_refinement, &[]);

    let source = basic_module("result == a + b");
    assert_not_reused("bitvector", &source, &source, &["--bitvec-i64"]);
    assert_not_reused("i64-overflow", &source, &source, &["--check-i64-overflow"]);

    let effects = r#"effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;
    transition close: Open -> Closed;
atom f(x: i64) -> i64
    effects: [File];
    effect_pre: { File: Closed };
    effect_post: { File: Open };
    requires: true;
    ensures: result == x;
    body: { perform File.open(x); x };
atom g(x: i64) -> i64
    effects: [File];
    effect_pre: { File: Closed };
    effect_post: { File: Open };
    requires: true;
    ensures: result == x;
    body: { f(x); x };
"#;
    let changed_effect = effects.replace(
        "atom f(x: i64) -> i64\n    effects: [File];\n    effect_pre: { File: Closed };\n    effect_post: { File: Open };",
        "atom f(x: i64) -> i64\n    effects: [File];\n    effect_pre: { File: Closed };\n    effect_post: { File: Closed };",
    );
    let scratch = Scratch::new("effect-post");
    let store = scratch.0.join("store");
    let first = scratch.project("first", effects);
    let second = scratch.project("second", &changed_effect);
    let initial = run(&first, &store, &["--proof-store"]);
    assert!(initial.status.success(), "{}", text(&initial));
    let changed = run(&second, &store, &["--proof-store"]);
    assert!(
        !text(&changed).contains("'g': skipped (reused from proof store)"),
        "{}",
        text(&changed)
    );
}

#[test]
fn failed_and_trusted_atoms_are_not_written() {
    let scratch = Scratch::new("ineligible");
    let store = scratch.0.join("store");
    let failed = scratch.project(
        "failed",
        "atom bad(a: i64) -> i64\n    requires: true;\n    ensures: result == 0;\n    body: 1;\n",
    );
    let failure = run(&failed, &store, &["--proof-store"]);
    assert!(!failure.status.success(), "{}", text(&failure));
    assert!(json_files(&store).is_empty());

    let trusted = scratch.project(
        "trusted",
        "trusted atom trusted_add(a: i64, b: i64) -> i64\n    requires: true;\n    ensures: result == a + b;\n    body: a + b;\n",
    );
    let trusted_result = run(&trusted, &store, &["--proof-store"]);
    assert!(trusted_result.status.success(), "{}", text(&trusted_result));
    assert!(json_files(&store).is_empty());
}

#[test]
fn unverified_trivial_contract_is_neither_written_nor_reused() {
    let scratch = Scratch::new("unverified");
    let store = scratch.0.join("store");
    let source = "unverified atom unchecked(x: i64) -> i64\n    requires: true;\n    ensures: true;\n    body: x;\n";
    let first = scratch.project("first", source);
    let initial = run(&first, &store, &["--proof-store", "--proof-cert"]);
    assert!(initial.status.success(), "{}", text(&initial));
    assert!(json_files(&store).is_empty());

    let cache: std::collections::HashMap<String, mumei_core::resolver::VerificationCacheEntry> =
        serde_json::from_slice(
            &fs::read(first.join(".mumei/cache/verification_cache.json")).unwrap(),
        )
        .unwrap();
    let entry = cache.get("unchecked").unwrap();
    let proof_hash = entry.proof_hash.clone();
    let z3_version = mumei_core::proof_cert::get_z3_version();
    let proof_store = mumei_core::resolver::ProofStore::open(Some(&store)).unwrap();
    proof_store
        .record("unchecked", &proof_hash, &z3_version, entry)
        .unwrap();
    assert_eq!(json_files(&store).len(), 1);

    let second = scratch.project("second", source);
    let result = run(&second, &store, &["--proof-store", "--proof-cert"]);
    assert!(result.status.success(), "{}", text(&result));
    assert!(
        !text(&result).contains("reused from proof store"),
        "{}",
        text(&result)
    );
    assert!(text(&result).contains("marked as 'unverified'"));
    let cert: Value =
        serde_json::from_slice(&fs::read(second.join("main.proof.json")).unwrap()).unwrap();
    assert_ne!(cert["atoms"][0]["reused_from_store"], true);
    assert_eq!(json_files(&store).len(), 1);
}

#[test]
fn escalation_candidate_is_neither_written_nor_reused_from_store() {
    let scratch = Scratch::new("escalation-candidate");
    let store = scratch.0.join("store");
    let source = "atom cube_small(x: i64) -> i64\n    requires: x >= 0 && x <= 20;\n    ensures: result >= 0;\n    body: x * x * x;\n";
    let verify_only = scratch.project("verify-only", source);
    let candidate = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args([
            "verify",
            "--proof-store",
            "--proof-cert",
            "--emit",
            "escalation-bundle",
            "main.mm",
        ])
        .current_dir(&verify_only)
        .env("MUMEI_PROOF_STORE", &store)
        .output()
        .unwrap();
    assert!(candidate.status.success(), "{}", text(&candidate));
    let candidate_text = text(&candidate);
    assert!(
        !candidate_text.contains("reused from proof store"),
        "{candidate_text}"
    );
    let cert: Value =
        serde_json::from_slice(&fs::read(verify_only.join("main.proof.json")).unwrap()).unwrap();
    assert_eq!(cert["atoms"][0]["status"], "escalation_candidate");
    assert_ne!(cert["atoms"][0]["reused_from_store"], true);
    assert!(json_files(&store).is_empty());

    let seed = scratch.project("build-seed", source);
    let built = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["build", "main.mm", "--proof-store", "--emit", "proof-cert"])
        .current_dir(&seed)
        .env("MUMEI_PROOF_STORE", &store)
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", text(&built));
    let cache: std::collections::HashMap<String, mumei_core::resolver::VerificationCacheEntry> =
        serde_json::from_slice(
            &fs::read(seed.join(".mumei/cache/verification_cache.json")).unwrap(),
        )
        .unwrap();
    let entry = cache.get("cube_small").unwrap();
    let proof_hash = entry.proof_hash.clone();
    let z3_version = mumei_core::proof_cert::get_z3_version();
    let proof_store = mumei_core::resolver::ProofStore::open(Some(&store)).unwrap();
    proof_store
        .record("cube_small", &proof_hash, &z3_version, entry)
        .unwrap();
    assert_eq!(json_files(&store).len(), 1);

    let second_verify = scratch.project("verify-seeded", source);
    let candidate = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args([
            "verify",
            "--proof-store",
            "--proof-cert",
            "--emit",
            "escalation-bundle",
            "main.mm",
        ])
        .current_dir(&second_verify)
        .env("MUMEI_PROOF_STORE", &store)
        .output()
        .unwrap();
    assert!(candidate.status.success(), "{}", text(&candidate));
    let candidate_text = text(&candidate);
    assert!(
        !candidate_text.contains("reused from proof store"),
        "{candidate_text}"
    );
    let cert: Value =
        serde_json::from_slice(&fs::read(second_verify.join("main.proof.json")).unwrap()).unwrap();
    assert_eq!(cert["atoms"][0]["status"], "escalation_candidate");
    assert_ne!(cert["atoms"][0]["reused_from_store"], true);
    assert_eq!(json_files(&store).len(), 1);
}

#[test]
fn invalid_records_warn_and_fall_back_to_z3() {
    type Mutation = (&'static str, fn(&mut Value));
    let mutations: [Mutation; 6] = [
        ("json", |_| {}),
        ("entry", |value| {
            value["entry"]["timestamp"] = "tampered".into()
        }),
        ("wrong-key", |value| value["key"] = "00".repeat(32).into()),
        ("z3-version", |value| {
            value["key_inputs"]["z3_version"] = "other-z3".into()
        }),
        ("policy", |value| {
            value["key_inputs"]["proof_hash"] = "other-policy".into()
        }),
        ("failed", |value| value["entry"]["result"] = "failed".into()),
    ];
    for (name, mutate) in mutations {
        let scratch = Scratch::new(name);
        let store = scratch.0.join("store");
        let source = basic_module("result == a + b");
        let first = scratch.project("first", &source);
        let second = scratch.project("second", &source);
        let seed = run(&first, &store, &["--proof-store"]);
        assert!(seed.status.success(), "{}", text(&seed));
        let entry = json_files(&store).pop().unwrap();
        let original = fs::read(&entry).unwrap();
        if name == "json" {
            fs::write(&entry, b"{").unwrap();
        } else {
            let mut value: Value = serde_json::from_slice(&original).unwrap();
            mutate(&mut value);
            fs::write(&entry, serde_json::to_vec(&value).unwrap()).unwrap();
        }
        let fallback = run(&second, &store, &["--proof-store"]);
        assert!(fallback.status.success(), "{}", text(&fallback));
        assert!(text(&fallback).contains("ignored:"), "{}", text(&fallback));
        assert!(
            text(&fallback).contains("'add': verified"),
            "{}",
            text(&fallback)
        );
        assert_eq!(json_files(&store).len(), 1);
    }
}

#[test]
fn proof_store_stats_prune_invalid_and_rejects_empty_selector() {
    let scratch = Scratch::new("stats-prune");
    let store = scratch.0.join("store");
    let project = scratch.project("project", &basic_module("result == a + b"));
    let verified = run(&project, &store, &["--proof-store"]);
    assert!(verified.status.success(), "{}", text(&verified));
    let canonical = json_files(&store).into_iter().next().unwrap();
    let misplaced = store.join("v1/misplaced.json");
    fs::copy(&canonical, &misplaced).unwrap();
    fs::create_dir_all(store.join("v1/aa")).unwrap();
    fs::write(store.join("v1/aa/invalid.json"), b"{").unwrap();
    let leftover_tmp = store.join("v1/aa/leftover.tmp");
    fs::write(&leftover_tmp, b"partial").unwrap();

    let stats = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "stats", "--dir"])
        .arg(&store)
        .args(["--json"])
        .output()
        .unwrap();
    assert!(stats.status.success(), "{}", text(&stats));
    let json: Value = serde_json::from_slice(&stats.stdout).unwrap();
    let json_bytes: u64 = json_files(&store)
        .iter()
        .map(|path| fs::metadata(path).unwrap().len())
        .sum();
    assert_eq!(json["entries"], 3);
    assert_eq!(json["total_bytes"], json_bytes);
    assert_eq!(json["invalid"], 2);

    let no_selector = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "prune", "--dir"])
        .arg(&store)
        .output()
        .unwrap();
    assert_eq!(no_selector.status.code(), Some(4));

    let pruned = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "prune", "--dir"])
        .arg(&store)
        .arg("--invalid")
        .output()
        .unwrap();
    assert!(pruned.status.success(), "{}", text(&pruned));
    assert_eq!(json_files(&store).len(), 1);
    assert!(canonical.exists());
    assert!(!misplaced.exists());
    assert!(leftover_tmp.exists());

    let old = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "prune", "--dir"])
        .arg(&store)
        .args(["--older-than-days", "0"])
        .output()
        .unwrap();
    assert!(old.status.success(), "{}", text(&old));
    assert!(json_files(&store).is_empty());
}

#[test]
fn proof_store_prunes_only_entries_older_than_the_requested_age() {
    let scratch = Scratch::new("age-prune");
    let store = scratch.0.join("store");
    let old_project = scratch.project("old", &basic_module("result == a + b"));
    let fresh_project = scratch.project("fresh", &basic_module("result == a + b + 0"));
    for project in [&old_project, &fresh_project] {
        let verified = run(project, &store, &["--proof-store"]);
        assert!(verified.status.success(), "{}", text(&verified));
    }
    let files = json_files(&store);
    assert_eq!(files.len(), 2);
    let old_time = SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
    fs::File::open(&files[0])
        .unwrap()
        .set_modified(old_time)
        .unwrap();

    let pruned = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "prune", "--dir"])
        .arg(&store)
        .args(["--older-than-days", "1"])
        .output()
        .unwrap();
    assert!(pruned.status.success(), "{}", text(&pruned));
    assert_eq!(json_files(&store).len(), 1);
    assert!(!files[0].exists());
    assert!(files[1].exists());
    assert!(fs::metadata(&files[1]).unwrap().modified().unwrap() > old_time);
}

#[cfg(unix)]
#[test]
fn proof_store_ignores_root_writable_by_other_users_and_falls_back_to_z3() {
    let scratch = Scratch::new("shared-store");
    let store = scratch.0.join("store");
    fs::create_dir_all(&store).unwrap();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o777)).unwrap();
    let project = scratch.project("project", &basic_module("result == a + b"));

    let verified = run(&project, &store, &["--proof-store"]);
    let output = text(&verified);
    assert!(verified.status.success(), "{output}");
    assert!(output.contains("proof store "));
    assert!(
        output.contains("is writable by other users; ignoring it"),
        "{output}"
    );
    assert!(output.contains("'add': verified"), "{output}");
    assert!(json_files(&store).is_empty());
}

#[cfg(unix)]
#[test]
fn proof_store_ignores_shared_v1_directory_and_falls_back_to_z3() {
    let scratch = Scratch::new("shared-v1");
    let store = scratch.0.join("store");
    fs::create_dir_all(store.join("v1")).unwrap();
    fs::set_permissions(store.join("v1"), fs::Permissions::from_mode(0o777)).unwrap();
    let project = scratch.project("project", &basic_module("result == a + b"));

    let verified = run(&project, &store, &["--proof-store"]);
    let output = text(&verified);
    assert!(verified.status.success(), "{output}");
    assert!(
        output.contains(&format!(
            "proof store {} is writable by other users; ignoring it",
            store.join("v1").display()
        )),
        "{output}"
    );
    assert!(output.contains("'add': verified"), "{output}");
    assert!(json_files(&store).is_empty());
}

#[cfg(unix)]
#[test]
fn proof_store_ignores_shared_prefix_directory_and_falls_back_to_z3() {
    let scratch = Scratch::new("shared-prefix");
    let store = scratch.0.join("store");
    let first = scratch.project("first", &basic_module("result == a + b"));
    let verified = run(&first, &store, &["--proof-store"]);
    assert!(verified.status.success(), "{}", text(&verified));
    let entry = json_files(&store).into_iter().next().unwrap();
    let prefix = entry.parent().unwrap();
    fs::set_permissions(prefix, fs::Permissions::from_mode(0o777)).unwrap();

    let second = scratch.project("second", &basic_module("result == a + b"));
    let verified = run(&second, &store, &["--proof-store"]);
    let output = text(&verified);
    assert!(verified.status.success(), "{output}");
    assert!(
        output.contains(&format!(
            "proof store {} is writable by other users; ignoring it",
            prefix.display()
        )),
        "{output}"
    );
    assert!(output.contains("'add': verified"), "{output}");
    assert_eq!(json_files(&store).len(), 1);
}

#[cfg(unix)]
#[test]
fn proof_store_ignores_writable_entry_files_and_stats_counts_them_invalid() {
    let scratch = Scratch::new("shared-entry");
    let store = scratch.0.join("store");
    let first = scratch.project("first", &basic_module("result == a + b"));
    let verified = run(&first, &store, &["--proof-store"]);
    assert!(verified.status.success(), "{}", text(&verified));
    let entry = json_files(&store).into_iter().next().unwrap();
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o666)).unwrap();

    let stats = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["proof-store", "stats", "--dir"])
        .arg(&store)
        .args(["--json"])
        .output()
        .unwrap();
    assert!(stats.status.success(), "{}", text(&stats));
    let stats: Value = serde_json::from_slice(&stats.stdout).unwrap();
    assert_eq!(stats["invalid"], 1);

    let second = scratch.project("second", &basic_module("result == a + b"));
    let verified = run(&second, &store, &["--proof-store"]);
    let output = text(&verified);
    assert!(verified.status.success(), "{output}");
    assert!(
        output.contains(&format!(
            "proof store {} is writable by other users; ignoring it",
            entry.display()
        )),
        "{output}"
    );
    assert!(output.contains("'add': verified"), "{output}");
    assert_eq!(
        fs::metadata(&entry).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn proof_store_creates_private_directories() {
    let scratch = Scratch::new("private-store");
    let store = scratch.0.join("store");
    let project = scratch.project("project", &basic_module("result == a + b"));
    let verified = run(&project, &store, &["--proof-store"]);
    assert!(verified.status.success(), "{}", text(&verified));
    let entry = json_files(&store).into_iter().next().unwrap();
    for directory in [
        store.clone(),
        store.join("v1"),
        entry.parent().unwrap().to_path_buf(),
    ] {
        assert_eq!(
            fs::metadata(directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    assert_eq!(
        fs::metadata(entry).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
