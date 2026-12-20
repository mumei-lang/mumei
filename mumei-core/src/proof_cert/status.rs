/// `z3_check_result`: Z3 proved the obligation (no counter-example).
pub const Z3_UNSAT: &str = "unsat";
/// `z3_check_result`: Z3 found a counter-example.
pub const Z3_SAT: &str = "sat";
/// `z3_check_result`: Z3 could not decide the obligation.
pub const Z3_UNKNOWN: &str = "unknown";
/// `z3_check_result`: the obligation was not checked by Z3.
pub const Z3_SKIPPED: &str = "skipped";
/// `z3_check_result`: discharged by the mumei-lean Lean 4 bridge.
pub const Z3_LEAN_VERIFIED: &str = "lean_verified";
/// `z3_check_result`: Z3 timed out before deciding the obligation.
pub const Z3_TIMEOUT: &str = "timeout";
/// `z3_check_result`: Z3 hit a resource limit.
pub const Z3_RESOURCE_LIMIT: &str = "resource_limit";
/// `z3_check_result`: Z3 produced a spurious candidate.
pub const Z3_SPURIOUS_CANDIDATE: &str = "spurious_candidate";

/// All accepted `z3_check_result` values, in schema order.
pub const Z3_CHECK_RESULTS: [&str; 8] = [
    Z3_UNSAT,
    Z3_SAT,
    Z3_UNKNOWN,
    Z3_SKIPPED,
    Z3_LEAN_VERIFIED,
    Z3_TIMEOUT,
    Z3_RESOURCE_LIMIT,
    Z3_SPURIOUS_CANDIDATE,
];

/// `status`: atom proven.
pub const VERIFIED: &str = "verified";
/// `status`: atom refuted by a counter-example.
pub const FAILED: &str = "failed";
/// `status`: atom not checked.
pub const SKIPPED: &str = "skipped";
/// `status`: atom assumed (e.g. trusted FFI boundary).
pub const TRUSTED: &str = "trusted";
/// `status`: atom pending escalation to the Lean bridge.
pub const ESCALATION_CANDIDATE: &str = "escalation_candidate";
/// `status`: solver returned unknown; the atom awaits Lean escalation.
pub const UNKNOWN: &str = "unknown";
/// `status`: the verifier could not translate an obligation.
pub const UNVERIFIABLE: &str = "unverifiable";

/// All accepted `status` values, in schema order.
pub const VERIFICATION_STATUSES: [&str; 7] = [
    VERIFIED,
    FAILED,
    SKIPPED,
    TRUSTED,
    ESCALATION_CANDIDATE,
    UNKNOWN,
    UNVERIFIABLE,
];

/// `verify_certificate` result: source content differs from the certificate.
pub const CERTIFICATE_CHANGED: &str = "changed";
/// `verify_certificate` result: a dependency contract changed.
pub const CERTIFICATE_DEPENDENCY_CHANGED: &str = "dependency_changed";
/// `verify_certificate` result: dependency freshness could not be checked.
pub const CERTIFICATE_DEPENDENCY_UNCHECKED: &str = "dependency_unchecked";
/// `verify_certificate` result: Lean translator metadata is no longer current.
pub const CERTIFICATE_STALE_TRANSLATOR: &str = "stale_translator";
/// `verify_certificate` result: certificate evidence matches current source.
pub const CERTIFICATE_PROVEN: &str = "proven";
/// `verify_certificate` result: source matches, but its body was not checked.
pub const CERTIFICATE_TRUSTED: &str = "trusted";
/// `verify_certificate` result: current source matches, but evidence did not prove it.
pub const CERTIFICATE_UNPROVEN: &str = "unproven";
/// `verify_certificate` result: Lean axiom audit rejected the evidence.
pub const CERTIFICATE_AXIOM_REJECTED: &str = "axiom_rejected";
/// `verify_certificate` result: the certificate atom is not in current source.
pub const CERTIFICATE_MISSING: &str = "missing";

