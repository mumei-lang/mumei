use mumei_core::claimbook;
use mumei_core::parser::{Atom, ClauseKind, ClauseMode, ClauseTrustMode, Span, TrustLevel};
use mumei_core::proof_cert::{
    self, check_certificate_hash, status, validate_certificate_authority, AcceptancePath,
    AcceptancePermit, AuthorityError, CertificateHashCheck, CertificateMintAuthority,
    LeanResultMetadata, ReusePolicy, VerificationReuse,
};
use mumei_core::verification::ModuleEnv;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

fn make_atom(name: &str, trust_level: TrustLevel, assumed: bool) -> Atom {
    let clause_modes = if assumed {
        vec![ClauseMode {
            kind: ClauseKind::Requires,
            mode: ClauseTrustMode::Assume,
            clause: "x > 0".to_string(),
        }]
    } else {
        Vec::new()
    };
    Atom {
        name: name.to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![],
        trace_id: None,
        spec_metadata: HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes,
        covers: Vec::new(),
        requires: if assumed {
            "x > 0".to_string()
        } else {
            "true".to_string()
        },
        forall_constraints: vec![],
        ensures: "result >= 0".to_string(),
        body_expr: "1".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::new("authority_test.mm", 0, 0, 0),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    }
}

#[test]
fn no_reuse_policy_rejects_every_reuse_permit_constructor() {
    let policy = ReusePolicy::no_reuse();

    assert_eq!(
        AcceptancePermit::project_cache("a", &policy, status::Z3_UNSAT, status::VERIFIED),
        Err(AuthorityError::ReuseDisallowed {
            atom: "a".to_string(),
            path: AcceptancePath::ProjectCache,
        })
    );
    assert_eq!(
        AcceptancePermit::proof_store("a", &policy, status::Z3_UNSAT, status::VERIFIED),
        Err(AuthorityError::ReuseDisallowed {
            atom: "a".to_string(),
            path: AcceptancePath::ProofStore,
        })
    );
    assert_eq!(
        AcceptancePermit::imported("a", &policy, false, status::Z3_SKIPPED, status::SKIPPED),
        Err(AuthorityError::ReuseDisallowed {
            atom: "a".to_string(),
            path: AcceptancePath::Import,
        })
    );
    assert_eq!(
        AcceptancePermit::imported(
            "a",
            &policy,
            true,
            status::Z3_LEAN_VERIFIED,
            status::VERIFIED
        ),
        Err(AuthorityError::ReuseDisallowed {
            atom: "a".to_string(),
            path: AcceptancePath::Import,
        })
    );

    // Import allowed, but Lean reuse disallowed: Z3 import passes, Lean import rejected.
    let z3_import_only = ReusePolicy::new(false, false, true, false);
    assert!(AcceptancePermit::imported(
        "a",
        &z3_import_only,
        false,
        status::Z3_SKIPPED,
        status::SKIPPED
    )
    .is_ok());
    assert_eq!(
        AcceptancePermit::imported(
            "a",
            &z3_import_only,
            true,
            status::Z3_LEAN_VERIFIED,
            status::VERIFIED
        ),
        Err(AuthorityError::ReuseDisallowed {
            atom: "a".to_string(),
            path: AcceptancePath::Import,
        })
    );
}

#[test]
fn mint_authority_rejects_cross_policy_smuggled_reuse_permits() {
    let atom = make_atom("cached_atom", TrustLevel::Verified, false);
    let mut env = ModuleEnv::new();
    env.register_atom(&atom);

    let permissive = ReusePolicy::allow_all();
    let no_reuse_authority = CertificateMintAuthority::for_policy(ReusePolicy::no_reuse());

    for (label, permit) in [
        (
            "project_cache",
            AcceptancePermit::project_cache(
                "cached_atom",
                &permissive,
                status::Z3_UNSAT,
                status::VERIFIED,
            )
            .expect("permissive project_cache permit"),
        ),
        (
            "proof_store",
            AcceptancePermit::proof_store(
                "cached_atom",
                &permissive,
                status::Z3_UNSAT,
                status::VERIFIED,
            )
            .expect("permissive proof_store permit"),
        ),
        (
            "import",
            AcceptancePermit::imported(
                "cached_atom",
                &permissive,
                false,
                status::Z3_SKIPPED,
                status::SKIPPED,
            )
            .expect("permissive import permit"),
        ),
    ] {
        let permits = HashMap::from([("cached_atom".to_string(), permit)]);
        let err = no_reuse_authority
            .mint_certificate(
                "authority_test.mm",
                &[&atom],
                &permits,
                &env,
                None,
                None,
                None,
                None,
            )
            .expect_err(&format!("{label} permit must be rejected under no_reuse"));
        assert!(
            matches!(err, AuthorityError::ReuseDisallowed { .. }),
            "expected ReuseDisallowed for {label}, got {err:?}"
        );
    }
}

