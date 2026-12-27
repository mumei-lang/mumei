//! Typed acceptance permits and certificate minting authority (Issue #2073).
//!
//! Accepting an atom without re-running the solver in the current invocation
//! (project cache hit, shared proof-store hit, imported certificate, trusted
//! declaration, or assumed clause) must pass through a narrow, typed boundary
//! rather than scattered boolean flags or raw string pairs.
//!
//! Every [`AcceptancePermit`] and [`CertificateMintAuthority`] has private
//! fields and intentionally omits `Deserialize`, so code outside this module
//! cannot forge a permit or bypass [`ReusePolicy`] checks.
//!
//! Design decision (deferred from #2061): [`ReusePolicy`] governs *reuse*
//! paths (`project_cache`, `proof_store`, `import`, `lean_reuse`) separately
//! from source-level trust declarations (`trusted atom`, `requires/ensures
//! assume:`). Turning off reuse (`ReusePolicy::no_reuse()`) forbids reusing
//! prior artifacts while keeping source-declared trust boundaries explicit and
//! separately classified as [`AcceptancePath::Trusted`] / [`AcceptancePath::Assumed`].

use super::generation::generate_certificate_with_reconstruction_losses;
use super::models::{
    AtomCertificate, HarnessCertificateMetadata, LeanResultMetadata, ProofCertificate,
    VerificationReuse,
};
use super::status;
use super::validation::refresh_certificate_integrity;
use crate::parser::{Atom, ClauseTrustMode, TrustLevel};
use crate::reconstruction_loss::ReconstructionLoss;
use crate::verification::{self, ModuleEnv};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// Per-atom acceptance path recorded in proof certificates and Claim Books.
///
/// Matches the eight acceptance routes inventoried in #2061 and the schema
/// enum in `schema/proof-cert.schema.json`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AcceptancePath {
    FreshZ3,
    FreshLean,
    ProjectCache,
    ProofStore,
    Import,
    Trusted,
    Assumed,
    NotAccepted,
}

impl AcceptancePath {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FreshZ3 => status::ACCEPTANCE_FRESH_Z3,
            Self::FreshLean => status::ACCEPTANCE_FRESH_LEAN,
            Self::ProjectCache => status::ACCEPTANCE_PROJECT_CACHE,
            Self::ProofStore => status::ACCEPTANCE_PROOF_STORE,
            Self::Import => status::ACCEPTANCE_IMPORT,
            Self::Trusted => status::ACCEPTANCE_TRUSTED,
            Self::Assumed => status::ACCEPTANCE_ASSUMED,
            Self::NotAccepted => status::ACCEPTANCE_NOT_ACCEPTED,
        }
    }

    /// True when the verdict came from reusing a prior artifact rather than
    /// checking the atom freshly in this invocation.
    pub const fn is_reuse(self) -> bool {
        matches!(self, Self::ProjectCache | Self::ProofStore | Self::Import)
    }

    /// True when the atom was accepted (proven, reused, trusted, or assumed).
    pub const fn is_accepted(self) -> bool {
        !matches!(self, Self::NotAccepted)
    }

    /// Derives the effective acceptance path from an [`AtomCertificate`].
    ///
    /// Returns the explicit `acceptance_path` when present; otherwise derives
    /// it deterministically from legacy fields (`reused_from_store`,
    /// `verification_reuse`, `status`, `assumed_clauses`, `z3_check_result`).
    pub fn from_atom_certificate(atom: &AtomCertificate) -> Self {
        if let Some(path) = atom.acceptance_path {
            return path;
        }
        Self::derive_from_legacy_fields(atom)
    }

    /// Derives the acceptance path solely from legacy certificate fields.
    pub fn derive_from_legacy_fields(atom: &AtomCertificate) -> Self {
        if atom.reused_from_store {
            return Self::ProofStore;
        }
        if let Some(reuse) = atom.verification_reuse {
            return match reuse {
                VerificationReuse::ProjectCache => Self::ProjectCache,
                VerificationReuse::Import => Self::Import,
            };
        }
        if atom.status == status::TRUSTED {
            return Self::Trusted;
        }
        if atom.status == status::VERIFIED {
            if !atom.assumed_clauses.is_empty() {
                return Self::Assumed;
            }
            if atom.z3_check_result == status::Z3_LEAN_VERIFIED {
                return Self::FreshLean;
            }
            return Self::FreshZ3;
        }
        Self::NotAccepted
    }
}

