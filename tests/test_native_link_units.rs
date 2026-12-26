//! `build-unit` / `link-units` / `accept-link` over independently built
//! objects (#2124).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use mumei_core::native_bundle::sha256;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const HELPER: &str =
    "atom inc(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result == x + 1; body: { x + 1 };\n";
const APP: &str = "import \"helper\" as h;\n\natom main() -> i64 requires: true; ensures: result == 6; body: { h::inc(5) };\n";
const LINK_RECORD: &str = "native-unit-link.json";
const UNIT_RECORD: &str = "native-unit.json";

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .output()
        .unwrap()
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn build_id(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Build ID: "))
        .unwrap()
        .to_owned()
}

struct Project {
    root: tempfile::TempDir,
}

impl Project {
    fn new(sources: &[(&str, &str)]) -> Self {
        let project = Self {
            root: tempfile::tempdir().unwrap(),
        };
        for (name, source) in sources {
            project.write(name, source);
        }
        project
    }

    fn app() -> Self {
        Self::new(&[("helper.mm", HELPER), ("app.mm", APP)])
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn write(&self, name: &str, source: &str) {
        fs::write(self.path(name), source).unwrap();
    }

    fn try_build(&self, source: &str, output: &str) -> Output {
        cli(&[
            "native-bundle",
            "build-unit",
            text(&self.path(source)),
            "-o",
            text(&self.path(output)),
        ])
    }

    /// (Re)build `<stem>.mm` into the unit directory `<stem>`.
    fn build(&self, stem: &str) -> String {
        let _ = fs::remove_dir_all(self.path(stem));
        build_id(&self.try_build(&format!("{stem}.mm"), stem))
    }

    fn try_link(&self, units: &[&str], output: &str) -> Output {
        let output = self.path(output);
        let units: Vec<_> = units.iter().map(|unit| self.path(unit)).collect();
        let mut args = vec!["native-bundle", "link-units", "-o", text(&output)];
        for unit in &units {
            args.extend(["--unit", text(unit)]);
        }
        cli(&args)
    }

    fn link(&self, units: &[&str]) -> String {
        let _ = fs::remove_dir_all(self.path("out"));
        build_id(&self.try_link(units, "out"))
    }

    fn accept(&self, id: &str, extra: &[&str]) -> Output {
        let (bundle, source) = (self.path("out"), self.path("app.mm"));
        let mut args = vec![
            "native-bundle",
            "accept-link",
            "--expected-build-id",
            id,
            text(&bundle),
            text(&source),
        ];
        args.extend(extra);
        cli(&args)
    }

    fn report(&self, id: &str, code: i32) -> Value {
        let output = self.accept(id, &[]);
        assert_eq!(
            output.status.code(),
            Some(code),
            "stdout: {}; stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output),
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["profile"], "mumei.native-independent-units/v1");
        assert_eq!(report["build_id"], id);
        assert_eq!(report["linked_verified"], code == 0);
        assert_eq!(
            report["outcome"],
            ["accepted", "rejected", "", "inconclusive"][code as usize]
        );
        report
    }

    fn assert_accepted(&self, id: &str) {
        let report = self.report(id, 0);
        assert_eq!(report["module_verified"], true);
        for check in [
            "dependency_freshness",
            "effect_closure",
            "contract_coherence",
            "loader_closure",
        ] {
            assert_eq!(report[check], "checked", "{check}");
        }
        assert_eq!(report["runtime_region_isolation"], "unchecked");
        assert!(report["reason"].is_null());
    }

    fn assert_rejected(&self, id: &str, reason: &str) -> Value {
        let report = self.report(id, 1);
        assert_eq!(report["reason"], reason);
        report
    }

    /// Invalid pinned inputs exit 1 without any report.
    fn assert_invalid(&self, id: &str, extra: &[&str]) {
        let output = self.accept(id, extra);
        assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
        assert!(output.stdout.is_empty());
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(name)).unwrap()).unwrap()
    }

    /// Rewrite a pinned unit record and re-pin it in the link record, as a
    /// producer that lies about its build would.
    fn forge(&self, stem: &str, change: impl FnOnce(&mut Value)) -> String {
        let record = format!("out/units/{stem}/{UNIT_RECORD}");
        let mut unit = self.json(&record);
        change(&mut unit);
        let bytes = serde_json::to_vec_pretty(&unit).unwrap();
        fs::write(self.path(&record), &bytes).unwrap();
        self.forge_link(|link| {
            for linked in link["units"].as_array_mut().unwrap() {
                if linked["unit"] == format!("{stem}.mm") {
                    linked["build_id"] = json!(sha256(&bytes));
                }
            }
        })
    }

    fn forge_link(&self, change: impl FnOnce(&mut Value)) -> String {
        let record = format!("out/{LINK_RECORD}");
        let mut link = self.json(&record);
        change(&mut link);
        let bytes = serde_json::to_vec_pretty(&link).unwrap();
        fs::write(self.path(&record), &bytes).unwrap();
        sha256(&bytes)
    }
}