#[test]
fn permit_constructors_reject_incoherent_verdicts_and_missing_declarations() {
    let plain_atom = make_atom("plain", TrustLevel::Verified, false);
    let trusted_atom = make_atom("ext", TrustLevel::Trusted, false);
    let assumed_atom = make_atom("with_assume", TrustLevel::Verified, true);

    assert!(matches!(
        AcceptancePermit::fresh_z3("plain", status::Z3_SAT, status::VERIFIED),
        Err(AuthorityError::InvalidVerdictForPath { .. })
    ));
    assert!(matches!(
        AcceptancePermit::fresh_z3("plain", status::Z3_LEAN_VERIFIED, status::VERIFIED),
        Err(AuthorityError::InvalidVerdictForPath { .. })
    ));
    assert!(matches!(
        AcceptancePermit::fresh_lean(
            "plain",
            &LeanResultMetadata {
                status: "failed".to_string(),
                theorem_name: "t".to_string(),
                ..Default::default()
            }
        ),
        Err(AuthorityError::MissingLeanMetadata { .. })
    ));
    assert!(matches!(
        AcceptancePermit::fresh_lean(
            "plain",
            &LeanResultMetadata {
                status: status::LEAN_STATUS_VERIFIED.to_string(),
                theorem_name: "   ".to_string(),
                ..Default::default()
            }
        ),
        Err(AuthorityError::MissingLeanMetadata { .. })
    ));
    assert_eq!(
        AcceptancePermit::trusted_atom(&plain_atom),
        Err(AuthorityError::MissingTrustedDeclaration {
            atom: "plain".to_string()
        })
    );
    assert!(AcceptancePermit::trusted_atom(&trusted_atom).is_ok());
    assert_eq!(
        AcceptancePermit::assumed_clauses(&plain_atom, status::Z3_UNSAT, status::VERIFIED),
        Err(AuthorityError::MissingAssumedClauses {
            atom: "plain".to_string()
        })
    );
    assert!(
        AcceptancePermit::assumed_clauses(&assumed_atom, status::Z3_UNSAT, status::VERIFIED)
            .is_ok()
    );
    assert!(matches!(
        AcceptancePermit::not_accepted("plain", status::Z3_UNSAT, status::VERIFIED),
        Err(AuthorityError::InvalidVerdictForPath { .. })
    ));
    assert!(matches!(
        AcceptancePermit::not_accepted("plain", status::Z3_SKIPPED, status::TRUSTED),
        Err(AuthorityError::InvalidVerdictForPath { .. })
    ));
    assert!(AcceptancePermit::not_accepted("plain", status::Z3_SAT, status::FAILED).is_ok());
    assert!(
        AcceptancePermit::not_accepted("plain", status::Z3_SAT, status::ESCALATION_CANDIDATE)
            .is_ok()
    );
    assert!(AcceptancePermit::not_accepted(
        "plain",
        status::Z3_SPURIOUS_CANDIDATE,
        status::ESCALATION_CANDIDATE
    )
    .is_ok());
}

