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

// ---------- machine-TV stage-3 PR-3: aliasing-boundary witnesses ----------
//
// These witnesses pin the exact aliasing boundary of the memory profile in
// machine-checked form. They are evidence consolidation only: no production
// behavior changes, no semantic proof overclaim. The fallback coarseness is
// documented as a boundary, not a defect, and the reverse overlap-fidelity
// direction is explicitly not claimed anywhere.

/// Separation witness, half 1 (exhaustion over store operand forms): every
/// memory-store form that does not target the frame is outside the lifter
/// profile — there is no operand shape through which a write could reach
/// input memory at all. This is a structural/exhaustion pin over the operand
/// parser, not a semantic proof.
#[test]
fn non_frame_memory_store_forms_are_all_outside_profile() {
    let context = Context::new(&Config::new());
    // Encoding matrix: stores through the array pointer register directly,
    // through a scaled index form, through a positive/negative displacement,
    // through a copy of the pointer, and through a leaq-composed element
    // address. Every one must fail closed — the lifter admits stores to
    // frame memory only.
    let cases: &[(&str, &[u8])] = &[
        // movq %rcx, (%rsi); ret
        ("store through array pointer", &[0x48, 0x89, 0x0e, 0xc3]),
        // movq %rcx, 8(%rsi); ret
        (
            "store through displaced pointer",
            &[0x48, 0x89, 0x4e, 0x08, 0xc3],
        ),
        // movq %rcx, -8(%rsi); ret
        (
            "store through negative displacement",
            &[0x48, 0x89, 0x4e, 0xf8, 0xc3],
        ),
        // movq %rcx, (%rsi,%rax,8); ret  (scaled index store)
        (
            "store through scaled element form",
            &[0x48, 0x89, 0x0c, 0xc6, 0xc3],
        ),
        // leaq (%rsi,%rax,8), %rbx; movq %rcx, (%rbx); ret
        (
            "store through leaq-composed element address",
            &[0x48, 0x8d, 0x1c, 0xc6, 0x48, 0x89, 0x0b, 0xc3],
        ),
        // movq %rsi, %rbx; movq %rcx, (%rbx); ret  (store through copy)
        (
            "store through copied pointer",
            &[0x48, 0x89, 0xf3, 0x48, 0x89, 0x0b, 0xc3],
        ),
    ];
    for (what, bytes) in cases {
        let decoded = disassemble(bytes, 0x2000).expect("store forms decode");
        let outcome = lift(
            &decoded,
            bytes.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context,
        );
        assert!(
            matches!(outcome, Err(FunctionOutcome::OutsideProfile(_))),
            "{what}: non-frame memory stores must stay outside the profile"
        );
    }
}

/// Frame-store admission boundary pin: the only admitted frame-store form
/// is the 8-aligned negative displacement `disp(%rsp)` inside the red-zone
/// bounds `[-128, -8]`. Direct zero-displacement, positive displacement,
/// out-of-red-zone negative displacement, scaled-index, copy-propagated and
/// leaq-composed stack store forms must all fail closed — this is the
/// admission boundary the separation witness matrix documentation relies on.
#[test]
fn non_red_zone_frame_store_forms_fail_closed() {
    let context = Context::new(&Config::new());
    let cases: &[(&str, &[u8])] = &[
        // movq %rdi, (%rsp); ret  — zero displacement, outside [-128, -8]
        (
            "direct zero-displacement store",
            &[0x48, 0x89, 0x3c, 0x24, 0xc3],
        ),
        // movq %rdi, 8(%rsp); ret  — positive displacement, outside red zone
        (
            "positive displacement store",
            &[0x48, 0x89, 0x7c, 0x24, 0x08, 0xc3],
        ),
        // movq %rdi, -136(%rsp); ret  — beyond the red-zone lower bound
        (
            "beyond red-zone lower bound store",
            &[0x48, 0x89, 0xbc, 0x24, 0x78, 0xff, 0xff, 0xff, 0xc3],
        ),
        // movq %rdi, -128(%rsp,%rcx,8); ret  — scaled-index frame store
        (
            "scaled-index frame store",
            &[0x48, 0x89, 0xbc, 0xcc, 0x80, 0xff, 0xff, 0xff, 0xc3],
        ),
        // movq %rsp, %rbx; movq %rdi, -8(%rbx); ret  — copy-propagated rsp
        (
            "copy-propagated rsp store",
            &[0x48, 0x89, 0xe3, 0x48, 0x89, 0x7b, 0xf8, 0xc3],
        ),
        // leaq -8(%rsp), %rbx; movq %rdi, (%rbx); ret  — leaq-composed rsp
        (
            "leaq-composed rsp store",
            &[0x48, 0x8d, 0x5c, 0x24, 0xf8, 0x48, 0x89, 0x3b, 0xc3],
        ),
    ];
    for (what, bytes) in cases {
        let decoded = disassemble(bytes, 0x2000).expect("stack store forms decode");
        let outcome = lift(
            &decoded,
            bytes.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context,
        );
        assert!(
            matches!(outcome, Err(FunctionOutcome::OutsideProfile(_))),
            "{what}: non-red-zone frame store forms must fail closed"
        );
    }
    // positive control: the admitted boundary forms do lift — the matrix is
    // not vacuously rejecting everything
    for (what, bytes) in [
        (
            "admitted -8 displacement",
            &[0x48, 0x89, 0x7c, 0x24, 0xf8, 0xc3][..],
        ),
        (
            "admitted -128 red-zone boundary",
            &[0x48, 0x89, 0xbc, 0x24, 0x80, 0xff, 0xff, 0xff, 0xc3][..],
        ),
    ] {
        let decoded = disassemble(bytes, 0x2000).expect("admitted forms decode");
        let outcome = lift(
            &decoded,
            bytes.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context,
        );
        assert!(
            outcome.is_ok(),
            "{what}: boundary frame stores must be admitted"
        );
    }
}

