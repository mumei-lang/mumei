use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SOURCE: &str = "atom clamp_positive(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: { if x < 0 { 0 } else { x } };\n";
const MEMBERS: [&str; 4] = [
    "correspondence-manifest.json",
    "semantic-contract.json",
    "solver-input.smt2",
    "source.mm",
];

fn mumei(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn export(dir: &Path, source: &str, name: &str) -> PathBuf {
    let input = dir.join(format!("{name}.mm"));
    fs::write(&input, source).unwrap();
    let output = mumei(
        dir,
        &[
            "evidence",
            "export-smt-correspondence",
            &format!("{name}.mm"),
            "--output-dir",
            name,
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    dir.join(name)
}

fn diagnose(dir: &Path, candidate: &str, source: &str, json: bool) -> Output {
    let mut args = vec![
        "evidence",
        "diagnose-external-proof-candidate",
        candidate,
        "--source",
        source,
    ];
    if json {
        args.push("--json");
    }
    mumei(dir, &args)
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_rejected_before_diagnosis(output: &Output, reason: &str) {
    assert_eq!(output.status.code(), Some(1), "{reason}");
    assert!(output.stdout.is_empty(), "{reason}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim_end(),
        format!("External proof candidate diagnosis failed: {reason}")
    );
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    files
}

#[test]
fn matching_candidate_is_reported_open_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    export(dir.path(), SOURCE, "current");
    let before = snapshot(dir.path());

    let output = diagnose(dir.path(), "current", "current.mm", true);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let diagnostic = report(&output);
    assert_eq!(diagnostic["outcome"], "identity_matched");
    assert_eq!(diagnostic["promotion"], "not_eligible");
    assert_eq!(
        diagnostic["coverage"]["current_obligation"]["closure"],
        "not_established"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("clamp_positive"));

    let output = diagnose(dir.path(), "current", "current.mm", false);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("the obligation stays open"));
    assert!(text.contains("proof_artifact_recheck"));
    assert_eq!(snapshot(dir.path()), before);
}

#[test]
fn checked_in_fixture_matches_the_published_diagnostic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let output = diagnose(
        &root,
        "correspondence-export",
        "correspondence-export/source.mm",
        true,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        fs::read_to_string(root.join("external_proof_candidate_diagnostic.json")).unwrap()
    );
}

#[test]
fn mismatched_and_unsupported_sources_have_distinct_exits() {
    let dir = tempfile::tempdir().unwrap();
    export(dir.path(), SOURCE, "current");
    fs::write(
        dir.path().join("other.mm"),
        SOURCE.replace("{ 0 }", "{ 1 }"),
    )
    .unwrap();
    let mixed = format!("{SOURCE}{}", SOURCE.replace("clamp_positive", "second"));
    fs::write(dir.path().join("mixed.mm"), mixed).unwrap();
    fs::write(dir.path().join("empty.mm"), "").unwrap();

    let output = diagnose(dir.path(), "current", "other.mm", true);
    assert_eq!(output.status.code(), Some(1));
    let diagnostic = report(&output);
    assert_eq!(diagnostic["outcome"], "not_matched");
    assert_eq!(diagnostic["checks"]["obligation_identity"], "matched");
    assert_eq!(
        diagnostic["checks"]["implementation_identity"],
        "mismatched"
    );

    for source in ["mixed.mm", "empty.mm"] {
        for json in [false, true] {
            let output = diagnose(dir.path(), "current", source, json);
            assert_eq!(output.status.code(), Some(2), "{source}");
            if json {
                let diagnostic = report(&output);
                assert_eq!(diagnostic["outcome"], "current_source_unsupported");
                assert_eq!(diagnostic["coverage"]["current_obligation"], Value::Null);
            }
        }
    }
}

#[test]
fn candidate_directory_must_hold_exactly_the_bounded_regular_members() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = export(dir.path(), SOURCE, "current");
    for member in MEMBERS {
        let path = bundle.join(member);
        let bytes = fs::read(&path).unwrap();

        fs::remove_file(&path).unwrap();
        let output = diagnose(dir.path(), "current", "current.mm", true);
        assert_rejected_before_diagnosis(&output, "missing component");

        fs::create_dir(&path).unwrap();
        let output = diagnose(dir.path(), "current", "current.mm", true);
        assert_rejected_before_diagnosis(&output, "unsupported component type or size");
        fs::remove_dir(&path).unwrap();

        fs::write(&path, vec![b' '; 1_048_577]).unwrap();
        let output = diagnose(dir.path(), "current", "current.mm", true);
        assert_rejected_before_diagnosis(&output, "unsupported component type or size");

        fs::write(&path, bytes).unwrap();
    }
    for extra in ["proof.bin", "SOURCE.mm", ".hidden"] {
        let path = bundle.join(extra);
        if path.exists() {
            continue;
        }
        fs::write(&path, "FAKE_PRIVATE").unwrap();
        let output = diagnose(dir.path(), "current", "current.mm", true);
        assert_rejected_before_diagnosis(&output, "directory contains an unexpected member");
        fs::remove_file(&path).unwrap();
    }
    assert_eq!(
        diagnose(dir.path(), "current", "current.mm", true)
            .status
            .code(),
        Some(0)
    );
    for missing in ["absent", "current.mm"] {
        let output = diagnose(dir.path(), missing, "current.mm", true);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
    }
    let output = diagnose(dir.path(), "current", "absent.mm", true);
    assert_rejected_before_diagnosis(&output, "missing component");
}