#[test]
fn mint_authority_rejects_missing_swapped_and_misclassified_permits() {
    let plain = make_atom("plain", TrustLevel::Verified, false);
    let assumed = make_atom("assumed", TrustLevel::Verified, true);
    let mut env = ModuleEnv::new();
    env.register_atom(&plain);
    env.register_atom(&assumed);

    let authority = CertificateMintAuthority::for_policy(ReusePolicy::no_reuse());

    // Missing permit
    let err = authority
        .mint_certificate(
            "authority_test.mm",
            &[&plain],
            &HashMap::new(),
            &env,
            None,
            None,
            None,
            None,
        )
        .expect_err("missing permit must fail");
    assert_eq!(
        err,
        AuthorityError::MissingPermit {
            atom: "plain".to_string()
        }
    );

    // Swapped permit (keyed under "plain" but minted for "other")
    let swapped =
        AcceptancePermit::fresh_z3("other", status::Z3_UNSAT, status::VERIFIED).expect("permit");
    let err = authority
        .mint_certificate(
            "authority_test.mm",
            &[&plain],
            &HashMap::from([("plain".to_string(), swapped)]),
            &env,
            None,
            None,
            None,
            None,
        )
        .expect_err("swapped permit must fail");
    assert_eq!(
        err,
        AuthorityError::PermitAtomMismatch {
            expected: "plain".to_string(),
            permit_atom: "other".to_string(),
        }
    );

    // Atom with assumed clauses cannot be minted as FreshZ3 or FreshLean
    let fresh_for_assumed =
        AcceptancePermit::fresh_z3("assumed", status::Z3_UNSAT, status::VERIFIED).expect("permit");
    let err = authority
        .mint_certificate(
            "authority_test.mm",
            &[&assumed],
            &HashMap::from([("assumed".to_string(), fresh_for_assumed)]),
            &env,
            None,
            None,
            None,
            None,
        )
        .expect_err("assumed atom minted as fresh_z3 must fail");
    assert_eq!(
        err,
        AuthorityError::AssumedClausesRequireAssumedPath {
            atom: "assumed".to_string(),
        }
    );

    let fresh_lean_for_assumed = AcceptancePermit::fresh_lean(
        "assumed",
        &LeanResultMetadata {
            status: status::LEAN_STATUS_VERIFIED.to_string(),
            theorem_name: "assumed_thm".to_string(),
            ..Default::default()
        },
    )
    .expect("lean permit");
    let err = authority
        .mint_certificate(
            "authority_test.mm",
            &[&assumed],
            &HashMap::from([("assumed".to_string(), fresh_lean_for_assumed)]),
            &env,
            None,
            None,
            None,
            None,
        )
        .expect_err("assumed atom minted as fresh_lean must fail");
    assert_eq!(
        err,
        AuthorityError::AssumedClausesRequireAssumedPath {
            atom: "assumed".to_string(),
        }
    );

    // Contradictory reuse flags are rejected by from_verification_outcome
    let err = AcceptancePermit::from_verification_outcome(
        &plain,
        status::Z3_UNSAT,
        status::VERIFIED,
        true,
        Some(VerificationReuse::ProjectCache),
        &ReusePolicy::allow_all(),
    )
    .expect_err("contradictory reuse flags must fail");
    assert!(matches!(
        err,
        AuthorityError::InconsistentCertificateField { .. }
    ));
}

