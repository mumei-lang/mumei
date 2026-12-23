use super::tests::cache_entry;
use super::{ProofStore, StoreLookup, VerificationCacheEntry};
use crate::parser::{parse_module, Item};
use crate::resolver::cache::{compute_proof_hash_with_policy, VERIFIER_POLICY_VERSION};
use crate::verification::{
    linked_z3_version_string, ModuleEnv, VacuityAssuranceMetadata, VerificationAssuranceMetadata,
};
use serde_json::Value;
use std::fs;
use std::sync::Barrier;
use std::thread;

const SLOTS: usize = 3;
const FOREIGN_SOLVER: &str = "foreign-z3";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Read,
    Record(u8),
    Invalidate,
    ForeignPolicy,
    ForeignSolver,
    ForeignSchema,
    ForeignCompiler,
    Interrupted(u8),
    Concurrent { other: usize, revision: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Op(usize, Action);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Missing,
    Present(u8),
    Invalid(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    IgnoreInvalidation,
    IgnoreSolverVersion,
    PromoteTornWrite,
    LoseConcurrentWrite,
}

struct Fixture {
    hashes: [(String, String); SLOTS],
    solver: String,
}

impl Fixture {
    fn new() -> Self {
        let env = ModuleEnv::default();
        let hashes = std::array::from_fn(|slot| {
            let input = format!(
                "atom {name}(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;",
                name = Self::atom(slot)
            );
            let Item::Atom(atom) = parse_module(&input).pop().unwrap() else {
                panic!("expected an atom");
            };
            (
                compute_proof_hash_with_policy(&atom, &env, &[], VERIFIER_POLICY_VERSION),
                compute_proof_hash_with_policy(&atom, &env, &[], VERIFIER_POLICY_VERSION + 1),
            )
        });
        Self {
            hashes,
            solver: linked_z3_version_string(),
        }
    }

    fn atom(slot: usize) -> String {
        format!("slot_{slot}")
    }

    fn entry(&self, slot: usize, revision: u8) -> VerificationCacheEntry {
        let mut entry = cache_entry(&self.hashes[slot].0);
        let count = usize::from(revision);
        entry.assurance = Some(VerificationAssuranceMetadata {
            vacuity: Some(VacuityAssuranceMetadata {
                total_mutations_tested: count,
                killed_mutations: count,
                ..Default::default()
            }),
        });
        entry
    }
}

#[derive(Debug, PartialEq)]
enum Lookup {
    Missing,
    Invalid(String),
    Hit { payload: Value, reusable: bool },
}

#[derive(Debug, PartialEq)]
struct Observation {
    canonical: [Lookup; SLOTS],
    version_probe: Option<(Lookup, Lookup)>,
    fresh_matches: bool,
}

fn record(state: &mut State, revision: u8) {
    if !matches!(state, State::Present(_)) {
        *state = State::Present(revision);
    }
}

fn model_step(fixture: &Fixture, states: &mut [State; SLOTS], Op(slot, action): Op) -> Observation {
    let revision = match action {
        Action::Record(revision) => {
            record(&mut states[slot], revision);
            revision
        }
        Action::Concurrent { other, revision } => {
            record(&mut states[slot], revision);
            record(&mut states[other], revision);
            revision
        }
        Action::Invalidate => {
            states[slot] = State::Missing;
            1
        }
        Action::ForeignCompiler | Action::ForeignSchema => {
            if matches!(states[slot], State::Present(_)) {
                states[slot] = State::Invalid(if action == Action::ForeignSchema {
                    "schema mismatch"
                } else {
                    "key_inputs mismatch"
                });
            }
            1
        }
        Action::Interrupted(revision) => revision,
        Action::Read | Action::ForeignPolicy | Action::ForeignSolver => 1,
    };
    Observation {
        canonical: std::array::from_fn(|slot| match states[slot] {
            State::Missing => Lookup::Missing,
            State::Invalid(reason) => Lookup::Invalid(reason.into()),
            State::Present(revision) => Lookup::Hit {
                payload: serde_json::to_value(fixture.entry(slot, revision)).unwrap(),
                reusable: true,
            },
        }),
        version_probe: matches!(action, Action::ForeignSolver | Action::ForeignPolicy)
            .then(|| (Lookup::Missing, Lookup::Invalid("key mismatch".into()))),
        fresh_matches: states[slot] == State::Present(revision),
    }
}

struct Disk<'a> {
    fixture: &'a Fixture,
    store: ProofStore,
    fault: Fault,
}