/// Separation witness, half 2 (structural identity): lifting any admitted
/// sequence — including frame stores, input-memory reads and leaq-composed
/// element reads — leaves the input memory array as the *identical* Z3 AST.
/// The array is created once at lift start and never reassigned or stored;
/// this pins that frame writes cannot influence input-memory reads even
/// inside the lifter's own value construction.
///
/// Nonvacuity: the frame-store entries execute real admitted stores — the
/// only admitted frame-store form is the 8-aligned negative displacement
/// `disp(%rsp)` inside the red-zone bounds `[-128, -8]` (direct
/// zero-displacement, scaled-index, copy-propagated and leaq-composed stack
/// forms all fail closed, pinned in `non_frame_memory_store_forms_are_all_outside_profile`
/// and `misaligned_frame_memory_forms_fail_closed`). Each store sequence
/// carries a store-load readback positive control proved equal to the
/// stored seed value: if the store silently failed to execute, the readback
/// would read the disconnected initial frame cell and the control would
/// fail. The store sources are non-argument scratch registers (`rbx`/`r8`):
/// in this array fixture the argument register `rdi` is empirically not
/// seed-identical after lifter setup (an `rdi`-sourced readback control
/// fails), while `rbx`/`r8`/`rsi` are seed-identical — so the control
/// compares readbacks against scratch-register seeds only. A production mutation that also
/// stores frame writes into input memory breaks the AST identity half (the
/// reviewer mutation-control patch — `input_memory.store(...)` beside the
/// frame store — fails this witness), proving the witness load-bearing.
#[test]
fn input_memory_ast_is_identical_after_admitted_sequences() {
    let context = Context::new(&Config::new());
    // (sequence, readback control): the control is `(readback register,
    // stored source register)` — after the sequence the readback register
    // must equal the initial seed of the stored source register, which only
    // holds when the frame store genuinely executed.
    let rdx = 2usize;
    let rbx = 3usize;
    let r8 = 8usize;
    let cases: Vec<(Vec<&str>, Option<(usize, usize)>)> = vec![
        // pure input-memory / array-element reads — no stores at all
        (vec!["movq (%rsi), %rax"], None),
        (
            vec!["movq (%rsi,%rcx,8), %rax", "movq 8(%rsi,%rcx,8), %rdx"],
            None,
        ),
        (vec!["leaq 8(%rsi,%rax,8), %rbx", "movq (%rbx), %rax"], None),
        (vec!["movq (%r8,%rcx,2), %rax"], None), // free-memory fallback path
        // admitted frame stores: single slot, store-load readback
        (
            vec![
                "movq %rbx, -8(%rsp)",
                "movq -8(%rsp), %rdx",
                "movq (%rsi), %rax",
            ],
            Some((rdx, rbx)),
        ),
        // red-zone boundary slot -128
        (
            vec![
                "movq %r8, -128(%rsp)",
                "movq -128(%rsp), %rdx",
                "movq (%rsi,%rcx,8), %rax",
            ],
            Some((rdx, r8)),
        ),
        // distinct slots do not alias: store rbx and r8 to separate slots, read the rbx slot back
        (
            vec![
                "movq %rbx, -8(%rsp)",
                "movq %r8, -16(%rsp)",
                "movq -8(%rsp), %rdx",
                "movq (%rsi), %rax",
            ],
            Some((rdx, rbx)),
        ),
        // last-write-wins chain: the second store to the same slot is what
        // reads back — proves the store ordering is genuinely modeled
        (
            vec![
                "movq %r8, -8(%rsp)",
                "movq %rbx, -8(%rsp)",
                "movq -8(%rsp), %rdx",
                "movq (%rsi), %rax",
            ],
            Some((rdx, rbx)),
        ),
        // store-load-store chain interleaved with input-memory reads
        (
            vec![
                "movq %rbx, -8(%rsp)",
                "movq (%rsi), %rax",
                "movq -8(%rsp), %rdx",
                "movq %rdx, -16(%rsp)",
                "movq -16(%rsp), %rbx",
            ],
            Some((rbx, rbx)),
        ),
    ];
    for (sequence, readback) in cases {
        let (probe, _store) = lift_symbolic_array_probe(&sequence, &context);
        let initial = probe
            .initial_input_memory
            .as_ref()
            .expect("probe captures the initial input memory array");
        let state = probe.final_state.expect("sequence lifts to completion");
        if let Some((readback_register, source_register)) = readback {
            let seeds = probe
                .symbolic_registers
                .as_ref()
                .expect("probe captures the symbolic register seeds");
            assert_proved_equal(
                &context,
                &state.registers[readback_register],
                &seeds[source_register],
                &format!(
                    "store-load readback positive control for {sequence:?}:                      the frame store must genuinely execute for the readback to observe the stored value"
                ),
            );
        }
        assert_eq!(
            initial.get_z3_ast(),
            state.input_memory.get_z3_ast(),
            "input memory must be the identical array after {sequence:?} — no store path exists"
        );
    }
}

