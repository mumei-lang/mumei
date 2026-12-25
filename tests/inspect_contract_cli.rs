use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "mumei_inspect_contract_{label}_{}_{}",
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, source: &str) {
        std::fs::write(self.path().join(name), source).expect("write fixture");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run mumei")
    }

    fn inspect_json(&self, file: &str) -> Value {
        let output = self.run(&["inspect-contract", file, "--format", "json"]);
        assert!(
            output.status.success(),
            "inspect-contract failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "invalid JSON ({error}):\n{}",
                String::from_utf8_lossy(&output.stdout)
            )
        })
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn warning_codes(atom: &Value) -> Vec<&str> {
    atom["warnings"]
        .as_array()
        .expect("warnings array")
        .iter()
        .map(|warning| warning["code"].as_str().expect("warning code"))
        .collect()
}

fn atom<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|atom| atom["name"] == name)
        .unwrap_or_else(|| panic!("missing atom {name}: {report}"))
}

#[test]
fn obligation_ids_separate_rename_query_edits_and_binding_changes() {
    let dir = TestDir::new("obligations");
    let source = include_str!("fixtures/obligation_id_poc.mm");
    dir.write("ids.mm", source);
    let first = dir.inspect_json("ids.mm");
    let poc = &first["obligation_id_poc"];
    assert_eq!(poc["schema"], "mumei.obligation-id-poc/v1");
    assert_eq!(poc["status"], "ok");
    let rows = poc["obligations"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    let original = &rows[0];
    assert_eq!(
        original["path"],
        serde_json::json!(["original", "requires", "contract_root", 0])
    );
    assert_eq!(
        original["query"],
        serde_json::json!(["int", "i64", 0, "ge", "0"])
    );
    assert_eq!(rows[1]["path"][3], 1);
    assert_eq!(rows[2]["path"][0], "renamed");
    assert_ne!(original["path_id"], rows[2]["path_id"]);
    assert_eq!(original["query_id"], rows[2]["query_id"]);
    assert_eq!(rows[1]["query_id"], rows[3]["query_id"]);
    assert_eq!(rows[4]["path"][0], "stricter");
    assert_ne!(original["query_id"], rows[4]["query_id"]);
    assert_eq!(rows[5]["query"][2], 1);
    assert_ne!(original["query_id"], rows[5]["query_id"]);
    assert_eq!(
        rows[6]["path"],
        serde_json::json!(["arithmetic", "requires", "contract_root", 1])
    );

    dir.write("renamed-file.mm", source);
    assert_eq!(
        dir.inspect_json("renamed-file.mm")["obligation_id_poc"],
        *poc
    );

    let parameter_rename = source.replacen("value", "input", 5);
    dir.write("ids.mm", &parameter_rename);
    assert_eq!(dir.inspect_json("ids.mm")["obligation_id_poc"], *poc);

    dir.write(
        "ids.mm",
        &source.replace("value >= 0 && value < 10", "value >= 1 && value < 10"),
    );
    let edited = dir.inspect_json("ids.mm");
    let edited = &edited["obligation_id_poc"]["obligations"][0];
    assert_eq!(edited["path_id"], original["path_id"]);
    assert_ne!(edited["query_id"], original["query_id"]);
    assert_eq!(edited["query_id"], rows[4]["query_id"]);
}

#[test]
fn obligation_ids_use_qualified_method_names() {
    let dir = TestDir::new("obligation_method");
    dir.write(
        "method.mm",
        "struct Counter { value: i64 }\n\
         impl Counter {\n\
             atom add(self: Counter, amount: i64) -> i64\n\
             requires: amount > 0;\n\
             ensures: true;\n\
             body: self.value + amount;\n\
         }\n",
    );
    let report = dir.inspect_json("method.mm");
    let row = &report["obligation_id_poc"]["obligations"][0];
    assert_eq!(row["path"][0], "Counter::add");
    assert_eq!(row["query"][2], 1);
}

#[test]
fn obligation_ids_preserve_large_literals_without_reordering_operands() {
    let dir = TestDir::new("obligation_literal");
    dir.write(
        "literal.mm",
        "atom f(x: i64) -> i64
         requires: 0 <= x && x <= 9223372036854775807;
         ensures: true;
         body: x;",
    );
    let report = dir.inspect_json("literal.mm");
    let rows = report["obligation_id_poc"]["obligations"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["path"][3], 1);
    assert_eq!(rows[0]["query"][4], "9223372036854775807");
}

#[test]
fn obligation_ids_do_not_depend_on_consume_spelling() {
    let dir = TestDir::new("obligation_consume");
    let plain_source = "atom f(x: i64) -> i64 requires: x >= 0; ensures: true; body: x;";
    dir.write("inline.mm", &plain_source.replace("f(x:", "f(consume x:"));
    dir.write(
        "clause.mm",
        &plain_source.replace("ensures:", "consume x; ensures:"),
    );
    dir.write("plain.mm", plain_source);

    let inline = dir.inspect_json("inline.mm");
    let clause = dir.inspect_json("clause.mm");
    let plain = dir.inspect_json("plain.mm");
    for report in [&inline, &clause] {
        assert_eq!(
            atom(report, "f")["canonical"]["consumed_params"],
            serde_json::json!(["x"])
        );
    }
    let expected = &plain["obligation_id_poc"];
    assert_eq!(expected["status"], "ok");
    assert_eq!(expected["obligations"].as_array().unwrap().len(), 1);
    assert_eq!(inline["obligation_id_poc"], *expected);
    assert_eq!(clause["obligation_id_poc"], *expected);
}

#[test]
fn json_report_splits_clauses_and_stably_hashes_canonical_contract() {
    let dir = TestDir::new("basic");
    dir.write(
        "contract.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0 && x < 100;\n\
         ensures: result == x + 1;\n\
         cover \"positive-input\": x > 0;\n\
         body: x + 1;\n",
    );

    let first = dir.inspect_json("contract.mm");
    let second = dir.inspect_json("contract.mm");
    assert_eq!(first, second);
    assert_eq!(first["schema"], "mumei.canonical-contract-report/v1");
    assert!(first["boundary"]
        .as_str()
        .unwrap()
        .contains("no solver verdict"));
    assert_eq!(first["summary"]["total_atoms"], 1);

    let atom = atom(&first, "increment");
    assert_eq!(
        atom["canonical_contract_hash_algorithm"],
        "sha256(canonical-contract-json-v1)"
    );
    assert_eq!(
        atom["canonical_contract_hash_scope"],
        "elaborated_representation_not_semantic_equivalence"
    );
    assert_eq!(atom["canonical_contract_hash"].as_str().unwrap().len(), 64);
    let canonical_bytes = serde_json::to_vec(&atom["canonical"]).unwrap();
    assert_eq!(
        atom["canonical_contract_hash"].as_str().unwrap(),
        hex::encode(Sha256::digest(&canonical_bytes))
    );
    assert_eq!(atom["canonical"]["semantic_mode"], "int");
    assert_eq!(
        atom["canonical"]["decidable_fragment_status"],
        "inside_z3_stable_fragment"
    );
    let clauses = atom["canonical"]["clauses"].as_array().unwrap();
    assert!(clauses.iter().any(|clause| {
        clause["kind"] == "requires"
            && clause["text"] == "x >= 0"
            && clause["lowering_status"] == "lowered"
    }));
    assert!(clauses
        .iter()
        .any(|clause| { clause["kind"] == "requires" && clause["text"] == "x < 100" }));
    assert!(clauses.iter().any(|clause| {
        clause["kind"] == "cover"
            && clause["label"] == "positive-input"
            && clause["text"] == "x > 0"
    }));
    assert_eq!(
        atom["canonical"]["verification_views"]["body_requires"],
        "x >= 0 && x < 100"
    );
    assert_eq!(
        atom["canonical"]["caller_requires_obligation"],
        "x >= 0 && x < 100"
    );
}

#[test]
fn assumption_and_check_modes_expose_verification_view_differences() {
    let dir = TestDir::new("modes");
    dir.write(
        "modes.mm",
        "atom bounded(x: i64) -> i64\n\
         requires: x >= 0;\n\
         requires assume: x < 100;\n\
         ensures: result >= x;\n\
         ensures check \"positive\": result > 0;\n\
         body: x;\n",
    );

    let report = dir.inspect_json("modes.mm");
    let atom = atom(&report, "bounded");
    let views = &atom["canonical"]["verification_views"];
    assert!(views["body_requires"].as_str().unwrap().contains("x < 100"));
    assert!(!views["caller_requires"]
        .as_str()
        .unwrap()
        .contains("x < 100"));
    assert!(views["dropped_conjuncts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|dropped| {
            dropped["view"] == "caller_requires"
                && dropped["conjuncts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|text| text == "x < 100")
        }));
    let modes = atom["canonical"]["clauses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|clause| {
            (
                clause["kind"].as_str().unwrap(),
                clause["mode"].as_str().unwrap(),
                clause["text"].as_str().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert!(modes.contains(&("requires", "assume", "x < 100")));
    assert!(modes.contains(&("ensures", "check", "result > 0")));
    assert!(atom["canonical"]["trust_boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|boundary| boundary == "assumed_clause"));
}

#[test]
fn warnings_cover_empty_trivial_false_shadowing_fragment_and_semantics_cases() {
    let dir = TestDir::new("warnings");
    dir.write(
        "warnings.mm",
        "atom empty(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n\
         atom falsepre(x: i64) -> i64\n\
         requires: false;\n\
         ensures: result >= 0;\n\
         body: x;\n\
         atom shadowed(i: i64) -> i64\n\
         requires: forall(i, 0, i, i >= 0);\n\
         ensures: result >= 0;\n\
         body: i;\n\
         atom pick(arr: [i64], i: i64) -> i64\n\
         requires: i >= 0;\n\
         ensures: result == arr[i];\n\
         body: arr[i];\n\
         atom badsem(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         semantics: bogus;\n\
         body: x;\n",
    );

    let report = dir.inspect_json("warnings.mm");
    assert!(warning_codes(atom(&report, "empty")).contains(&"empty_effective_contract"));
    assert!(warning_codes(atom(&report, "falsepre")).contains(&"trivially_false_clause"));
    assert!(
        warning_codes(atom(&report, "shadowed")).contains(&"quantifier_binder_shadows_parameter")
    );
    let pick = atom(&report, "pick");
    assert!(warning_codes(pick).contains(&"outside_decidable_fragment"));
    assert_eq!(
        pick["canonical"]["decidable_fragment_status"],
        "outside_z3_stable_fragment"
    );
    assert!(pick["canonical"]["logic_fragment_tags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tag| tag == "array_without_bounds"));
    let badsem = atom(&report, "badsem");
    assert!(warning_codes(badsem).contains(&"unsupported_semantics_value"));
    assert_eq!(badsem["canonical"]["semantic_mode"], "unsupported");
    assert_eq!(badsem["canonical"]["unsupported_semantics_value"], "bogus");
    assert!(report["summary"]["warning_count"].as_u64().unwrap() >= 5);
}

#[test]
fn effects_state_transitions_cover_and_decreases_are_machine_readable() {
    let dir = TestDir::new("effects");
    dir.write(
        "effects.mm",
        "effect Order\n\
         states: [Created, Paid, Shipped];\n\
         initial: Created;\n\
         transition pay: Created -> Paid;\n\
         transition ship: Paid -> Shipped;\n\
         atom process(x: i64) -> i64\n\
         effects: [Order];\n\
         effect_pre: { Order: Created };\n\
         effect_post: { Order: Shipped };\n\
         requires: x > 0;\n\
         ensures: result >= 0;\n\
         cover \"done\": x == 1;\n\
         decreases: x;\n\
         body: {\n\
             perform Order.pay;\n\
             perform Order.ship;\n\
             x\n\
         }\n\
         atom effect_only(x: i64) -> i64\n\
         effects: [Order];\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n",
    );

    let report = dir.inspect_json("effects.mm");
    let process = atom(&report, "process");
    assert_eq!(process["canonical"]["effects"][0]["name"], "Order");
    assert_eq!(process["canonical"]["effect_pre"]["Order"], "Created");
    assert!(process["canonical"]["trust_boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|boundary| boundary == "effect_pre_override"));
    assert_eq!(process["canonical"]["effect_post"]["Order"], "Shipped");
    assert_eq!(process["canonical"]["decreases"], "x");
    assert!(process["canonical"]["clauses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|clause| {
            clause["kind"] == "cover" && clause["label"] == "done" && clause["text"] == "x == 1"
        }));
    assert!(!warning_codes(atom(&report, "effect_only")).contains(&"empty_effective_contract"));
}

#[test]
fn impl_methods_use_qualified_names_and_generic_instances_are_monomorphized() {
    let dir = TestDir::new("shapes");
    dir.write(
        "impl.mm",
        "enum Choice { A, B }\n\
         struct Counter { value: i64 }\n\
         impl Counter {\n\
             atom get(self: Counter) -> i64\n\
                 requires: true;\n\
                 ensures: result == self.value;\n\
                 body: self.value;\n\
         }\n\
         atom classify(choice: Choice) -> i64\n\
         requires: true;\n\
         ensures: result >= 0;\n\
         body: 1;\n",
    );
    let report = dir.inspect_json("impl.mm");
    assert!(report.get("obligation_id_poc").is_none());
    assert_eq!(
        atom(&report, "Counter::get")["surface"]["ensures"],
        "result == self.value"
    );
    assert_eq!(
        atom(&report, "classify")["canonical"]["signature"]["params"][0]["type_name"],
        "Choice"
    );

    dir.write(
        "generic.mm",
        "atom id<T>(x: T) -> T\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n\
         atom main() -> i64\n\
         requires: true;\n\
         ensures: result == 3;\n\
         body: id<i64>(3);\n",
    );
    let report = dir.inspect_json("generic.mm");
    assert!(report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|atom| atom["name"] == "id<i64>"));
    assert!(!report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|atom| atom["name"] == "id"));
}

#[test]
fn signature_types_and_higher_order_contracts_are_part_of_canonical_hash() {
    let dir = TestDir::new("higher-order");
    dir.write(
        "higher_order.mm",
        "atom apply64(x: i64, f: atom_ref(i64) -> i64)\n\
             requires: x >= 0;\n\
             ensures: result >= 0;\n\
             contract(f): requires: x >= 0, ensures: result >= 0;\n\
             body: call(f, x);\n\
         atom apply32(x: i32, f: atom_ref(i32) -> i32)\n\
             requires: x >= 0;\n\
             ensures: result >= 0;\n\
             contract(f): requires: x >= 0, ensures: result >= 0;\n\
             body: call(f, x);\n",
    );

    let report = dir.inspect_json("higher_order.mm");
    let apply64 = atom(&report, "apply64");
    let apply32 = atom(&report, "apply32");
    assert_ne!(
        apply64["canonical_contract_hash"],
        apply32["canonical_contract_hash"]
    );
    assert_eq!(
        apply64["canonical"]["signature"]["params"][0]["type_name"],
        "i64"
    );
    assert_eq!(
        apply64["canonical"]["signature"]["params"][1]["fn_contract_requires"],
        "x >= 0"
    );
    assert_eq!(
        apply64["canonical"]["signature"]["params"][1]["fn_contract_ensures"],
        "result >= 0"
    );
}

#[test]
fn unlowerable_clauses_are_reported_instead_of_silently_dropped() {
    let dir = TestDir::new("unlowerable");
    dir.write(
        "unlowerable.mm",
        "atom malformed(x: i64) -> i64\n\
         requires: x === 1;\n\
         ensures: result >= 0;\n\
         body: x;\n",
    );

    let report = dir.inspect_json("unlowerable.mm");
    let atom = atom(&report, "malformed");
    assert!(atom["canonical"]["clauses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|clause| clause["kind"] == "requires" && clause["lowering_status"] == "unlowerable"));
    assert!(warning_codes(atom).contains(&"unlowerable_clause"));
    assert_eq!(report["summary"]["unlowerable_clauses"], 1);
}

#[test]
fn semantic_mode_includes_transitive_bitvector_callees() {
    let dir = TestDir::new("semantic-mode");
    dir.write(
        "semantic_mode.mm",
        "atom callee(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         semantics: bitvec;\n\
         body: x;\n\
         atom caller(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         body: callee(x);\n",
    );

    let report = dir.inspect_json("semantic_mode.mm");
    assert_eq!(
        atom(&report, "callee")["canonical"]["semantic_mode"],
        "bitvec"
    );
    assert_eq!(
        atom(&report, "caller")["canonical"]["semantic_mode"],
        "bitvec"
    );
}

#[test]
fn imports_stay_environment_only_while_their_semantics_apply() {
    let dir = TestDir::new("imports");
    dir.write(
        "lib.mm",
        "atom helper(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         semantics: bitvec;\n\
         body: x;\n",
    );
    dir.write(
        "main.mm",
        "import \"./lib.mm\" as lib;\n\
         atom useit(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         body: lib::helper(x);\n",
    );

    let report = dir.inspect_json("main.mm");
    assert_eq!(report["summary"]["total_atoms"], 1);
    assert_eq!(report["atoms"][0]["name"], "useit");
    assert_eq!(report["atoms"][0]["canonical"]["semantic_mode"], "bitvec");
}

#[test]
fn imported_callback_ensure_changes_are_higher_order_transfer_drift() {
    let dir = TestDir::new("baseline-higher-order-transfer");
    let baseline_lib = "atom callback(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         body: x;\n\
         atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         contract(f): requires: arg0 >= 0, ensures: result >= arg0;\n\
         body: call(f, x);\n";
    dir.write("lib.mm", baseline_lib);
    dir.write(
        "main.mm",
        "import \"./lib.mm\" as lib;\n\
         atom run(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         body: lib::apply(atom_ref(callback), x);\n",
    );
    let baseline = dir.inspect_json("main.mm");
    let baseline_transfers = atom(&baseline, "run")["higher_order_transfers"].clone();
    assert_eq!(baseline_transfers.as_array().unwrap().len(), 1);
    dir.write("baseline.json", &baseline.to_string());

    let current_lib = baseline_lib.replacen("ensures: result >= x;", "ensures: result > x;", 1);
    dir.write("lib.mm", &current_lib);
    for format in ["json", "text"] {
        let output = dir.run(&[
            "inspect-contract",
            "main.mm",
            "--format",
            format,
            "--baseline",
            "baseline.json",
        ]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "format={format}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if format == "json" {
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
            assert_eq!(drift.len(), 1);
            assert_eq!(drift[0]["kind"], "higher_order_transfer_changed");
            assert_eq!(drift[0]["baseline"], baseline_transfers);
            assert_ne!(drift[0]["current"], baseline_transfers);
        } else {
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("higher_order_transfer_changed")
            );
        }
    }
}

#[test]
fn malformed_higher_order_transfer_entries_fail_with_input_error() {
    let dir = TestDir::new("baseline-invalid-transfers");
    dir.write(
        "lib.mm",
        "atom callback(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         body: x;\n\
         atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         contract(f): requires: arg0 >= 0, ensures: result >= arg0;\n\
         body: call(f, x);\n",
    );
    dir.write(
        "main.mm",
        "import \"./lib.mm\" as lib;\n\
         atom run(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         body: lib::apply(atom_ref(callback), x);\n",
    );
    let baseline = dir.inspect_json("main.mm");
    let mut missing_key = atom(&baseline, "run")["higher_order_transfers"][0].clone();
    missing_key.as_object_mut().unwrap().remove("reason");
    let cases = [
        ("scalar", serde_json::json!([1])),
        ("missing-key", serde_json::json!([missing_key])),
    ];
    for (name, transfers) in cases {
        let mut malformed = baseline.clone();
        malformed["atoms"][0]["higher_order_transfers"] = transfers;
        let baseline_path = format!("{name}.json");
        dir.write(&baseline_path, &malformed.to_string());
        let output = dir.run(&[
            "inspect-contract",
            "main.mm",
            "--format",
            "json",
            "--baseline",
            baseline_path.as_str(),
        ]);
        assert_eq!(
            output.status.code(),
            Some(4),
            "case={name}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn refined_type_and_struct_invariants_are_explicit_type_contracts() {
    let dir = TestDir::new("type-contracts");
    dir.write(
        "types.mm",
        "type Pos = i64 where v > 0;\n\
         struct Guard {\n\
             lo: Pos where v >= 0,\n\
             hi: i64 where v > 0,\n\
             invariant: self.lo <= self.hi\n\
         }\n\
         atom refine(input: Pos) -> Pos\n\
         requires: true;\n\
         ensures: true;\n\
         body: input;\n\
         atom use_guard(g: Guard) -> Guard\n\
         requires: true;\n\
         ensures: true;\n\
         body: g;\n",
    );

    let report = dir.inspect_json("types.mm");
    let refine = atom(&report, "refine");
    let pos = &refine["canonical"]["type_contracts"][0];
    assert_eq!(pos["type_name"], "Pos");
    assert_eq!(pos["parameters"][0], "input");
    assert_eq!(pos["applies_to_result"], true);
    assert_eq!(pos["resolution_status"], "resolved");
    assert_eq!(pos["refined_chain"][0]["predicate"], "v > 0");
    assert!(!warning_codes(refine).contains(&"empty_effective_contract"));

    let guard = atom(&report, "use_guard");
    let contract = &guard["canonical"]["type_contracts"][0];
    assert_eq!(contract["type_name"], "Guard");
    assert_eq!(contract["parameters"][0], "g");
    assert_eq!(contract["applies_to_result"], true);
    assert_eq!(contract["struct_invariants"][0], "self.lo <= self.hi");
    assert!(contract["struct_field_constraints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|constraint| constraint["field"] == "lo" && constraint["constraint"] == "v >= 0"));
    let lo_type_contract = contract["struct_field_type_contracts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field_contract| field_contract["field"] == "lo")
        .unwrap();
    assert_eq!(lo_type_contract["type_name"], "Pos");
    assert_eq!(lo_type_contract["resolution_status"], "resolved");
    assert_eq!(lo_type_contract["refined_chain"][0]["predicate"], "v > 0");
}

#[test]
fn cyclic_refined_type_chains_are_explicit_warnings() {
    let dir = TestDir::new("cyclic-types");
    dir.write(
        "cycle.mm",
        "type A = B where v > 0;\n\
         type B = A where v > 0;\n\
         struct CyclicHolder {\n\
             x: A\n\
         }\n\
         atom cyclic_input(x: A) -> i64\n\
         requires: true;\n\
         ensures: result >= 0;\n\
         body: 0;\n\
         atom cyclic_struct(h: CyclicHolder) -> i64\n\
         requires: true;\n\
         ensures: result >= 0;\n\
         body: 0;\n",
    );

    let report = dir.inspect_json("cycle.mm");
    let cyclic_atom = atom(&report, "cyclic_input");
    let contract = &cyclic_atom["canonical"]["type_contracts"][0];
    assert_eq!(contract["resolution_status"], "cyclic_refinement");
    assert_eq!(contract["refined_chain"][0]["name"], "A");
    assert!(warning_codes(cyclic_atom).contains(&"cyclic_refined_type_contract"));

    let struct_atom = atom(&report, "cyclic_struct");
    let struct_contract = &struct_atom["canonical"]["type_contracts"][0];
    let field_contract = &struct_contract["struct_field_type_contracts"][0];
    assert_eq!(field_contract["field"], "x");
    assert_eq!(field_contract["resolution_status"], "cyclic_refinement");
    assert_eq!(field_contract["refined_chain"][0]["name"], "A");
    assert!(warning_codes(struct_atom).contains(&"cyclic_refined_type_contract"));
}

#[test]
fn parameterized_effects_preserve_value_and_constant_metadata() {
    let dir = TestDir::new("effect-params");
    dir.write(
        "effect_params.mm",
        "effect SafeFileRead(path: Str) where starts_with(path, \"/tmp/\");\n\
         atom read_path(path: Str) -> i64\n\
         effects: [SafeFileRead(path)];\n\
         requires: true;\n\
         ensures: result >= 0;\n\
         body: 0;\n\
         atom read_fixed(path: Str) -> i64\n\
         effects: [SafeFileRead(\"fixed\")];\n\
         requires: true;\n\
         ensures: result >= 0;\n\
         body: 0;\n",
    );

    let report = dir.inspect_json("effect_params.mm");
    let variable = &atom(&report, "read_path")["canonical"]["effects"][0]["params"][0];
    assert_eq!(variable["value"], "path");
    assert_eq!(variable["is_constant"], false);
    let constant = &atom(&report, "read_fixed")["canonical"]["effects"][0]["params"][0];
    assert_eq!(constant["value"], "fixed");
    assert_eq!(constant["is_constant"], true);
}

#[test]
fn invariant_resources_consumption_and_bounds_are_machine_readable() {
    let dir = TestDir::new("assurance-fields");
    dir.write(
        "assurance.mm",
        "resource db priority: 1 mode: exclusive;\n\
         atom bounded_resource(consume input: i64) -> i64\n\
         requires: input >= 0;\n\
         ensures: result >= 0;\n\
         invariant: input >= 0;\n\
         resources: [db];\n\
         max_unroll: 4;\n\
         str_bound: 8;\n\
         body: input;\n",
    );

    let report = dir.inspect_json("assurance.mm");
    let atom = atom(&report, "bounded_resource");
    assert_eq!(atom["canonical"]["invariant"], "input >= 0");
    assert_eq!(atom["canonical"]["resources"][0], "db");
    assert_eq!(atom["canonical"]["consumed_params"][0], "input");
    assert_eq!(atom["canonical"]["max_unroll"], 4);
    assert_eq!(atom["canonical"]["str_bound"], 8);
    assert_eq!(atom["canonical"]["signature"]["params"][0]["consume"], true);
}

#[test]
fn text_output_is_human_readable_and_directory_input_is_rejected() {
    let dir = TestDir::new("text");
    dir.write(
        "contract.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x + 1;\n\
         body: x + 1;\n",
    );
    let output = dir.run(&["inspect-contract", "contract.mm"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("canonical contract inspection: contract.mm"));
    assert!(text.contains("atom increment"));
    assert!(text.contains("canonical contract hash:"));
    assert!(text.contains("verification views:"));
    assert!(text.contains("summary: 1 atom(s)"));

    let output = dir.run(&["inspect-contract", ".", "--format", "json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a directory"));

    let output = dir.run(&["inspect-contract", "missing.mm", "--format", "json"]);
    assert_eq!(output.status.code(), Some(4));
    assert!(!output.stdout.is_empty() || !output.stderr.is_empty());
}

#[test]
fn text_output_lists_definedness_obligations_only_when_present() {
    let dir = TestDir::new("text_definedness");
    dir.write(
        "division.mm",
        "atom quotient(x: i64, y: i64) -> i64\n\
         requires: y != 0;\n\
         ensures: true;\n\
         body: x / y;\n",
    );
    let output = dir.run(&["inspect-contract", "division.mm"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let semantics_line = text.find("  core semantics:").unwrap();
    let obligations_line = text
        .find("  definedness obligations: divisor_nonzero, signed_division_no_overflow")
        .unwrap();
    assert!(semantics_line < obligations_line);

    dir.write(
        "identity.mm",
        "atom identity(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n",
    );
    let output = dir.run(&["inspect-contract", "identity.mm"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("definedness obligations:"));
}

#[test]
fn inspection_does_not_write_project_files() {
    let dir = TestDir::new("readonly");
    dir.write(
        "contract.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x + 1;\n\
         body: x + 1;\n",
    );
    let before = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    let _ = dir.inspect_json("contract.mm");
    let after = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(before, after);
}

#[test]
fn identical_baseline_is_clean_in_json_and_text() {
    let dir = TestDir::new("baseline-identical");
    dir.write(
        "contract.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x + 1;\n\
         body: x + 1;\n",
    );
    let baseline = dir.inspect_json("contract.mm");
    assert!(baseline.get("baseline_comparison").is_none());
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 0);
    assert_eq!(
        report["baseline_comparison"]["drift"],
        serde_json::json!([])
    );

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--baseline",
        "baseline.json",
    ]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("baseline comparison: baseline.json"));
    assert!(text.contains("drift count: 0"));
}

#[test]
fn refined_alias_predicate_change_is_elaboration_drift() {
    let dir = TestDir::new("baseline-elaboration");
    dir.write(
        "baseline.mm",
        "type Positive = i64 where v > 0;\n\
         atom accept(x: Positive) -> i64\n\
         requires: true;\n\
         ensures: result >= x;\n\
         body: x;\n",
    );
    let baseline = dir.inspect_json("baseline.mm");
    dir.write("baseline.json", &baseline.to_string());
    dir.write(
        "current.mm",
        "type Positive = i64 where v >= 0;\n\
         atom accept(x: Positive) -> i64\n\
         requires: true;\n\
         ensures: result >= x;\n\
         body: x;\n",
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 1);
    assert_eq!(
        report["baseline_comparison"]["drift"][0]["kind"],
        "elaboration_drift"
    );
    assert_eq!(
        atom(&report, "accept")["surface_contract_hash"],
        atom(&baseline, "accept")["surface_contract_hash"]
    );
}

#[test]
fn changed_ensures_is_surface_drift() {
    let dir = TestDir::new("baseline-surface");
    dir.write(
        "baseline.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= x;\n\
         body: x + 1;\n",
    );
    let baseline = dir.inspect_json("baseline.mm");
    dir.write("baseline.json", &baseline.to_string());
    dir.write(
        "current.mm",
        "atom increment(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result > x;\n\
         body: x + 1;\n",
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 1);
    assert_eq!(
        report["baseline_comparison"]["drift"][0]["kind"],
        "surface_changed"
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("atom increment: surface_changed"));
}

#[test]
fn quantifier_range_change_is_surface_drift() {
    let dir = TestDir::new("baseline-quantifier-range");
    dir.write(
        "baseline.mm",
        "atom quantified(x: i64) -> i64\n\
         requires: x >= 0 && forall(i, 0, x, i >= 0);\n\
         ensures: result == x;\n\
         body: x;\n",
    );
    let baseline = dir.inspect_json("baseline.mm");
    dir.write("baseline.json", &baseline.to_string());
    dir.write(
        "current.mm",
        "atom quantified(x: i64) -> i64\n\
         requires: x >= 0 && forall(i, 0, x + 1, i >= 0);\n\
         ensures: result == x;\n\
         body: x;\n",
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 1);
    assert_eq!(
        report["baseline_comparison"]["drift"][0]["kind"],
        "surface_changed"
    );
    assert_ne!(
        atom(&report, "quantified")["canonical_contract_hash"],
        atom(&baseline, "quantified")["canonical_contract_hash"]
    );
}

#[test]
fn clause_mode_change_is_surface_drift() {
    let dir = TestDir::new("baseline-clause-mode");
    dir.write(
        "baseline.mm",
        "atom bounded(x: i64) -> i64\n\
         requires: x >= 0;\n\
         requires assume: x < 100;\n\
         ensures: result >= x;\n\
         body: x;\n",
    );
    let baseline = dir.inspect_json("baseline.mm");
    dir.write("baseline.json", &baseline.to_string());
    dir.write(
        "current.mm",
        "atom bounded(x: i64) -> i64\n\
         requires: x >= 0;\n\
         requires check: x < 100;\n\
         ensures: result >= x;\n\
         body: x;\n",
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 1);
    assert_eq!(
        report["baseline_comparison"]["drift"][0]["kind"],
        "surface_changed"
    );
    assert_ne!(
        atom(&report, "bounded")["canonical_contract_hash"],
        atom(&baseline, "bounded")["canonical_contract_hash"]
    );
}

#[test]
fn core_semantics_version_and_admission_drift_are_reported_separately() {
    let dir = TestDir::new("baseline-core-semantics");
    dir.write(
        "contract.mm",
        "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );
    let mut baseline = dir.inspect_json("contract.mm");
    baseline["atoms"][0]["core_semantics"]["version"] =
        Value::String("mumei.core-source-semantics/v0".to_string());
    baseline["atoms"][0]["core_semantics"]["in_subset"] = Value::Bool(false);
    baseline["atoms"][0]["core_semantics"]["exclusions"] =
        serde_json::json!(["baseline_exclusion"]);
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
    assert_eq!(drift.len(), 2);
    assert_eq!(drift[0]["kind"], "core_semantics_admission_changed");
    assert_eq!(drift[1]["kind"], "core_semantics_version_changed");
}

#[test]
fn legacy_core_semantics_baseline_without_definedness_only_reports_version_drift() {
    let dir = TestDir::new("baseline-core-semantics-v1");
    dir.write(
        "contract.mm",
        "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );
    let mut baseline = dir.inspect_json("contract.mm");
    let semantics = baseline["atoms"][0]["core_semantics"]
        .as_object_mut()
        .unwrap();
    semantics.insert(
        "version".to_owned(),
        Value::String("mumei.core-source-semantics/v1".to_owned()),
    );
    semantics.remove("definedness_obligations");
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
    assert_eq!(drift.len(), 1);
    assert_eq!(drift[0]["kind"], "core_semantics_version_changed");
}

#[test]
fn differing_v2_definedness_obligations_report_admission_drift() {
    let dir = TestDir::new("baseline-core-semantics-v2-obligations");
    dir.write(
        "contract.mm",
        "atom f(x: i64, y: i64) -> i64 requires: y != 0; ensures: true; body: x / y;",
    );
    let mut baseline = dir.inspect_json("contract.mm");
    baseline["atoms"][0]["core_semantics"]["definedness_obligations"] =
        serde_json::json!(["divisor_nonzero"]);
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
    assert_eq!(drift.len(), 1);
    assert_eq!(drift[0]["kind"], "core_semantics_admission_changed");
}

#[test]
fn malformed_definedness_obligations_baseline_is_input_error() {
    let dir = TestDir::new("baseline-core-semantics-malformed-obligations");
    dir.write(
        "contract.mm",
        "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );
    let mut baseline = dir.inspect_json("contract.mm");
    baseline["atoms"][0]["core_semantics"]["definedness_obligations"] =
        Value::String("malformed".to_owned());
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(4));

    baseline["atoms"][0]["core_semantics"]["definedness_obligations"] =
        serde_json::json!(["unknown_obligation"]);
    dir.write("baseline.json", &baseline.to_string());
    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn baseline_reports_added_and_removed_atoms_in_sorted_order() {
    let dir = TestDir::new("baseline-atoms");
    dir.write(
        "baseline.mm",
        "atom removed(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );
    let baseline = dir.inspect_json("baseline.mm");
    dir.write("baseline.json", &baseline.to_string());
    dir.write(
        "current.mm",
        "atom added(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );

    let output = dir.run(&[
        "inspect-contract",
        "current.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
    assert_eq!(drift.len(), 2);
    assert_eq!(drift[0]["atom"], "added");
    assert_eq!(drift[0]["kind"], "atom_added");
    assert_eq!(drift[1]["atom"], "removed");
    assert_eq!(drift[1]["kind"], "atom_removed");
}

#[test]
fn malformed_and_wrong_schema_baselines_fail_with_input_error() {
    let dir = TestDir::new("baseline-invalid");
    dir.write(
        "contract.mm",
        "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
    );
    dir.write("malformed.json", "{");
    let malformed = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "malformed.json",
    ]);
    assert_eq!(malformed.status.code(), Some(4));

    dir.write(
        "wrong-schema.json",
        r#"{"schema":"mumei.other-report/v1","atoms":[]}"#,
    );
    let wrong_schema = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "wrong-schema.json",
    ]);
    assert_eq!(wrong_schema.status.code(), Some(4));
}

#[test]
fn legacy_baseline_without_bindings_compares_common_surface_fields() {
    let dir = TestDir::new("baseline-old");
    let source = "atom f(x: i64) -> i64 requires: x >= 0; ensures: result >= x; body: x;";
    dir.write("contract.mm", source);
    let mut baseline = dir.inspect_json("contract.mm");
    for atom in baseline["atoms"].as_array_mut().unwrap() {
        let object = atom.as_object_mut().unwrap();
        object.remove("surface_contract_hash");
        object.remove("surface_contract_hash_algorithm");
        object.remove("core_semantics");
        let surface = object
            .get_mut("surface")
            .and_then(Value::as_object_mut)
            .unwrap();
        for field in ["clause_labels", "clause_modes", "forall_constraints"] {
            surface.remove(field);
        }
    }
    dir.write("baseline.json", &baseline.to_string());

    let output = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["baseline_comparison"]["drift_count"], 1);
    assert_eq!(
        report["baseline_comparison"]["drift"][0]["kind"],
        "baseline_missing_binding"
    );

    dir.write(
        "contract.mm",
        &source.replace("ensures: result >= x;", "ensures: result > x;"),
    );
    let changed = dir.run(&[
        "inspect-contract",
        "contract.mm",
        "--format",
        "json",
        "--baseline",
        "baseline.json",
    ]);
    assert_eq!(changed.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&changed.stdout).unwrap();
    let drift = report["baseline_comparison"]["drift"].as_array().unwrap();
    assert!(drift
        .iter()
        .any(|item| item["kind"] == "baseline_missing_binding"));
    assert!(drift.iter().any(|item| item["kind"] == "surface_changed"));
}
