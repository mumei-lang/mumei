#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use mumei_core::machine_tv_abi::ABI_RECHECK_REPORT_SCHEMA;
use mumei_core::native_bundle::{sha256, BundleFile, ContentIdentity, RECORD_FILE};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SOURCE: &str = "atom main() -> i64 requires: true; ensures: result == 7; body: { 7 };";
const NATIVE_TARGET: &str = mumei_emit_llvm::translation_validation::NATIVE_TARGET;

struct Bundle {
    _work: tempfile::TempDir,
    path: PathBuf,
    id: String,
}

impl Bundle {
    fn build() -> Self {
        let work = tempfile::tempdir().unwrap();
        let source = work.path().join("main.mm");
        let path = work.path().join("bundle");
        fs::write(&source, SOURCE).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(work.path())
            .args(["native-bundle", "build"])
            .arg(source)
            .arg("--output")
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let id = sha256(&fs::read(path.join(RECORD_FILE)).unwrap());
        Self {
            _work: work,
            path,
            id,
        }
    }

    fn command(&self, id: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
        cmd.args(["native-bundle", "recheck-abi"])
            .arg(&self.path)
            .args(["--expected-build-id", id]);
        cmd
    }

    fn pinned_record(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path.join(RECORD_FILE)).unwrap()).unwrap()
    }

    fn write_record(&self, record: &Value) -> String {
        let bytes = serde_json::to_vec(record).unwrap();
        fs::write(self.path.join(RECORD_FILE), &bytes).unwrap();
        sha256(&bytes)
    }
}

fn read_report(output: Output, accepted: bool) -> Value {
    assert_eq!(output.status.success(), accepted, "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema_version"], ABI_RECHECK_REPORT_SCHEMA);
    assert_eq!(report["accepted"], accepted);
    report
}

fn rejected(output: Output, dimension: &str, reason_part: &str) {
    let report = read_report(output, false);
    assert_eq!(report["verdict"], "rejected");
    assert_eq!(report["honesty_boundary"]["checked"], json!([]));
    assert!(report["descriptor"].is_null());
    let mismatch = &report["mismatches"][0];
    assert_eq!(mismatch["dimension"], dimension, "{report}");
    assert!(
        mismatch["reason"].as_str().unwrap().contains(reason_part),
        "{report}"
    );
}

fn save_descriptor(path: &Path, descriptor: &Value) {
    fs::write(path, serde_json::to_vec(descriptor).unwrap()).unwrap();
}

#[test]
fn accepts_real_native_bundle_and_replays_descriptor_without_source_or_executable() {
    let bundle = Bundle::build();
    for role in [BundleFile::Certificate, BundleFile::Executable] {
        fs::remove_file(bundle.path.join(role.file_name())).unwrap();
    }
    fs::remove_file(bundle._work.path().join("main.mm")).unwrap();
    let report = read_report(
        bundle
            .command(&bundle.id)
            .args(["--expected-target", NATIVE_TARGET, "--json"])
            .output()
            .unwrap(),
        true,
    );
    let descriptor = &report["descriptor"];
    assert_eq!(descriptor["target"]["target_triple"], NATIVE_TARGET);
    let default_report = read_report(
        bundle.command(&bundle.id).arg("--json").output().unwrap(),
        true,
    );
    assert_eq!(default_report, report);
    assert_eq!(descriptor["target"]["pointer_width_bits"], 64);
    assert_eq!(descriptor["target"]["integer_width_bits"], 64);
    assert_eq!(descriptor["digest_binding"]["bundle_build_id"], bundle.id);
    for (role, key) in [
        (BundleFile::LlvmIr, "llvm_ir_sha256"),
        (BundleFile::Object, "object_sha256"),
    ] {
        assert_eq!(
            descriptor["digest_binding"][key],
            sha256(&fs::read(bundle.path.join(role.file_name())).unwrap())
        );
    }
    for (bucket, name) in [
        ("checked", "object_ir_digest_binding"),
        ("assumed", "ffi_and_stack_runtime"),
        ("unchecked", "machine_semantics_and_definedness"),
        ("unsupported", "arbitrary_heap_aliasing"),
    ] {
        assert!(report["honesty_boundary"][bucket]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["dimension"] == name && entry["status"] == bucket));
    }
    let descriptor_path = bundle._work.path().join("abi.json");
    save_descriptor(&descriptor_path, descriptor);
    let output = bundle
        .command(&bundle.id)
        .args(["--expected-target", NATIVE_TARGET, "--descriptor"])
        .arg(&descriptor_path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output
        .contains("Native ABI recheck accepted within the bounded Linux/x86-64 GNU LP64 profile."));
    assert!(output.contains("Not checked: Machine-TV verdict"));
}

