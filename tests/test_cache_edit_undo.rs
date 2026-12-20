#[allow(dead_code)]
mod common;

use common::{OracleNonVacuityReport, OracleRequirements};
use mumei_core::proof_cert::ProofCertificate;
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path, process::Command};

const ROOT: &str = "caller";
const CALLEE: &str = "read";
const SENTINEL: &str = "unrelated";
const SOURCE: &str = r#"
effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;

atom read(x: i64) -> i64
    effect_pre: { File: Closed };
    requires: x >= 0;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    effects: [File];
    effect_pre: { File: Closed };
    effect_post: { File: Open };
    requires: x >= 0;
    ensures: result == x;
    body: {
        let value = read(x);
        perform File.open(x);
        value
    };

atom unrelated(x: i64) -> i64
    requires: true;
    ensures: result == x;
    body: x;
"#;

type Cache = BTreeMap<String, Value>;

fn read_cache(project: &Path) -> Cache {
    let mut cache: Cache = match fs::read(project.join(".mumei/cache/verification_cache.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).expect("parse project cache"),
        Err(error) if error.kind() == ErrorKind::NotFound => return Cache::new(),
        Err(error) => panic!("read project cache: {error}"),
    };
    for entry in cache.values_mut() {
        // Writes replace the timestamp; the dependency graph is a set.
        entry.as_object_mut().unwrap().remove("timestamp");
        entry["dependencies"]
            .as_array_mut()
            .expect("cache dependencies")
            .sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    cache
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lookup {
    Miss,
    Hit,
    Invalidation,
}

#[derive(Debug, PartialEq, Eq)]
struct Verdict {
    exit_code: i32,
    atoms: BTreeMap<String, (String, String)>,
}

impl Verdict {
    fn compare(&self, fresh: &Self) -> Result<(), &'static str> {
        if self != fresh {
            return Err("cached verdict differs from fresh verification");
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Identity {
    content_hash: String,
    proof_hash: String,
    dependencies: BTreeMap<String, String>,
}

struct Run {
    verdict: Verdict,
    identity: BTreeMap<String, Identity>,
    lookups: BTreeMap<String, Lookup>,
    cache: Cache,
}

fn verify(project: &Path, source: &str) -> Run {
    fs::create_dir_all(project).unwrap();
    fs::write(project.join("main.mm"), source).unwrap();
    let before = read_cache(project);
    let certificate_path = project.join("proof.json");
    match fs::remove_file(&certificate_path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => panic!("remove previous proof certificate: {error}"),
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
    cmd.env_clear();
    for key in [
        "PATH",
        "LD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH",
        "SYSTEMROOT",
        "TMPDIR",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let output = cmd
        .current_dir(project)
        .env("HOME", project)
        .env("USERPROFILE", project)
        .env("MUMEI_QUERY_CACHE", "off")
        .args([
            "verify",
            "--json",
            "--proof-cert",
            "--output",
            "proof.json",
            "--report-dir",
            "reports",
            "--cache-scope",
            "module",
            "--disable-execution-log",
            "main.mm",
        ])
        .output()
        .expect("verify edit");
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("invalid verification JSON ({e}): {output:?}"));
    let exit_code = output.status.code().expect("verify exited normally");
    assert_eq!(report["exit_code"], exit_code);
    let cert: ProofCertificate = serde_json::from_slice(
        &fs::read(certificate_path)
            .unwrap_or_else(|e| panic!("read proof certificate ({e}): {output:?}")),
    )
    .expect("parse proof certificate");
    let runtime = cert
        .runtime_effective_configuration
        .expect("runtime observations");
    let observations = runtime["atoms"].as_array().expect("atom observations");
    let cache = read_cache(project);
    let mut run = Run {
        verdict: Verdict {
            exit_code,
            atoms: BTreeMap::new(),
        },
        identity: BTreeMap::new(),
        lookups: BTreeMap::new(),
        cache,
    };
    assert_eq!(cert.atoms.len(), 3);
    assert_eq!(observations.len(), cert.atoms.len());
    for (index, atom) in cert.atoms.into_iter().enumerate() {
        let observation = &observations[index];
        assert_eq!(observation["atom_index"], index);
        let solver = &observation["solver_execution"];
        let lanes = &observation["cache_reuse"];
        assert_eq!(lanes["query_cache"]["outcome"], "disabled");
        let lookup = match solver["reuse_kind"].as_str().unwrap() {
            "project_cache" => {
                assert_eq!(solver["fresh_solver_invocation"], false);
                assert_eq!(lanes["project_cache"]["outcome"], "reused");
                assert!(before.contains_key(&atom.name));
                assert_eq!(run.cache[&atom.name], before[&atom.name]);
                Lookup::Hit
            }
            "none" => {
                assert_eq!(solver["fresh_solver_invocation"], true);
                assert_eq!(lanes["project_cache"]["outcome"], "miss");
                if before.contains_key(&atom.name) {
                    if let Some(entry) = run.cache.get(&atom.name) {
                        assert_ne!(entry["proof_hash"], before[&atom.name]["proof_hash"]);
                    }
                    Lookup::Invalidation
                } else {
                    Lookup::Miss
                }
            }
            other => panic!("unexpected verification reuse for {}: {other}", atom.name),
        };
        assert_eq!(
            run.cache.contains_key(&atom.name),
            atom.status == "verified"
        );
        assert!(!atom.content_hash.is_empty() && !atom.proof_hash.is_empty());
        run.verdict
            .atoms
            .insert(atom.name.clone(), (atom.status, atom.z3_check_result));
        run.lookups.insert(atom.name.clone(), lookup);
        run.identity.insert(
            atom.name,
            Identity {
                content_hash: atom.content_hash,
                proof_hash: atom.proof_hash,
                dependencies: atom.dependency_hashes.unwrap_or_default(),
            },
        );
    }
    run
}

fn assert_same_result_and_state(reference: &Run, actual: &Run) {
    actual.verdict.compare(&reference.verdict).unwrap();
    assert_eq!(actual.identity, reference.identity);
    assert_eq!(actual.cache, reference.cache);
}

fn model_verdict<'a>(original: &'a Run, changed: &'a Run, omit: Option<&str>) -> &'a Verdict {
    // Only the caller's verdict changes in these controls, so reusing its
    // old verdict is equivalent to returning the baseline verdict.
    let original_key = &original.identity[ROOT];
    let changed_key = &changed.identity[ROOT];
    let keep = |name: &str| Some(name) != omit;
    let same_inputs = original_key.content_hash == changed_key.content_hash
        && original_key
            .dependencies
            .iter()
            .filter(|(name, _)| keep(name))
            .eq(changed_key
                .dependencies
                .iter()
                .filter(|(name, _)| keep(name)));
    if same_inputs {
        &original.verdict
    } else {
        &changed.verdict
    }
}

#[test]
fn project_cache_distinguishes_retained_invalidated_and_rebuilt_entries() {
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("incremental");
    let baseline = verify(&project, SOURCE);
    assert_eq!(baseline.verdict.exit_code, 0);
    assert!(baseline.lookups.values().all(|path| *path == Lookup::Miss));
    let mut coverage = OracleNonVacuityReport {
        oracle_name: "project_cache_edits",
        comparisons: 0,
        cache_hits: 0,
        cache_invalidations: 0,
        positive_controls_fired: 0,
        negative_controls_rejected: 0,
        not_covered: &[
            "redundant parentheses and algebraic rewrites",
            "import, trait implementation and law edits",
            "proof store, query cache and multi-process builds",
        ],
    };

    for (name, source) in [
        (
            "whitespace",
            SOURCE.replace("    requires: x >= 0;", "  requires:  x>=0  ;"),
        ),
        (
            "comment",
            SOURCE.replace("atom caller", "// Caller description.\n\natom caller"),
        ),
    ] {
        assert_ne!(source, SOURCE, "{name}");
        let edited = verify(&project, &source);
        let fresh = verify(&scratch.path().join(name), &source);
        assert!(
            edited.lookups.values().all(|path| *path == Lookup::Hit),
            "{name}"
        );
        assert!(
            fresh.lookups.values().all(|path| *path == Lookup::Miss),
            "{name}"
        );
        assert_same_result_and_state(&baseline, &fresh);
        assert_same_result_and_state(&fresh, &edited);
        coverage.comparisons += 2;
        coverage.cache_hits += 1;
        coverage.positive_controls_fired += 1;
    }

    for (name, old, new, exit_code) in [
        ("requires", "requires: x >= 0;", "requires: x > 0;", 1),
        // Weakening the callee guarantee admits a model that contradicts its
        // unchanged body. Spurious detection makes the caller inconclusive.
        (
            "ensures",
            "ensures: result == x;",
            "ensures: result >= x;",
            3,
        ),
        (
            "effect_pre",
            "effect_pre: { File: Closed };",
            "effect_pre: { File: Open };",
            1,
        ),
        ("valid_edit", "requires: x >= 0;", "requires: true;", 0),
    ] {
        let accepts = exit_code == 0;
        let changed = SOURCE.replacen(old, new, 1);
        assert_ne!(changed, SOURCE, "{name}");
        let edited = verify(&project, &changed);
        let fresh = verify(&scratch.path().join(name), &changed);
        assert_eq!(edited.lookups[ROOT], Lookup::Invalidation, "{name}");
        assert_eq!(edited.lookups[CALLEE], Lookup::Invalidation, "{name}");
        assert_eq!(edited.lookups[SENTINEL], Lookup::Hit, "{name}");
        assert!(fresh.lookups.values().all(|path| *path == Lookup::Miss));
        assert_ne!(
            edited.identity[ROOT].proof_hash,
            baseline.identity[ROOT].proof_hash
        );
        assert_same_result_and_state(&fresh, &edited);
        assert_eq!(fresh.verdict.exit_code, exit_code, "{name}");
        assert_eq!(
            fresh.verdict.atoms[ROOT].0,
            if accepts { "verified" } else { "failed" }
        );
        coverage.comparisons += 1;
        coverage.cache_invalidations += 1;

        if accepts {
            let warm = verify(&project, &changed);
            assert!(
                warm.lookups.values().all(|path| *path == Lookup::Hit),
                "{name}"
            );
            assert_same_result_and_state(&edited, &warm);
            coverage.comparisons += 1;
            coverage.cache_hits += 1;
        } else {
            let before = &baseline.identity[ROOT].dependencies;
            let after = &fresh.identity[ROOT].dependencies;
            assert_ne!(before["atom:read"], after["atom:read"], "{name}");
            assert_eq!(
                baseline.identity[ROOT].content_hash,
                fresh.identity[ROOT].content_hash
            );
            assert_eq!(baseline.verdict.atoms[CALLEE], fresh.verdict.atoms[CALLEE]);
            assert_eq!(
                baseline.verdict.atoms[SENTINEL],
                fresh.verdict.atoms[SENTINEL]
            );
            assert_eq!(
                model_verdict(&baseline, &fresh, None).compare(&fresh.verdict),
                Ok(())
            );
            assert_eq!(
                model_verdict(&baseline, &fresh, Some("atom:read")).compare(&fresh.verdict),
                Err("cached verdict differs from fresh verification"),
                "{name}: dropping the changed dependency must make the oracle fail"
            );
            coverage.negative_controls_rejected += 1;
        }

        // Successful edits overwrite the slot; rejected edits remove it. Undo
        // therefore rebuilds from an invalidation or a miss, not an instant hit.
        let undo = verify(&project, SOURCE);
        assert_eq!(
            undo.lookups[ROOT],
            if accepts {
                Lookup::Invalidation
            } else {
                Lookup::Miss
            }
        );
        assert_eq!(undo.lookups[SENTINEL], Lookup::Hit);
        assert_eq!(undo.lookups[CALLEE], Lookup::Invalidation);
        assert_same_result_and_state(&baseline, &undo);
        let warm = verify(&project, SOURCE);
        assert!(warm.lookups.values().all(|path| *path == Lookup::Hit));
        assert_same_result_and_state(&baseline, &warm);
        coverage.comparisons += 2;
        coverage.cache_hits += 1;
    }
    coverage.assert_non_vacuous(&OracleRequirements::cache_oracle());
}