/// `LeanResultMetadata.status`: the Lean bridge discharged the obligation.
///
/// This is the mumei-lean-side result status (distinct from the
/// certificate-level `z3_check_result`/`status` fields above), even though
/// it shares the `"lean_verified"` spelling with [`Z3_LEAN_VERIFIED`].
pub const LEAN_STATUS_VERIFIED: &str = "lean_verified";

/// `acceptance_path`: atom obligations were freshly proven by Z3 in this run.
pub const ACCEPTANCE_FRESH_Z3: &str = "fresh_z3";
/// `acceptance_path`: atom obligations were freshly discharged by Lean in this run.
pub const ACCEPTANCE_FRESH_LEAN: &str = "fresh_lean";
/// `acceptance_path`: atom verdict was reused from the project verification cache.
pub const ACCEPTANCE_PROJECT_CACHE: &str = "project_cache";
/// `acceptance_path`: atom verdict was reused from the shared local proof store.
pub const ACCEPTANCE_PROOF_STORE: &str = "proof_store";
/// `acceptance_path`: atom was accepted via an imported proof certificate.
pub const ACCEPTANCE_IMPORT: &str = "import";
/// `acceptance_path`: atom body proof was omitted by a `trusted atom` declaration.
pub const ACCEPTANCE_TRUSTED: &str = "trusted";
/// `acceptance_path`: atom was accepted with one or more `requires assume:` / `ensures assume:` clauses.
pub const ACCEPTANCE_ASSUMED: &str = "assumed";
/// `acceptance_path`: atom was not accepted as proven or trusted.
pub const ACCEPTANCE_NOT_ACCEPTED: &str = "not_accepted";

/// All accepted `acceptance_path` values, in schema order.
pub const ACCEPTANCE_PATHS: [&str; 8] = [
    ACCEPTANCE_FRESH_Z3,
    ACCEPTANCE_FRESH_LEAN,
    ACCEPTANCE_PROJECT_CACHE,
    ACCEPTANCE_PROOF_STORE,
    ACCEPTANCE_IMPORT,
    ACCEPTANCE_TRUSTED,
    ACCEPTANCE_ASSUMED,
    ACCEPTANCE_NOT_ACCEPTED,
];

/// Returns true iff `value` is a schema-valid `z3_check_result`.
pub fn is_valid_z3_check_result(value: &str) -> bool {
    Z3_CHECK_RESULTS.contains(&value)
}

/// Returns true iff `value` is a schema-valid per-atom verification `status`.
pub fn is_valid_verification_status(value: &str) -> bool {
    VERIFICATION_STATUSES.contains(&value)
}

/// Validates that a `(z3_check_result, status)` pair is semantically coherent
/// for certificate minting (for example, `sat` cannot be paired with `verified`).
pub fn is_valid_verdict_pair(z3_check_result: &str, verification_status: &str) -> bool {
    if !is_valid_z3_check_result(z3_check_result)
        || !is_valid_verification_status(verification_status)
    {
        return false;
    }
    match verification_status {
        VERIFIED => matches!(z3_check_result, Z3_UNSAT | Z3_LEAN_VERIFIED),
        TRUSTED => z3_check_result == Z3_SKIPPED,
        FAILED => matches!(
            z3_check_result,
            Z3_SAT
                | Z3_SPURIOUS_CANDIDATE
                | Z3_TIMEOUT
                | Z3_RESOURCE_LIMIT
                | Z3_UNKNOWN
                | Z3_SKIPPED
        ),
        SKIPPED => z3_check_result == Z3_SKIPPED,
        ESCALATION_CANDIDATE => matches!(
            z3_check_result,
            Z3_SKIPPED
                | Z3_UNKNOWN
                | Z3_TIMEOUT
                | Z3_RESOURCE_LIMIT
                | Z3_UNSAT
                | Z3_SAT
                | Z3_SPURIOUS_CANDIDATE
        ),
        UNKNOWN => matches!(z3_check_result, Z3_UNKNOWN | Z3_TIMEOUT | Z3_RESOURCE_LIMIT),
        UNVERIFIABLE => matches!(z3_check_result, Z3_SKIPPED | Z3_UNKNOWN),
        _ => false,
    }
}