#[test]
fn rejects_symlinked_bundle_and_over_limit_record_without_reading_components() {
    let bundle = Bundle::build();
    let alias = bundle._work.path().join("bundle-link");
    std::os::unix::fs::symlink(&bundle.path, &alias).unwrap();
    rejected(
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(["native-bundle", "recheck-abi"])
            .arg(alias)
            .args(["--expected-build-id", &bundle.id, "--json"])
            .output()
            .unwrap(),
        "bundle",
        "unsupported parent directory",
    );
    fs::OpenOptions::new()
        .write(true)
        .open(bundle.path.join(RECORD_FILE))
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    rejected(
        bundle.command(&bundle.id).arg("--json").output().unwrap(),
        "bundle",
        "unsupported component type or size",
    );
}

#[test]
fn rejects_unpinned_ids_changed_and_missing_snapshots_even_with_no_descriptor() {
    let bundle = Bundle::build();
    rejected(
        bundle
            .command(&"0".repeat(64))
            .arg("--json")
            .output()
            .unwrap(),
        "bundle",
        "build identity mismatch",
    );
    for (role, diagnostic) in [
        (BundleFile::Object, "object digest"),
        (BundleFile::LlvmIr, "LLVM IR digest"),
    ] {
        let path = bundle.path.join(role.file_name());
        let initial = fs::read(&path).unwrap();
        fs::write(&path, b"tampered").unwrap();
        rejected(
            bundle.command(&bundle.id).arg("--json").output().unwrap(),
            "bundle",
            diagnostic,
        );
        fs::remove_file(&path).unwrap();
        rejected(
            bundle.command(&bundle.id).arg("--json").output().unwrap(),
            "bundle",
            "missing component",
        );
        fs::write(path, initial).unwrap();
    }
}

#[test]
fn rejects_wrong_target_and_descriptor_assumptions_and_symlinks() {
    let bundle = Bundle::build();
    rejected(
        bundle
            .command(&bundle.id)
            .args(["--expected-target", "aarch64-unknown-linux-gnu", "--json"])
            .output()
            .unwrap(),
        "target_triple",
        "differs",
    );
    let report = read_report(
        bundle
            .command(&bundle.id)
            .args(["--expected-target", NATIVE_TARGET, "--json"])
            .output()
            .unwrap(),
        true,
    );
    let path = bundle._work.path().join("abi.json");
    for (group, key, value) in [
        ("target", "target_triple", json!("x86_64-unknown-linux-gnu")),
        ("target", "calling_convention", json!("win64")),
        ("runtime_assumptions", "ffi_boundary", json!("unverified")),
        ("digest_binding", "object_sha256", json!("1".repeat(64))),
    ] {
        let mut descriptor = report["descriptor"].clone();
        descriptor[group][key] = value;
        save_descriptor(&path, &descriptor);
        rejected(
            bundle
                .command(&bundle.id)
                .args(["--expected-target", NATIVE_TARGET, "--json", "--descriptor"])
                .arg(&path)
                .output()
                .unwrap(),
            key,
            "does not match",
        );
    }
    let alias = bundle._work.path().join("abi-link.json");
    std::os::unix::fs::symlink(path, &alias).unwrap();
    rejected(
        bundle
            .command(&bundle.id)
            .args(["--json", "--descriptor"])
            .arg(&alias)
            .output()
            .unwrap(),
        "descriptor",
        "unsupported component",
    );
}

#[test]
fn rejects_unsupported_abi_ir_even_when_a_new_record_pins_it() {
    let bundle = Bundle::build();
    let path = bundle.path.join(BundleFile::LlvmIr.file_name());
    let original = fs::read_to_string(&path).unwrap();
    let record = bundle.pinned_record();
    for (from, to, why) in [
        (
            NATIVE_TARGET,
            "x86_64-unknown-linux-gnu",
            "target or data layout differs",
        ),
        (
            mumei_emit_llvm::translation_validation::DATA_LAYOUT,
            "e-m:e-p:32:32",
            "target or data layout differs",
        ),
        (
            "define i64 @__mumei_user_main",
            "define fastcc i64 @__mumei_user_main",
            "unsupported LLVM signature",
        ),
        (
            "ret i64 7",
            "%wide = add nsw i64 4, 3\n  ret i64 %wide",
            "flagged LLVM arithmetic",
        ),
        ("ret i64 7", "%stack = alloca i64\n  ret i64 7", "alloca"),
        ("ret i64 7", "unreachable", "explicit abort"),
        (
            "ret i64 7\n}",
            "%external = call i64 @foreign()\n  ret i64 %external\n}\n\ndeclare i64 @foreign()",
            "two-function native profile",
        ),
    ] {
        let ir = original.replace(from, to);
        assert_ne!(ir, original, "{from:?}: {original}");
        fs::write(&path, &ir).unwrap();
        let mut record = record.clone();
        record["files"]["llvm_ir"] = json!(ContentIdentity::of(ir.as_bytes()));
        let id = bundle.write_record(&record);
        rejected(
            bundle
                .command(&id)
                .args(["--expected-target", NATIVE_TARGET, "--json"])
                .output()
                .unwrap(),
            "llvm_ir_abi",
            why,
        );
    }
}