impl fmt::Display for AcceptancePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Policy controlling which non-fresh reuse paths may mint an [`AcceptancePermit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReusePolicy {
    pub allow_project_cache: bool,
    pub allow_proof_store: bool,
    pub allow_import: bool,
    pub allow_lean_reuse: bool,
}

impl ReusePolicy {
    pub const fn new(
        allow_project_cache: bool,
        allow_proof_store: bool,
        allow_import: bool,
        allow_lean_reuse: bool,
    ) -> Self {
        Self {
            allow_project_cache,
            allow_proof_store,
            allow_import,
            allow_lean_reuse,
        }
    }

    /// Prohibits every reuse path (`--no-cache` / no-reuse mode).
    pub const fn no_reuse() -> Self {
        Self {
            allow_project_cache: false,
            allow_proof_store: false,
            allow_import: false,
            allow_lean_reuse: false,
        }
    }

    /// Allows every reuse path.
    pub const fn allow_all() -> Self {
        Self {
            allow_project_cache: true,
            allow_proof_store: true,
            allow_import: true,
            allow_lean_reuse: true,
        }
    }

    /// Returns true iff `path` is permitted under this policy.
    pub const fn allows(&self, path: AcceptancePath, is_lean_verified: bool) -> bool {
        match path {
            AcceptancePath::ProjectCache => self.allow_project_cache,
            AcceptancePath::ProofStore => self.allow_proof_store,
            AcceptancePath::Import => {
                self.allow_import && (!is_lean_verified || self.allow_lean_reuse)
            }
            AcceptancePath::FreshZ3
            | AcceptancePath::FreshLean
            | AcceptancePath::Trusted
            | AcceptancePath::Assumed
            | AcceptancePath::NotAccepted => true,
        }
    }
}

/// Error returned when an acceptance permit or certificate mint violates
/// authority or reuse-policy invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityError {
    ReuseDisallowed {
        atom: String,
        path: AcceptancePath,
    },
    InvalidVerdictForPath {
        atom: String,
        path: AcceptancePath,
        z3_check_result: String,
        status: String,
    },
    MissingTrustedDeclaration {
        atom: String,
    },
    MissingAssumedClauses {
        atom: String,
    },
    AssumedClausesRequireAssumedPath {
        atom: String,
    },
    MissingLeanMetadata {
        atom: String,
    },
    MissingPermit {
        atom: String,
    },
    PermitAtomMismatch {
        expected: String,
        permit_atom: String,
    },
    InconsistentCertificateField {
        atom: String,
        detail: String,
    },
}

impl fmt::Display for AuthorityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReuseDisallowed { atom, path } => {
                write!(
                    f,
                    "acceptance path '{path}' is disallowed for atom '{atom}' under the active reuse policy"
                )
            }
            Self::InvalidVerdictForPath {
                atom,
                path,
                z3_check_result,
                status,
            } => write!(
                f,
                "invalid verdict ({z3_check_result}, {status}) for atom '{atom}' on acceptance path '{path}'"
            ),
            Self::MissingTrustedDeclaration { atom } => write!(
                f,
                "trusted acceptance permit requires `trusted atom` declaration for '{atom}'"
            ),
            Self::MissingAssumedClauses { atom } => write!(
                f,
                "assumed acceptance permit requires at least one assumed clause for '{atom}'"
            ),
            Self::AssumedClausesRequireAssumedPath { atom } => write!(
                f,
                "atom '{atom}' declares assumed clauses and cannot be minted as fresh_z3"
            ),
            Self::MissingLeanMetadata { atom } => write!(
                f,
                "fresh_lean acceptance permit requires verified Lean metadata with a theorem name for '{atom}'"
            ),
            Self::MissingPermit { atom } => {
                write!(f, "no acceptance permit supplied for atom '{atom}'")
            }
            Self::PermitAtomMismatch {
                expected,
                permit_atom,
            } => write!(
                f,
                "acceptance permit for '{permit_atom}' cannot be applied to atom '{expected}'"
            ),
            Self::InconsistentCertificateField { atom, detail } => {
                write!(f, "inconsistent certificate authority for '{atom}': {detail}")
            }
        }
    }
}

impl std::error::Error for AuthorityError {}

fn has_assumed_clauses(atom: &Atom) -> bool {
    atom.clause_modes
        .iter()
        .any(|mode| mode.mode == ClauseTrustMode::Assume)
}

fn normalize_z3_result_for_check(z3_result: &str) -> &str {
    if z3_result == verification::COVER_SOLVER_UNKNOWN {
        status::Z3_UNKNOWN
    } else if matches!(
        z3_result,
        verification::TEMPORAL_MERGE_BUDGET_EXCEEDED | verification::TEMPORAL_STATE_LIMIT_EXCEEDED
    ) {
        status::Z3_SKIPPED
    } else {
        z3_result
    }
}

/// Typed capability witnessing that an atom's verdict was produced through an
/// authorized acceptance path.
///
/// Fields are private and `Deserialize` is intentionally not implemented so
/// external modules cannot forge an `AcceptancePermit`.
///
/// ```compile_fail
/// use mumei_core::proof_cert::{AcceptancePath, AcceptancePermit};
/// let _forged = AcceptancePermit {
///     atom_name: "a".to_string(),
///     path: AcceptancePath::FreshZ3,
///     z3_check_result: "unsat".to_string(),
///     status: "verified".to_string(),
///     reused_from_store: false,
///     verification_reuse: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptancePermit {
    atom_name: String,
    path: AcceptancePath,
    z3_check_result: String,
    status: String,
    reused_from_store: bool,
    verification_reuse: Option<VerificationReuse>,
}