fn pin_interface(pinned: &mut Value, change: impl FnOnce(&mut Value)) {
    change(&mut pinned["interface"]);
    // Field order is part of the digest, so serialize through the record type.
    let interface: mumei_core::native_bundle::link_units::AtomInterface =
        serde_json::from_value(pinned["interface"].clone()).unwrap();
    pinned["interface_sha256"] = json!(interface.sha256());
}

fn built_app() -> (Project, String) {
    let project = Project::app();
    project.build("app");
    project.build("helper");
    let id = project.link(&["app", "helper"]);
    (project, id)
}

#[test]
fn accepts_independently_built_units() {
    let (project, id) = built_app();
    project.assert_accepted(&id);
    let run = Command::new(project.path("out/program")).status().unwrap();
    assert_eq!(run.code(), Some(6));
    let app = project.json(&format!("app/{UNIT_RECORD}"));
    assert_eq!(app["imports"]["inc"]["unit"], "helper.mm");
    let helper = project.json(&format!("helper/{UNIT_RECORD}"));
    assert_eq!(
        app["imports"]["inc"]["interface_sha256"],
        helper["exports"]["inc"]["interface_sha256"]
    );
    assert_eq!(helper["imports"], json!({}));
}

#[test]
fn builds_and_links_are_reproducible_and_order_independent() {
    let (project, id) = built_app();
    let app = sha256(&fs::read(project.path(&format!("app/{UNIT_RECORD}"))).unwrap());
    assert_eq!(project.build("app"), app);
    assert_eq!(project.link(&["helper", "app"]), id);
}

#[test]
fn accepts_transitive_and_shared_dependencies() {
    let project = Project::new(&[
        ("helper.mm", HELPER),
        (
            "left.mm",
            "import \"helper\" as h;\natom left(x: i64) -> i64 requires: x >= 0 && x < 50; ensures: result == x + 1; body: { h::inc(x) };\n",
        ),
        (
            "right.mm",
            "import \"helper\" as h;\natom right(x: i64) -> i64 requires: x >= 0 && x < 50; ensures: result == x + 1; body: { h::inc(x) };\n",
        ),
        (
            "app.mm",
            "import \"left\" as l;\nimport \"right\" as r;\natom main() -> i64 requires: true; ensures: result == 14; body: { l::left(5) + r::right(7) };\n",
        ),
    ]);
    let stems = ["app", "helper", "left", "right"];
    for stem in stems {
        project.build(stem);
    }
    let id = project.link(&stems);
    project.assert_accepted(&id);
}

#[test]
fn accepts_control_flow_and_intra_unit_calls() {
    for body in [
        "atom inc(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result == x + 1; body: { if x > 3 { x + 1 } else { 1 + x } };\n",
        "atom one(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result == x + 1; body: { x + 1 };\natom inc(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result == x + 1; body: { one(x) };\n",
    ] {
        let project = Project::new(&[("helper.mm", body), ("app.mm", APP)]);
        project.build("app");
        project.build("helper");
        let id = project.link(&["app", "helper"]);
        project.assert_accepted(&id);
    }
}