/// Fallback-conservativeness witness: the free-memory fallback model admits a
/// superset of byte-correlated memory behaviors. For concrete byte-correlated
/// memory contents at controlled overlapping offsets, a model assignment
/// reproducing every observed read exists (SAT). The reverse direction —
/// that every free-model behavior is byte-realizable — is false by the
/// coarseness witness below and is not claimed anywhere.
#[test]
fn free_memory_fallback_admits_byte_correlated_concrete_behaviors() {
    let context = Context::new(&Config::new());
    let (probe, _) = lift_symbolic_array_probe(
        &["movq (%r8,%rcx,1), %rax", "movq (%r8,%r9,1), %rdx"],
        &context,
    );
    let state = probe.final_state.unwrap();
    let registers = probe.symbolic_registers.unwrap();
    let input = probe.initial_input_memory.unwrap();
    let bv = |value| BV::from_u64(&context, value, 64);

    // Sweep overlapping start offsets 0..=8 in wrapping space: build the
    // concrete byte-correlated memory, read both spans as real hardware
    // would, and require a free-array assignment reproducing both reads.
    for delta in 0u64..=8 {
        let first = Span::new(u64::MAX - 3, 8);
        let second = Span::new((u64::MAX - 3).wrapping_add(delta), 8); // wrapping at the boundary
        let mut memory = ByteMemory::default();
        memory.write_le(Span::new(u64::MAX - 6, 8), 0x8877_6655_4433_2211);
        memory.write_le(Span::new(1, 8), 0xffee_ddcc_bbaa_9900);
        let first_value = memory.read_le(first);
        let second_value = memory.read_le(second);

        let solver = Solver::new(&context);
        solver.assert(&registers[8]._eq(&bv(0)));
        solver.assert(&registers[1]._eq(&bv(first.start)));
        solver.assert(&registers[9]._eq(&bv(second.start)));
        solver.assert(
            &input
                .select(&bv(first.start))
                .as_bv()
                .unwrap()
                ._eq(&bv(first_value)),
        );
        solver.assert(
            &input
                .select(&bv(second.start))
                .as_bv()
                .unwrap()
                ._eq(&bv(second_value)),
        );
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "free fallback must admit the byte-correlated behavior at delta {delta}: \
             first {first_value:#x} second {second_value:#x} — the model is a superset"
        );
        // The lifted registers read exactly those constrained cells: equality
        // with the concrete values is consistent (never contradictory).
        let agree = Solver::new(&context);
        agree.assert(&registers[8]._eq(&bv(0)));
        agree.assert(&registers[1]._eq(&bv(first.start)));
        agree.assert(&registers[9]._eq(&bv(second.start)));
        agree.assert(
            &input
                .select(&bv(first.start))
                .as_bv()
                .unwrap()
                ._eq(&bv(first_value)),
        );
        agree.assert(
            &input
                .select(&bv(second.start))
                .as_bv()
                .unwrap()
                ._eq(&bv(second_value)),
        );
        agree.assert(&state.registers[0]._eq(&bv(first_value)));
        agree.assert(&state.registers[2]._eq(&bv(second_value)));
        assert_eq!(
            agree.check(),
            SatResult::Sat,
            "delta {delta}: the lifted reads can agree with every byte-correlated concrete behavior"
        );
    }

    // Strictness of the superset, same construction: values that violate
    // byte coupling at overlapping starts — impossible in any real byte
    // memory — are *also* admissible in the fallback. At delta 4 the high
    // half of the first qword is byte-identical to the low half of the
    // second in real memory; the fallback imposes no such coupling. This
    // half is what a byte-faithful mutation of the fallback would fail,
    // keeping the witness load-bearing.
    let first = Span::new(0x8000, 8);
    let second = Span::new(0x8004, 8);
    let coupling_violating_first = 0xaabb_ccdd_1122_3344u64;
    let coupling_violating_second = 0x5566_7788_99aa_bbccu64;
    // In real byte memory, bits 32..64 of the first read would equal bits
    // 0..32 of the second: 0xaabb_ccdd vs 0x99aa_bbcc here — a violation.
    assert_ne!(
        (coupling_violating_first >> 32) as u32,
        coupling_violating_second as u32,
        "the chosen values are not byte-realizable at delta 4"
    );
    let solver = Solver::new(&context);
    solver.assert(&registers[8]._eq(&bv(0)));
    solver.assert(&registers[1]._eq(&bv(first.start)));
    solver.assert(&registers[9]._eq(&bv(second.start)));
    solver.assert(
        &input
            .select(&bv(first.start))
            .as_bv()
            .unwrap()
            ._eq(&bv(coupling_violating_first)),
    );
    solver.assert(
        &input
            .select(&bv(second.start))
            .as_bv()
            .unwrap()
            ._eq(&bv(coupling_violating_second)),
    );
    assert_eq!(
        solver.check(),
        SatResult::Sat,
        "the fallback admits even byte-impossible combinations at overlapping starts —          the superset is strict, and overlap fidelity is not claimed anywhere"
    );
}

