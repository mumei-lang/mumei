use std::{fs, path::Path, process::Command};

const GUIDE: &str = include_str!("../docs/SPEC_GUIDE.md");
const PATTERNS: [&str; 4] = ["bounds.mm", "array.mm", "aggregation.mm", "effect.mm"];

#[test]
fn guide_patterns_match_their_sources() {
    assert_eq!(
        GUIDE.matches("](../examples/contract_patterns/").count(),
        PATTERNS.len(),
        "each pattern source must be linked exactly once"
    );
    for name in PATTERNS {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/contract_patterns")
            .join(name);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("missing pattern source {}: {err}", path.display()));
        let block = format!(
            "Source: [`{name}`](../examples/contract_patterns/{name})\n\n```mumei\n{source}```\n"
        );
        assert!(
            GUIDE.contains(&block),
            "Spec Guide snippet for {name} differs from its source"
        );
    }
}

#[test]
fn guide_patterns_verify() {
    for name in PATTERNS {
        let dir = tempfile::tempdir().expect("create verification directory");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/contract_patterns")
            .join(name);
        fs::copy(source, dir.path().join(name)).expect("copy pattern to verification directory");
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(["verify", name, "--json"])
            .current_dir(dir.path())
            .output()
            .expect("run mumei verify --json");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{name}:\n{stdout}\n{stderr}");
        let report: serde_json::Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|err| panic!("{name}: invalid verify JSON: {err}\n{stdout}"));
        assert_eq!(report["status"], "success", "{name}: {report}");
        assert_eq!(report["exit_code"], 0, "{name}: {report}");
        assert_eq!(report["skipped_clauses"], 0, "{name}: {report}");
        assert_eq!(
            report["context_reachability"], "reachable",
            "{name}: {report}"
        );
        let outcomes = report["ensures_outcomes"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: missing ensures outcomes: {report}"));
        assert!(!outcomes.is_empty(), "{name}: {report}");
        assert!(
            outcomes
                .iter()
                .all(|outcome| outcome["outcome"] == "proved"),
            "{name}: {report}"
        );
    }
}