#[test]
fn accepts_a_call_into_the_unit_that_owns_main() {
    let project = Project::new(&[
        (
            "entry.mm",
            "atom main() -> i64 requires: true; ensures: result == 3; body: { 3 };\n",
        ),
        (
            "app.mm",
            "import \"entry\" as e;\natom top() -> i64 requires: true; ensures: result == 3; body: { e::main() };\n",
        ),
    ]);
    project.build("app");
    project.build("entry");
    assert_eq!(
        project.json(&format!("app/{UNIT_RECORD}"))["imports"]["main"]["unit"],
        "entry.mm"
    );
    let id = project.link(&["app", "entry"]);
    project.assert_accepted(&id);
}

#[test]
fn link_units_gives_the_linker_only_relocatable_objects() {
    let project = Project::app();
    project.build("app");
    project.build("helper");
    let script = b"INPUT(/dev/null)\n";
    fs::write(project.path("helper/program.o"), script).unwrap();
    let mut record = project.json(&format!("helper/{UNIT_RECORD}"));
    record["object_sha256"] = json!(sha256(script));
    project.write(
        &format!("helper/{UNIT_RECORD}"),
        &serde_json::to_string(&record).unwrap(),
    );
    let output = project.try_link(&["app", "helper"], "out");
    assert!(stderr(&output).contains("link unit object is not a relocatable ELF file"));
    assert!(!project.path("out").exists());
}

#[test]
fn a_changed_root_is_stale_even_if_its_imports_no_longer_resolve() {
    let (project, id) = built_app();
    project.write("app.mm", &APP.replace("\"helper\"", "\"absent\""));
    let report = project.assert_rejected(&id, "stale_dependency");
    assert_eq!(report["dependency_freshness"], "inconsistent");
}

#[test]
fn rejects_a_contract_that_does_not_survive_wrapping_arithmetic() {
    let project = Project::new(&[
        (
            "helper.mm",
            "atom inc(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result >= 0; body: { x + 1 };\n",
        ),
        (
            "app.mm",
            "import \"helper\" as h;\natom main() -> i64 requires: true; ensures: result >= 0; body: { h::inc(1) + h::inc(2) };\n",
        ),
    ]);
    project.build("app");
    project.build("helper");
    let id = project.link(&["app", "helper"]);
    let report = project.assert_rejected(&id, "source postcondition refuted");
    assert_eq!(report["module_verified"], false);
}

#[test]
fn build_unit_refuses_code_that_needs_more_than_its_imports() {
    let project = Project::new(&[(
        "loop.mm",
        "atom count(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result >= 0; body: { let i = 0; while i < x invariant: i >= 0 && i <= x && x < 100 decreases: x - i { i = i + 1; }; i };\n",
    )]);
    let output = project.try_build("loop.mm", "loop");
    assert!(stderr(&output).contains("unit references a symbol outside its imported atoms"));
    assert!(!project.path("loop").exists());
}

#[test]
fn rebuilding_only_an_implementation_keeps_the_link_coherent() {
    let (project, old) = built_app();
    project.write(
        "helper.mm",
        &HELPER.replace("body: { x + 1 }", "body: { 1 + x }"),
    );
    project.build("helper");
    let id = project.link(&["app", "helper"]);
    assert_ne!(id, old);
    project.assert_accepted(&id);
}

#[test]
fn rejects_a_source_change_that_was_not_rebuilt() {
    for (name, source) in [("helper.mm", HELPER), ("app.mm", APP)] {
        let (project, id) = built_app();
        project.write(name, &format!("{source}// changed\n"));
        let report = project.assert_rejected(&id, "stale_dependency");
        assert_eq!(report["dependency_freshness"], "inconsistent");
        assert_eq!(report["contract_coherence"], "unchecked");
    }
}

#[test]
fn rejects_an_exporter_rebuilt_with_a_different_contract() {
    for (old, new) in [
        // Stronger precondition, weaker and stronger postconditions, and a
        // renamed parameter all leave the symbol and ABI unchanged.
        ("x < 100", "x < 10"),
        ("result == x + 1", "result > x"),
        ("result == x + 1", "result == x + 1 && result > 0"),
        (
            "inc(x: i64) -> i64 requires: x >= 0 && x < 100; ensures: result == x + 1; body: { x + 1 }",
            "inc(y: i64) -> i64 requires: y >= 0 && y < 100; ensures: result == y + 1; body: { y + 1 }",
        ),
    ] {
        let (project, _) = built_app();
        assert!(HELPER.contains(old));
        project.write("helper.mm", &HELPER.replace(old, new));
        project.build("helper");
        let id = project.link(&["app", "helper"]);
        let report = project.assert_rejected(&id, "contract_incoherence");
        assert_eq!(report["dependency_freshness"], "checked", "{new}");
        assert_eq!(report["contract_coherence"], "inconsistent", "{new}");
        assert_eq!(report["module_verified"], false);
    }
}

