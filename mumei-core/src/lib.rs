#![allow(clippy::result_large_err)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::new_without_default)]

pub mod adapter_manifest;
pub mod assurance;
pub mod ast;
pub mod attempt_schedule;
pub mod canonical_contract;
pub mod charter;
pub mod claimbook;
pub mod contract_host;
pub mod controls;
pub mod core_semantics;
pub mod correspondence_export;
pub mod counterexample_repro;
pub mod cross_spec;
pub mod effect_trace;
pub mod emitter;
pub mod erosion;
pub mod escalation;
pub mod evidence_acceptance;
pub mod evidence_check_acceptance;
pub mod evidence_consumer_trust;
pub mod execution_log;
pub mod kernel_statement_correspondence;
pub mod object_acceptance;
// NOTE: ffi module contains HTTP/JSON/server FFI backends not yet wired into the public API
#[allow(dead_code)]
pub mod external_proof_candidate;
pub mod ffi;
pub mod hir;
pub mod inspect;
pub mod lowering;
pub mod machine_tv_abi;
pub mod manifest;
pub mod mir;
pub mod mir_analysis;
pub mod native_bundle;
pub mod noreturn_ffi;
pub mod observe;
pub mod parser;
pub mod producer_signature;
pub mod proof_cert;
pub mod proof_graph;
pub mod reconstruction_loss;
pub mod refinement_claim_graph;
pub mod registry;
pub mod repair_candidates;
pub mod resolver;
pub mod runtime_config;
pub mod semantic_contract;
pub mod source_evidence;
pub mod source_hir_correspondence;
mod strict_json;
pub mod structural_termination;
pub mod structured_feedback;
pub mod transformation_edge;
pub mod trust_boundary;
pub mod url_display;
pub mod verification;
pub mod verification_evidence;
pub mod wake_debt;