/// Byte-boundary witness: overlapping-vs-distinct qword reads at controlled
/// byte offsets, exact boundary. In the free-memory fallback, reads at
/// distinct start addresses are independent cells even when the byte spans
/// overlap in real memory — the documented coarseness. Reads at equal starts
/// are one cell. The array-element-bound path has no such coarseness (the
/// element-indexed binding is exact) — pinned separately above.
#[test]
fn fallback_byte_boundary_distinct_starts_independent_equal_starts_coupled() {
    let context = Context::new(&Config::new());
    let (probe, _) = lift_symbolic_array_probe(
        &["movq (%r8,%rcx,1), %rax", "movq (%r8,%r9,1), %rdx"],
        &context,
    );
    let state = probe.final_state.unwrap();
    let registers = probe.symbolic_registers.unwrap();
    let bv = |value| BV::from_u64(&context, value, 64);
    let base = 0x4000u64;

    for delta in 0u64..=8 {
        let solver = Solver::new(&context);
        solver.assert(&registers[8]._eq(&bv(base)));
        solver.assert(&registers[1]._eq(&bv(0)));
        solver.assert(&registers[9]._eq(&bv(delta)));
        if delta == 0 {
            solver.assert(&state.registers[0]._eq(&state.registers[2]).not());
            assert_eq!(
                solver.check(),
                SatResult::Unsat,
                "equal start addresses observe one cell"
            );
        } else {
            // Even when the byte spans overlap in real memory (delta < 8),
            // the fallback cells are independent: inequality is satisfiable.
            // This is the exact coarseness boundary — conservativeness only,
            // never overlap fidelity.
            solver.assert(&state.registers[0]._eq(&state.registers[2]).not());
            assert_eq!(
                solver.check(),
                SatResult::Sat,
                "delta {delta}: distinct starts are independent cells even when byte spans overlap"
            );
            // ... and equality is equally satisfiable — the fallback imposes
            // no constraint either way across distinct starts.
            let equality = Solver::new(&context);
            equality.assert(&registers[8]._eq(&bv(base)));
            equality.assert(&registers[1]._eq(&bv(0)));
            equality.assert(&registers[9]._eq(&bv(delta)));
            equality.assert(&state.registers[0]._eq(&state.registers[2]));
            assert_eq!(
                equality.check(),
                SatResult::Sat,
                "delta {delta}: fallback imposes no cross-cell constraint at all"
            );
        }
    }
}