#[test]
fn authorized_mint_records_acceptance_paths_and_propagates_to_claimbook() {
    let fresh = make_atom("fresh_atom", TrustLevel::Verified, false);
    let trusted = make_atom("trusted_atom", TrustLevel::Trusted, false);
    let assumed = make_atom("assumed_atom", TrustLevel::Verified, true);
    let cached = make_atom("cached_atom", TrustLevel::Verified, false);
    let stored = make_atom("stored_atom", TrustLevel::Verified, false);
    let imported = make_atom("imported_atom", TrustLevel::Verified, false);
    let failed = make_atom("failed_atom", TrustLevel::Verified, false);
    let lean = make_atom("lean_atom", TrustLevel::Verified, false);

    let all_atoms = [
        &fresh, &trusted, &assumed, &cached, &stored, &imported, &failed, &lean,
    ];
    let mut env = ModuleEnv::new();
    for atom in &all_atoms {
        env.register_atom(atom);
    }

    let policy = ReusePolicy::allow_all();
    let permits = HashMap::from([
        (
            "fresh_atom".to_string(),
            AcceptancePermit::fresh_z3("fresh_atom", status::Z3_UNSAT, status::VERIFIED).unwrap(),
        ),
        (
            "trusted_atom".to_string(),
            AcceptancePermit::trusted_atom(&trusted).unwrap(),
        ),
        (
            "assumed_atom".to_string(),
            AcceptancePermit::assumed_clauses(&assumed, status::Z3_UNSAT, status::VERIFIED)
                .unwrap(),
        ),
        (
            "cached_atom".to_string(),
            AcceptancePermit::project_cache(
                "cached_atom",
                &policy,
                status::Z3_UNSAT,
                status::VERIFIED,
            )
            .unwrap(),
        ),
        (
            "stored_atom".to_string(),
            AcceptancePermit::proof_store(
                "stored_atom",
                &policy,
                status::Z3_UNSAT,
                status::VERIFIED,
            )
            .unwrap(),
        ),
        (
            "imported_atom".to_string(),
            AcceptancePermit::imported(
                "imported_atom",
                &policy,
                false,
                status::Z3_SKIPPED,
                status::SKIPPED,
            )
            .unwrap(),
        ),
        (
            "failed_atom".to_string(),
            AcceptancePermit::not_accepted("failed_atom", status::Z3_SAT, status::FAILED).unwrap(),
        ),
        (
            "lean_atom".to_string(),
            AcceptancePermit::fresh_lean(
                "lean_atom",
                &LeanResultMetadata {
                    status: status::LEAN_STATUS_VERIFIED.to_string(),
                    theorem_name: "lean_atom_correct".to_string(),
                    ..Default::default()
                },
            )
            .unwrap(),
        ),
    ]);

    let authority = CertificateMintAuthority::for_policy(policy);
    let cert = authority
        .mint_certificate(
            "authority_test.mm",
            &all_atoms,
            &permits,
            &env,
            None,
            None,
            None,
            None,
        )
        .expect("authorized certificate mint should succeed");

    assert_eq!(check_certificate_hash(&cert), CertificateHashCheck::Match);
    assert!(validate_certificate_authority(&cert, &policy).is_ok());
    // Rejects reuse when checked under no_reuse
    assert!(matches!(
        validate_certificate_authority(&cert, &ReusePolicy::no_reuse()),
        Err(AuthorityError::ReuseDisallowed { .. })
    ));

    let by_name: HashMap<&str, AcceptancePath> = cert
        .atoms
        .iter()
        .map(|a| (a.name.as_str(), a.acceptance_path.expect("acceptance_path")))
        .collect();
    assert_eq!(by_name["fresh_atom"], AcceptancePath::FreshZ3);
    assert_eq!(by_name["trusted_atom"], AcceptancePath::Trusted);
    assert_eq!(by_name["assumed_atom"], AcceptancePath::Assumed);
    assert_eq!(by_name["cached_atom"], AcceptancePath::ProjectCache);
    assert_eq!(by_name["stored_atom"], AcceptancePath::ProofStore);
    assert_eq!(by_name["imported_atom"], AcceptancePath::Import);
    assert_eq!(by_name["failed_atom"], AcceptancePath::NotAccepted);
    assert_eq!(by_name["lean_atom"], AcceptancePath::FreshLean);

    // Propagates into ClaimBook claims
    let book = claimbook::create_claimbook(
        "authority_test.mm",
        "authority_test.proof-cert.json",
        Some(&cert),
        &all_atoms,
        true,
        Some(&env),
    );
    let claim_paths: HashMap<&str, AcceptancePath> = book
        .claims
        .iter()
        .map(|c| {
            (
                c.atom.as_str(),
                c.acceptance_path.expect("claim acceptance_path"),
            )
        })
        .collect();
    assert_eq!(claim_paths, by_name);

    // Tampering acceptance_path to disagree with reuse fields is rejected
    let mut tampered = cert.clone();
    tampered.atoms[3].acceptance_path = Some(AcceptancePath::FreshZ3);
    assert!(matches!(
        validate_certificate_authority(&tampered, &policy),
        Err(AuthorityError::InconsistentCertificateField { .. })
    ));

    // Setting both reused_from_store and verification_reuse is rejected
    let mut both_reuse = cert.clone();
    both_reuse.atoms[4].verification_reuse = Some(VerificationReuse::ProjectCache);
    assert!(matches!(
        validate_certificate_authority(&both_reuse, &policy),
        Err(AuthorityError::InconsistentCertificateField { .. })
    ));
}

