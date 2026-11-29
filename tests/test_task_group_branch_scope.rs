use serde_json::Value;
use std::process::{Command, Output};

struct Run {
    dir: std::path::PathBuf,
    output: Output,
    report: Value,
    text: String,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn verify(source: &str) -> Run {
    let dir = std::env::temp_dir().join(format!(
        "mumei_task_group_branch_scope_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("create isolated HOME");
    let fixture = dir.join("main.mm");
    std::fs::write(&fixture, source).expect("write fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--json")
        .arg("--report-dir")
        .arg(&dir)
        .arg(&fixture)
        .current_dir(&dir)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .output()
        .expect("run mumei verify");
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse verify JSON: {error}\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Run {
        dir,
        output,
        report,
        text,
    }
}

#[test]
fn task_group_assertions_do_not_leak_between_sibling_branches() {
    let run = verify(
        r#"
atom task_group_branch(n: i64) -> i64
requires: true;
ensures: result == 0;
body: {
    if n == 0 {
        task_group:any {
            task { 0 };
        }
    } else {
        task_group:any {
            task { n };
        }
    }
};
"#,
    );
    assert!(
        !run.output.status.success(),
        "expected the false postcondition to be refuted:\n{}",
        run.text
    );
    assert_eq!(
        run.report["failure_type"], "postcondition_violated",
        "{}",
        run.text
    );
}