#[test]
fn rejects_an_exporter_rebuilt_with_different_types_until_the_importer_follows() {
    let (project, _) = built_app();
    project.write(
        "helper.mm",
        "atom inc(x: i64, step: i64) -> i64 requires: x >= 0 && x < 100 && step == 1; ensures: result == x + step; body: { x + step };\n",
    );
    project.build("helper");
    let id = project.link(&["app", "helper"]);
    let report = project.assert_rejected(&id, "interface_type_mismatch");
    assert_eq!(report["contract_coherence"], "inconsistent");

    project.write("app.mm", &APP.replace("h::inc(5)", "h::inc(5, 1)"));
    project.build("app");
    let id = project.link(&["app", "helper"]);
    project.assert_accepted(&id);
}

#[test]
fn rejects_forged_interfaces_that_do_not_reproduce() {
    let (project, _) = built_app();
    let fake = |interface: &mut Value| interface["ensures"] = json!("true");
    project.forge("app", |unit| {
        pin_interface(&mut unit["imports"]["inc"], fake)
    });
    let id = project.forge("helper", |unit| {
        pin_interface(&mut unit["exports"]["inc"], fake)
    });
    let report = project.assert_rejected(&id, "unit_not_reproduced");
    assert_eq!(report["module_verified"], false);
    assert_eq!(report["contract_coherence"], "unchecked");
}

#[test]
fn a_forged_import_cannot_hide_an_importer_that_no_longer_verifies() {
    let (project, _) = built_app();
    project.write(
        "helper.mm",
        &HELPER.replace("result == x + 1", "result > x"),
    );
    project.build("helper");
    project.link(&["app", "helper"]);
    let id = project.forge("app", |unit| {
        pin_interface(&mut unit["imports"]["inc"], |interface| {
            interface["ensures"] = json!("result > x")
        })
    });
    let report = project.report(&id, 3);
    assert_eq!(report["reason"], "source verification failed");
    assert_eq!(report["module_verified"], false);
}

#[test]
fn a_unit_from_another_toolchain_is_inconclusive() {
    for field in ["llvm_version", "target_triple", "data_layout"] {
        let (project, _) = built_app();
        let id = project.forge("helper", |unit| {
            unit["object_build"][field] = json!("other");
        });
        let report = project.report(&id, 3);
        assert_eq!(report["reason"], "unit toolchain not reproduced", "{field}");
        assert_eq!(report["module_verified"], false);
        assert_eq!(report["contract_coherence"], "unchecked");
    }
}

#[test]
fn rejects_an_object_built_from_other_source() {
    let (project, _) = built_app();
    project.write(
        "helper.mm",
        &HELPER.replace("body: { x + 1 }", "body: { 1 + x }"),
    );
    project.build("helper");
    project.link(&["app", "helper"]);
    project.write("helper.mm", HELPER);
    let id = project.forge("helper", |unit| {
        unit["source_sha256"] = json!(sha256(HELPER.as_bytes()));
    });
    project.assert_rejected(&id, "unit_not_reproduced");
}

#[test]
fn rejects_an_executable_that_the_pinned_objects_do_not_link_to() {
    let (project, _) = built_app();
    let mut executable = fs::read(project.path("out/program")).unwrap();
    executable.push(0);
    fs::write(project.path("out/program"), &executable).unwrap();
    let id = project.forge_link(|link| {
        link["executable_sha256"] = json!(sha256(&executable));
    });
    project.assert_rejected(&id, "link_not_reproduced");
}

