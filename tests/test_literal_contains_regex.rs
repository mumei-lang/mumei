use std::process::{Command, Output};

fn verify_with_args(source: &str, bitvec_i64: bool) -> Output {
    let root = tempfile::tempdir().unwrap();
    let fixture = root.path().join("literal_contains.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command.arg("verify").arg("--disable-spurious-detection");
    if bitvec_i64 {
        command.arg("--bitvec-i64");
    }
    command.arg(&fixture).output().unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_verify(source: &str) {
    for bitvec_i64 in [false, true] {
        let output = verify_with_args(source, bitvec_i64);
        assert!(
            output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

fn assert_reject(source: &str, diagnostic: &str) {
    for bitvec_i64 in [false, true] {
        let output = verify_with_args(source, bitvec_i64);
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains(diagnostic),
            "bitvec_i64={bitvec_i64}, expected '{diagnostic}': {}",
            text(&output)
        );
    }
}

#[test]
fn not_contains_literal_proves_concat_with_safe_boundaries() {
    assert_verify(
        "atom concat_positive(user_id: Str) -> bool
    requires: not_contains(user_id, \"..\");
    ensures: result == true;
    body: not_contains(\"/tmp/\" + user_id + \"/log.txt\", \"..\");
",
    );
}

#[test]
fn not_contains_literal_rejects_dot_boundary_witness() {
    assert_reject(
        "atom concat_boundary_negative(user_id: Str) -> bool
    requires: not_contains(user_id, \"..\");
    ensures: result == true;
    body: not_contains(\"/tmp/\" + user_id + \".log\", \"..\");
",
        "Postcondition",
    );
}

#[test]
fn contains_literal_treats_regex_metacharacters_as_data() {
    assert_verify(
        "atom metachar_exact() -> bool
    requires: true;
    ensures: result == false;
    body: contains(\"axb\", \"a.b\");
",
    );
    assert_verify(
        "atom metachar_present() -> bool
    requires: true;
    ensures: result == true;
    body: contains(\"xxa.bxx\", \"a.b\");
",
    );
}

#[test]
fn contains_empty_literal_is_true() {
    assert_verify(
        "atom empty_needle() -> bool
    requires: true;
    ensures: result == true;
    body: contains(\"abc\", \"\");
",
    );
}

#[test]
fn contains_literal_proves_concat_membership() {
    assert_verify(
        "atom contains_concat(user_id: Str) -> bool
    requires: contains(user_id, \"abc\");
    ensures: result == true;
    body: contains(\"/tmp/\" + user_id + \"/log.txt\", \"abc\");
",
    );
}

#[test]
fn not_contains_literal_is_independent_of_requires_order() {
    for requires in [
        "not_contains(user_id, \"x\") && not_contains(user_id, \"..\")",
        "not_contains(user_id, \"..\") && not_contains(user_id, \"x\")",
    ] {
        assert_verify(&format!(
            "atom concat_order(user_id: Str) -> bool
    requires: {requires};
    ensures: result == true;
    body: not_contains(\"/tmp/\" + user_id + \"/log.txt\", \"..\");
"
        ));
    }
}

#[test]
fn contains_literal_handles_unicode_and_newline_exactly() {
    assert_verify(
        "atom unicode_exact() -> bool
    requires: true;
    ensures: result == true;
    body: contains(\"xx日本語yy\", \"日本語\");
",
    );
    assert_verify(
        "atom unicode_mismatch() -> bool
    requires: true;
    ensures: result == false;
    body: contains(\"xx日本語yy\", \"日木語\");
",
    );
    assert_verify(
        "atom newline_before_needle() -> bool
    requires: true;
    ensures: result == true;
    body: contains(\"\\nxx\", \"xx\");
",
    );
    assert_verify(
        "atom newline_mismatch() -> bool
    requires: true;
    ensures: result == false;
    body: contains(\"aXb\", \"a\\nb\");
",
    );
}

#[test]
fn contains_and_not_contains_cover_primary_concat_proof_shape() {
    assert_verify(
        "atom path_safe(user_id: Str) -> bool
    requires: not_contains(user_id, \"..\") && not_contains(user_id, \"/\");
    ensures: result == true;
    body: {
        let path = \"/tmp/\" + user_id + \"/log.txt\";
        starts_with(path, \"/tmp/\") && not_contains(path, \"..\")
    };
",
    );
}

#[test]
fn contains_symbolic_pattern_keeps_native_fallback() {
    assert_verify(
        "atom symbolic_pattern_positive(value: Str, needle: Str) -> bool
    requires: value == \"xxabcxx\" && needle == \"abc\";
    ensures: result == true;
    body: contains(value, needle);
",
    );
    assert_verify(
        "atom symbolic_pattern_negative(value: Str, needle: Str) -> bool
    requires: value == \"axb\" && needle == \"a.b\";
    ensures: result == false;
    body: contains(value, needle);
",
    );
}

#[test]
fn duplicated_literal_boolean_constraints_stay_native_fast() {
    assert_verify(
        "atom duplicate_bool(name: Str) -> bool
    requires: not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
    ensures: result == true;
    body: not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
",
    );
}

#[test]
fn literal_contains_discharges_conjunctive_ffi_preconditions() {
    assert_verify(
        "extern \"Rust\" {
    fn ffi_header_get(handle: i64, name: Str) -> Str
        requires: handle > 0 && not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
        ensures: true;
}

atom header_get(handle: i64, name: Str) -> Str
    requires: handle > 0 && not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
    ensures: true;
    body: ffi_header_get(handle, name);
",
    );
    assert_verify(
        "extern \"Rust\" {
    fn ffi_header_get(handle: i64, name: Str) -> Str
        requires: handle > 0 && not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
        ensures: true;
}

atom header_get(handle: i64, name: Str) -> Str
    requires: not_contains(name, \"\\r\") && not_contains(name, \"\\n\") && handle > 0;
    ensures: true;
    body: ffi_header_get(handle, name);
",
    );
    assert_reject(
        "extern \"Rust\" {
    fn ffi_header_get(handle: i64, name: Str) -> Str
        requires: handle > 0 && not_contains(name, \"\\n\") && not_contains(name, \"\\r\");
        ensures: true;
}

atom header_get(handle: i64, name: Str) -> Str
    requires: handle > 0 && not_contains(name, \"\\n\");
    ensures: true;
    body: ffi_header_get(handle, name);
",
        "precondition (requires) not satisfied",
    );
}

#[test]
fn carriage_return_escape_is_exact_and_distinct_from_backslash_r() {
    assert_verify(
        r#"atom cr_exact() -> bool
    requires: true;
    ensures: result == true;
    body: contains("a\rb", "\r");
"#,
    );
    assert_verify(
        r#"atom cr_backslash_mismatch() -> bool
    requires: true;
    ensures: result == false;
    body: contains("a\\rb", "\r");
"#,
    );
    assert_verify(
        r#"atom cr_boundary_only() -> bool
    requires: true;
    ensures: result == true;
    body: contains("\r", "\r") && starts_with("\rabc", "\r");
"#,
    );
    assert_reject(
        r#"atom cr_wrong_positive() -> bool
    requires: true;
    ensures: result == true;
    body: contains("a\\rb", "\r");
"#,
        "Postcondition",
    );
}

#[test]
fn ffi_carriage_return_precondition_uses_decoded_cr_exactly() {
    let extern_block = r#"extern "Rust" {
    fn ffi_header_get(handle: i64, name: Str) -> Str
        requires: handle > 0 && not_contains(name, "\n") && not_contains(name, "\r");
        ensures: true;
}
"#;
    assert_verify(&format!(
        r#"{extern_block}
atom header_get_literal_backslash() -> Str
    requires: true;
    ensures: true;
    body: ffi_header_get(1, "a\\rb");
"#
    ));
    assert_verify(&format!(
        r#"{extern_block}
atom header_get_empty_boundary() -> Str
    requires: true;
    ensures: true;
    body: ffi_header_get(1, "");
"#
    ));
    assert_reject(
        &format!(
            r#"{extern_block}
atom header_get_literal_cr() -> Str
    requires: true;
    ensures: true;
    body: ffi_header_get(1, "a\rb");
"#
        ),
        "precondition (requires) not satisfied",
    );
    assert_reject(
        &format!(
            r#"{extern_block}
atom header_get_boundary_cr() -> Str
    requires: true;
    ensures: true;
    body: ffi_header_get(1, "\r");
"#
        ),
        "precondition (requires) not satisfied",
    );
}

#[test]
fn ffi_nul_precondition_uses_nul_free_str_domain() {
    // `Str` is NUL-terminated at the FFI/LLVM boundary, so interior NUL is
    // outside the domain. `not_contains(key, "\0")` is therefore exact true,
    // while an actual NUL literal remains unrepresentable and fails closed.
    let extern_block = r#"extern "Rust" {
    fn ffi_json_get(handle: i64, key: Str) -> i64
        requires: handle > 0 && not_contains(key, "\0");
        ensures: true;
}
"#;
    assert_verify(&format!(
        r#"{extern_block}
atom json_get_constant_safe() -> i64
    requires: true;
    ensures: true;
    body: ffi_json_get(1, "abc");
"#
    ));
    assert_reject(
        &format!(
            r#"{extern_block}
atom json_get_constant_nul() -> i64
    requires: true;
    ensures: true;
    body: ffi_json_get(1, "a\0b");
"#
        ),
        "NUL cannot be represented",
    );
}

#[test]
fn escaped_nul_negative_guard_is_exact_and_positive_patterns_fail_closed() {
    assert_verify(
        r#"atom escaped_nul_negative_guard() -> bool
    requires: true;
    ensures: result == true;
    body: not_contains("abc", "\0");
"#,
    );

    for (name, call) in [
        ("contains", r#"contains("abc", "a\0b")"#),
        ("starts_with", r#"starts_with("abc", "\0")"#),
        ("ends_with", r#"ends_with("abc", "\0")"#),
    ] {
        assert_reject(
            &format!(
                r#"atom escaped_nul_positive_{name}() -> bool
    requires: true;
    ensures: result == false;
    body: {call};
"#
            ),
            "NUL cannot be represented",
        );
    }

    assert_reject(
        r#"atom escaped_nul_value() -> bool
    requires: true;
    ensures: result == true;
    body: "abc" == "a\0b";
"#,
        "NUL cannot be represented",
    );
}

#[test]
fn regex_metaclasses_use_escaped_backslashes_after_checked_string_lexing() {
    assert_verify(
        r#"atom regex_class_double_escape() -> bool
    requires: true;
    ensures: result == true;
    body: matches("123.45", "\\d+\\.\\d+");
"#,
    );
    assert_reject(
        r#"atom regex_class_single_escape() -> bool
    requires: true;
    ensures: result == true;
    body: matches("123.45", "\d+\.\d+");
"#,
        "unknown escape sequence `\\d`",
    );
}

#[test]
fn unknown_escape_is_rejected_before_verification() {
    assert_reject(
        r#"atom unknown_escape() -> bool
    requires: true;
    ensures: result == true;
    body: "a\qb" == "a\qb";
"#,
        "unknown escape sequence `\\q`",
    );
}

#[test]
fn std_http_http_server_and_json_escape_contracts_verify() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for module in ["http", "http_server", "json"] {
        let work = tempfile::tempdir().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .arg("verify")
            .arg(manifest.join(format!("std/{module}.mm")))
            .current_dir(work.path())
            .env("MUMEI_STD_PATH", manifest.join("std"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "std/{module}.mm must verify after escape decoding:\n{}",
            text(&output)
        );
    }
}

#[test]
fn literal_contains_lemmas_survive_intervening_scoped_obligations() {
    assert_verify(
        "extern \"Rust\" {
    fn sanitize(input: Str) -> Str
        requires: true;
        ensures: not_contains(result, \"..\") && not_contains(result, \"/\");
    fn positive(x: i64) -> bool
        requires: x > 0;
        ensures: result == true;
}

atom wrapper(user: Str) -> bool
    requires: true;
    ensures: result == true;
    body: {
        let clean = sanitize(user);
        positive(1);
        not_contains(\"/tmp/\" + clean + \"/log.txt\", \"..\")
    };
",
    );
}

#[test]
fn literal_contains_lemmas_reach_match_coverage_solver() {
    assert_verify(
        "atom match_concat(user_id: Str, x: i64) -> i64
    requires: not_contains(user_id, \"..\");
    ensures: result == 1;
    body: {
        let path = \"/tmp/\" + user_id + \"/log.txt\";
        match x {
            n if not_contains(path, \"..\") => 1
        }
    }
",
    );
}

#[test]
fn literal_contains_lemmas_reach_callback_subsumption_solver() {
    assert_verify(
        "atom publish_path(user_id: Str) -> Str
    requires: not_contains(user_id, \"..\");
    ensures: not_contains(result, \"..\");
    body: user_id;

atom apply_path(f: atom_ref(Str) -> Str, user_id: Str) -> Str
    requires: not_contains(user_id, \"..\");
    ensures: true;
    contract(f): requires: not_contains(arg0, \"..\"), ensures: not_contains(\"/tmp/\" + arg0 + \"/log.txt\", \"..\");
    body: call(f, user_id);

atom use_path(user_id: Str) -> Str
    requires: not_contains(user_id, \"..\");
    ensures: true;
    body: apply_path(atom_ref(publish_path), user_id);
",
    );
}

#[test]
fn literal_contains_lemmas_reach_refined_parameter_solver() {
    assert_verify(
        "type SafePath = Str where not_contains(v, \"..\");

extern \"Rust\" {
    fn sanitize(input: Str) -> Str
        requires: true;
        ensures: not_contains(result, \"..\") && not_contains(result, \"/\");
    fn takes_safe(path: SafePath) -> bool
        requires: true;
        ensures: result == true;
}

atom wrapper(user: Str) -> bool
    requires: true;
    ensures: result == true;
    body: {
        let clean = sanitize(user);
        takes_safe(\"/tmp/\" + clean + \"/log.txt\")
    };
",
    );
}

#[test]
fn literal_contains_lemmas_reach_struct_field_refinement_solver() {
    assert_verify(
        "type SafePath = Str where not_contains(v, \"..\");

struct Out {
    path: SafePath
}

extern \"Rust\" {
    fn sanitize(input: Str) -> Str
        requires: true;
        ensures: not_contains(result, \"..\") && not_contains(result, \"/\");
}

atom wrapper(user: Str) -> bool
    requires: true;
    ensures: result == true;
    body: {
        let clean = sanitize(user);
        let out = Out { path: \"/tmp/\" + clean + \"/log.txt\" };
        true
    };
",
    );
}

#[test]
fn actual_nul_literal_fails_closed_without_panic() {
    assert_reject(
        "atom actual_nul() -> bool
    requires: true;
    ensures: result == false;
    body: contains(\"abc\", \"a\0b\");
",
        "NUL cannot be represented",
    );
}
