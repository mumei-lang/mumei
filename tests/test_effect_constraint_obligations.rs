use std::process::{Command, Output};

fn verify(source: &str, bitvec_i64: bool) -> Output {
    let root = tempfile::tempdir().unwrap();
    let fixture = root.path().join("effect_constraint.mm");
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
        let output = verify(source, bitvec_i64);
        assert!(
            output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

fn assert_reject(source: &str, diagnostic: &str) {
    for bitvec_i64 in [false, true] {
        let output = verify(source, bitvec_i64);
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

const PATH_EFFECT: &str = "effect SafeFileRead(path: Str) where starts_with(path, \"/tmp/\");\n";
const COMPOUND_PATH_EFFECT: &str = "effect SafeFileRead(path: Str) where starts_with(path, \"/tmp/\") && not_contains(path, \"..\");\n";

#[test]
fn unconstrained_symbolic_perform_is_rejected() {
    let source = format!(
        "{PATH_EFFECT}
atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(path);
    0
  }}
"
    );
    assert_reject(&source, "Effect constraint not satisfied at perform site");
}

#[test]
fn direct_requires_protected_perform_verifies() {
    let source = format!(
        "{PATH_EFFECT}
atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: starts_with(path, \"/tmp/\");
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(path);
    0
  }}
"
    );
    assert_verify(&source);
}

#[test]
fn branch_and_short_circuit_protection_verifies() {
    let source = format!(
        "{COMPOUND_PATH_EFFECT}
atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {{
    if starts_with(path, \"/tmp/\") && not_contains(path, \"..\") {{
      perform SafeFileRead.read(path);
      0
    }} else {{
      0
    }}
  }}
"
    );
    assert_verify(&source);
}

#[test]
fn missing_branch_protection_is_rejected() {
    let source = format!(
        "{PATH_EFFECT}
atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {{
    if starts_with(path, \"/tmp/\") {{
      0
    }} else {{
      perform SafeFileRead.read(path);
      0
    }}
  }}
"
    );
    assert_reject(&source, "Effect constraint not satisfied at perform site");
}

#[test]
fn proven_effect_fact_does_not_escape_its_branch() {
    let source = format!(
        "{PATH_EFFECT}
atom caller(path: Str) -> bool
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: starts_with(path, \"/tmp/\");
  body: {{
    if starts_with(path, \"/tmp/\") {{
      perform SafeFileRead.read(path);
      true
    }} else {{
      true
    }}
  }}
"
    );
    assert_reject(&source, "Postcondition");
}

