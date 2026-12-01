//! Escalation backend registry (Wave 5 step 2).
//!
//! The escalation export/import path is backend-agnostic: every prover the
//! host can escalate to is described by a static [`EscalationBackend`]
//! descriptor, and the driver in the binary iterates the registered backends
//! instead of naming any one of them. The Lean lane is the first — and
//! currently only — registered backend; its behavior is unchanged.
//!
//! Contract invariants (see `docs/VERIFIER_PLUGIN_CONTRACT.md`):
//! - backends communicate by evidence files, never in-process calls;
//! - verdict-changing evidence must survive the backend's freshness pins and
//!   the audit hook before it is applied;
//! - the trusted base grows only when a new *checker* is added, never when a
//!   new prover is — registering a backend here does not trust it.

use crate::verification::{LEAN_BRIDGE_LEMMA_HASH, LEAN_TRANSLATOR_VERSION};

/// Evidence class of a backend's positive output, per the verifier plugin
/// contract. Class K artifacts are kernel-checked proof objects; class C are
/// decision-procedure proof formats (no backend registered yet); class O
/// evidence never changes verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceClass {
    KernelChecked,
    DecisionProcedureProof,
    SearchOracle,
}

/// Static description of one escalation backend. Everything the generic
/// driver needs to discover, invoke, freshness-check and audit the backend's
/// evidence lives here; nothing else in the host names the backend.
pub struct EscalationBackend {
    /// Stable backend identifier, used in backend-keyed evidence fields.
    pub id: &'static str,
    /// Evidence class of the backend's positive output.
    pub evidence_class: EvidenceClass,
    /// Environment variable overriding the backend repo/script location.
    pub discovery_env_var: &'static str,
    /// Sibling-directory name probed when the env var is unset.
    pub discovery_sibling_dir: &'static str,
    /// Script path inside the backend repository.
    pub bridge_script_relpath: &'static str,
    /// Interpreter the bridge script is invoked with.
    pub interpreter: &'static str,
    /// Current translator version pin: evidence produced by any other
    /// translator version is stale and must not be applied.
    pub translator_version: &'static str,
    /// Current bridge-lemma/evidence-schema hash pin, same staleness rule.
    pub bridge_lemma_hash: &'static str,
    /// Verdict marker written to `z3_check_result` when evidence is applied.
    pub verdict_marker: &'static str,
}

/// The Lean backend: proof terms re-checked by the Lean kernel (class K).
pub static LEAN_BACKEND: EscalationBackend = EscalationBackend {
    id: "lean",
    evidence_class: EvidenceClass::KernelChecked,
    discovery_env_var: "MUMEI_LEAN_PATH",
    discovery_sibling_dir: "mumei-lean",
    bridge_script_relpath: "scripts/bridge.py",
    interpreter: "python3",
    translator_version: LEAN_TRANSLATOR_VERSION,
    bridge_lemma_hash: LEAN_BRIDGE_LEMMA_HASH,
    verdict_marker: "lean_verified",
};

/// Every registered escalation backend, in the order the driver attempts
/// them. Step 2 keeps exactly one entry; the registry is the seam a second
/// backend plugs into without touching the generic path.
pub fn escalation_backends() -> &'static [EscalationBackend] {
    std::slice::from_ref(&LEAN_BACKEND)
}

/// Look up a backend by id.
pub fn escalation_backend(id: &str) -> Option<&'static EscalationBackend> {
    escalation_backends()
        .iter()
        .find(|backend| backend.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lean_backend_is_registered_and_current() {
        let lean = escalation_backend("lean").expect("lean backend registered");
        assert_eq!(lean.evidence_class, EvidenceClass::KernelChecked);
        assert_eq!(lean.translator_version, LEAN_TRANSLATOR_VERSION);
        assert_eq!(lean.bridge_lemma_hash, LEAN_BRIDGE_LEMMA_HASH);
        assert_eq!(lean.verdict_marker, "lean_verified");
        assert_eq!(escalation_backends().len(), 1);
    }
}
