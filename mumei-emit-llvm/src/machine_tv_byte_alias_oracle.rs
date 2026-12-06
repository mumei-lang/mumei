use super::{lift_symbolic_array_probe, Ast, Bool, Config, Context, SatResult, Solver, BV};
use std::collections::BTreeMap;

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

    fn overlaps(self, other: Self) -> bool {
        self.addresses()
            .any(|byte| other.addresses().any(|other_byte| byte == other_byte))
    }
}

#[derive(Default)]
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
