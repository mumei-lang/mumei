use super::{
    array_fixture_model, assert_proved_equal, disassemble, lift, lift_symbolic_array_probe, Ast,
    Bool, Config, Context, FunctionOutcome, SatResult, Solver, BV,
};
use std::collections::BTreeMap;

#[path = "machine_tv_store_write_trace_oracle.rs"]
mod store_write_trace_oracle;

#[derive(Clone, Copy)]
struct Span {
    start: u64,
    bytes: u8,
}

impl Span {
    fn new(start: u64, bytes: u8) -> Self {
        Self { start, bytes }
    }

    fn addresses(self) -> impl Iterator<Item = u64> {
        (0..self.bytes).map(move |offset| self.start.wrapping_add(u64::from(offset)))
    }

    fn contains(self, address: u64) -> bool {
        address.wrapping_sub(self.start) < u64::from(self.bytes)
    }

    fn overlaps(self, other: Self) -> bool {
        self.addresses()
            .any(|byte| other.addresses().any(|other_byte| byte == other_byte))
    }
}

#[derive(Clone, Default)]
struct ByteMemory(BTreeMap<u64, u8>);

impl ByteMemory {
    fn read_le(&self, span: Span) -> u64 {
        assert!(span.bytes <= 8);
        let mut bytes = [0; 8];
        for (address, byte) in span.addresses().zip(&mut bytes) {
            *byte = self.0.get(&address).copied().unwrap_or(0);
        }
        u64::from_le_bytes(bytes)
    }

    fn write_le(&mut self, span: Span, value: u64) {
        assert!(span.bytes <= 8);
        for (address, byte) in span.addresses().zip(value.to_le_bytes()) {
            self.0.insert(address, byte);
        }
    }

    fn write_trace_in_frame(&mut self, frame: Span, writes: &[(Span, u64)]) -> Result<(), u64> {
        for &(span, _) in writes {
            assert!(span.bytes <= 8);
            if let Some(outside) = span.addresses().find(|&address| !frame.contains(address)) {
                return Err(outside);
            }
        }
        for &(span, value) in writes {
            self.write_le(span, value);
        }
        Ok(())
    }

    fn unchanged_outside(&self, post: &Self, frame: Span) -> bool {
        self.0
            .keys()
            .chain(post.0.keys())
            .copied()
            .filter(|&address| !frame.contains(address))
            .all(|address| {
                let byte = Span::new(address, 1);
                self.read_le(byte) == post.read_le(byte)
            })
    }
}

#[test]
fn overlap_requires_a_shared_byte_in_wrapping_address_space() {
    for ((a, a_bytes), (b, b_bytes), overlaps) in [
        ((5, 0), (5, 0), false),
        ((5, 0), (4, 8), false),
        ((5, 8), (5, 8), true),
        ((5, 8), (5, 1), true),
        ((5, 8), (12, 4), true),
        ((5, 8), (13, 4), false),
        ((u64::MAX, 1), (0, 1), false),
        ((u64::MAX, 2), (0, 1), true),
        ((u64::MAX - 1, 4), (0, 8), true),
        ((u64::MAX - 1, 4), (2, 8), false),
    ] {
        let (a, b) = (Span::new(a, a_bytes), Span::new(b, b_bytes));
        assert_eq!(a.overlaps(b), overlaps);
        assert_eq!(b.overlaps(a), overlaps);
    }
}

#[test]
fn overlapping_writes_change_only_the_bytes_written_in_order() {
    let start = u64::MAX - 1;
    let qword = Span::new(start, 8);
    let mut memory = ByteMemory::default();
    memory.write_le(Span::new(start - 1, 1), 0x13);
    memory.write_le(Span::new(6, 1), 0x37);
    memory.write_le(qword, 0x8877_6655_4433_2211);
    assert_eq!(memory.read_le(Span::new(u64::MAX, 4)), 0x5544_3322);
    memory.write_le(Span::new(u64::MAX, 4), 0xccbb_aa99);
    memory.write_le(Span::new(0, 1), 0xfe);
    let before_empty = memory.0.clone();
    memory.write_le(Span::new(0, 0), u64::MAX);
    assert_eq!(memory.0, before_empty);
    assert_eq!(memory.read_le(Span::new(0, 0)), 0);
    assert_eq!(memory.read_le(qword), 0x8877_66cc_bbfe_9911);
    assert_eq!(memory.read_le(Span::new(start - 1, 1)), 0x13);
    assert_eq!(memory.read_le(Span::new(6, 1)), 0x37);
}