impl AcceptancePermit {
    pub fn atom_name(&self) -> &str {
        &self.atom_name
    }

    pub const fn path(&self) -> AcceptancePath {
        self.path
    }

    pub fn z3_check_result(&self) -> &str {
        &self.z3_check_result
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub const fn reused_from_store(&self) -> bool {
        self.reused_from_store
    }

    pub const fn verification_reuse(&self) -> Option<VerificationReuse> {
        self.verification_reuse
    }

    /// Mint a permit for an atom freshly proven by Z3 in this run.
    pub fn fresh_z3(
        atom_name: impl Into<String>,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        if verification_status != status::VERIFIED || z3_check_result != status::Z3_UNSAT {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom_name,
                path: AcceptancePath::FreshZ3,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::FreshZ3,
            z3_check_result,
            status: verification_status,
            reused_from_store: false,
            verification_reuse: None,
        })
    }

    /// Mint a permit for an atom freshly discharged by the Lean bridge in this run.
    pub fn fresh_lean(
        atom_name: impl Into<String>,
        metadata: &LeanResultMetadata,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        if metadata.status != status::LEAN_STATUS_VERIFIED
            || metadata.theorem_name.trim().is_empty()
        {
            return Err(AuthorityError::MissingLeanMetadata { atom: atom_name });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::FreshLean,
            z3_check_result: status::Z3_LEAN_VERIFIED.to_string(),
            status: status::VERIFIED.to_string(),
            reused_from_store: false,
            verification_reuse: None,
        })
    }

    /// Mint a permit for a project verification cache hit.
    pub fn project_cache(
        atom_name: impl Into<String>,
        policy: &ReusePolicy,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        if !policy.allow_project_cache {
            return Err(AuthorityError::ReuseDisallowed {
                atom: atom_name,
                path: AcceptancePath::ProjectCache,
            });
        }
        let valid = matches!(
            (z3_check_result.as_str(), verification_status.as_str()),
            (status::Z3_UNSAT, status::VERIFIED)
                | (status::Z3_UNSAT, status::ESCALATION_CANDIDATE)
                | (status::Z3_SKIPPED, status::TRUSTED)
        );
        if !valid {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom_name,
                path: AcceptancePath::ProjectCache,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::ProjectCache,
            z3_check_result,
            status: verification_status,
            reused_from_store: false,
            verification_reuse: Some(VerificationReuse::ProjectCache),
        })
    }

    /// Mint a permit for a shared local proof-store hit.
    pub fn proof_store(
        atom_name: impl Into<String>,
        policy: &ReusePolicy,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        if !policy.allow_proof_store {
            return Err(AuthorityError::ReuseDisallowed {
                atom: atom_name,
                path: AcceptancePath::ProofStore,
            });
        }
        let valid = matches!(
            (z3_check_result.as_str(), verification_status.as_str()),
            (status::Z3_UNSAT, status::VERIFIED) | (status::Z3_UNSAT, status::ESCALATION_CANDIDATE)
        );
        if !valid {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom_name,
                path: AcceptancePath::ProofStore,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::ProofStore,
            z3_check_result,
            status: verification_status,
            reused_from_store: true,
            verification_reuse: None,
        })
    }

    /// Mint a permit for an atom accepted via an imported proof certificate.
    pub fn imported(
        atom_name: impl Into<String>,
        policy: &ReusePolicy,
        is_lean_verified: bool,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        if !policy.allows(AcceptancePath::Import, is_lean_verified) {
            return Err(AuthorityError::ReuseDisallowed {
                atom: atom_name,
                path: AcceptancePath::Import,
            });
        }
        let valid = matches!(
            (z3_check_result.as_str(), verification_status.as_str()),
            (status::Z3_SKIPPED, status::SKIPPED)
                | (status::Z3_SKIPPED, status::TRUSTED)
                | (status::Z3_SKIPPED, status::ESCALATION_CANDIDATE)
                | (status::Z3_UNSAT, status::VERIFIED)
                | (status::Z3_LEAN_VERIFIED, status::VERIFIED)
        );
        if !valid {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom_name,
                path: AcceptancePath::Import,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::Import,
            z3_check_result,
            status: verification_status,
            reused_from_store: false,
            verification_reuse: Some(VerificationReuse::Import),
        })
    }

    /// Mint a permit for a `trusted atom` whose body proof was omitted by declaration.
    pub fn trusted_atom(atom: &Atom) -> Result<Self, AuthorityError> {
        if atom.trust_level != TrustLevel::Trusted {
            return Err(AuthorityError::MissingTrustedDeclaration {
                atom: atom.name.clone(),
            });
        }
        Ok(Self {
            atom_name: atom.name.clone(),
            path: AcceptancePath::Trusted,
            z3_check_result: status::Z3_SKIPPED.to_string(),
            status: status::TRUSTED.to_string(),
            reused_from_store: false,
            verification_reuse: None,
        })
    }

    /// Mint a permit for an atom accepted with one or more `requires assume:` /
    /// `ensures assume:` clauses.
    pub fn assumed_clauses(
        atom: &Atom,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        if !has_assumed_clauses(atom) {
            return Err(AuthorityError::MissingAssumedClauses {
                atom: atom.name.clone(),
            });
        }
        if verification_status != status::VERIFIED
            || !matches!(
                z3_check_result.as_str(),
                status::Z3_UNSAT | status::Z3_LEAN_VERIFIED
            )
        {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom.name.clone(),
                path: AcceptancePath::Assumed,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name: atom.name.clone(),
            path: AcceptancePath::Assumed,
            z3_check_result,
            status: verification_status,
            reused_from_store: false,
            verification_reuse: None,
        })
    }

    /// Mint a permit for an atom that was not accepted (failed, unknown, skipped,
    /// escalation_candidate, or unverifiable).
    pub fn not_accepted(
        atom_name: impl Into<String>,
        z3_check_result: impl Into<String>,
        verification_status: impl Into<String>,
    ) -> Result<Self, AuthorityError> {
        let atom_name = atom_name.into();
        let z3_check_result = z3_check_result.into();
        let verification_status = verification_status.into();
        let normalized_z3 = normalize_z3_result_for_check(&z3_check_result);
        if matches!(
            verification_status.as_str(),
            status::VERIFIED | status::TRUSTED
        ) || !status::is_valid_verdict_pair(normalized_z3, &verification_status)
        {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom_name,
                path: AcceptancePath::NotAccepted,
                z3_check_result,
                status: verification_status,
            });
        }
        Ok(Self {
            atom_name,
            path: AcceptancePath::NotAccepted,
            z3_check_result,
            status: verification_status,
            reused_from_store: false,
            verification_reuse: None,
        })
    }

    /// Classify an atom's verification outcome into a typed [`AcceptancePermit`]
    /// under `policy`.
    pub fn from_verification_outcome(
        atom: &Atom,
        z3_check_result: &str,
        verification_status: &str,
        reused_from_store: bool,
        verification_reuse: Option<VerificationReuse>,
        policy: &ReusePolicy,
    ) -> Result<Self, AuthorityError> {
        if reused_from_store && verification_reuse.is_some() {
            return Err(AuthorityError::InconsistentCertificateField {
                atom: atom.name.clone(),
                detail: "reused_from_store and verification_reuse cannot both be set".to_string(),
            });
        }
        if reused_from_store {
            return Self::proof_store(&atom.name, policy, z3_check_result, verification_status);
        }
        if let Some(reuse) = verification_reuse {
            return match reuse {
                VerificationReuse::ProjectCache => {
                    Self::project_cache(&atom.name, policy, z3_check_result, verification_status)
                }
                VerificationReuse::Import => Self::imported(
                    &atom.name,
                    policy,
                    z3_check_result == status::Z3_LEAN_VERIFIED,
                    z3_check_result,
                    verification_status,
                ),
            };
        }
        if verification_status == status::TRUSTED {
            return Self::trusted_atom(atom);
        }
        if verification_status == status::VERIFIED {
            if has_assumed_clauses(atom) {
                return Self::assumed_clauses(atom, z3_check_result, verification_status);
            }
            if z3_check_result == status::Z3_UNSAT {
                return Self::fresh_z3(&atom.name, z3_check_result, verification_status);
            }
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom.name.clone(),
                path: AcceptancePath::FreshZ3,
                z3_check_result: z3_check_result.to_string(),
                status: verification_status.to_string(),
            });
        }
        Self::not_accepted(&atom.name, z3_check_result, verification_status)
    }
}