/// Misaligned frame forms fail closed: frame memory operands require
/// 8-aligned displacements, so byte-overlapping frame slots cannot be
/// constructed inside the profile at all — misalignment is a parse-level
/// rejection, never a semantic hazard.
#[test]
fn misaligned_frame_memory_forms_fail_closed() {
    let context = Context::new(&Config::new());
    let cases: &[(&str, &[u8])] = &[
        // movq %rax, -7(%rsp); ret  — misaligned frame store
        (
            "misaligned frame store",
            &[0x48, 0x89, 0x44, 0x24, 0xf9, 0xc3],
        ),
        // movq -7(%rsp), %rax; ret  — misaligned frame load
        (
            "misaligned frame load",
            &[0x48, 0x8b, 0x44, 0x24, 0xf9, 0xc3],
        ),
        // movq %rax, -4(%rsp); ret  — half-slot frame store
        (
            "half-slot frame store",
            &[0x48, 0x89, 0x44, 0x24, 0xfc, 0xc3],
        ),
    ];
    for (what, bytes) in cases {
        let decoded = disassemble(bytes, 0x2000).expect("frame forms decode");
        let outcome = lift(
            &decoded,
            bytes.len() as u64,
            &array_fixture_model(&context),
            &BTreeMap::new(),
            &context,
        );
        assert!(
            matches!(outcome, Err(FunctionOutcome::OutsideProfile(_))),
            "{what}: misaligned frame forms must fail closed"
        );
    }
}

/// Vacuous-witness mutation control: a comparison against unwritten memory
/// can never prove equality — fallback cells are unconstrained fresh cells,
/// so a witness that accidentally compared against an unwritten span (the
/// vacuity pattern of asserting nothing) cannot pass silently. This pins
/// that the byte-alias witnesses above are load-bearing.
#[test]
fn unwritten_memory_comparison_is_never_provable() {
    let context = Context::new(&Config::new());
    let (probe, _) = lift_symbolic_array_probe(&["movq (%r8,%rcx,1), %rax"], &context);
    let state = probe.final_state.unwrap();
    let registers = probe.symbolic_registers.unwrap();
    let bv = |value| BV::from_u64(&context, value, 64);
    let solver = Solver::new(&context);
    solver.assert(&registers[8]._eq(&bv(0x5000)));
    solver.assert(&registers[1]._eq(&bv(0)));
    // The concrete byte memory reads 0 at unwritten spans; the free fallback
    // does not — the cell is unconstrained, so equality with 0 (or any
    // constant) is not a theorem.
    solver.assert(&state.registers[0]._eq(&bv(0)));
    assert_eq!(
        solver.check(),
        SatResult::Sat,
        "a written-zero comparison is only a model, never a theorem"
    );
    let solver2 = Solver::new(&context);
    solver2.assert(&registers[8]._eq(&bv(0x5000)));
    solver2.assert(&registers[1]._eq(&bv(0)));
    solver2.assert(&state.registers[0]._eq(&bv(0)).not());
    assert_eq!(
        solver2.check(),
        SatResult::Sat,
        "nonzero is equally satisfiable — no unwritten-memory equality can be witnessed"
    );
}
