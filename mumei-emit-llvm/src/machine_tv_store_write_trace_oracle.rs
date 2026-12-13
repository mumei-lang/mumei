use super::{
    array_fixture_model, disassemble, lift, ByteMemory, Config, Context, FunctionOutcome, Span,
};
use crate::machine_tv::call_boundary_frame_replay::caller_write_trace_fixture;
use std::collections::BTreeMap;
use std::ops::Range;

type Bytes = BTreeMap<u64, u8>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Store {
    offset: usize,
    address: u64,
    width: u8,
}

impl Store {
    fn new(offset: usize, address: u64, width: u8) -> Self {
        Self {
            offset,
            address,
            width,
        }
    }
}

fn replay(code: &[u8], rsi: u64, rax: u64, rcx: u64, memory: Bytes) -> Option<(Vec<Store>, Bytes)> {
    replay_stores(code, 0, &[(6, rsi)], &[(0, rax), (1, rcx)], memory)
}

fn replay_stores(
    mut code: &[u8],
    mut offset: usize,
    bases: &[(u8, u64)],
    sources: &[(u8, u64)],
    mut memory: Bytes,
) -> Option<(Vec<Store>, Bytes)> {
    let mut trace = Vec::new();
    while code != [0xc3] {
        let (prefix, width, operands) = match code.strip_prefix(&[0x48]) {
            Some(rest) => (1, 8, rest),
            None => (0, 4, code),
        };
        let [0x89, mode, operands @ ..] = operands else {
            return None;
        };
        let base = mode & 7;
        if base == 4 || (base == 5 && mode >> 6 == 0) {
            return None;
        }
        let (size, displacement, rest) = match (mode >> 6, operands) {
            (0, rest) => (2, 0, rest),
            (1, [displacement, rest @ ..]) => (3, i64::from(*displacement as i8), rest),
            _ => return None,
        };
        let (_, base) = bases.iter().find(|(reg, _)| *reg == base)?;
        let (_, value) = sources.iter().find(|(reg, _)| *reg == (mode >> 3) & 7)?;
        let address = base.checked_add_signed(displacement)?;
        trace.push(Store::new(offset, address, width));
        for index in 0..width {
            let byte = (value >> (8 * index)) as u8;
            memory.insert(address.wrapping_add(u64::from(index)), byte);
        }
        code = rest;
        offset += prefix + size;
    }
    Some((trace, memory))
}

#[derive(Debug, PartialEq, Eq)]
enum Rejection {
    TraceMismatch,
    Wrap,
    ProtectedFrame,
    OutsideBuffer,
}

#[path = "machine_tv_pinned_writable_object_trace.rs"]
mod pinned_writable_object_trace;

fn compare(
    observed: &[Store],
    claimed: &[Store],
    caller: &Range<u64>,
    frame: &Range<u64>,
) -> Result<(), Rejection> {
    if observed != claimed {
        return Err(Rejection::TraceMismatch);
    }
    for store in observed {
        let end = store
            .address
            .checked_add(u64::from(store.width))
            .ok_or(Rejection::Wrap)?;
        if store.address < frame.end && frame.start < end {
            return Err(Rejection::ProtectedFrame);
        }
        if store.address < caller.start || end > caller.end {
            return Err(Rejection::OutsideBuffer);
        }
    }
    Ok(())
}

fn fixture() -> (Range<u64>, Range<u64>) {
    let (rsp, caller, frame) = caller_write_trace_fixture();
    assert_eq!(
        (rsp, &caller, &frame),
        (0xff8, &(0x2000..0x2018), &(0xf78..0x1000))
    );
    (caller, frame)
}

fn record_case(
    name: &str,
    code: &[u8],
    observed: &[Store],
    claimed: &[Store],
    verdict: &Result<(), Rejection>,
    outside_unchanged: bool,
) {
    let events = |stores: &[Store]| {
        stores
            .iter()
            .map(|s| [s.offset as u64, s.address, u64::from(s.width)])
            .collect::<Vec<_>>()
    };
    println!(
        "store_trace_replay {{\"case\":{name:?},\"code\":{code:?},\"observed\":{:?},\"claimed\":{:?},\"trace_verdict\":{:?},\"outside_unchanged\":{outside_unchanged}}}",
        events(observed), events(claimed), format!("{verdict:?}")
    );
}