#[test]
fn frame_replay_preserves_outside_bytes_and_orders_wrapping_overlap() {
    let frame = Span::new(u64::MAX - 1, 4);
    let before_frame = Span::new(u64::MAX - 2, 1);
    let after_frame = Span::new(2, 1);
    let mut before = ByteMemory::default();
    before.write_le(before_frame, 0x91);
    before.write_le(after_frame, 0x29);
    let trace = [
        (frame, 0x4433_2211),
        (Span::new(u64::MAX, 2), 0xaabb),
        (Span::new(2, 0), u64::MAX),
    ];

    let mut after = before.clone();
    assert_eq!(after.write_trace_in_frame(frame, &trace), Ok(()));
    assert_eq!(after.read_le(frame), 0x44aa_bb11);
    assert!(before.unchanged_outside(&after, frame));
    assert_eq!(after.read_le(before_frame), 0x91);
    assert_eq!(after.read_le(after_frame), 0x29);

    let mut reordered = before.clone();
    assert_eq!(
        reordered.write_trace_in_frame(frame, &[trace[1], trace[0], trace[2]]),
        Ok(())
    );
    assert_eq!(reordered.read_le(frame), 0x4433_2211);
    assert!(before.unchanged_outside(&reordered, frame));

    for (outside, corrupt_value) in [(before_frame, 0), (Span::new(3, 1), 0x77)] {
        let mut corrupt = after.clone();
        corrupt.write_le(outside, corrupt_value);
        assert!(!before.unchanged_outside(&corrupt, frame));
    }
}

#[test]
fn frame_checks_the_write_footprint_even_when_the_final_bytes_match() {
    let frame = Span::new(u64::MAX, 2);
    let outside = Span::new(1, 1);
    let mut before = ByteMemory::default();
    before.write_le(outside, 0x55);

    let crosses_boundary = (Span::new(0, 2), 0x5500);
    let restore_outside = [(outside, 0x66), (outside, 0x55)];
    for writes in [[(frame, 0xbeef), crosses_boundary], restore_outside] {
        let mut unguarded = before.clone();
        for (span, value) in writes {
            unguarded.write_le(span, value);
        }
        assert!(before.unchanged_outside(&unguarded, frame));

        let mut checked = before.clone();
        assert_eq!(checked.write_trace_in_frame(frame, &writes), Err(1));
        assert_eq!(checked.0, before.0);
    }

    let mut checked = before.clone();
    let empty_frame = Span::new(0, 0);
    assert_eq!(
        checked.write_trace_in_frame(empty_frame, &[(Span::new(1, 0), u64::MAX)]),
        Ok(())
    );
    assert_eq!(
        checked.write_trace_in_frame(empty_frame, &[(outside, 0x55)]),
        Err(1)
    );
    assert_eq!(checked.0, before.0);
}

#[test]
fn caller_array_reads_agree_but_real_byte_stores_remain_outside_profile() {
    let context = Context::new(&Config::new());
    let cell = Span::new(0x1000, 8);
    let mut before = ByteMemory::default();
    before.write_le(cell, 0x1122_3344_5566_7788);
    let mut post = before.clone();
    assert_eq!(
        post.write_trace_in_frame(cell, &[(cell, 0x8877_6655_4433_2211)]),
        Ok(())
    );
    assert_ne!(before.read_le(cell), post.read_le(cell));
    assert!(before.unchanged_outside(&post, cell));

    let (probe, elements) = lift_symbolic_array_probe(&["movq (%rsi), %rax"], &context);
    let entry = probe.symbolic_registers.unwrap();
    let first_element = elements
        .select(&BV::from_u64(&context, 0, 64))
        .as_bv()
        .unwrap();
    assert_proved_equal(
        &context,
        &probe.final_state.unwrap().registers[0],
        &first_element,
        "the read-only lift observes the same entry cell as the oracle",
    );
    let solver = Solver::new(&context);
    solver.assert(&entry[6]._eq(&BV::from_u64(&context, cell.start, 64)));
    solver.assert(&entry[1]._eq(&BV::from_u64(&context, post.read_le(cell), 64)));
    solver.assert(&first_element._eq(&BV::from_u64(&context, before.read_le(cell), 64)));
    assert_eq!(solver.check(), SatResult::Sat, "shared concrete pre-state");

    let store_then_load = [0x48, 0x89, 0x0e, 0x48, 0x8b, 0x06, 0xc3];
    let decoded = disassemble(&store_then_load, 0x2000).expect("decode caller store and load");
    let [store, load, ret] = decoded.as_slice() else {
        panic!("expected store, load and return: {decoded:?}");
    };
    assert_eq!(
        (store.mnemonic.as_str(), store.operands.as_str()),
        ("movq", "%rcx, (%rsi)")
    );
    assert_eq!(
        (load.mnemonic.as_str(), load.operands.as_str()),
        ("movq", "(%rsi), %rax")
    );
    assert_eq!(ret.mnemonic, "retq");
    assert!(matches!(
        lift(
            &decoded,
            store_then_load.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context,
        ),
        Err(FunctionOutcome::OutsideProfile(_)),
    ));
}

