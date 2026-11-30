use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, process::Command};

static REPORT_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

// Each verify run gets its own report dir so concurrent `mumei` processes
// (from this or other test binaries) can't clobber one another's report.json
// in the shared repo-root cwd.
fn unique_report_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_infer_invariants_{}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
        REPORT_DIR_COUNTER.fetch_add(1, Ordering::SeqCst),
    ));
    fs::create_dir_all(&dir).expect("create report dir");
    dir
}

fn run(path: &str, json: bool) -> std::process::Output {
    let root = env!("CARGO_MANIFEST_DIR");
    let _ = fs::remove_dir_all(format!("{root}/tests/positive/.mumei"));
    let _ = fs::remove_dir_all(format!("{root}/tests/negative/.mumei"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command.arg("verify");
    let report_dir = unique_report_dir();
    command.arg("--report-dir").arg(&report_dir);
    if json {
        command.arg("--json");
    }
    command.arg(path);
    let output = command
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify");
    let _ = fs::remove_dir_all(&report_dir);
    output
}

#[test]
fn counter_inference_verifies_and_reports_human_output() {
    let output = run("tests/positive/infer_invariant_counter.mm", false);
    assert!(output.status.success(), "{:?}", output);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("inferred loop invariant"));
}

#[test]
fn bound_inference_verifies() {
    let output = run("tests/positive/infer_invariant_bound.mm", false);
    assert!(output.status.success(), "{:?}", output);
}

#[test]
fn unchanged_prefix_inference_verifies_and_adopts_forall() {
    let output = run("tests/positive/infer_invariant_unchanged_prefix.mm", true);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find("{\n  \"atom\"")
        .expect("JSON object in verify output");
    let payload: Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json payload");
    let adopted = payload["inferred_invariants"][0]["adopted"]
        .as_array()
        .expect("adopted invariant candidates");
    assert!(adopted.iter().any(|candidate| {
        candidate
            .as_str()
            .is_some_and(|text| text.contains("forall"))
    }));
}

#[test]
fn nested_inference_verifies() {
    let output = run("tests/positive/infer_invariant_nested.mm", false);
    assert!(output.status.success(), "{:?}", output);
}

#[test]
fn nested_inference_reports_each_loop_once() {
    let output = run("tests/positive/infer_invariant_nested.mm", true);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find("{\n  \"atom\"")
        .expect("JSON object in verify output");
    let payload: Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json payload");
    let reports = payload["inferred_invariants"]
        .as_array()
        .expect("inferred invariant reports");
    assert_eq!(reports.len(), 2);
    let mut locations = reports
        .iter()
        .map(|report| {
            (
                report["line"].as_u64().expect("report line"),
                report["column"].as_u64().expect("report column"),
            )
        })
        .collect::<Vec<_>>();
    locations.sort_unstable();
    locations.dedup();
    assert_eq!(locations.len(), reports.len());
}

#[test]
fn nested_inference_bad_postcondition_fails() {
    let output = run("tests/negative/infer_invariant_nested.mm", false);
    assert!(!output.status.success(), "{:?}", output);
}

#[test]
fn counter_inference_is_present_in_json() {
    let output = run("tests/positive/infer_invariant_counter.mm", true);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find("{\n  \"atom\"")
        .expect("JSON object in verify output");
    let payload: Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json payload");
    assert!(payload["inferred_invariants"]
        .as_array()
        .is_some_and(|items| !items.is_empty()));
}

#[test]
fn unprovable_inference_still_fails_closed() {
    let output = run("tests/negative/infer_invariant_unprovable.mm", false);
    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!combined.contains("__mumei_infer_invariant"));
}

#[test]
fn array_reassignment_and_element_store_do_not_report_snapshot_collision() {
    let output = run("tests/negative/infer_invariant_array_store.mm", false);
    assert!(!output.status.success(), "{:?}", output);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("none verified"));
    assert!(!combined.contains("reserved for loop invariant inference"));
}

#[test]
fn missing_invariant_remains_a_parse_error() {
    let output = run("tests/negative/while_missing_invariant.mm", false);
    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("requires an 'invariant' clause"));
}

#[test]
fn reserved_inference_snapshot_name_is_rejected() {
    let output = run("tests/negative/infer_invariant_reserved_name.mm", false);
    assert!(!output.status.success(), "{:?}", output);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("identifier '__loop0_init_i' is reserved for loop invariant inference")
    );
}

#[test]
fn dependent_candidates_adopt_through_fixpoint_retry() {
    // The accumulator `a` is alphabetically ordered before the counter `x`,
    // so its snapshot candidates are generated before the counter's lower
    // bound they may depend on. The fixpoint retry pass re-evaluates
    // rejected candidates once further conjuncts are adopted; this pins
    // that the full dependent set is adopted.
    let output = run("tests/positive/infer_invariant_ordering.mm", true);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find("{\n  \"atom\"")
        .expect("JSON object in verify output");
    let payload: Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json payload");
    let adopted: Vec<&str> = payload["inferred_invariants"][0]["adopted"]
        .as_array()
        .expect("adopted invariant candidates")
        .iter()
        .filter_map(|candidate| candidate.as_str())
        .collect();
    assert!(adopted
        .iter()
        .any(|text| text.contains("x <=") || text.contains("(x <")));
    assert!(adopted.iter().any(|text| text.contains("init_x")));
    assert!(adopted.iter().any(|text| text.contains("a >=")));
}