#[test]
fn cli_verify_emits_acceptance_path_in_proof_certificate() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_path = tmp.path().join("paths.mm");
    let cert_path = tmp.path().join("paths.proof-cert.json");
    std::fs::write(
        &src_path,
        r#"
atom fresh_inc(x: i64)
    requires: x >= 0;
    ensures: result == x + 1;
    body: { x + 1 }

trusted atom trusted_const()
    requires: true;
    ensures: result >= 0;
    body: { 1 }

atom assumed_inc(x: i64)
    requires assume: x >= 0;
    ensures: result > 0;
    body: { x + 1 }
"#,
    )
    .expect("write .mm fixture");

    let bin = env!("CARGO_BIN_EXE_mumei");
    let output = Command::new(bin)
        .args([
            "verify",
            src_path.to_str().unwrap(),
            "--proof-cert",
            "--output",
            cert_path.to_str().unwrap(),
            "--cache-scope",
            "module",
        ])
        .env("MUMEI_QUERY_CACHE", "off")
        .output()
        .expect("run mumei verify");
    assert!(
        output.status.success(),
        "mumei verify failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert = proof_cert::load_certificate(&cert_path).expect("load emitted certificate");
    assert!(validate_certificate_authority(&cert, &ReusePolicy::no_reuse()).is_ok());

    let paths: HashMap<&str, AcceptancePath> = cert
        .atoms
        .iter()
        .map(|a| (a.name.as_str(), a.acceptance_path.expect("acceptance_path")))
        .collect();
    assert_eq!(paths.get("fresh_inc"), Some(&AcceptancePath::FreshZ3));
    assert_eq!(paths.get("trusted_const"), Some(&AcceptancePath::Trusted));
    assert_eq!(paths.get("assumed_inc"), Some(&AcceptancePath::Assumed));

    // Re-running with the populated module cache emits project_cache and is
    // rejected when validated under ReusePolicy::no_reuse().
    let cert_path_cached = tmp.path().join("paths_cached.proof-cert.json");
    let output_cached = Command::new(bin)
        .args([
            "verify",
            src_path.to_str().unwrap(),
            "--proof-cert",
            "--output",
            cert_path_cached.to_str().unwrap(),
            "--cache-scope",
            "module",
        ])
        .env("MUMEI_QUERY_CACHE", "off")
        .output()
        .expect("run cached mumei verify");
    assert!(
        output_cached.status.success(),
        "cached mumei verify failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output_cached.stdout),
        String::from_utf8_lossy(&output_cached.stderr)
    );
    let cert_cached =
        proof_cert::load_certificate(&cert_path_cached).expect("load cached certificate");
    assert!(validate_certificate_authority(&cert_cached, &ReusePolicy::allow_all()).is_ok());
    assert!(matches!(
        validate_certificate_authority(&cert_cached, &ReusePolicy::no_reuse()),
        Err(AuthorityError::ReuseDisallowed {
            path: AcceptancePath::ProjectCache,
            ..
        })
    ));
    let cached_paths: HashMap<&str, AcceptancePath> = cert_cached
        .atoms
        .iter()
        .map(|a| (a.name.as_str(), a.acceptance_path.expect("acceptance_path")))
        .collect();
    assert_eq!(
        cached_paths.get("fresh_inc"),
        Some(&AcceptancePath::ProjectCache)
    );
}

#[test]
fn cli_build_cached_proof_cert_records_project_cache_and_fails_no_reuse() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_path = tmp.path().join("cached_build.mm");
    std::fs::write(
        &src_path,
        r#"
atom inc_cached(x: i64) -> i64
    requires: x >= 0 && x < 10;
    ensures: result == x + 1;
    body: { x + 1 }
"#,
    )
    .expect("write .mm fixture");
    let out_prefix = tmp.path().join("out");
    let bin = env!("CARGO_BIN_EXE_mumei");

    let first = Command::new(bin)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            out_prefix.to_str().unwrap(),
            "--emit",
            "proof-cert",
        ])
        .current_dir(tmp.path())
        .output()
        .expect("run first mumei build");
    assert!(
        first.status.success(),
        "first build failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    let cert_path = tmp.path().join("out.proof-cert.json");
    let first_cert = proof_cert::load_certificate(&cert_path).expect("load first cert");
    assert_eq!(
        first_cert.atoms[0].acceptance_path,
        Some(AcceptancePath::FreshZ3)
    );
    assert!(validate_certificate_authority(&first_cert, &ReusePolicy::no_reuse()).is_ok());

    let second = Command::new(bin)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            out_prefix.to_str().unwrap(),
            "--emit",
            "proof-cert",
        ])
        .current_dir(tmp.path())
        .output()
        .expect("run cached mumei build");
    assert!(
        second.status.success(),
        "second build failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    let second_cert = proof_cert::load_certificate(&cert_path).expect("load cached cert");
    assert_eq!(
        second_cert.atoms[0].acceptance_path,
        Some(AcceptancePath::ProjectCache)
    );
    assert_eq!(
        second_cert.atoms[0].verification_reuse,
        Some(VerificationReuse::ProjectCache)
    );
    assert!(validate_certificate_authority(&second_cert, &ReusePolicy::allow_all()).is_ok());
    assert!(matches!(
        validate_certificate_authority(&second_cert, &ReusePolicy::no_reuse()),
        Err(AuthorityError::ReuseDisallowed {
            path: AcceptancePath::ProjectCache,
            ..
        })
    ));
}

#[test]
fn mechanical_authority_and_dependency_gate_passes_on_repository() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = repo_root.join("scripts/check_authority_and_dependency_gate.py");
    let output = Command::new("python3")
        .arg(&script)
        .arg("--repo-root")
        .arg(&repo_root)
        .output()
        .expect("run check_authority_and_dependency_gate.py");
    assert!(
        output.status.success(),
        "authority/dependency gate failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