#[test]
fn array_elements_match_disjoint_cells_but_not_wrapped_index_aliases() {
    let context = Context::new(&Config::new());
    let (probe, elements) = lift_symbolic_array_probe(
        &["movq (%rsi,%rcx,8), %rax", "movq (%rsi,%r8,8), %rdx"],
        &context,
    );
    let state = probe.final_state.unwrap();
    let registers = probe.symbolic_registers.unwrap();
    let bv = |value| BV::from_u64(&context, value, 64);
    let mut memory = ByteMemory::default();
    let base = 0x1000;
    let first = Span::new(base, 8);
    let next = Span::new(base + 8, 8);
    memory.write_le(first, 0x8877_6655_4433_2211);
    memory.write_le(next, 0xffee_ddcc_bbaa_9900);
    assert!(!first.overlaps(next));
    let solver = Solver::new(&context);
    solver.assert(&registers[6]._eq(&bv(base)));
    solver.assert(&registers[1]._eq(&bv(0)));
    for (index, span) in [(0, first), (1, next)] {
        solver.assert(
            &elements
                .select(&bv(index))
                .as_bv()
                .unwrap()
                ._eq(&bv(memory.read_le(span))),
        );
    }

    solver.push();
    solver.assert(&registers[8]._eq(&bv(1)));
    assert_eq!(solver.check(), SatResult::Sat, "shared disjoint pre-state");
    let first_matches = state.registers[0]._eq(&bv(memory.read_le(first)));
    let next_matches = state.registers[2]._eq(&bv(memory.read_le(next)));
    solver.assert(&Bool::and(&context, &[&first_matches, &next_matches]).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "disjoint aligned cells agree"
    );
    solver.pop(1);

    let wrapped_index = 1_u64 << 61;
    let wrapped = Span::new(base.wrapping_add(wrapped_index << 3), 8);
    assert!(first.overlaps(wrapped));
    assert_eq!(memory.read_le(first), memory.read_le(wrapped));
    solver.assert(&registers[8]._eq(&bv(wrapped_index)));
    solver.assert(&state.registers[0]._eq(&state.registers[2]).not());
    assert_eq!(
        solver.check(),
        SatResult::Sat,
        "element keys do not merge on byte wrap"
    );
}

#[test]
fn fallback_shares_equal_starts_but_not_overlapping_byte_slices() {
    let context = Context::new(&Config::new());
    let (probe, _) = lift_symbolic_array_probe(
        &["movq (%r8,%rcx,2), %rax", "movq 8(%r8,%r9,2), %rdx"],
        &context,
    );
    let state = probe.final_state.unwrap();
    assert!(state.used_input_memory);
    let registers = probe.symbolic_registers.unwrap();
    let input = probe.initial_input_memory.unwrap();
    let bv = |value| BV::from_u64(&context, value, 64);
    let base = u64::MAX - 11;
    let first = Span::new(u64::MAX - 1, 8);
    let second = Span::new(2, 8);
    assert!(first.overlaps(second));
    let mut memory = ByteMemory::default();
    memory.write_le(first, 0x8877_6655_4433_2211);
    memory.write_le(Span::new(6, 4), 0xccbb_aa99);
    let first_value = memory.read_le(first);
    assert_eq!((first_value >> 32) as u32, memory.read_le(second) as u32);

    let solver = Solver::new(&context);
    solver.assert(&registers[8]._eq(&bv(base)));
    solver.assert(&registers[1]._eq(&bv(5)));
    solver.assert(
        &input
            .select(&bv(first.start))
            .as_bv()
            .unwrap()
            ._eq(&bv(first_value)),
    );

    solver.push();
    solver.assert(&registers[9]._eq(&bv(1)));
    assert_eq!(
        solver.check(),
        SatResult::Sat,
        "shared equal-start pre-state"
    );
    let first_matches = state.registers[0]._eq(&bv(first_value));
    let same_matches = state.registers[2]._eq(&bv(first_value));
    solver.assert(&Bool::and(&context, &[&first_matches, &same_matches]).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "equal starts observe one cell"
    );
    solver.pop(1);

    solver.assert(&registers[9]._eq(&bv(3)));
    solver.assert(
        &state.registers[0]
            .extract(63, 32)
            ._eq(&state.registers[2].extract(31, 0))
            .not(),
    );
    assert_eq!(
        solver.check(),
        SatResult::Sat,
        "fallback does not couple shared bytes"
    );
}