/// Narrow certificate-minting authority bound to a [`ReusePolicy`].
///
/// The private `_sealed` field prevents construction outside this module.
///
/// ```compile_fail
/// use mumei_core::proof_cert::{CertificateMintAuthority, ReusePolicy};
/// let _forged = CertificateMintAuthority {
///     policy: ReusePolicy::allow_all(),
///     _sealed: (),
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CertificateMintAuthority {
    policy: ReusePolicy,
    _sealed: (),
}

impl CertificateMintAuthority {
    pub const fn for_policy(policy: ReusePolicy) -> Self {
        Self {
            policy,
            _sealed: (),
        }
    }

    pub const fn policy(&self) -> ReusePolicy {
        self.policy
    }

    /// Mints a [`ProofCertificate`] only after verifying that every atom has a
    /// matching [`AcceptancePermit`] allowed by this authority's [`ReusePolicy`].
    #[allow(clippy::too_many_arguments)]
    pub fn mint_certificate(
        &self,
        file: &str,
        atoms: &[&Atom],
        permits: &HashMap<String, AcceptancePermit>,
        module_env: &ModuleEnv,
        package_name: Option<&str>,
        package_version: Option<&str>,
        harness_metadata: Option<HarnessCertificateMetadata>,
        reconstruction_losses: Option<&HashMap<String, ReconstructionLoss>>,
    ) -> Result<ProofCertificate, AuthorityError> {
        let mut results: HashMap<String, (String, String)> = HashMap::with_capacity(atoms.len());
        for atom in atoms {
            let permit = permits
                .get(&atom.name)
                .ok_or_else(|| AuthorityError::MissingPermit {
                    atom: atom.name.clone(),
                })?;
            if permit.atom_name() != atom.name {
                return Err(AuthorityError::PermitAtomMismatch {
                    expected: atom.name.clone(),
                    permit_atom: permit.atom_name().to_string(),
                });
            }
            let is_lean = permit.z3_check_result() == status::Z3_LEAN_VERIFIED;
            if !self.policy.allows(permit.path(), is_lean) {
                return Err(AuthorityError::ReuseDisallowed {
                    atom: atom.name.clone(),
                    path: permit.path(),
                });
            }
            match permit.path() {
                AcceptancePath::Trusted if atom.trust_level != TrustLevel::Trusted => {
                    return Err(AuthorityError::MissingTrustedDeclaration {
                        atom: atom.name.clone(),
                    });
                }
                AcceptancePath::Assumed if !has_assumed_clauses(atom) => {
                    return Err(AuthorityError::MissingAssumedClauses {
                        atom: atom.name.clone(),
                    });
                }
                AcceptancePath::FreshZ3 | AcceptancePath::FreshLean
                    if has_assumed_clauses(atom) =>
                {
                    return Err(AuthorityError::AssumedClausesRequireAssumedPath {
                        atom: atom.name.clone(),
                    });
                }
                _ => {}
            }
            results.insert(
                atom.name.clone(),
                (
                    permit.z3_check_result().to_string(),
                    permit.status().to_string(),
                ),
            );
        }

        let mut cert = generate_certificate_with_reconstruction_losses(
            file,
            atoms,
            &results,
            module_env,
            package_name,
            package_version,
            harness_metadata,
            reconstruction_losses,
        );
        for atom_cert in &mut cert.atoms {
            if let Some(permit) = permits.get(&atom_cert.name) {
                atom_cert.acceptance_path = Some(permit.path());
                atom_cert.reused_from_store = permit.reused_from_store();
                atom_cert.verification_reuse = permit.verification_reuse();
            }
        }
        refresh_certificate_integrity(&mut cert);
        Ok(cert)
    }
}