#[test]
fn rejects_units_outside_the_current_import_closure() {
    let project = Project::app();
    project.write(
        "extra.mm",
        "atom extra() -> i64 requires: true; ensures: result == 0; body: { 0 };\n",
    );
    for stem in ["app", "helper", "extra"] {
        project.build(stem);
    }
    let id = project.link(&["app", "helper", "extra"]);
    project.assert_rejected(&id, "stale_dependency");
}

#[test]
fn unreadable_current_sources_are_inconclusive() {
    let (project, id) = built_app();
    fs::remove_file(project.path("helper.mm")).unwrap();
    let report = project.report(&id, 3);
    assert_eq!(report["dependency_freshness"], "unchecked");
}

#[test]
fn tampered_pinned_inputs_yield_no_report() {
    let (project, id) = built_app();
    project.assert_invalid(&"0".repeat(64), &[]);
    let contract = project.path("contract.json");
    fs::write(
        &contract,
        r#"{"schema_version":"mumei.native-link-provider-contract/v1","provided_effects":[]}"#,
    )
    .unwrap();
    project.assert_invalid(&id, &["--provider-contract", text(&contract)]);
    for file in [
        "out/program",
        "out/units/helper/program.o",
        "out/units/helper/native-unit.json",
        "out/native-unit-link.json",
    ] {
        let original = fs::read(project.path(file)).unwrap();
        let mut changed = original.clone();
        changed.push(b'\n');
        fs::write(project.path(file), changed).unwrap();
        project.assert_invalid(&id, &[]);
        fs::write(project.path(file), original).unwrap();
    }
    project.assert_accepted(&id);
}

#[test]
fn link_units_refuses_incomplete_or_ambiguous_links() {
    let project = Project::app();
    project.build("app");
    project.build("helper");
    assert!(!project.try_link(&["app"], "missing").status.success());
    let duplicate = project.try_link(&["app", "helper", "helper"], "duplicate");
    assert!(stderr(&duplicate).contains("duplicate link unit name"));
    assert!(!project.path("duplicate").exists());
    project.link(&["app", "helper"]);
    let existing = project.try_link(&["app", "helper"], "out");
    assert!(stderr(&existing).contains("output already exists"));
}

#[test]
fn build_unit_rejects_modules_outside_the_profile() {
    for (source, reason) in [
        (
            "trusted atom f(x: i64) -> i64 requires: true; ensures: true; body: { x };",
            "unsupported or invalid module source",
        ),
        (
            "atom f(x: u64) -> u64 requires: true; ensures: true; body: { x };",
            "unsupported or invalid module source",
        ),
        (
            "atom f(x: i64) -> i64 requires: true; ensures: result > x; body: { x };",
            "source verification failed",
        ),
        (
            "import \"helper\" as h;\natom f(x: i64) -> i64 requires: true; ensures: true; body: { h::inc(x) };",
            "source verification failed",
        ),
        (
            "import \"helper\" as h;\natom inc(x: i64) -> i64 requires: true; ensures: true; body: { x };",
            "unsupported or invalid module source",
        ),
        (
            "import \"entry\" as e;\nimport \"helper\" as h;\natom f() -> i64 requires: true; ensures: true; body: { e::inc(5) };",
            "qualified call names an atom its module does not define",
        ),
        (
            "import \"sub/dep\" as d;\natom f() -> i64 requires: true; ensures: true; body: { d::g() };",
            "link units require flat .mm member names",
        ),
    ] {
        let project = Project::app();
        fs::create_dir(project.path("sub")).unwrap();
        project.write(
            "sub/dep.mm",
            "atom g() -> i64 requires: true; ensures: true; body: { 0 };",
        );
        project.write(
            "entry.mm",
            "atom main() -> i64 requires: true; ensures: true; body: { 0 };",
        );
        project.write("f.mm", source);
        let output = project.try_build("f.mm", "f");
        assert!(!output.status.success(), "{source}");
        assert!(stderr(&output).contains(reason), "{}", stderr(&output));
        assert!(!project.path("f").exists());
    }
}

#[test]
fn build_unit_does_not_replace_an_existing_unit() {
    let project = Project::app();
    project.build("helper");
    let output = project.try_build("helper.mm", "helper");
    assert!(stderr(&output).contains("output already exists"));
}