#[test]
fn rejects_replaced_elf_object_even_when_a_new_record_pins_it() {
    let bundle = Bundle::build();
    let path = bundle.path.join(BundleFile::Object.file_name());
    let mut object = fs::read(&path).unwrap();
    let mut record = bundle.pinned_record();
    object.push(0);
    fs::write(&path, &object).unwrap();
    record["files"]["object"] = json!(ContentIdentity::of(&object));
    let id = bundle.write_record(&record);
    rejected(
        bundle
            .command(&id)
            .args(["--expected-target", NATIVE_TARGET, "--json"])
            .output()
            .unwrap(),
        "object_reproduction",
        "fresh LLVM object differs",
    );
}

#[test]
fn rejects_bad_ir_without_echoing_input_to_either_stream() {
    const SENTINEL: &str = "fake_secret_from_abi_ir";
    let bundle = Bundle::build();
    let path = bundle.path.join(BundleFile::LlvmIr.file_name());
    let original = fs::read_to_string(&path).unwrap();
    let mut record = bundle.pinned_record();
    for (ir, reason) in [
        (SENTINEL.to_owned(), "invalid LLVM IR"),
        (format!("{original}\0"), "NUL bytes"),
        (
            format!(
                "{original}\n!llvm.dbg.cu = !{{}}\n!llvm.module.flags = !{{!0}}\n!0 = !{{i32 2, !\"Debug Info Version\", i32 0}}\n"
            ),
            "LLVM reported a diagnostic",
        ),
    ] {
        fs::write(&path, &ir).unwrap();
        record["files"]["llvm_ir"] = json!(ContentIdentity::of(ir.as_bytes()));
        let id = bundle.write_record(&record);
        let output = bundle
            .command(&id)
            .args(["--expected-target", NATIVE_TARGET, "--json"])
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&output.stdout).contains(SENTINEL));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains(SENTINEL));
        assert!(!stderr.contains("ignoring debug info"));
        rejected(output, "llvm_ir_abi", reason);
    }
}

#[test]
fn rejects_duplicate_record_roles_even_when_the_duplicate_bytes_are_pinned() {
    let bundle = Bundle::build();
    let path = bundle.path.join(RECORD_FILE);
    let record = fs::read_to_string(&path).unwrap();
    let identity = bundle.pinned_record()["files"]["object"].to_string();
    let duplicate = record.replacen(
        "\"object\":",
        &format!("\"object\":{identity},\"object\":"),
        1,
    );
    assert_ne!(duplicate, record);
    fs::write(path, &duplicate).unwrap();
    let id = sha256(duplicate.as_bytes());
    rejected(
        bundle.command(&id).arg("--json").output().unwrap(),
        "bundle",
        "invalid or ambiguous native bundle record",
    );
}

#[test]
fn rejects_pinned_but_unsupported_runtime_toolchain_and_object_format() {
    let bundle = Bundle::build();
    let record = bundle.pinned_record();
    let mut unsupported_runtime = record.clone();
    unsupported_runtime["link_build"]["runtime_source_sha256"] = json!("1".repeat(64));
    unsupported_runtime["settings"]["runtime"] =
        json!(mumei_core::native_bundle::RUNTIME_SYSTEM_CRT_WITH_EMBEDDED_MUMEI_C);
    let mut wrong_llvm = record.clone();
    wrong_llvm["object_build"]["llvm_version"] = json!("17.999.999");
    let not_elf = b"not an ELF object";
    for (record, dimension, reason) in [
        (unsupported_runtime, "bundle", "only the system CRT"),
        (wrong_llvm, "object_toolchain", "version differs"),
    ] {
        let id = bundle.write_record(&record);
        rejected(
            bundle
                .command(&id)
                .args(["--expected-target", NATIVE_TARGET, "--json"])
                .output()
                .unwrap(),
            dimension,
            reason,
        );
    }
    fs::write(bundle.path.join(BundleFile::Object.file_name()), not_elf).unwrap();
    let mut record = record;
    record["files"]["object"] = json!(ContentIdentity::of(not_elf));
    let id = bundle.write_record(&record);
    rejected(
        bundle
            .command(&id)
            .args(["--expected-target", NATIVE_TARGET, "--json"])
            .output()
            .unwrap(),
        "object_abi",
        "ELF64",
    );
}
