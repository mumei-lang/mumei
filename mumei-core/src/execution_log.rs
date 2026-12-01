//! Phase A append-only execution log (issue #1556).
//!
//! Every verify execution appends one JSONL entry linking the previous
//! chain digest, the input digest, and the verdict digest. Consumers
//! recompute the chain to detect removal, rollback, or insertion of
//! executions.
//!
//! **Honest limit (witnessless)**: the chain does not resist full-history
//! forgery — a producer can always regenerate a complete fabricated chain.
//! The chain raises tampering cost from single-record edits to wholesale
//! recomputation and detects accidental or partial tampering only. Closing
//! the gap needs external witnessing (RFC 3161 / transparency anchoring),
//! which is Phase C and out of scope here. `declared_at` is producer-
//! declared, never witnessed: ordering comes from the chain, not the clock.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const EXECUTION_LOG_ENTRY_SCHEMA: &str = "mumei.execution-log-entry/v1";
pub const EXECUTION_LOG_CHAIN_SCHEMA: &str = "mumei.execution-log-chain/v1";
const GENESIS_PREV: &str = "genesis";

fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// One execution-log entry. `chain_digest` is computed over the canonical
/// serialization of every other field including `prev_chain_digest`, so an
/// entry commits to the entire history before it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionLogEntry {
    pub schema: String,
    pub prev_chain_digest: String,
    pub input_digest: String,
    pub verdict_digest: String,
    pub verifier_build: String,
    /// Producer-declared wall-clock time — never witnessed; ordering is
    /// carried by the chain, not by this field.
    pub declared_at: String,
    pub chain_digest: String,
}

impl ExecutionLogEntry {
    /// Canonical bytes the chain digest commits to. Field order is fixed by
    /// construction; the serialization is compact JSON of a tuple so no key
    /// ordering ambiguity exists.
    fn digest_payload(&self) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!([
            self.schema,
            self.prev_chain_digest,
            self.input_digest,
            self.verdict_digest,
            self.verifier_build,
            self.declared_at,
        ]))
        .expect("execution log payload serializes")
    }

    fn compute_chain_digest(&self) -> String {
        sha256_hex(self.digest_payload())
    }
}

pub fn execution_log_path(base_dir: &Path) -> PathBuf {
    base_dir.join(".mumei").join("execution-log.jsonl")
}

fn verifier_build_string() -> String {
    format!(
        "mumei {}+policy{}+z3-{}",
        env!("CARGO_PKG_VERSION"),
        crate::resolver::VERIFIER_POLICY_VERSION,
        crate::verification::linked_z3_version_string()
    )
}

/// Read the current chain head digest, or the genesis marker for an
/// empty/missing log.
pub fn chain_head(log_path: &Path) -> std::io::Result<String> {
    if !log_path.exists() {
        return Ok(GENESIS_PREV.to_string());
    }
    let mut last_digest = GENESIS_PREV.to_string();
    let content = std::fs::read_to_string(log_path)?;
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<ExecutionLogEntry>(line) {
            last_digest = entry.chain_digest;
        }
    }
    Ok(last_digest)
}

/// Append one execution entry. Returns the entry with its chain digest.
/// Concurrent producers are serialized with an exclusive flock spanning
/// the head read and the append, so writers cannot chain off the same tail
/// (non-unix builds degrade to best-effort: the append is still a single
/// write per line, but the read-write pair is not atomic).
pub fn append_execution(
    base_dir: &Path,
    input_digest: &str,
    verdict_digest: &str,
    declared_at: &str,
) -> std::io::Result<ExecutionLogEntry> {
    let log_path = execution_log_path(base_dir);
    // Refuse to write through symlinks: verifying a third party's working
    // tree must never modify files outside it (hard links are inherent to
    // POSIX and out of scope for this best-effort substrate).
    for path in [
        log_path.parent().map(|p| p.to_path_buf()),
        Some(log_path.clone()),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(meta) = path.symlink_metadata() {
            if meta.file_type().is_symlink() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("refusing to append through symlink: {}", path.display()),
                ));
            }
        }
    }
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    // Serialize concurrent producers: the head read and the append must be
    // one critical section or two writers can chain off the same tail and
    // corrupt every later link. flock is per-open-file-description, so the
    // lock covers writers that cooperate by opening the same path.
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    let prev = chain_head(&log_path)?;
    let mut entry = ExecutionLogEntry {
        schema: EXECUTION_LOG_ENTRY_SCHEMA.to_string(),
        prev_chain_digest: prev,
        input_digest: input_digest.to_string(),
        verdict_digest: verdict_digest.to_string(),
        verifier_build: verifier_build_string(),
        declared_at: declared_at.to_string(),
        chain_digest: String::new(),
    };
    entry.chain_digest = entry.compute_chain_digest();
    let mut line = serde_json::to_string(&entry).expect("entry serializes");
    line.push('\n');
    file.write_all(line.as_bytes())?;
    Ok(entry)
}