#[cfg(unix)]
#[test]
fn symlinks_and_fifos_are_rejected_without_blocking() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let bundle = export(dir.path(), SOURCE, "current");
    symlink(&bundle, dir.path().join("bundle-link")).unwrap();
    let output = diagnose(dir.path(), "bundle-link", "current.mm", true);
    assert_rejected_before_diagnosis(&output, "unsupported parent directory");

    symlink(dir.path().join("current.mm"), dir.path().join("link.mm")).unwrap();
    let output = diagnose(dir.path(), "current", "link.mm", true);
    assert_rejected_before_diagnosis(&output, "unsupported component type or size");

    let member = bundle.join("source.mm");
    fs::remove_file(&member).unwrap();
    for target in ["current.mm", "dangling.mm"] {
        symlink(dir.path().join(target), &member).unwrap();
        let output = diagnose(dir.path(), "current", "current.mm", true);
        assert_rejected_before_diagnosis(&output, "unsupported component type or size");
        fs::remove_file(&member).unwrap();
    }
    assert!(Command::new("mkfifo")
        .arg(&member)
        .status()
        .unwrap()
        .success());
    let output = diagnose(dir.path(), "current", "current.mm", true);
    assert_rejected_before_diagnosis(&output, "unsupported component type or size");
}

#[test]
fn diagnostic_is_not_readable_as_a_certificate_or_evidence() {
    let dir = tempfile::tempdir().unwrap();
    export(dir.path(), SOURCE, "current");
    let output = diagnose(dir.path(), "current", "current.mm", true);
    fs::write(dir.path().join("diagnostic.json"), &output.stdout).unwrap();
    for args in [
        ["verify-cert", "diagnostic.json", "current.mm"].as_slice(),
        ["evidence", "check", "diagnostic.json"].as_slice(),
        [
            "evidence",
            "recheck-source",
            "diagnostic.json",
            "--source",
            "current.mm",
        ]
        .as_slice(),
    ] {
        assert!(!mumei(dir.path(), args).status.success(), "{args:?}");
    }
}

/// Verdict, certificate, Claim Book (grades and trust) and cache for one source.
fn existing_routes(dir: &Path) -> (Value, Value, Value, BTreeMap<PathBuf, Vec<u8>>) {
    let certificate = dir.join("current.proof-cert.json");
    let verify = mumei(
        dir,
        &[
            "verify",
            "current.mm",
            "--json",
            "--proof-cert",
            "--output",
            "current.proof-cert.json",
        ],
    );
    assert!(certificate.is_file());
    let claims = mumei(
        dir,
        &[
            "claims",
            "current.mm",
            "--cert",
            "current.proof-cert.json",
            "--format",
            "json",
            "--trust-inventory",
        ],
    );
    let verdict = json!({
        "exit": verify.status.code(),
        "status": report(&verify)["status"],
    });
    let mut certificate: Value = serde_json::from_slice(&fs::read(certificate).unwrap()).unwrap();
    normalize_time(&mut certificate);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
    };
    let mut claims = json!({
        "exit": claims.status.code(),
        "claimbook": read("claimbook.json"),
        "trust_inventory": read("trust-inventory.json"),
    });
    assert!(claims["claimbook"].to_string().contains("effective_grade"));
    normalize_time(&mut claims);
    let caches: BTreeMap<_, _> = snapshot(dir)
        .into_iter()
        .filter(|(path, _)| path.to_string_lossy().contains("cache"))
        .collect();
    assert!(!caches.is_empty());
    (verdict, certificate, claims, caches)
}

/// Drop wall-clock values, durations and the certificate hash that covers them.
fn normalize_time(value: &mut Value) {
    fn is_utc_time(value: &Value) -> bool {
        value.as_str().is_some_and(|text| {
            text.len() == "2026-01-01T00:00:00Z".len()
                && text.ends_with('Z')
                && text.as_bytes()[10] == b'T'
        })
    }
    match value {
        Value::Object(object) => {
            object.retain(|key, value| {
                key != "certificate_hash" && !key.ends_with("_ms") && !is_utc_time(value)
            });
            object.values_mut().for_each(normalize_time);
        }
        Value::Array(values) => values.iter_mut().for_each(normalize_time),
        _ => (),
    }
}

#[test]
fn candidate_presence_and_outcome_leave_every_authority_surface_unchanged() {
    let failing = SOURCE.replace("result >= 0", "result > 0");
    for source in [SOURCE, failing.as_str()] {
        let baseline_dir = tempfile::tempdir().unwrap();
        fs::write(baseline_dir.path().join("current.mm"), source).unwrap();
        existing_routes(baseline_dir.path());
        let baseline = existing_routes(baseline_dir.path());
        assert_eq!(baseline.0["exit"] == 0, source == SOURCE);

        for candidate in [source.to_owned(), source.replace("{ 0 }", "{ 1 }")] {
            let dir = tempfile::tempdir().unwrap();
            export(dir.path(), &candidate, "candidate");
            fs::write(dir.path().join("current.mm"), source).unwrap();
            existing_routes(dir.path());
            let before = snapshot(dir.path());
            let output = diagnose(dir.path(), "candidate", "current.mm", true);
            assert_eq!(output.status.code(), Some(i32::from(candidate != source)));
            assert_eq!(snapshot(dir.path()), before);

            let after = existing_routes(dir.path());
            assert_eq!(after.0, baseline.0);
            assert_eq!(after.1, baseline.1);
            assert_eq!(after.2, baseline.2);
            assert_eq!(after.3.len(), baseline.3.len());
        }
    }
}