impl Disk<'_> {
    fn write(&self, slot: usize, revision: u8) {
        let (hash, _) = &self.fixture.hashes[slot];
        self.store
            .record(
                &Fixture::atom(slot),
                hash,
                &self.fixture.solver,
                &self.fixture.entry(slot, revision),
            )
            .unwrap();
    }

    fn lookup(&self, hash: &str, solver: &str) -> Lookup {
        self.lookup_at(&ProofStore::key(hash, solver), hash, solver)
    }

    fn lookup_at(&self, key: &str, hash: &str, solver: &str) -> Lookup {
        match self.store.lookup(key, hash, solver) {
            StoreLookup::Hit(entry) => Lookup::Hit {
                payload: serde_json::to_value(&entry).unwrap(),
                reusable: entry.reusable_for(hash),
            },
            StoreLookup::Miss => Lookup::Missing,
            StoreLookup::Invalid(reason) => Lookup::Invalid(reason),
        }
    }

    fn step(&self, Op(slot, action): Op) -> Observation {
        let (hash, other_policy) = &self.fixture.hashes[slot];
        let solver = &self.fixture.solver;
        let key = ProofStore::key(hash, solver);
        let path = self.store.path(&key);
        let mut version_probe = None;
        let revision = match action {
            Action::Record(revision) => {
                self.write(slot, revision);
                revision
            }
            Action::Invalidate => {
                // The store delegates eviction of its persisted file to the host.
                if self.fault != Fault::IgnoreInvalidation {
                    match fs::remove_file(&path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => panic!("{error}"),
                    }
                }
                1
            }
            Action::ForeignSolver => {
                let solver_for_old_key = if self.fault == Fault::IgnoreSolverVersion
                    && matches!(self.lookup(hash, solver), Lookup::Hit { .. })
                {
                    solver
                } else {
                    FOREIGN_SOLVER
                };
                version_probe = Some((
                    self.lookup(hash, FOREIGN_SOLVER),
                    self.lookup_at(&key, hash, solver_for_old_key),
                ));
                1
            }
            Action::ForeignPolicy => {
                version_probe = Some((
                    self.lookup(other_policy, solver),
                    self.lookup_at(&key, other_policy, solver),
                ));
                1
            }
            Action::ForeignSchema | Action::ForeignCompiler => {
                if matches!(self.lookup(hash, solver), Lookup::Hit { .. }) {
                    let mut document: Value =
                        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    if action == Action::ForeignSchema {
                        document["schema"] = "mumei.proof-store-entry/v0".into();
                    } else {
                        document["key_inputs"]["mumei_version"] = "foreign-version".into();
                    }
                    fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
                }
                1
            }
            Action::Interrupted(revision) => {
                // Leave a partial sibling as if the writer stopped before rename.
                super::create_private_dirs(path.parent().unwrap()).unwrap();
                let partial = path.with_file_name(format!(".{key}.abandoned.tmp"));
                fs::write(&partial, b"{\"schema\":").unwrap();
                if self.fault == Fault::PromoteTornWrite {
                    fs::rename(partial, &path).unwrap();
                }
                revision
            }
            Action::Concurrent { other, revision } => {
                // Disjoint keys commute; same-key writers submit the same payload.
                let barrier = Barrier::new(2);
                thread::scope(|scope| {
                    scope.spawn(|| {
                        barrier.wait();
                        self.write(slot, revision);
                    });
                    scope.spawn(|| {
                        barrier.wait();
                        if self.fault != Fault::LoseConcurrentWrite {
                            self.write(other, revision);
                        }
                    });
                });
                revision
            }
            Action::Read => 1,
        };
        Observation {
            canonical: std::array::from_fn(|slot| {
                self.lookup(&self.fixture.hashes[slot].0, solver)
            }),
            version_probe,
            fresh_matches: self
                .store
                .compare_fresh_entry(
                    &Fixture::atom(slot),
                    hash,
                    solver,
                    &self.fixture.entry(slot, revision),
                )
                .is_ok(),
        }
    }
}

#[derive(Debug)]
struct Divergence {
    index: usize,
    detail: String,
}