#[test]
fn in_bounds_trace_and_final_bytes_agree_with_write_effect_oracle() {
    const FORWARD: &[u8] = &[0x48, 0x89, 0x46, 0x00, 0x89, 0x4e, 0x04, 0xc3];
    const REVERSE: &[u8] = &[0x89, 0x4e, 0x04, 0x48, 0x89, 0x46, 0x00, 0xc3];
    const END: &[u8] = &[0x48, 0x89, 0x46, 0x10, 0xc3];
    let (caller, frame) = fixture();
    let rax = 0x8877_6655_4433_2211;
    let rcx = 0xaabb_ccdd_1020_3040;
    let qword = (Span::new(caller.start, 8), rax);
    let dword = (Span::new(caller.start + 4, 4), rcx);
    let allowed = Span::new(caller.start, 24);
    let mut before = ByteMemory::default();
    before.write_le(Span::new(frame.end - 1, 1), 0x5a);
    before.write_le(Span::new(caller.end, 1), 0xa5);
    for (name, code, gold, reference, readback) in [
        (
            "forward",
            FORWARD,
            vec![Store::new(0, 0x2000, 8), Store::new(4, 0x2004, 4)],
            vec![qword, dword],
            0x1020_3040_4433_2211,
        ),
        (
            "reverse",
            REVERSE,
            vec![Store::new(0, 0x2004, 4), Store::new(3, 0x2000, 8)],
            vec![dword, qword],
            rax,
        ),
        (
            "end_adjacent",
            END,
            vec![Store::new(0, 0x2010, 8)],
            vec![(Span::new(0x2010, 8), rax)],
            0,
        ),
        ("empty", &[0xc3], vec![], vec![], 0),
    ] {
        let (trace, post) = replay(code, caller.start, rax, rcx, before.0.clone()).unwrap();
        let verdict = compare(&trace, &gold, &caller, &frame);
        assert_eq!(verdict, Ok(()));
        let mut expected = before.clone();
        assert_eq!(expected.write_trace_in_frame(allowed, &reference), Ok(()));
        assert_eq!(post, expected.0);
        assert_eq!(expected.read_le(qword.0), readback);
        let unchanged = before.unchanged_outside(&ByteMemory(post), allowed);
        assert!(unchanged);
        record_case(name, code, &trace, &gold, &verdict, unchanged);
    }
}

#[test]
fn transient_forbidden_store_and_restore_has_identical_final_state() {
    const CODE: &[u8] = &[0x48, 0x89, 0x46, 0x18, 0x48, 0x89, 0x4e, 0x18, 0xc3];
    let (caller, frame) = fixture();
    let original = 0x8877_6655_4433_2211;
    let outside = Span::new(caller.end, 8);
    let mut before = ByteMemory::default();
    before.write_le(outside, original);
    let (_, intermediate) = replay(
        &[0x48, 0x89, 0x46, 0x18, 0xc3],
        caller.start,
        0,
        original,
        before.0.clone(),
    )
    .unwrap();
    let allowed = Span::new(caller.start, 24);
    assert!(!before.unchanged_outside(&ByteMemory(intermediate), allowed));
    let (trace, post) = replay(CODE, caller.start, 0, original, before.0.clone()).unwrap();
    assert_eq!(before.0, post);
    let unchanged = before.unchanged_outside(&ByteMemory(post), allowed);
    assert!(unchanged);
    let gold = [Store::new(0, 0x2018, 8), Store::new(4, 0x2018, 8)];
    let verdict = compare(&trace, &gold, &caller, &frame);
    assert_eq!(verdict, Err(Rejection::OutsideBuffer));
    record_case(
        "transient_restore",
        CODE,
        &trace,
        &gold,
        &verdict,
        unchanged,
    );
}

