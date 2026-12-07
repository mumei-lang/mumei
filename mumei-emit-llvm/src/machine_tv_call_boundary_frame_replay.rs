use super::{check_function_with_frame_memory, disassemble, FunctionOutcome};
use mumei_core::semantic_contract::{encode_pure_i64_module, RefinedAdmission};
use std::collections::{BTreeMap, BTreeSet};
use z3::{Config, Context};

const CODE: [u8; 44] = [
    0x48, 0x83, 0xec, 0x08, 0x48, 0x87, 0xf7, 0xe8, 0x05, 0x00, 0x00, 0x00, 0x48, 0x83, 0xc4, 0x08,
    0xc3, 0x48, 0x89, 0x54, 0x24, 0xf8, 0x48, 0x8b, 0x54, 0x24, 0xf8, 0x31, 0xc0, 0x48, 0x85, 0xd2,
    0x7c, 0x09, 0x48, 0x39, 0xfa, 0x7d, 0x04, 0x48, 0x8b, 0x04, 0xd6, 0xc3,
];
const WORD: u64 = 8;
const MAX_ELEMENTS: u64 = 4;
const RED_ZONE: u64 = 128;
const WRAPPER_ENTRY: u64 = 0x1008;
const CALLEE_ENTRY: u64 = 0xff8;

struct Bytes<'a> {
    code: &'a [u8],
    pc: usize,
    starts: Vec<u64>,
}

impl Bytes<'_> {
    fn take<const N: usize>(&mut self, opcode: &[u8]) -> Option<[u8; N]> {
        let bytes = self.code.get(self.pc..)?.strip_prefix(opcode)?;
        let operand = bytes.get(..N)?.try_into().ok()?;
        self.starts.push(self.pc as u64);
        self.pc += opcode.len() + N;
        Some(operand)
    }

    fn expect(&mut self, opcode: &[u8]) -> Option<()> {
        self.take::<0>(opcode).map(|_| ())
    }

    fn rel8(&mut self, opcode: u8) -> Option<usize> {
        let [offset] = self.take(&[opcode])?;
        self.pc.checked_add_signed(isize::from(offset as i8))
    }
}

#[derive(Debug)]
struct CallShape {
    adjust: u64,
    callee: usize,
    spill: i64,
    starts: Vec<u64>,
}

