use mumei_core::{
    parser::{parse_module_checked, Atom, ClauseTrustMode, Item, TrustLevel},
    structured_feedback::OutcomeClass,
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const CATALOG: &str = include_str!("../docs/DIAGNOSTIC_FIX_CATALOG.md");
const FIXTURES: &str = "examples/diagnostic_fixes";
const NON_PASSED: [OutcomeClass; 8] = [
    OutcomeClass::Refuted,
    OutcomeClass::ContradictorySpec,
    OutcomeClass::Vacuous,
    OutcomeClass::Timeout,
    OutcomeClass::ResourceLimit,
    OutcomeClass::UnsupportedFragment,
    OutcomeClass::EncodingError,
    OutcomeClass::Unknown,
];

fn broken_case(class: OutcomeClass) -> (i32, &'static [&'static str]) {
    // Exhaustive against the public enum: a new class needs a catalog decision.
    match class {
        OutcomeClass::Refuted
        | OutcomeClass::ContradictorySpec
        | OutcomeClass::EncodingError
        | OutcomeClass::Unknown => (1, &[]),
        OutcomeClass::Vacuous => (1, &["--enable-vacuity-check"]),
        OutcomeClass::Timeout => (3, &["--solver-timeout", "50"]),
        OutcomeClass::ResourceLimit | OutcomeClass::UnsupportedFragment => (3, &[]),
        OutcomeClass::Passed => panic!("success does not need a repair"),
    }
}

fn fixture_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURES)
}