/// Digest helper for input content.
pub fn input_digest_of(bytes: impl AsRef<[u8]>) -> String {
    sha256_hex(bytes)
}

/// Canonical verdict digest: outcome, per-severity counts, and the input
/// digest. v1 deliberate limitation: counts-level granularity, not per-atom;
/// two runs with identical tallies but different per-atom verdicts share a
/// verdict digest. Phase B may bind finer detail (per-atom proof hashes)
/// into evidence rather than the log.
pub fn verdict_digest_of(
    outcome_exit_code: i32,
    verified: usize,
    failed: usize,
    unverifiable: usize,
    skipped: usize,
    escalated: usize,
) -> String {
    sha256_hex(
        serde_json::to_vec(&serde_json::json!([
            outcome_exit_code,
            verified,
            failed,
            unverifiable,
            skipped,
            escalated,
        ]))
        .expect("verdict payload serializes"),
    )
}

/// Per-entry chain validation verdict.
#[derive(Debug, Clone, Serialize)]
pub struct ChainEntryReport {
    pub position: usize,
    pub chain_digest: String,
    pub digest_valid: bool,
    pub link_valid: bool,
    /// Whether `declared_at` is non-decreasing against the previous chain
    /// entry. `None` when this is the first entry or either timestamp is
    /// unparseable — unparseable is never ordering evidence either way.
    /// This is a producer-consistency signal only: timestamps are
    /// producer-declared, so monotonicity raises the cost of sloppy
    /// forgery but says nothing about a consistently forged clock.
    pub time_monotonic: Option<bool>,
}

/// Whole-chain validation report: the machine-readable output of the
/// chain-verification command.
#[derive(Debug, Clone, Serialize)]
pub struct ChainReport {
    pub schema: String,
    pub log_path: String,
    pub entry_count: usize,
    pub chain_valid: bool,
    pub head_digest: Option<String>,
    pub entries: Vec<ChainEntryReport>,
    /// Count of entries whose `declared_at` decreases against the previous
    /// chain entry. Zero means the declared times are consistent with the
    /// chain order — a necessary, never sufficient, honesty condition.
    pub time_inversions: usize,
    /// Count of entries whose `declared_at` does not parse as strict
    /// RFC 3339. Producer-declared timestamps that cannot even be compared
    /// defeat the consistency signal.
    pub time_unparseable: usize,
    /// True when every entry parses and no inversion exists. Reported
    /// separately from `chain_valid` on purpose: hash-chain integrity and
    /// declared-time consistency are independent evidence dimensions, and
    /// collapsing them would let a re-clocked honest history look tampered
    /// or a consistently re-clocked forgery look clean.
    pub time_monotonicity_valid: bool,
    /// Reminder surfaced to every consumer: this chain is witnessless and
    /// does not resist full-history forgery.
    pub witnessless_limit: String,
}

pub const WITNESSLESS_LIMIT_TEXT: &str =
    "witnessless chain: detects removal/rollback/insertion but not wholesale \
     regenerated history; ordering only, timestamps are producer-declared";