#[test]
fn compound_concat_constraint_positive_and_negative_boundary() {
    let positive = format!(
        "{COMPOUND_PATH_EFFECT}
atom caller(user: Str) -> i64
  effects: [SafeFileRead(\"/tmp/\" + user + \"/log.txt\")];
  requires: not_contains(user, \"/\") && not_contains(user, \"..\");
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(\"/tmp/\" + user + \"/log.txt\");
    0
  }}
"
    );
    assert_verify(&positive);

    let negative = format!(
        "{COMPOUND_PATH_EFFECT}
atom caller(user: Str) -> i64
  effects: [SafeFileRead(\"/tmp/\" + user + \".log\")];
  requires: not_contains(user, \"/\") && not_contains(user, \"..\");
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(\"/tmp/\" + user + \".log\");
    0
  }}
"
    );
    assert_reject(&negative, "not_contains(path, \"..\")");
}

#[test]
fn literal_perform_arguments_are_enforced() {
    let positive = format!(
        "{COMPOUND_PATH_EFFECT}
atom caller() -> i64
  effects: [SafeFileRead(\"/tmp/ok.log\")];
  requires: true;
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(\"/tmp/ok.log\");
    0
  }}
"
    );
    assert_verify(&positive);

    let negative = format!(
        "{COMPOUND_PATH_EFFECT}
atom caller() -> i64
  effects: [SafeFileRead(\"/tmp/ok.log\")];
  requires: true;
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(\"/etc/passwd\");
    0
  }}
"
    );
    assert_reject(&negative, "starts_with(path, \"/tmp/\")");
}

fn constant_effect_source(constraint: &str, declared: &str, performed: &str) -> String {
    format!(
        r#"effect NoAmp(path: Str) where {constraint};

atom caller() -> i64
  effects: [NoAmp({declared})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform NoAmp.read({performed});
    0
  }}
"#
    )
}

#[test]
fn phase_1g_keeps_operators_and_escaped_quotes_inside_literals() {
    let safe = r#""zzz""#;
    for (constraint, blocked) in [
        (r#"not_contains(path, "a&&b")"#, r#""za&&bz""#),
        (r#"not_contains(path, "a||b")"#, r#""za||bz""#),
        (r#"not_contains(path, "a\"&&b")"#, r#""za\"&&bz""#),
        (
            r#"starts_with(path, "z") && (not_contains(path, "a&&b") && not_contains(path, "a||b"))"#,
            r#""za||bz""#,
        ),
    ] {
        assert_verify(&constant_effect_source(constraint, safe, safe));
        assert_reject(
            &constant_effect_source(constraint, blocked, blocked),
            "violates constraint",
        );
        assert_reject(
            &constant_effect_source(constraint, safe, blocked),
            "Effect constraint not satisfied at perform site",
        );
    }
}

#[test]
fn phase_1g_decodes_escaped_constant_strings_in_both_effect_list_forms() {
    for effects_clause in ["effects: [Quoted({value})];", "effects: Quoted({value});"] {
        for (value, expected) in [
            (r#""z\"qzz""#, None),
            (r#""xzz""#, Some("violates constraint")),
        ] {
            let source = format!(
                r#"effect Quoted(path: Str) where starts_with(path, "z\"q");

atom caller() -> i64
  {effects_clause}
  requires: true;
  ensures: result == 0;
  body: 0;
"#,
                effects_clause = effects_clause.replace("{value}", value)
            );
            match expected {
                None => assert_verify(&source),
                Some(reason) => assert_reject(&source, reason),
            }
        }
    }
}

#[test]
fn phase_1g_uses_positional_constants_for_multi_parameter_effects() {
    let source = |path: &str, suffix: &str| {
        format!(
            r#"effect MultiFile(path: Str, suffix: Str) where starts_with(path, "/safe") && ends_with(suffix, ".txt");

atom caller() -> i64
  effects: [MultiFile({path}, {suffix})];
  requires: true;
  ensures: result == 0;
  body: 0;
"#
        )
    };

    assert_verify(&source(r#""/safe/a""#, r#""x.txt""#));
    for (path, suffix) in [
        (r#""/elsewhere/a""#, r#""x.txt""#),
        (r#""/safe/a""#, r#""x.bin""#),
    ] {
        assert_reject(&source(path, suffix), "violates constraint");
    }
}

#[test]
fn phase_1g_respects_boolean_precedence_and_parentheses() {
    let first = r#"starts_with(path, "z")"#;
    let second = r#"starts_with(path, "a")"#;
    let third = r#"ends_with(path, "b")"#;
    let constraint = format!("{first} || {second} && {third}");
    for allowed in [r#""zzz""#, r#""ab""#] {
        assert_verify(&constant_effect_source(&constraint, allowed, allowed));
    }
    for blocked in [r#""az""#, r#""xb""#] {
        assert_reject(
            &constant_effect_source(&constraint, blocked, blocked),
            "violates constraint",
        );
    }
    let grouped = format!("({first} || {second}) && {third}");
    assert_reject(
        &constant_effect_source(&grouped, r#""zzz""#, r#""zzz""#),
        "violates constraint",
    );
}

#[test]
fn phase_1g_rejects_malformed_constraints_even_behind_a_true_disjunct() {
    for constraint in [
        r#"not_contains(path, "a&&b") trailing garbage"#,
        r#"not_contains(path, "a&&b") &&"#,
        r#"not_contains(path, "a&&b") ||"#,
        r#"not_contains(path, "a&&b") || not_contains(path, 1)"#,
        r#"not_contains(path, "a&&b") || not_contains(other, "a||b")"#,
        r#"not_contains(path, "a&&b") || not_contains("a||b")"#,
        r#"not_contains(path, "a&&b") || not_contains(path, "a||b", "extra")"#,
        r#"not_contains(path, "a&&b") || unsupported(path, "a||b")"#,
        r#"not_contains(path, "a&&b") || matches(path, "[")"#,
    ] {
        assert_reject(
            &constant_effect_source(constraint, r#""zzz""#, r#""zzz""#),
            "violates constraint",
        );
    }
}

#[test]
fn arithmetic_multi_parameter_constraints_are_enforced() {
    let positive = "effect Level(role: i64, resource: i64) where role >= resource && resource >= 1;

atom caller(role: i64) -> i64
  effects: [Level(role, 1)];
  requires: role >= 1;
  ensures: result == 0;
  body: {
    perform Level.access(role, 1);
    0
  }
";
    assert_verify(positive);

    let negative = "effect Level(role: i64, resource: i64) where role >= resource && resource >= 1;

atom caller(role: i64) -> i64
  effects: [Level(role, 1)];
  requires: role >= 0;
  ensures: result == 0;
  body: {
    perform Level.access(role, 1);
    0
  }
";
    assert_reject(negative, "role >= resource");
}

#[test]
fn constraint_ordering_does_not_change_the_verdict() {
    let source = "effect Bounded(x: i64) where x >= 1 && x <= 10;

atom caller(x: i64) -> i64
  effects: [Bounded(x)];
  requires: x <= 10 && x >= 1;
  ensures: result == 0;
  body: {
    perform Bounded.use(x);
    0
  }
";
    assert_verify(source);
}

#[test]
fn perform_argument_type_mismatch_fails_closed() {
    let source = format!(
        "{PATH_EFFECT}
atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(1);
    0
  }}
"
    );
    assert_reject(&source, "expects type 'Str'");
}

#[test]
fn regex_constraints_have_positive_and_negative_controls() {
    let positive = "effect RegexFile(path: Str) where matches(path, \"^/tmp/[a-z]+/.*\");

atom caller(path: Str) -> i64
  effects: [RegexFile(path)];
  requires: matches(path, \"^/tmp/[a-z]+/.*\");
  ensures: result == 0;
  body: {
    perform RegexFile.read(path);
    0
  }
";
    assert_verify(positive);

    let negative = "effect RegexFile(path: Str) where matches(path, \"^/tmp/[a-z]+/.*\");

atom caller(path: Str) -> i64
  effects: [RegexFile(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform RegexFile.read(path);
    0
  }
";
    assert_reject(negative, "matches(path, \"^/tmp/[a-z]+/.*\")");
}

#[test]
fn capability_constraints_are_enforced_independently() {
    let positive = "effect FileRead(path: Str) where starts_with(path, \"/tmp/\");
type CleanFileCap = capability FileRead(path: Str) where not_contains(path, \"..\");

atom caller(cap: CleanFileCap) -> i64
  effects: [FileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform cap.read(\"/tmp/ok\");
    0
  }
";
    assert_verify(positive);

    let capability_negative = positive.replace("\"/tmp/ok\"", "\"/tmp/../passwd\"");
    assert_reject(&capability_negative, "not_contains(path, \"..\")");

    let backing_negative = positive.replace("\"/tmp/ok\"", "\"/etc/ok\"");
    assert_reject(&backing_negative, "starts_with(path, \"/tmp/\")");
}

#[test]
fn capability_fixed_width_domains_are_enforced_without_a_where_clause() {
    let source = |value: &str| {
        format!(
            "effect Small(level: i64);
type SmallCap = capability Small(level: u8);

atom caller(cap: SmallCap) -> i64
  effects: [Small(0)];
  requires: true;
  ensures: result == 0;
  body: {{
    perform cap.use({value});
    0
  }}
"
        )
    };

    assert_verify(&source("255"));
    assert_reject(&source("256"), "outside the 'u8' domain");
}

#[test]
fn unary_not_boolean_constraints_are_supported() {
    let positive = "effect CleanPath(path: Str) where !contains(path, \"..\");

atom caller(path: Str) -> i64
  effects: [CleanPath(path)];
  requires: !contains(path, \"..\");
  ensures: result == 0;
  body: {
    perform CleanPath.read(path);
    0
  }
";
    assert_verify(positive);

    let negative = positive.replace("requires: !contains(path, \"..\");", "requires: true;");
    assert_reject(&negative, "Effect constraint not satisfied at perform site");
}

#[test]
fn int_alias_arithmetic_constraints_are_supported() {
    let positive = "effect BoundedWrite(offset: Int, len: Int) where offset >= 0 && len >= 0 && offset + len <= 1024;

atom caller(offset: Int, len: Int) -> i64
  effects: [BoundedWrite(offset, len)];
  requires: offset >= 0 && len >= 0 && offset + len <= 1024;
  ensures: result == 0;
  body: {
    perform BoundedWrite.write(offset, len);
    0
  }
";
    assert_verify(positive);

    let negative = positive.replace(
        "requires: offset >= 0 && len >= 0 && offset + len <= 1024;",
        "requires: offset >= 0 && len >= 0;",
    );
    assert_reject(&negative, "offset + len");
}

#[test]
fn constraint_builtin_argument_type_mismatch_fails_closed() {
    let source = "effect BadPath(path: Str) where starts_with(path, 1);

atom caller(path: Str) -> i64
  effects: [BadPath(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform BadPath.read(path);
    0
  }
";
    assert_reject(source, "requires string arguments");
}

#[test]
fn string_length_constraints_are_enforced() {
    let positive = "effect ShortPath(path: Str) where len(path) < 32;

atom caller(path: Str) -> i64
  effects: [ShortPath(path)];
  requires: len(path) < 32;
  ensures: result == 0;
  body: {
    perform ShortPath.read(path);
    0
  }
";
    assert_verify(positive);

    let negative = positive.replace("requires: len(path) < 32;", "requires: true;");
    assert_reject(&negative, "len(path) < 32");
}

#[test]
fn unsupported_constraint_constructs_fail_closed() {
    let source = "effect Odd(path: Str) where path == unknown(path);

atom caller(path: Str) -> i64
  effects: [Odd(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Odd.read(path);
    0
  }
";
    assert_reject(source, "cannot be enforced symbolically");
}

#[test]
fn match_guard_perform_constraints_use_the_solverful_arm_window() {
    let positive = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
  effects: [SecureHttpGet(url)];
  requires: true;
  ensures: result >= 0;
  body: match url {
    u if starts_with(u, \"https://\") && { perform SecureHttpGet.get(u); true } => 0,
    _ => 1
  };
";
    assert_verify(positive);

    let negative = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
  effects: [SecureHttpGet(url)];
  requires: true;
  ensures: result >= 0;
  body: match url {
    u if { perform SecureHttpGet.get(u); true } => 0,
    _ => 1
  };
";
    assert_reject(negative, "Effect constraint not satisfied at perform site");
}

#[test]
fn mixed_boolean_precedence_is_not_split_as_a_conjunction() {
    let source = |args: &str| {
        format!(
            "effect Flag(allow: bool, audit: bool, ready: bool) where allow || audit && ready;

atom caller() -> i64
  effects: [Flag({args})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Flag.use({args});
    0
  }}
"
        )
    };

    assert_verify(&source("true, false, false"));
    assert_verify(&source("false, true, true"));
    assert_reject(
        &source("false, true, false"),
        "Effect constraint not satisfied at perform site",
    );
}

#[test]
fn unsigned_u64_constraints_use_the_effect_formal_type() {
    let high_half = "4611686018427387904 * 2";
    let positive = format!(
        "effect HighLevel(level: u64) where level > 0;

atom caller(x: u64) -> i64
  effects: [HighLevel(x)];
  requires: x >= {high_half};
  ensures: result == 0;
  body: {{
    perform HighLevel.use(x);
    0
  }}
"
    );
    assert_verify(&positive);

    let negative = format!(
        "effect HighLevel(level: u64) where level < {high_half};

atom caller(x: u64) -> i64
  effects: [HighLevel(x)];
  requires: x >= {high_half};
  ensures: result == 0;
  body: {{
    perform HighLevel.use(x);
    0
  }}
"
    );
    assert_reject(&negative, "level <");
}

#[test]
fn malformed_effect_constraints_fail_closed_instead_of_truncating() {
    let source = |constraint: &str| {
        format!(
            "effect SafeFileRead(path: Str) where {constraint};

atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: starts_with(path, \"/tmp/\");
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(path);
    0
  }}
"
        )
    };

    assert_reject(
        &source("starts_with(path, \"/tmp/\") trailing garbage"),
        "cannot be parsed completely",
    );
    assert_reject(
        &source("starts_with(path, \"/tmp/\") &&"),
        "cannot be parsed completely",
    );
}

#[test]
fn nul_effect_constraints_use_domain_exactly_and_positive_patterns_fail_closed() {
    let source = |constraint: &str| {
        format!(
            "effect SafeFileRead(path: Str) where {constraint};

atom caller(path: Str) -> i64
  effects: [SafeFileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {{
    perform SafeFileRead.read(path);
    0
  }}
"
        )
    };

    assert_verify(&source(r#"not_contains(path, "\0")"#));
    for constraint in [
        r#"contains(path, "\0")"#,
        r#"starts_with(path, "\0")"#,
        r#"ends_with(path, "\0")"#,
    ] {
        assert_reject(&source(constraint), "unsatisfiable (Z3 String Sort)");
    }
}

#[test]
fn while_condition_performs_are_checked_with_solver_backing() {
    let positive = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
  effects: [SecureHttpGet(url)];
  requires: starts_with(url, \"https://\");
  ensures: result == 0;
  body: {
    let i = 0;
    while { perform SecureHttpGet.get(url); true } && i < 1
      invariant: i >= 0
      decreases: 1 - i
      { i = i + 1; };
    0
  }
";
    assert_verify(positive);

    let negative = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
  effects: [SecureHttpGet(url)];
  requires: true;
  ensures: result == 0;
  body: {
    let i = 0;
    while { perform SecureHttpGet.get(url); true } && i < 1
      invariant: i >= 0
      decreases: 1 - i
      { i = i + 1; };
    0
  }
";
    assert_reject(negative, "Effect constraint not satisfied");
}

#[test]
fn while_condition_effect_constraints_use_short_circuiting_condition_prefix() {
    let source = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
  effects: [SecureHttpGet(url)];
  requires: true;
  ensures: result == 0;
  body: {
    let i = 0;
    while starts_with(url, \"https://\") && { perform SecureHttpGet.get(url); true } && i < 1
      invariant: i >= 0
      decreases: 1 - i
      { i = i + 1; };
    0
  }
";
    assert_verify(source);
}

#[test]
fn while_condition_effect_constraints_use_the_enclosing_branch_path() {
    let source = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str, secure: bool) -> i64
  effects: [SecureHttpGet(url)];
  requires: true;
  ensures: result == 0;
  body: if secure && starts_with(url, \"https://\") {
    let i = 0;
    while { perform SecureHttpGet.get(url); true } && i < 1
      invariant: i >= 0
      decreases: 1 - i
      { i = i + 1; };
    0
  } else {
    0
  }
";
    assert_verify(source);

    let negative = source.replace("if secure && starts_with(url, \"https://\")", "if secure");
    assert_reject(&negative, "Effect constraint not satisfied");
}

#[test]
fn while_condition_effect_constraints_use_the_loop_invariant() {
    let positive = "effect NonNegative(level: i64) where level >= 0;

atom caller() -> i64
  effects: [NonNegative(0)];
  requires: true;
  ensures: result == 0;
  body: {
    let i = 0;
    while { perform NonNegative.use(i); true } && i < 1
      invariant: i >= 0
      decreases: 1 - i
      { i = i + 1; };
    0
  }
";
    assert_verify(positive);

    let negative = "effect NonNegative(level: i64) where level >= 0;

atom caller() -> i64
  effects: [NonNegative(0)];
  requires: true;
  ensures: result == 0;
  body: {
    let i = 0;
    while { perform NonNegative.use(i); true } && i < 1
      invariant: i >= -1
      decreases: 1 - i
      { i = i + 1; };
    0
  }
";
    assert_reject(negative, "Effect constraint not satisfied");
}

#[test]
fn narrow_integer_types_are_supported_in_effect_constraints() {
    let positive = "effect SmallSigned(level: i8) where level >= 0;
effect SmallUnsigned(level: u16) where level >= 0;

atom caller(x: i8, y: u16) -> i64
  effects: [SmallSigned(x), SmallUnsigned(y)];
  requires: x >= 0 && y >= 0;
  ensures: result == 0;
  body: {
    perform SmallSigned.use(x);
    perform SmallUnsigned.use(y);
    0
  }
";
    assert_verify(positive);
}

#[test]
fn fixed_width_perform_arguments_enforce_declared_ranges() {
    let source = |type_name: &str, value: &str| {
        format!(
            "effect Small(level: {type_name}) where true;

atom caller() -> i64
  effects: [Small({value})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Small.use({value});
    0
  }}
"
        )
    };

    assert_verify(&source("u8", "255"));
    assert_verify(&source("i8", "127"));
    assert_verify(&source("i8", "-128"));
    assert_reject(&source("u8", "256"), "outside the 'u8' domain");
    assert_reject(&source("u8", "-1"), "outside the 'u8' domain");
    assert_reject(&source("i8", "128"), "outside the 'i8' domain");
    assert_reject(&source("i8", "-129"), "outside the 'i8' domain");
}

#[test]
fn fixed_width_perform_argument_domains_use_the_active_path_condition() {
    let source = |upper_guard: &str| {
        format!(
            "effect Small(level: u8) where true;

atom caller(x: i64) -> i64
  effects: [Small(x)];
  requires: true;
  ensures: result == 0;
  body: {{
    if x >= 0{upper_guard} {{
      perform Small.use(x);
      0
    }} else {{
      0
    }}
  }}
"
        )
    };

    assert_verify(&source(" && x <= 255"));
    assert_reject(&source(""), "outside the 'u8' domain");
}

#[test]
fn unconstrained_fixed_width_perform_arguments_enforce_declared_ranges() {
    let source = |type_name: &str, value: &str| {
        format!(
            "effect Small(level: {type_name});

atom caller() -> i64
  effects: [Small({value})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Small.use({value});
    0
  }}
"
        )
    };

    assert_verify(&source("u8", "255"));
    assert_verify(&source("i8", "127"));
    assert_verify(&source("i8", "-128"));
    assert_reject(&source("u8", "256"), "outside the 'u8' domain");
    assert_reject(&source("u8", "-1"), "outside the 'u8' domain");
    assert_reject(&source("i8", "128"), "outside the 'i8' domain");
    assert_reject(&source("i8", "-129"), "outside the 'i8' domain");
}

#[test]
fn unconstrained_fixed_width_domains_use_the_active_path_condition() {
    let source = |upper_guard: &str| {
        format!(
            "effect Small(level: u8);

atom caller(x: i64) -> i64
  effects: [Small(x)];
  requires: true;
  ensures: result == 0;
  body: {{
    if x >= 0{upper_guard} {{
      perform Small.use(x);
      0
    }} else {{
      0
    }}
  }}
"
        )
    };

    assert_verify(&source(" && x <= 255"));
    assert_reject(&source(""), "outside the 'u8' domain");
}

#[test]
fn unconstrained_effects_without_fixed_width_parameters_do_not_need_domain_proofs() {
    let source = "effect Console(message: Str);

atom caller(message: Str) -> i64
  effects: [Console(message)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Console.write(message);
    0
  }
";
    assert_verify(source);
}

#[test]
fn parameterless_marker_effect_operations_may_carry_payload_arguments() {
    let source = "effect FileRead;

atom caller(path: i64) -> i64
  effects: [FileRead];
  requires: path > 0;
  ensures: result == 0;
  body: {
    perform FileRead.read(path);
    0
  }
";
    assert_verify(source);
}

#[test]
fn unconstrained_effect_perform_signatures_are_checked() {
    let source = |perform_args: &str| {
        format!(
            "effect Small(level: u8);

atom caller() -> i64
  effects: [Small(0)];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Small.use({perform_args});
    0
  }}
"
        )
    };

    assert_verify(&source("0"));
    assert_reject(&source(""), "expects 1 argument(s), but perform supplies 0");
    assert_reject(
        &source("0, 1"),
        "expects 1 argument(s), but perform supplies 2",
    );
    assert_reject(&source("\"text\""), "parameter 'level' expects type 'u8'");
}

#[test]
fn unconstrained_fixed_width_perform_in_while_condition_uses_solver_backing() {
    let source = |requires: &str| {
        format!(
            "effect Small(level: u8);

atom caller(x: i64) -> i64
  effects: [Small(x)];
  requires: {requires};
  ensures: result == 0;
  body: {{
    let i = 0;
    while {{ perform Small.use(x); true }} && i < 1
      invariant: i >= 0
      decreases: 1 - i
      {{ i = i + 1; }};
    0
  }}
"
        )
    };

    assert_verify(&source("x >= 0 && x <= 255"));
    assert_reject(&source("true"), "outside the 'u8' domain");
}

#[test]
fn duplicate_effect_formal_parameters_fail_closed() {
    let source = |second_type: &str, args: &str| {
        format!(
            "effect Level(x: i64, x: {second_type}) where true;

atom caller() -> i64
  effects: [Level({args})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Level.use({args});
    0
  }}
"
        )
    };

    assert_reject(
        &source("i64", "-1, 2"),
        "duplicate formal parameter name 'x'",
    );
    assert_reject(
        &source("Str", "-1, \"x\""),
        "duplicate formal parameter name 'x'",
    );
}

#[test]
fn imported_effect_modules_use_checked_parsing() {
    for bitvec_i64 in [false, true] {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("bad.mm"),
            "effect Level(x: i64, x: i64);\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join("main.mm"),
            "import \"bad\" as bad;

atom caller() -> i64
  effects: [Level(-1, 2)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Level.use(-1, 2);
    0
  }
",
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command.arg("verify").arg("--disable-spurious-detection");
        if bitvec_i64 {
            command.arg("--bitvec-i64");
        }
        let output = command.arg(root.path().join("main.mm")).output().unwrap();
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains("duplicate formal parameter name 'x'"),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

#[test]
fn malformed_prelude_fails_closed_instead_of_dropping_effect_constraints() {
    for bitvec_i64 in [false, true] {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("std")).unwrap();
        std::fs::write(
            root.path().join("std/prelude.mm"),
            "effect Secret(path: Str) where starts_with(path, \"/safe/\");
effect Broken(x: i64, x: i64);
",
        )
        .unwrap();
        std::fs::write(
            root.path().join("main.mm"),
            "atom caller(path: Str) -> i64
  effects: [Secret(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Secret.read(\"/etc/passwd\");
    0
  }
",
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command.arg("verify").arg("--disable-spurious-detection");
        if bitvec_i64 {
            command.arg("--bitvec-i64");
        }
        let output = command.arg(root.path().join("main.mm")).output().unwrap();
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains("Prelude resolution failed"),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

#[test]
fn unreadable_prelude_fails_closed_instead_of_dropping_effect_constraints() {
    for bitvec_i64 in [false, true] {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("std")).unwrap();
        std::fs::create_dir(root.path().join("std/prelude.mm")).unwrap();
        std::fs::write(
            root.path().join("main.mm"),
            "atom caller(path: Str) -> i64
  effects: [Secret(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Secret.read(\"/etc/passwd\");
    0
  }
",
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command.arg("verify").arg("--disable-spurious-detection");
        if bitvec_i64 {
            command.arg("--bitvec-i64");
        }
        let output = command.arg(root.path().join("main.mm")).output().unwrap();
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains("Failed to read prelude module"),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

#[test]
fn imported_unique_effect_formal_parameters_still_verify() {
    for bitvec_i64 in [false, true] {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("good.mm"),
            "effect Level(x: i64, y: i64) where y > 0;\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join("main.mm"),
            "import \"good\" as good;

atom caller() -> i64
  effects: [Level(-1, 2)];
  requires: true;
  ensures: result == 0;
  body: {
    perform Level.use(-1, 2);
    0
  }
",
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command.arg("verify").arg("--disable-spurious-detection");
        if bitvec_i64 {
            command.arg("--bitvec-i64");
        }
        let output = command.arg(root.path().join("main.mm")).output().unwrap();
        assert!(
            output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

#[test]
fn duplicate_capability_formal_parameters_fail_closed() {
    let source = "effect FileRead(path: Str) where starts_with(path, \"/tmp/\");
type CleanFileCap = capability FileRead(path: Str, path: Str) where not_contains(path, \"..\");

atom caller(cap: CleanFileCap) -> i64
  effects: [FileRead(path)];
  requires: true;
  ensures: result == 0;
  body: {
    perform cap.read(\"/tmp/ok\");
    0
  }
";
    assert_reject(source, "duplicate formal parameter name 'path'");
}

#[test]
fn small_decimal_effect_constraints_round_trip_through_float_formatting() {
    let source = |literal: &str| {
        format!(
            "effect Level(x: f64) where x >= 0.00001;

atom caller() -> i64
  effects: [Level({literal})];
  requires: true;
  ensures: result == 0;
  body: {{
    perform Level.use({literal});
    0
  }}
"
        )
    };

    assert_verify(&source("0.00001"));
    assert_verify(&source("1e-5"));
    assert_reject(&source("0.000001"), "Effect constraint not satisfied");
}