fn replay(fixture: &Fixture, ops: &[Op], fault: Fault) -> Result<usize, Divergence> {
    let root = tempfile::tempdir().unwrap();
    let disk = Disk {
        fixture,
        store: ProofStore::open(Some(root.path())).unwrap(),
        fault,
    };
    let mut state = [State::Missing; SLOTS];
    let mut comparisons = 0;
    for &op in ops {
        let expected = model_step(fixture, &mut state, op);
        let actual = disk.step(op);
        comparisons += 1;
        if actual != expected {
            return Err(Divergence {
                index: comparisons - 1,
                detail: format!("expected {expected:?}, observed {actual:?}"),
            });
        }
    }
    Ok(comparisons)
}

fn check_sequence(seed: u64, ops: &[Op], fault: Fault) -> Result<(), String> {
    let fixture = Fixture::new();
    match replay(&fixture, ops, fault) {
        Ok(0) => Err(format!(
            "seed={seed}: comparisons must be > 0 (vacuous oracle)"
        )),
        Ok(_) => Ok(()),
        Err(mut failure) => {
            // Preserve the failing operation and minimize its prefix by deletion.
            let mut trace = ops[..=failure.index].to_vec();
            let mut index = 0;
            while index + 1 < trace.len() {
                let mut candidate = trace.clone();
                candidate.remove(index);
                match replay(&fixture, &candidate, fault) {
                    Err(reduced) if reduced.index + 1 == candidate.len() => {
                        (trace, failure, index) = (candidate, reduced, 0);
                    }
                    _ => index += 1,
                }
            }
            Err(format!("seed={seed} trace={trace:?}: {}", failure.detail))
        }
    }
}

fn seeded_ops(seed: u64) -> Vec<Op> {
    let mut state = seed;
    let mut sample = |bound: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 32) as usize % bound
    };
    let slot = sample(SLOTS);
    let other = (slot + 1) % SLOTS;
    let revision = 1 + sample(4) as u8;
    // Drive each rejection/recovery boundary before the unconstrained suffix.
    let mut ops = vec![
        Op(slot, Action::Read),
        Op(slot, Action::Record(revision)),
        Op(slot, Action::Record(revision + 1)),
        Op(slot, Action::ForeignPolicy),
        Op(slot, Action::ForeignSolver),
        Op(slot, Action::Interrupted(revision + 1)),
        Op(slot, Action::ForeignSchema),
        Op(slot, Action::Record(revision)),
        Op(slot, Action::ForeignCompiler),
        Op(slot, Action::Invalidate),
        Op(slot, Action::Record(revision)),
        Op(slot, Action::Invalidate),
        Op(
            slot,
            Action::Concurrent {
                other: slot,
                revision,
            },
        ),
        Op(slot, Action::Invalidate),
        Op(slot, Action::Concurrent { other, revision }),
    ];
    ops.extend((0..48).map(|_| {
        let slot = sample(SLOTS);
        let revision = 1 + sample(4) as u8;
        let action = match sample(10) {
            0 => Action::Read,
            1 => Action::Record(revision),
            2 => Action::Invalidate,
            3 => Action::ForeignPolicy,
            4 => Action::ForeignSolver,
            5 => Action::ForeignSchema,
            6 => Action::ForeignCompiler,
            7 => Action::Interrupted(revision),
            _ => Action::Concurrent {
                other: sample(SLOTS),
                revision,
            },
        };
        Op(slot, action)
    }));
    ops
}

#[test]
fn proof_store_matches_seeded_model() {
    for seed in [0, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 2074, 65535] {
        check_sequence(seed, &seeded_ops(seed), Fault::None).unwrap();
    }
}

#[test]
fn model_detects_simulated_faults_with_short_reproduction() {
    let seed = 2074;
    for (fault, action, trace_length) in [
        (Fault::IgnoreInvalidation, "Invalidate", 2),
        (Fault::IgnoreSolverVersion, "ForeignSolver", 2),
        (Fault::PromoteTornWrite, "Interrupted", 1),
        (Fault::LoseConcurrentWrite, "Concurrent", 1),
    ] {
        let failure = check_sequence(seed, &seeded_ops(seed), fault).unwrap_err();
        assert!(failure.starts_with("seed=2074 trace=[Op("), "{failure}");
        let (trace, difference) = failure.split_once("]: ").unwrap();
        assert!(trace.contains(action), "{failure}");
        assert_eq!(trace.matches("Op(").count(), trace_length, "{failure}");
        assert!(difference.contains("observed"), "{failure}");
    }
}

#[test]
fn model_rejects_a_sequence_without_comparisons() {
    let failure = check_sequence(2074, &[], Fault::None).unwrap_err();
    assert!(failure.contains("comparisons must be > 0"), "{failure}");
}