/// Validates that an existing or loaded [`ProofCertificate`] satisfies
/// verdict/status coherence, `acceptance_path` consistency, and `policy`.
pub fn validate_certificate_authority(
    cert: &ProofCertificate,
    policy: &ReusePolicy,
) -> Result<(), AuthorityError> {
    for atom in &cert.atoms {
        if !status::is_valid_verdict_pair(&atom.z3_check_result, &atom.status) {
            return Err(AuthorityError::InvalidVerdictForPath {
                atom: atom.name.clone(),
                path: AcceptancePath::from_atom_certificate(atom),
                z3_check_result: atom.z3_check_result.clone(),
                status: atom.status.clone(),
            });
        }
        if atom.reused_from_store && atom.verification_reuse.is_some() {
            return Err(AuthorityError::InconsistentCertificateField {
                atom: atom.name.clone(),
                detail: "reused_from_store and verification_reuse cannot both be set".to_string(),
            });
        }
        let derived = AcceptancePath::derive_from_legacy_fields(atom);
        let effective = match atom.acceptance_path {
            Some(declared) => {
                if declared != derived {
                    return Err(AuthorityError::InconsistentCertificateField {
                        atom: atom.name.clone(),
                        detail: format!(
                            "declared acceptance_path '{declared}' disagrees with certificate fields ('{derived}')"
                        ),
                    });
                }
                declared
            }
            None => derived,
        };
        let is_lean = atom.z3_check_result == status::Z3_LEAN_VERIFIED;
        if !policy.allows(effective, is_lean) {
            return Err(AuthorityError::ReuseDisallowed {
                atom: atom.name.clone(),
                path: effective,
            });
        }
    }
    Ok(())
}