#[test]
fn trace_rejects_one_byte_straddles_protected_frame_and_wrap() {
    let (caller, frame) = fixture();
    for (name, rsi, displacement, address, error) in [
        (
            "start_straddle",
            caller.start,
            0xff,
            0x1fff,
            Rejection::OutsideBuffer,
        ),
        (
            "end_straddle",
            caller.start,
            0x11,
            0x2011,
            Rejection::OutsideBuffer,
        ),
        (
            "protected_frame",
            frame.end - 1,
            0x00,
            0x0fff,
            Rejection::ProtectedFrame,
        ),
        ("wrap", u64::MAX - 3, 0x00, u64::MAX - 3, Rejection::Wrap),
    ] {
        let code = [0x48, 0x89, 0x46, displacement, 0xc3];
        let before = ByteMemory::default();
        let (trace, post) = replay(&code, rsi, u64::MAX, 0, before.0.clone()).unwrap();
        let gold = [Store::new(0, address, 8)];
        let verdict = compare(&trace, &gold, &caller, &frame);
        if error == Rejection::Wrap {
            assert_eq!(post.get(&u64::MAX), Some(&0xff));
            assert_eq!(post.get(&0), Some(&0xff));
        }
        let unchanged = before.unchanged_outside(&ByteMemory(post), Span::new(caller.start, 24));
        assert!(!unchanged);
        assert_eq!(verdict, Err(error));
        record_case(name, &code, &trace, &gold, &verdict, unchanged);
    }
}

#[test]
fn trace_rejects_wrong_width_address_order_and_missing_store() {
    const CODE: &[u8] = &[0x48, 0x89, 0x46, 0x00, 0x89, 0x4e, 0x04, 0xc3];
    let (caller, frame) = fixture();
    let before = ByteMemory::default();
    let (trace, post) = replay(CODE, caller.start, u64::MAX, 0, before.0.clone()).unwrap();
    let wide = Store::new(0, 0x2000, 8);
    let narrow = Store::new(4, 0x2004, 4);
    assert_eq!(compare(&trace, &[wide, narrow], &caller, &frame), Ok(()));
    let unchanged = before.unchanged_outside(&ByteMemory(post), Span::new(caller.start, 24));
    assert!(unchanged);
    for (name, wrong) in [
        ("too_narrow", vec![Store { width: 4, ..wide }, narrow]),
        ("too_wide", vec![wide, Store { width: 8, ..narrow }]),
        (
            "wrong_address",
            vec![
                Store {
                    address: 0x2001,
                    ..wide
                },
                narrow,
            ],
        ),
        ("reordered", vec![narrow, wide]),
        ("missing_store", vec![wide]),
    ] {
        let verdict = compare(&trace, &wrong, &caller, &frame);
        assert_eq!(verdict, Err(Rejection::TraceMismatch));
        record_case(name, CODE, &trace, &wrong, &verdict, unchanged);
    }
}

#[test]
fn unsupported_or_incomplete_streams_do_not_yield_a_trace() {
    for code in [
        &[][..],
        &[0x48, 0x89, 0x46],
        &[0x48, 0x89, 0x47, 0, 0xc3],
        &[0x66, 0x89, 0x46, 0, 0xc3],
        &[0xc3, 0xc3],
    ] {
        assert!(replay(code, 0x2000, 0, 0, BTreeMap::new()).is_none());
    }
    assert!(replay(&[0x89, 0x46, 0xff, 0xc3], 0, 0, 0, Bytes::new()).is_none());
    assert!(replay(&[0x89, 0x46, 0x01, 0xc3], u64::MAX, 0, 0, Bytes::new()).is_none());
    for code in [
        &[0x48, 0x89, 0x04, 0x24, 0xc3][..],
        &[0x48, 0x89, 0x05, 0, 0, 0, 0, 0xc3],
        &[0x48, 0x89, 0x80, 0, 0, 0, 0, 0xc3],
        &[0x48, 0x89, 0xc0, 0xc3],
        &[0x48, 0x89, 0x08, 0xc3],
        &[0x48, 0x89, 0x02, 0xc3],
    ] {
        assert!(replay_stores(code, 0, &[(0, 0x2000)], &[(0, 1)], Bytes::new()).is_none());
    }
}

#[test]
fn independently_replayed_caller_store_stays_outside_production_profile() {
    const CODE: &[u8] = &[0x48, 0x89, 0x4e, 0x00, 0xc3];
    let (caller, frame) = fixture();
    let (trace, _) = replay(CODE, caller.start, 0, 0x55, BTreeMap::new()).unwrap();
    assert_eq!(
        compare(&trace, &[Store::new(0, 0x2000, 8)], &caller, &frame),
        Ok(())
    );
    let context = Context::new(&Config::new());
    let decoded = disassemble(CODE, 0).unwrap();
    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded[0].mnemonic, "movq");
    assert!(matches!(
        lift(
            &decoded,
            CODE.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context
        ),
        Err(FunctionOutcome::OutsideProfile(_))
    ));
}