/// Recompute the chain from the log head and validate every link.
pub fn verify_chain(log_path: &Path) -> std::io::Result<ChainReport> {
    let mut entries = Vec::new();
    let mut expected_prev = GENESIS_PREV.to_string();
    let mut all_valid = true;
    let mut head = None;
    let mut time_inversions = 0usize;
    let mut time_unparseable = 0usize;
    if log_path.exists() {
        let mut content = String::new();
        std::fs::File::open(log_path)?.read_to_string(&mut content)?;
        let mut prev_epoch: Option<i64> = None;
        for (position, line) in content.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: ExecutionLogEntry = serde_json::from_str(line).map_err(|err| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "execution log line {} is not a valid entry: {err}",
                        position + 1
                    ),
                )
            })?;
            let digest_valid = entry.chain_digest == entry.compute_chain_digest();
            let link_valid = entry.prev_chain_digest == expected_prev;
            if !digest_valid || !link_valid {
                all_valid = false;
            }
            let epoch = parse_rfc3339_epoch(&entry.declared_at);
            if epoch.is_none() {
                time_unparseable += 1;
            }
            // Unparseable or missing predecessors yield no comparison at
            // all: an unparseable timestamp is never ordering evidence in
            // either direction, so it neither counts as monotonic nor as
            // an inversion — it is its own defect class.
            let time_monotonic = match (epoch, prev_epoch) {
                (Some(current), Some(previous)) => Some(current >= previous),
                _ => None,
            };
            if time_monotonic == Some(false) {
                time_inversions += 1;
            }
            if epoch.is_some() {
                prev_epoch = epoch;
            }
            expected_prev = entry.chain_digest.clone();
            head = Some(entry.chain_digest.clone());
            entries.push(ChainEntryReport {
                position,
                chain_digest: entry.chain_digest,
                digest_valid,
                link_valid,
                time_monotonic,
            });
        }
    }
    Ok(ChainReport {
        schema: EXECUTION_LOG_CHAIN_SCHEMA.to_string(),
        log_path: log_path.display().to_string(),
        entry_count: entries.len(),
        chain_valid: all_valid,
        head_digest: head,
        entries,
        time_inversions,
        time_unparseable,
        time_monotonicity_valid: time_inversions == 0 && time_unparseable == 0,
        witnessless_limit: WITNESSLESS_LIMIT_TEXT.to_string(),
    })
}

/// Minimal UTC RFC3339 formatting from the system clock — no external time
/// crate. Producer-declared by construction (see the witnessless limit).
pub fn rfc3339_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (h, mi, sec) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{mi:02}:{sec:02}Z")
}
/// Parse a strict RFC 3339 timestamp into epoch seconds. Returns `None`
/// for anything outside the strict shape — the monotonicity check treats
/// unparseable timestamps as a distinct defect class, never as ordering
/// evidence in either direction.
pub fn parse_rfc3339_epoch(text: &str) -> Option<i64> {
    let (date_part, time_part) = text.split_once('T')?;
    let mut date_iter = date_part.split('-');
    let year: i64 = date_iter.next()?.parse().ok()?;
    let month: i64 = date_iter.next()?.parse().ok()?;
    let day: i64 = date_iter.next()?.parse().ok()?;
    if date_iter.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Split off the timezone designator: trailing Z or +/-HH:MM.
    let (hms, offset_secs) = if let Some(hms) = time_part.strip_suffix('Z') {
        (hms, 0i64)
    } else {
        let sign_pos = time_part.rfind(['+', '-']).filter(|pos| *pos > 0)?;
        let sign = if time_part.as_bytes()[sign_pos] == b'+' {
            1i64
        } else {
            -1i64
        };
        let offset = &time_part[sign_pos + 1..];
        let (oh, om) = offset.split_once(':')?;
        let oh: i64 = oh.parse().ok()?;
        let om: i64 = om.parse().ok()?;
        if oh > 23 || om > 59 {
            return None;
        }
        (&time_part[..sign_pos], sign * (oh * 3600 + om * 60))
    };
    let hms_main = hms.split_once('.').map(|(main, _)| main).unwrap_or(hms);
    let mut hms_iter = hms_main.split(':');
    let hour: i64 = hms_iter.next()?.parse().ok()?;
    let minute: i64 = hms_iter.next()?.parse().ok()?;
    let second: i64 = hms_iter.next()?.parse().ok()?;
    if hms_iter.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days-from-civil (Howard Hinnant's algorithm, inverse of rfc3339_now).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset_secs)
}