fn extract(code: &[u8]) -> Option<CallShape> {
    let mut bytes = Bytes {
        code,
        pc: 0,
        starts: Vec::new(),
    };
    let [adjust] = bytes.take(&[0x48, 0x83, 0xec])?;
    let adjust = u64::try_from(adjust as i8).ok()?;
    bytes.expect(&[0x48, 0x87, 0xf7])?; // xchg rdi, rsi
    let displacement = i32::from_le_bytes(bytes.take(&[0xe8])?);
    let callee = bytes.pc.checked_add_signed(displacement as isize)?;
    let [restore] = bytes.take(&[0x48, 0x83, 0xc4])?;
    bytes.expect(&[0xc3])?;
    if u64::from(restore) != adjust || bytes.pc != callee {
        return None;
    }
    let [store] = bytes.take(&[0x48, 0x89, 0x54, 0x24])?;
    let [load] = bytes.take(&[0x48, 0x8b, 0x54, 0x24])?;
    let spill = i64::from(store as i8);
    if store != load || !(-128..=-8).contains(&spill) || spill % 8 != 0 {
        return None;
    }
    bytes.expect(&[0x31, 0xc0])?; // default return value
    bytes.expect(&[0x48, 0x85, 0xd2])?; // signed index vs zero
    let negative = bytes.rel8(0x7c)?;
    bytes.expect(&[0x48, 0x39, 0xfa])?; // signed index vs length
    let at_or_above_len = bytes.rel8(0x7d)?;
    bytes.expect(&[0x48, 0x8b, 0x04, 0xd6])?; // [rsi + rdx*8]
    if negative != bytes.pc || at_or_above_len != bytes.pc {
        return None;
    }
    bytes.expect(&[0xc3])?;
    (bytes.pc == code.len()).then_some(CallShape {
        adjust,
        callee,
        spill,
        starts: bytes.starts,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    base: u64,
    width: u64,
}

impl Span {
    fn end(self) -> Option<u64> {
        self.base.checked_add(self.width)
    }

    fn aligned(self) -> bool {
        self.width == 0 || self.base % WORD == 0
    }

    fn disjoint(self, other: Self) -> Option<bool> {
        let (end, other_end) = (self.end()?, other.end()?);
        Some(self.width == 0 || other.width == 0 || end <= other.base || other_end <= self.base)
    }

    fn contains(self, access: Self) -> Option<bool> {
        Some(self.base <= access.base && access.end()? <= self.end()?)
    }

    fn enumerate(self) -> Option<BTreeSet<u64>> {
        assert!(self.width <= RED_ZONE + WORD);
        let end = u128::from(self.base) + u128::from(self.width);
        u64::try_from(end).ok()?;
        (0..self.width)
            .map(|i| u64::try_from(u128::from(self.base) + u128::from(i)).ok())
            .collect()
    }
}

struct Boundary {
    regs: [u64; 3],
    entry_rsp: u64,
    spill: Span,
    frame: Span,
    buffer: Span,
    load: Option<Span>,
}

fn replay(shape: &CallShape, wrapper_rsp: u64, wrapper_args: [u64; 3]) -> Option<Boundary> {
    let [base, len, index_bits] = wrapper_args;
    let call_rsp = wrapper_rsp.checked_sub(shape.adjust)?;
    let entry_rsp = call_rsp.checked_sub(WORD)?;
    let frame = Span {
        base: entry_rsp.checked_sub(RED_ZONE)?,
        width: RED_ZONE + WORD,
    };
    let spill = Span {
        base: entry_rsp.checked_add_signed(shape.spill)?,
        width: WORD,
    };
    let len = u64::try_from(len as i64).ok()?;
    if len > MAX_ELEMENTS {
        return None;
    }
    let buffer = Span {
        base,
        width: len.checked_mul(WORD)?,
    };
    buffer.end()?;
    let index = index_bits as i64;
    let load = if index >= 0 && index < len as i64 {
        Some(Span {
            base: base.checked_add((index as u64).checked_mul(WORD)?)?,
            width: WORD,
        })
    } else {
        None
    };
    Some(Boundary {
        regs: [len, base, index_bits],
        entry_rsp,
        spill,
        frame,
        buffer,
        load,
    })
}

pub(super) fn caller_write_trace_fixture() -> (u64, std::ops::Range<u64>, std::ops::Range<u64>) {
    let boundary = replay(&extract(&CODE).unwrap(), WRAPPER_ENTRY, [0x2000, 3, 2]).unwrap();
    (
        boundary.entry_rsp,
        boundary.buffer.base..boundary.buffer.end().unwrap(),
        boundary.frame.base..boundary.frame.end().unwrap(),
    )
}

#[test]
fn machine_tv_call_boundary_byte_replay_extracts_call_and_both_memory_kinds() {
    let shape = extract(&CODE).unwrap();
    let decoded = disassemble(&CODE, 0).unwrap();
    assert_eq!(
        decoded.iter().map(|insn| insn.offset).collect::<Vec<_>>(),
        shape.starts
    );
    assert_eq!(shape.callee, 0x11);
    let boundary = replay(&shape, WRAPPER_ENTRY, [0x2000, 3, 2]).unwrap();
    assert_eq!(boundary.regs, [3, 0x2000, 2]);
    assert_eq!(boundary.entry_rsp, CALLEE_ENTRY);
    assert_eq!(boundary.entry_rsp % 16, 8);
    assert_eq!(
        boundary.spill,
        Span {
            base: 0xff0,
            width: 8
        }
    );
    assert_eq!(
        boundary.frame,
        Span {
            base: 0xf78,
            width: 136
        }
    );
    assert_eq!(
        boundary.load,
        Some(Span {
            base: 0x2010,
            width: 8
        })
    );
    let context = Context::new(&Config::new());
    let model = encode_pure_i64_module(
        "atom read_at(a: [i64], i: i64) -> i64 requires: true; ensures: true; body: { a[i] };",
        &context,
        true,
        RefinedAdmission::CompositeV26,
    )
    .unwrap()
    .pop()
    .unwrap();
    let (result, _, frame_use) = check_function_with_frame_memory(
        &CODE[shape.callee..],
        shape.callee as u64,
        &model,
        &BTreeMap::new(),
        &context,
    );
    assert_eq!(result, FunctionOutcome::Equivalent);
    assert!(frame_use.red_zone && frame_use.input && !frame_use.allocated);
}

#[test]
fn machine_tv_call_boundary_interval_matches_byte_sets_on_alignment_and_overlap_controls() {
    let shape = extract(&CODE).unwrap();
    for (base, len, index, disjoint, aligned) in [
        (0x2000, 3, 2, true, true),
        (0x1000, 1, 0, true, true),  // adjacent to return slot
        (0xf70, 1, 0, true, true),   // adjacent to red zone
        (0xf71, 1, 0, false, false), // one shared byte, red zone only
        (0xf80, 1, 0, false, true),  // entirely in unused protected red zone
        (0xff8, 1, 0, false, true),  // entirely inside return slot
        (0x2001, 1, 0, true, false),
        (0xff9, 0, 0, true, true),
    ] {
        let boundary = replay(&shape, WRAPPER_ENTRY, [base, len, index]).unwrap();
        let bytes = boundary.buffer.enumerate().unwrap();
        let frame = boundary.frame.enumerate().unwrap();
        assert_eq!(bytes.is_disjoint(&frame), disjoint);
        assert_eq!(boundary.buffer.disjoint(boundary.frame), Some(disjoint));
        assert_eq!(boundary.buffer.aligned(), aligned);
        if let Some(load) = boundary.load {
            assert_eq!(load.aligned(), aligned);
            assert_eq!(load.enumerate().unwrap().first().unwrap() & 7 == 0, aligned);
            assert_eq!(boundary.buffer.contains(load), Some(true));
            assert!(load.enumerate().unwrap().is_subset(&bytes));
        } else {
            assert!(bytes.is_empty());
        }
    }
    let boundary = replay(&shape, WRAPPER_ENTRY, [0x2000, 2, 1]).unwrap();
    let misaligned_load = Span {
        base: boundary.load.unwrap().base - 1,
        width: WORD,
    };
    assert!(boundary.buffer.aligned());
    assert_eq!(boundary.buffer.contains(misaligned_load), Some(true));
    assert!(!misaligned_load.aligned());
    for index in [i64::MIN, -1, 2, i64::MAX] {
        assert!(replay(&shape, WRAPPER_ENTRY, [0x2000, 2, index as u64])
            .unwrap()
            .load
            .is_none());
    }
}

#[test]
fn machine_tv_call_boundary_rejects_wrap_and_exposes_wrong_extraction() {
    let shape = extract(&CODE).unwrap();
    let wraps = Span {
        base: u64::MAX - 7,
        width: WORD,
    };
    let remaining = Span {
        base: 0,
        width: WORD,
    };
    assert_eq!(wraps.disjoint(remaining), None);
    assert!(wraps.enumerate().is_none());
    assert!(replay(&shape, WRAPPER_ENTRY, [wraps.base, 1, 0]).is_none());
    assert!(replay(&shape, 0x80, [0, 0, 0]).is_none());
    assert!(replay(&shape, 0, [0, 0, 0]).is_none());
    assert!(replay(&shape, WRAPPER_ENTRY, [0, MAX_ELEMENTS + 1, 0]).is_none());
    assert!(replay(&shape, WRAPPER_ENTRY, [0, u64::MAX, 0]).is_none());

    let boundary = replay(&shape, WRAPPER_ENTRY, [0xff8, 1, 0]).unwrap();
    let forgot_call_push = Span {
        base: boundary.frame.base + WORD,
        ..boundary.frame
    };
    let omitted_return_slot = Span {
        width: RED_ZONE,
        ..boundary.frame
    };
    assert_eq!(boundary.buffer.disjoint(boundary.frame), Some(false));
    assert_eq!(boundary.buffer.disjoint(omitted_return_slot), Some(true));
    let boundary = replay(&shape, WRAPPER_ENTRY, [0xf78, 1, 0]).unwrap();
    assert_eq!(boundary.buffer.disjoint(boundary.frame), Some(false));
    assert_eq!(boundary.buffer.disjoint(forgot_call_push), Some(true));

    for offset in [7, 8, 20, 32, 38, 42] {
        let mut wrong = CODE;
        wrong[offset] ^= 1;
        assert!(extract(&wrong).is_none(), "wrong byte at {offset:#x}");
    }
}