fn fixture_entries(path: &Path) -> BTreeSet<String> {
    fs::read_dir(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn catalog_matches_outcome_classes_and_fixtures() {
    let classes: BTreeSet<_> = NON_PASSED
        .map(|class| {
            serde_json::to_value(class)
                .unwrap()
                .as_str()
                .unwrap()
                .into()
        })
        .into();
    assert_eq!(classes.len(), NON_PASSED.len());
    assert_eq!(fixture_entries(&fixture_root()), classes);
    assert_eq!(
        CATALOG.matches(&format!("](../{FIXTURES}/")).count(),
        2 * classes.len()
    );
    let sections = CATALOG.lines().filter_map(|line| {
        line.strip_prefix("## `")
            .and_then(|name| name.strip_suffix('`'))
    });
    assert_eq!(sections.clone().count(), classes.len());
    assert_eq!(
        sections.collect::<BTreeSet<_>>(),
        classes.iter().map(String::as_str).collect()
    );

    for class in classes {
        let (_, section) = CATALOG.split_once(&format!("## `{class}`\n")).unwrap();
        let section = section.split("\n## ").next().unwrap();
        assert_eq!(
            fixture_entries(&fixture_root().join(&class)),
            ["broken.mm".into(), "fixed.mm".into()].into(),
            "{class}"
        );
        for (label, file) in [("Broken", "broken.mm"), ("Fixed", "fixed.mm")] {
            let source = fs::read_to_string(fixture_root().join(&class).join(file)).unwrap();
            let block =
                format!("[{label}](../{FIXTURES}/{class}/{file})\n\n```mumei\n{source}```\n");
            assert!(
                section.contains(&block),
                "{class}: catalog listing differs from {file}"
            );
        }
        assert!(
            section.contains("**Bad fix:**"),
            "{class}: missing anti-example"
        );
    }
}

fn verify(path: &Path, flags: &[&str], exit_code: i32) -> Value {
    let dir = tempfile::tempdir().expect("create isolated verification directory");
    let name = path.file_name().expect("fixture filename");
    fs::copy(path, dir.path().join(name)).expect("copy fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "--json"])
        .args(flags)
        .arg(name)
        .current_dir(dir.path())
        .output()
        .expect("run mumei verify");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(exit_code),
        "{}:\n{stdout}\n{stderr}",
        path.display()
    );
    let report: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|err| panic!("{}: invalid verify JSON: {err}\n{stdout}", path.display()));
    assert_eq!(
        report["exit_code"],
        exit_code,
        "{}: {report}",
        path.display()
    );
    report
}

fn fixture_atoms(path: &Path) -> Vec<Atom> {
    let source = fs::read_to_string(path).expect("read fixture source");
    parse_module_checked(&source)
        .unwrap_or_else(|errors| panic!("{}: {errors:?}", path.display()))
        .into_iter()
        .map(|item| match item {
            Item::Atom(atom) => atom,
            _ => panic!("{}: expected a self-contained atom", path.display()),
        })
        .collect()
}

#[test]
fn broken_fixtures_report_the_exact_class_and_fixed_fixtures_verify() {
    for class in NON_PASSED {
        let wire_class = serde_json::to_value(class).unwrap();
        let slug = wire_class.as_str().unwrap();
        let path = fixture_root().join(slug);
        let broken = path.join("broken.mm");
        let fixed = path.join("fixed.mm");
        let (exit, flags) = broken_case(class);

        let report = verify(&broken, flags, exit);
        assert_eq!(report["outcome_class"], wire_class, "{slug}: {report}");
        if class == OutcomeClass::Unknown {
            let classes: BTreeSet<_> = report["atom_feedback"]
                .as_array()
                .expect("mixed failures have per-atom feedback")
                .iter()
                .map(|entry| entry["outcome_class"].as_str().unwrap())
                .collect();
            assert_eq!(
                classes,
                ["contradictory_spec", "refuted"].into(),
                "{report}"
            );
        }

        let report = verify(&fixed, flags, 0);
        assert_eq!(report["status"], "success", "{slug}: {report}");
        assert_eq!(report["outcome_class"], "passed", "{slug}: {report}");
        assert_eq!(report["skipped_clauses"], 0, "{slug}: {report}");
        assert_eq!(
            report["context_reachability"], "reachable",
            "{slug}: {report}"
        );
        let outcomes = report["ensures_outcomes"]
            .as_array()
            .expect("proof outcomes");
        assert!(
            !outcomes.is_empty() && outcomes.iter().all(|row| row["outcome"] == "proved"),
            "{slug}: {report}"
        );

        let before = fixture_atoms(&broken);
        let after = fixture_atoms(&fixed);
        assert_eq!(before.len(), after.len(), "{slug}: removed or added atoms");
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(old.name, new.name, "{slug}: atom replaced");
            assert_eq!(
                old.return_type, new.return_type,
                "{slug}: changed return type"
            );
            assert_eq!(old.params.len(), new.params.len(), "{slug}: changed arity");
            for (before, after) in old.params.iter().zip(&new.params) {
                assert_eq!(before.name, after.name, "{slug}: changed parameter name");
                assert_eq!(
                    before.type_ref, after.type_ref,
                    "{slug}: changed parameter type"
                );
                assert_eq!(
                    (before.consume, before.is_ref, before.is_ref_mut),
                    (after.consume, after.is_ref, after.is_ref_mut),
                    "{slug}: changed parameter ownership"
                );
            }
            assert_eq!(
                new.trust_level,
                TrustLevel::Verified,
                "{slug}: alternate trust level"
            );
            assert!(
                new.clause_modes
                    .iter()
                    .all(|clause| clause.mode != ClauseTrustMode::Assume),
                "{slug}: assumed clause"
            );
            if matches!(
                class,
                OutcomeClass::ContradictorySpec | OutcomeClass::Unknown
            ) && old.name == "identity"
            {
                assert_eq!(old.requires, "x > 0 && x < 0");
                assert_eq!(new.requires, "x > 0");
            } else {
                assert_eq!(old.requires, new.requires, "{slug}: changed input domain");
            }
            match class {
                OutcomeClass::Vacuous => {
                    assert_eq!(old.ensures, "result >= 0");
                    assert_eq!(new.ensures, "result == x + y + 1 && result >= 0");
                }
                OutcomeClass::UnsupportedFragment => {
                    assert_eq!(old.ensures, "ff_eq(result, 0, p)");
                    assert_eq!(new.ensures, "result == 0");
                }
                _ => assert_eq!(old.ensures, new.ensures, "{slug}: changed guarantee"),
            }
        }
    }
}
