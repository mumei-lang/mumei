//! `--hardware-observation` input: parse a reported observation file, bind it
//! to the reproduced object, and replay it against the independent reference.

use mumei_core::native_bundle::BundleError;
use mumei_emit_llvm::machine_tv::{
    HardwareReplay, HardwareState, HardwareStepObservation, IndependentSemanticsReport,
    HARDWARE_REGISTERS,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};

pub const SCHEMA: &str = "mumei.hardware-observation/v1";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_OBSERVATIONS: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: String,
    object_sha256: String,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    function: String,
    offset: u64,
    instruction: String,
    before: State,
    after: State,
    branch_taken: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    registers: BTreeMap<String, String>,
    flags: Flags,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flags {
    cf: bool,
    zf: bool,
    sf: bool,
    of: bool,
}

pub fn object_sha256(object_bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(object_bytes))
}

fn state(state: &State) -> Result<HardwareState, BundleError> {
    const REGISTERS: BundleError =
        BundleError("hardware observation registers must be the 15 non-%rsp GPRs as 0x hex");
    if state.registers.len() != HARDWARE_REGISTERS.len() {
        return Err(REGISTERS);
    }
    let mut registers = [0u64; 16];
    for (name, index) in HARDWARE_REGISTERS {
        registers[index] = state
            .registers
            .get(name)
            .and_then(|value| value.strip_prefix("0x"))
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|digits| u64::from_str_radix(digits, 16).ok())
            .ok_or(REGISTERS)?;
    }
    Ok(HardwareState {
        registers,
        cf: state.flags.cf,
        zf: state.flags.zf,
        sf: state.flags.sf,
        of: state.flags.of,
    })
}

/// Replays `bytes` per function. Anything that does not bind to this object
/// is an error, so stale or foreign observations are never reported.
pub fn replay(
    bytes: &[u8],
    object_sha256: &str,
    reports: &BTreeMap<String, IndependentSemanticsReport>,
) -> Result<BTreeMap<String, HardwareReplay>, BundleError> {
    let document: Document = serde_json::from_slice(bytes)
        .map_err(|_| BundleError("cannot parse hardware observation file"))?;
    if document.schema != SCHEMA {
        return Err(BundleError("unsupported hardware observation schema"));
    }
    if document.object_sha256 != object_sha256 {
        return Err(BundleError(
            "hardware observation was recorded for a different object",
        ));
    }
    if document.observations.is_empty() || document.observations.len() > MAX_OBSERVATIONS {
        return Err(BundleError(
            "hardware observation count is outside 1..=4096",
        ));
    }
    let mut functions = BTreeMap::<String, Vec<HardwareStepObservation>>::new();
    for observation in document.observations {
        functions
            .entry(observation.function)
            .or_default()
            .push(HardwareStepObservation {
                offset: observation.offset,
                instruction: observation.instruction,
                before: state(&observation.before)?,
                after: state(&observation.after)?,
                branch_taken: observation.branch_taken,
            });
    }
    functions
        .into_iter()
        .map(|(function, observations)| {
            let replay = reports
                .get(&function)
                .ok_or(BundleError(
                    "hardware observation names a function without a double-check report",
                ))?
                .replay_hardware_observations(&observations)
                .map_err(BundleError)?;
            Ok((function, replay))
        })
        .collect()
}

pub fn replay_file(
    path: &Path,
    object_sha256: &str,
    reports: &BTreeMap<String, IndependentSemanticsReport>,
) -> Result<BTreeMap<String, HardwareReplay>, BundleError> {
    const UNREADABLE: BundleError = BundleError("cannot read hardware observation file");
    let file = std::fs::File::open(path).map_err(|_| UNREADABLE)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(BundleError("hardware observation file exceeds 4 MiB"));
    }
    replay(&bytes, object_sha256, reports)
}

pub fn replay_json(replay: &HardwareReplay) -> serde_json::Value {
    serde_json::json!({
        "schema_version": SCHEMA,
        "observations": replay.observations,
        "observed_offsets": replay.observed_offsets,
        "mismatches": replay.mismatches.iter().map(|mismatch| serde_json::json!({
            "offset": mismatch.offset,
            "observables": mismatch.observables,
        })).collect::<Vec<_>>(),
    })
}

pub fn replay_line(replays: &BTreeMap<String, HardwareReplay>) -> String {
    let observations: usize = replays.values().map(|replay| replay.observations).sum();
    let steps: usize = replays
        .values()
        .map(|replay| replay.observed_offsets.len())
        .sum();
    format!(
        "Hardware observation (reported, not authenticated): {observations} observations of {steps} exact steps agree with the independent reference."
    )
}
