use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

const STATUSES: [&str; 5] = [
    "checked",
    "assumed",
    "unchecked",
    "unsupported",
    "inconsistent",
];

// Edge 1 calls check_atom_with_name from refinement_claim_graph.rs, whose
// status vocabulary in source_hir_correspondence.rs has no Assumed variant.
// Edge 2 only selects Assumed or Unsupported in refinement_claim_graph.rs.
// Edges 4–8 use project_chain_coverage_cell in transformation_edge.rs, which
// cannot produce Assumed; edge 9's runtime projection cannot produce it either.
const UNREACHABLE_STATUSES: [(&str, &str, &str); 8] = [
    ("source_atom", "hir", "assumed"),
    ("hir", "solver_obligation", "checked"),
    ("hir", "mir", "assumed"),
    ("source_atom", "llvm_ir", "assumed"),
    ("llvm_ir", "object_code", "assumed"),
    ("source_atom", "machine_code", "assumed"),
    ("machine_code", "instruction_observables", "assumed"),
    ("object_code", "runtime_observation", "assumed"),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn inventory() -> Value {
    serde_json::from_slice(
        &fs::read(root().join("inventory/claim-graph-tcb.v1.json"))
            .expect("read claim-graph TCB inventory"),
    )
    .expect("parse claim-graph TCB inventory")
}

#[test]
fn claim_graph_tcb_inventory_matches_projection_and_schema_budget() {
    let inventory = inventory();
    let components = inventory["components"]
        .as_array()
        .expect("components array");
    let mut component_ids = HashSet::new();
    for component in components {
        let id = component["id"].as_str().expect("component id");
        assert!(
            component_ids.insert(id.to_owned()),
            "duplicate component {id}"
        );
        let paths = component["paths"].as_array().expect("component paths");
        match component["kind"].as_str().expect("component kind") {
            "mumei_code" => {
                assert!(!paths.is_empty(), "{id} must have repository paths");
                for path in paths {
                    let path = path.as_str().expect("component path");
                    assert!(
                        root().join(path).exists(),
                        "component {id} path does not exist: {path}"
                    );
                }
            }
            "external_repo" | "external_tool" | "platform" => {}
            other => panic!("unknown component kind {other}"),
        }
        if matches!(
            component["kind"].as_str(),
            Some("external_tool" | "platform")
        ) {
            assert!(paths.is_empty(), "{id} must not claim local paths");
        }
    }

    let mut used_components = HashSet::new();
    let trusted_base_mapping = inventory["trusted_base_mapping"]
        .as_object()
        .expect("trusted-base mapping");
    let expected_trusted_base =
        mumei_core::refinement_claim_graph::REFINEMENT_CLAIM_GRAPH_TRUSTED_BASE
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
    let actual_trusted_base = trusted_base_mapping
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(actual_trusted_base, expected_trusted_base);
    for ids in trusted_base_mapping.values() {
        for id in ids.as_array().expect("trusted-base component list") {
            let id = id.as_str().expect("trusted-base component id");
            assert!(component_ids.contains(id), "unknown component {id}");
            used_components.insert(id.to_owned());
        }
    }

    let edges = inventory["edges"].as_array().expect("inventory edges");
    let mut inventory_edges = BTreeSet::new();
    for edge in edges {
        let from = edge["from"].as_str().expect("edge from");
        let to = edge["to"].as_str().expect("edge to");
        assert!(
            inventory_edges.insert((from.to_owned(), to.to_owned())),
            "duplicate edge {from}->{to}"
        );
        let statuses = edge["statuses"].as_object().expect("edge statuses");
        assert_eq!(
            statuses.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            STATUSES.into_iter().collect()
        );
        for status in STATUSES {
            for id in statuses[status].as_array().expect("status component list") {
                let id = id.as_str().expect("status component id");
                assert!(component_ids.contains(id), "unknown component {id}");
                used_components.insert(id.to_owned());
            }
        }
    }
    assert_eq!(used_components, component_ids, "unused inventory component");
    for (from, to, status) in UNREACHABLE_STATUSES {
        let edge = edges
            .iter()
            .find(|edge| edge["from"] == from && edge["to"] == to)
            .unwrap_or_else(|| panic!("missing edge {from}->{to}"));
        assert!(
            edge["statuses"][status]
                .as_array()
                .expect("unreachable status component list")
                .is_empty(),
            "{from}->{to} cannot emit {status}"
        );
    }
    let kernel_checked = edges
        .iter()
        .find(|edge| edge["from"] == "solver_obligation" && edge["to"] == "kernel_obligation")
        .expect("kernel-obligation edge")["statuses"]["checked"]
        .as_array()
        .expect("checked component list");
    assert!(
        kernel_checked
            .iter()
            .any(|id| id.as_str() == Some("mumei.parser")),
        "kernel-statement matching depends on the parsed atom"
    );

    let fixture = root().join("tests/fixtures/refinement-claim-graph/scalar.mm");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args([
            "inspect-claim-graph",
            fixture.to_str().expect("fixture path"),
            "--format",
            "json",
        ])
        .output()
        .expect("run inspect-claim-graph");
    assert!(
        output.status.success(),
        "inspect-claim-graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse claim graph");
    let atoms = report["atoms"].as_array().expect("report atoms");
    assert!(!atoms.is_empty(), "fixture must emit at least one atom");
    let emitted_edges = atoms
        .iter()
        .flat_map(|atom| atom["edges"].as_array().expect("atom edges"))
        .map(|edge| {
            (
                edge["from"].as_str().expect("edge from").to_owned(),
                edge["to"].as_str().expect("edge to").to_owned(),
            )
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(emitted_edges, inventory_edges);

    let schema_budget = &inventory["schema_budget"];
    let schemas = schema_budget["schemas"]
        .as_array()
        .expect("schema budget list");
    for (index, schema) in schemas.iter().enumerate() {
        let file = schema["file"].as_str().unwrap_or("<missing file>");
        let status = schema["status"].as_str().unwrap_or("<missing status>");
        assert!(
            matches!(status, "active" | "deprecated"),
            "schema entry {index} ({file}) has invalid status {status}"
        );
    }
    let listed_schemas = schemas
        .iter()
        .map(|schema| schema["file"].as_str().expect("schema file").to_owned())
        .collect::<BTreeSet<_>>();
    let actual_schemas = fs::read_dir(root().join("schema"))
        .expect("read schema directory")
        .map(|entry| entry.expect("schema directory entry").path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".schema.json"))
        })
        .map(|path| {
            path.strip_prefix(root())
                .expect("schema path below repository root")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(listed_schemas, actual_schemas);
    let max_active = schema_budget["max_active"]
        .as_u64()
        .expect("schema budget max_active");
    let active_count = schemas
        .iter()
        .filter(|schema| schema["status"] == "active")
        .count() as u64;
    assert_eq!(active_count, max_active);
    let history = schema_budget["budget_history"]
        .as_array()
        .expect("schema budget history");
    for (index, entry) in history.iter().enumerate() {
        assert!(
            entry.is_object(),
            "schema budget history entry {index} must be an object"
        );
        let entry_max_active = &entry["max_active"];
        assert!(
            entry_max_active.as_u64().is_some() || entry_max_active.as_i64().is_some(),
            "schema budget history entry {index} max_active must be an integer"
        );
        let reason = entry["reason"].as_str().unwrap_or("");
        assert!(
            !reason.trim().is_empty(),
            "schema budget history entry {index} reason must be non-empty"
        );
    }
    assert_eq!(
        history.last().expect("schema budget history entry")["max_active"].as_u64(),
        Some(max_active)
    );
}
