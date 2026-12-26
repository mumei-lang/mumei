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
const MAX_BYTES: u64 = 8 * 1024 * 1024;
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
    registers: Registers,
    flags: Flags,
}

/// A struct rather than a map, so that a repeated register is rejected.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registers {
    rax: String,
    rcx: String,
    rdx: String,
    rbx: String,
    rbp: String,
    rsi: String,
    rdi: String,
    r8: String,
    r9: String,
    r10: String,
    r11: String,
    r12: String,
    r13: String,
    r14: String,
    r15: String,
}

impl Registers {
    /// In `HARDWARE_REGISTERS` order.
    fn values(&self) -> [&str; HARDWARE_REGISTERS.len()] {
        [
            &self.rax, &self.rcx, &self.rdx, &self.rbx, &self.rbp, &self.rsi, &self.rdi, &self.r8,
            &self.r9, &self.r10, &self.r11, &self.r12, &self.r13, &self.r14, &self.r15,
        ]
    }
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
        BundleError("hardware observation register values must be 64-bit 0x hex");
    let mut registers = [0u64; 16];
    for ((_, index), value) in HARDWARE_REGISTERS.into_iter().zip(state.registers.values()) {
        registers[index] = value
            .strip_prefix("0x")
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
        return Err(BundleError("hardware observation file exceeds 8 MiB"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn state_json() -> Value {
        let registers = HARDWARE_REGISTERS
            .iter()
            .map(|(name, index)| ((*name).to_owned(), json!(format!("{index:#x}"))))
            .collect::<serde_json::Map<_, _>>();
        json!({"registers": registers, "flags": {"cf": true, "zf": false, "sf": true, "of": false}})
    }

    fn document() -> Value {
        json!({
            "schema": SCHEMA,
            "object_sha256": "digest",
            "observations": [{
                "function": "f",
                "offset": 0,
                "instruction": "cqto",
                "before": state_json(),
                "after": state_json(),
            }],
        })
    }

    fn error(bytes: &[u8]) -> &'static str {
        replay(bytes, "digest", &BTreeMap::new()).unwrap_err().0
    }

    fn edited(edit: impl FnOnce(&mut Value)) -> &'static str {
        let mut document = document();
        edit(&mut document);
        error(&serde_json::to_vec(&document).unwrap())
    }

    #[test]
    fn registers_bind_by_name_to_their_gpr_index() {
        let parsed = state(&serde_json::from_value(state_json()).unwrap()).unwrap();
        for (name, index) in HARDWARE_REGISTERS {
            assert_eq!(parsed.registers[index], index as u64, "{name}");
        }
        assert_eq!(parsed.registers[4], 0);
        assert_eq!(
            (parsed.cf, parsed.zf, parsed.sf, parsed.of),
            (true, false, true, false)
        );
    }

    #[test]
    fn malformed_documents_are_rejected() {
        const UNBOUND: &str = "hardware observation names a function without a double-check report";
        const PARSE: &str = "cannot parse hardware observation file";
        const VALUE: &str = "hardware observation register values must be 64-bit 0x hex";
        const COUNT: &str = "hardware observation count is outside 1..=4096";
        assert_eq!(edited(|_| ()), UNBOUND);
        assert_eq!(
            edited(|d| d["schema"] = json!("mumei.hardware-observation/v2")),
            "unsupported hardware observation schema"
        );
        assert_eq!(
            edited(|d| d["object_sha256"] = json!("DIGEST")),
            "hardware observation was recorded for a different object"
        );
        for value in ["1", "0x", "0x+1", "0x-1", "0x10000000000000000", "0xg"] {
            let register =
                |d: &mut Value| d["observations"][0]["after"]["registers"]["rax"] = json!(value);
            assert_eq!(edited(register), VALUE, "{value}");
        }
        assert_eq!(
            edited(|d| {
                d["observations"][0]["before"]["registers"]
                    .as_object_mut()
                    .unwrap()
                    .remove("r15");
            }),
            PARSE
        );
        assert_eq!(
            edited(|d| d["observations"][0]["before"]["registers"]["rsp"] = json!("0x0")),
            PARSE
        );
        assert_eq!(
            edited(|d| d["observations"][0]["offset"] = json!(-1)),
            PARSE
        );
        let repeated = document()
            .to_string()
            .replacen("\"rax\":", "\"rax\":\"0x1\",\"rax\":", 1);
        assert_eq!(error(repeated.as_bytes()), PARSE);

        let observation = document()["observations"][0].clone();
        for (count, expected) in [
            (0, COUNT),
            (MAX_OBSERVATIONS, UNBOUND),
            (MAX_OBSERVATIONS + 1, COUNT),
        ] {
            assert_eq!(
                edited(|d| d["observations"] = json!(vec![observation.clone(); count])),
                expected,
                "{count}"
            );
        }
    }

    #[test]
    fn oversized_files_are_rejected_before_parsing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("observation.json");
        for (length, expected) in [
            (MAX_BYTES, "cannot parse hardware observation file"),
            (MAX_BYTES + 1, "hardware observation file exceeds 8 MiB"),
        ] {
            std::fs::write(&path, vec![b' '; length as usize]).unwrap();
            let error = replay_file(&path, "digest", &BTreeMap::new()).unwrap_err();
            assert_eq!(error.0, expected);
        }
    }
}
