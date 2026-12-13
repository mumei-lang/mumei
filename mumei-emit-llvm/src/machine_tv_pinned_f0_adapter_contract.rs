use super::super::EVIDENCE;
use super::{feasible, pinned, qword, Exit, CASES, CONFIG_SHA};
use crate::machine_tv::disassemble;
use object::{Object, ObjectSection, ObjectSymbol};
use std::{collections::BTreeMap, ops::Range};
use z3::{
    ast::{Ast, BV},
    SatResult, Solver,
};

const ELF_SHA: &str = "5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce";
const MANIFEST_SHA: &str = "7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb";
const MAIN: u64 = 0x4010f0;
const SETUP: u64 = 0x4015ad;
const RESUME: u64 = 0x4015ea;
const CLEANED: u64 = 0x401600;
const STACK: u64 = 0x100080000;
const FRAME: Range<u64> = STACK - 0x38..STACK + 0x150;
const INTEGER: [usize; 6] = [7, 6, 2, 1, 8, 9];
const SAVED: [usize; 6] = [3, 5, 12, 13, 14, 15];
type Check<T> = Result<T, &'static str>;

struct Image<'a> {
    main: &'a [u8],
    wrapper: &'a [u8],
    wrapper_pc: u64,
    transfer_pc: u64,
}

fn symbol<'a>(file: &object::File<'a>, name: &str) -> (u64, &'a [u8]) {
    let mut matches = file.symbols().filter(|s| s.name() == Ok(name));
    let sym = matches.next().unwrap();
    assert!(matches.next().is_none());
    let section = file.section_by_index(sym.section_index().unwrap()).unwrap();
    (
        sym.address(),
        section
            .data_range(sym.address(), sym.size())
            .unwrap()
            .unwrap(),
    )
}

fn image<'a>(elf: &'a [u8], transfer: &[u8]) -> Image<'a> {
    let file = object::File::parse(elf).unwrap();
    assert_eq!(file.architecture(), object::Architecture::X86_64);
    assert_eq!(file.kind(), object::ObjectKind::Executable);
    let (main_pc, main) = symbol(&file, "main");
    let (wrapper_pc, wrapper) = symbol(&file, "sret_invoke6");
    let (transfer_pc, linked) = symbol(&file, "transfer");
    assert_eq!(main_pc, MAIN);
    assert_eq!(linked, transfer);
    assert_eq!(symbol(&file, "sret_target").0, transfer_pc);
    Image {
        main,
        wrapper,
        wrapper_pc,
        transfer_pc,
    }
}

fn span(code: &[u8], first: u64, range: Range<u64>) -> &[u8] {
    &code[(range.start - first) as usize..(range.end - first) as usize]
}

fn insns(code: &[u8], first: u64) -> Check<Vec<(u64, &[u8])>> {
    let decoded = disassemble(code, first).map_err(|_| "invalid adapter instructions")?;
    let ends = decoded
        .iter()
        .skip(1)
        .map(|i| i.offset as usize)
        .chain([code.len()]);
    Ok(decoded
        .iter()
        .zip(ends)
        .map(|(i, end)| (first + i.offset, &code[i.offset as usize..end]))
        .collect())
}

fn rel32(next: u64, bytes: &[u8]) -> Check<u64> {
    let disp = i32::from_le_bytes(bytes.try_into().map_err(|_| "invalid rel32")?);
    next.checked_add_signed(i64::from(disp))
        .ok_or("relative target wraps")
}

struct Cpu {
    regs: [Option<u64>; 16],
    stack: BTreeMap<u64, u64>,
}

impl Cpu {
    fn reg(&self, n: usize) -> Check<u64> {
        self.regs[n].ok_or("uninitialized adapter register")
    }

    fn load(&self, address: u64) -> Check<u64> {
        self.stack
            .get(&address)
            .copied()
            .ok_or("uninitialized adapter stack word")
    }

    fn store(&mut self, address: u64, value: u64) -> Check<()> {
        if address % 8 != 0 || !(STACK - 0x38..STACK).contains(&address) {
            return Err("adapter store outside call scratch");
        }
        self.stack.insert(address, value);
        Ok(())
    }

    fn record_call(&mut self, address: u64) -> Check<()> {
        if address != STACK + 0x28 {
            return Err("wrong call observation slot");
        }
        self.stack.insert(address, 1);
        Ok(())
    }

    fn adjust(&mut self, n: i64) -> Check<u64> {
        let rsp = self
            .reg(4)?
            .checked_add_signed(n)
            .ok_or("stack arithmetic wraps")?;
        self.regs[4] = Some(rsp);
        Ok(rsp)
    }

    fn address(&self, disp: &[u8]) -> Check<u64> {
        let disp = match disp {
            [d] => i64::from(*d as i8),
            [a, b, c, d] => i64::from(i32::from_le_bytes([*a, *b, *c, *d])),
            _ => return Err("unsupported stack address"),
        };
        self.reg(4)?
            .checked_add_signed(disp)
            .ok_or("stack address wraps")
    }

    fn push(&mut self, v: u64) -> Check<()> {
        let rsp = self.adjust(-8)?;
        self.store(rsp, v)
    }

    fn pop(&mut self) -> Check<u64> {
        let v = self.load(self.reg(4)?)?;
        self.adjust(8)?;
        Ok(v)
    }
}

fn replay(
    image: &Image<'_>,
    object: u64,
    args: [u64; 6],
    callee: impl FnOnce(u64, [u64; 6]) -> Check<u64>,
) -> Check<u64> {
    let start = object.checked_sub(32).ok_or("mapping wraps")?;
    let end = object.checked_add(64).ok_or("mapping wraps")?;
    if start < FRAME.end && FRAME.start < end {
        return Err("mapping overlaps modeled frame");
    }
    if object % 8 != 0 {
        return Err("unaligned result object");
    }
    let mut cpu = Cpu {
        regs: [None; 16],
        stack: BTreeMap::new(),
    };
    for r in SAVED {
        cpu.regs[r] = Some(0xab00 + r as u64);
    }
    cpu.regs[3] = Some(object);
    cpu.regs[4] = Some(STACK);
    cpu.stack.insert(STACK + 0xc0, 0); // Positive capture: fault selector.
    for (i, v) in args.into_iter().enumerate() {
        cpu.stack.insert(STACK + 0xc8 + i as u64 * 8, v);
    }
    let saved = SAVED.map(|r| cpu.regs[r]);
    let mut callee = Some(callee);
    let mut expected_pc = SETUP;
    let main = insns(span(image.main, MAIN, SETUP..RESUME), SETUP)?;
    let wrapper = insns(image.wrapper, image.wrapper_pc)?;
    let resume = insns(span(image.main, MAIN, RESUME..CLEANED), RESUME)?;
    for (pc, bytes) in main.into_iter().chain(wrapper).chain(resume) {
        if expected_pc != pc {
            return Err("unexpected adapter control flow");
        }
        let next = pc + bytes.len() as u64;
        expected_pc = next;
        match bytes {
            [0xff, 0xb4, 0x24, disp @ ..] => cpu.push(cpu.load(cpu.address(disp)?)?)?,
            [0x48, 0x8d, 0x3d, disp @ ..] => cpu.regs[7] = Some(rel32(next, disp)?),
            [rex @ (0x48 | 0x4c), 0x8b, mode, 0x24, disp @ ..]
                if mode & 7 == 4 && matches!(mode >> 6, 1 | 2) =>
            {
                let reg = usize::from((mode >> 3) & 7) + 8 * usize::from(rex & 4 != 0);
                cpu.regs[reg] = Some(cpu.load(cpu.address(disp)?)?);
            }
            [rex @ (0x48 | 0x49 | 0x4c | 0x4d), 0x89, mode] if mode >> 6 == 3 => {
                let src = usize::from((mode >> 3) & 7) + 8 * usize::from(rex & 4 != 0);
                let dst = usize::from(mode & 7) + 8 * usize::from(rex & 1 != 0);
                cpu.regs[dst] = Some(cpu.reg(src)?);
            }
            [0xe8, disp @ ..] if next == RESUME => {
                if rel32(next, disp)? != image.wrapper_pc || cpu.reg(4)? % 16 != 0 {
                    return Err("invalid wrapper dispatch or alignment");
                }
                cpu.push(next)?;
                expected_pc = image.wrapper_pc;
            }
            [0x53] => cpu.push(cpu.reg(3)?)?,
            [op @ (0x5b | 0x5a | 0x5e)] => cpu.regs[usize::from(op & 7)] = Some(cpu.pop()?),
            [0x48, 0x83, op @ (0xec | 0xc4), imm] => {
                let n = i64::from(*imm as i8);
                cpu.adjust(if *op == 0xec { -n } else { n })?;
            }
            [0x4c, 0x89, 0x1c, 0x24] => cpu.store(cpu.reg(4)?, cpu.reg(11)?)?,
            [0xff, 0xd3] => {
                if cpu.reg(3)? != image.transfer_pc {
                    return Err("wrong indirect target");
                }
                if cpu.reg(4)? % 16 != 0 {
                    return Err("unaligned callee call");
                }
                cpu.push(next)?;
                let regs = INTEGER.map(|r| cpu.reg(r));
                let [hidden, a, b, c, d, e] = regs;
                let rsp = cpu.reg(4)?;
                let entered = [a?, b?, c?, d?, e?, cpu.load(rsp + 8)?];
                if hidden? != object {
                    return Err("wrong hidden result pointer");
                }
                if entered != args {
                    return Err("wrong INTEGER binding");
                }
                let returned = callee.take().ok_or("multiple transfer calls")?(hidden?, entered)?;
                if cpu.pop()? != next {
                    return Err("bad callee continuation");
                }
                for r in [0, 1, 2, 6, 7, 8, 9, 10, 11] {
                    cpu.regs[r] = None;
                }
                cpu.regs[0] = Some(returned);
            }
            [0xc3] => {
                let ret = cpu.pop()?;
                if ret != RESUME || cpu.reg(4)? != STACK - 16 {
                    return Err("bad wrapper continuation");
                }
                if cpu.reg(0)? != object {
                    return Err("wrong sret return pointer");
                }
                expected_pc = ret;
            }
            [0x48, 0xc7, 0x44, 0x24, 0x38, 1, 0, 0, 0] if pc == RESUME => {
                cpu.record_call(cpu.reg(4)? + 0x38)?;
            }
            _ => return Err("unsupported adapter instruction"),
        }
    }
    if expected_pc != CLEANED
        || callee.is_some()
        || cpu.reg(4)? != STACK
        || SAVED.map(|r| cpu.regs[r]) != saved
    {
        return Err("adapter did not restore frame or callee-saved registers");
    }
    let pointer = cpu.reg(1)?;
    if pointer != object {
        return Err("wrong sret return pointer");
    }
    Ok(pointer)
}

fn check_lifetime_bindings(main: &[u8]) -> Check<()> {
    let at = |pc, n| span(main, MAIN, pc..pc + n);
    // The positive-config slice binds the successful mmap result to R12,
    // adds the configured object offset in RBX, and checks RBX alignment.
    for (pc, expected) in [
        (
            0x401102,
            &[
                0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x55, 0x53, 0x48, 0x81, 0xec, 0x18, 0x01, 0, 0,
            ][..],
        ),
        (0x4010f4, &[0x41, 0x57][..]),
        (
            0x40141b,
            &[
                0x48, 0x8b, 0xb4, 0x24, 0x88, 0, 0, 0, 0x48, 0x39, 0xd6, 0x0f, 0x85, 0x3c, 0xfd,
                0xff, 0xff,
            ][..],
        ),
        (
            0x401452,
            &[
                0x45, 0x31, 0xc9, 0x41, 0x83, 0xc8, 0xff, 0xb9, 0x22, 0, 0, 0, 0x31, 0xff, 0xba, 3,
                0, 0, 0,
            ][..],
        ),
        (
            0x40146a,
            &[
                0x49, 0x89, 0xc4, 0x48, 0x83, 0xf8, 0xff, 0x0f, 0x84, 0x63, 3, 0, 0,
            ][..],
        ),
        (0x401477, &[0x48, 0x8b, 0x9c, 0x24, 0x90, 0, 0, 0][..]),
        (0x401492, &[0x4c, 0x01, 0xe3][..]),
        (
            0x401495,
            &[0x48, 0x83, 0xbc, 0x24, 0xc0, 0, 0, 0, 1, 0x75, 4][..],
        ),
        (0x4014a9, &[0xf6, 0xc3, 7, 0x0f, 0x85, 0x2f, 2, 0, 0][..]),
        (
            0x40160f,
            &[
                0x48, 0x83, 0xf8, 4, 0x75, 4, 0x41, 0xf6, 0x14, 0x24, 0x48, 0x83, 0xbc, 0x24, 0xc0,
                0, 0, 0, 6, 0x0f, 0x85, 0, 1, 0, 0,
            ][..],
        ),
        (
            0x401728,
            &[
                0x4c, 0x8b, 0x84, 0x24, 0x80, 0, 0, 0, 0x48, 0x8b, 0x3c, 0x24, 0x48, 0x89, 0xde,
                0x48, 0x89, 0x4c, 0x24, 0x18, 0x4c, 0x89, 0xc2, 0x4c, 0x89, 0x44, 0x24, 0x10,
            ][..],
        ),
        (
            0x401749,
            &[
                0x48, 0x8b, 0x94, 0x24, 0x98, 0, 0, 0, 0x4c, 0x89, 0xe6, 0x4c, 0x89, 0xef,
            ][..],
        ),
        (
            0x40175c,
            &[
                0x4c, 0x8b, 0x44, 0x24, 0x10, 0x48, 0x8b, 0x94, 0x24, 0xa0, 0, 0, 0, 0x4c, 0x89,
                0xf7, 0x4a, 0x8d, 0x34, 0x03,
            ][..],
        ),
        (
            0x4014b2,
            &[
                0x48, 0x8b, 0x94, 0x24, 0x98, 0, 0, 0, 0x8b, 0xb4, 0x24, 0xa8, 0, 0, 0, 0x4c, 0x89,
                0xe7,
            ][..],
        ),
        (
            0x4014c9,
            &[
                0x48, 0x8b, 0x94, 0x24, 0x80, 0, 0, 0, 0x8b, 0xb4, 0x24, 0xb0, 0, 0, 0, 0x48, 0x89,
                0xdf,
            ][..],
        ),
        (
            0x4014e0,
            &[
                0x48, 0x8b, 0xbc, 0x24, 0x80, 0, 0, 0, 0x48, 0x8b, 0x94, 0x24, 0xa0, 0, 0, 0, 0x8b,
                0xb4, 0x24, 0xa8, 0, 0, 0, 0x48, 0x01, 0xdf,
            ][..],
        ),
        (
            0x4016cc,
            &[0x48, 0x8b, 0xb4, 0x24, 0x88, 0, 0, 0, 0x4c, 0x89, 0xe7][..],
        ),
    ] {
        if at(pc, expected.len() as u64) != expected {
            return Err("changed allocation or initialization binding");
        }
    }
    for (pc, target) in [
        (0x401465, 0x401070),
        (0x4014c4, 0x401080),
        (0x4014db, 0x401080),
        (0x4014fa, 0x401080),
        (0x4015a8, 0x4010b0),
        (0x401744, 0x4010b0),
        (0x401757, 0x4010b0),
        (0x401770, 0x4010b0),
        (0x4016d7, 0x4010c0),
    ] {
        let [0xe8, disp @ ..] = at(pc, 5) else {
            return Err("missing lifetime call");
        };
        if rel32(pc + 5, disp)? != target {
            return Err("changed lifetime call target");
        }
    }
    Ok(())
}

struct Mapping {
    bytes: [u8; 96],
    object: u64,
    live: bool,
    trace: Vec<(usize, u8)>,
}

impl Mapping {
    fn new(address: u64, guard: u8, fill: u8) -> Check<Self> {
        let object = address.checked_add(32).ok_or("mapping wraps")?;
        address.checked_add(96).ok_or("mapping wraps")?;
        let mut bytes = [guard; 96];
        bytes[32..64].fill(fill);
        Ok(Self {
            bytes,
            object,
            live: true,
            trace: Vec::new(),
        })
    }

    fn store(&mut self, pointer: u64, pc: usize, disp: u8, data: &[u8]) -> Check<()> {
        if !self.live {
            return Err("store outside mapping lifetime");
        }
        let address = pointer.checked_add(u64::from(disp)).ok_or("store wraps")?;
        let offset = address
            .checked_sub(self.object)
            .ok_or("store outside object")?;
        let end = offset.checked_add(data.len() as u64).ok_or("store wraps")?;
        if end > 32 {
            return Err("store outside object");
        }
        self.bytes[32 + offset as usize..32 + end as usize].copy_from_slice(data);
        self.trace.push((pc, disp));
        Ok(())
    }

    fn release(&mut self, address: u64, size: u64) -> Check<()> {
        if !self.live || address != self.object - 32 || size != 96 {
            return Err("invalid mapping release");
        }
        self.live = false;
        Ok(())
    }

    fn observe(&self, offset: usize, size: usize) -> Check<&[u8]> {
        if !self.live {
            return Err("observation outside mapping lifetime");
        }
        let end = offset.checked_add(size).ok_or("observation wraps")?;
        self.bytes
            .get(offset..end)
            .ok_or("observation outside mapping")
    }
}

fn positive_config(config: &[u8]) -> Check<()> {
    if config.len() != 144
        || &config[..8] != b"MSRTCFG1"
        || [8, 16, 24, 32, 40, 48, 56, 80, 88].map(|p| qword(config, p))
            != [1, 4, 32, 96, 32, 32, 32, 6, 0]
    {
        return Err("outside positive caller configuration");
    }
    let guard = qword(config, 64);
    let fill = qword(config, 72);
    if !(1..=255).contains(&guard) || !(1..=255).contains(&fill) || guard == fill {
        return Err("invalid caller fill bytes");
    }
    Ok(())
}

fn exit_at<'ctx>(
    inputs: &[BV<'ctx>; 6],
    base: &BV<'ctx>,
    paths: &[Exit<'ctx>],
    solver: &Solver<'ctx>,
    pointer: u64,
    args: [u64; 6],
    memory: &mut Mapping,
) -> Check<u64> {
    solver.push();
    let outcome = (|| {
        let word = |v| BV::from_u64(base.get_ctx(), v, 64);
        solver.assert(&base._eq(&word(pointer)));
        for (input, v) in inputs.iter().zip(args) {
            solver.assert(&input._eq(&word(v)));
        }
        let mut selected = None;
        for exit in paths {
            if feasible(solver, &exit.guard)? && selected.replace(exit).is_some() {
                return Err("ambiguous transfer exit");
            }
        }
        let exit = selected.ok_or("outside verified callee domain")?;
        solver.assert(&exit.guard);
        if solver.check() != SatResult::Sat {
            return Err("unresolved callee exit");
        }
        let model = solver.get_model().ok_or("missing model")?;
        let eval = |v: &BV<'ctx>| {
            model
                .eval(v, false)
                .and_then(|v| v.as_u64())
                .ok_or("unresolved callee word")
        };
        let returned = eval(&exit.pointer)?;
        for (pc, disp, v) in &exit.stores {
            memory.store(returned, *pc, *disp, &eval(v)?.to_le_bytes())?;
        }
        Ok(returned)
    })();
    solver.pop(1);
    outcome
}

pub(super) fn check_adapter<'ctx>(
    case: &str,
    captures: [&str; 4],
    transfer: &[u8],
    inputs: &[BV<'ctx>; 6],
    base: &BV<'ctx>,
    paths: &[Exit<'ctx>],
    solver: &Solver<'ctx>,
) {
    let manifest = std::fs::read(format!("{EVIDENCE}MANIFEST.md")).unwrap();
    assert_eq!(mumei_core::native_bundle::sha256(&manifest), MANIFEST_SHA);
    let elf = pinned(case, &format!("{case}-adapter-executable"), ELF_SHA);
    let image = image(&elf, transfer);
    check_lifetime_bindings(image.main).unwrap();
    for (i, (config_sha, result_sha)) in CONFIG_SHA.into_iter().zip(captures).enumerate() {
        let config = pinned(case, &format!("{case}-positive-{i}-config.bin"), config_sha);
        let result = pinned(case, &format!("{case}-positive-{i}-result.bin"), result_sha);
        positive_config(&config).unwrap();
        assert_eq!(result.len(), 224);
        assert_eq!(&result[..8], b"MSRTRES1");
        assert_eq!(
            [8, 16, 24, 48, 56, 64, 72, 80, 88].map(|p| qword(&result, p)),
            [1, 0, 1, 1, 32, 32, 32, 32, 6]
        );
        let object = qword(&result, 32);
        let address = object.checked_sub(32).unwrap();
        let guard = u8::try_from(qword(&config, 64)).unwrap();
        let fill = u8::try_from(qword(&config, 72)).unwrap();
        let mut memory = Mapping::new(address, guard, fill).unwrap();
        assert_eq!(memory.observe(32, 32).unwrap(), &result[96..128]);
        let args = [96, 104, 112, 120, 128, 136].map(|p| qword(&config, p));
        let returned = replay(&image, memory.object, args, |ptr, entered| {
            exit_at(inputs, base, paths, solver, ptr, entered, &mut memory)
        })
        .unwrap();
        assert_eq!(returned, qword(&result, 40));
        assert_eq!(memory.trace, [(0x5b, 0), (0x5e, 8), (0x62, 16), (0x66, 24)]);
        assert_eq!(memory.observe(32, 32).unwrap(), &result[128..160]);
        assert_eq!(memory.observe(0, 32).unwrap(), &result[160..192]);
        assert_eq!(memory.observe(64, 32).unwrap(), &result[192..224]);
        memory.release(address, qword(&config, 32)).unwrap();
    }
}

#[test]
fn pinned_f0_adapter_raw_controls_and_object_lease() {
    let case = CASES[0].0;
    let elf = pinned(case, &format!("{case}-adapter-executable"), ELF_SHA);
    let file = object::File::parse(elf.as_slice()).unwrap();
    let (_, transfer) = symbol(&file, "transfer");
    let baseline = image(&elf, transfer);
    assert_eq!(check_lifetime_bindings(baseline.main), Ok(()));
    let object = 0x2020;
    let args = [1, 2, 3, 4, 5, 6];
    assert_eq!(replay(&baseline, object, args, |p, _| Ok(p)), Ok(object));
    assert_eq!(
        replay(&baseline, object, args, |p, _| Ok(p + 8)),
        Err("wrong sret return pointer")
    );
    assert_eq!(
        replay(&baseline, STACK, args, |p, _| Ok(p)),
        Err("mapping overlaps modeled frame")
    );
    assert_eq!(
        replay(&baseline, object + 1, args, |p, _| Ok(p)),
        Err("unaligned result object")
    );
    for (offset, byte, error) in [
        (8, 0x10, "wrong INTEGER binding"),
        (16, 0xd7, "wrong hidden result pointer"),
        (41, 0xd0, "unsupported adapter instruction"),
        (35, 8, "unaligned callee call"),
        (45, 24, "bad wrapper continuation"),
        (
            46,
            0x5e,
            "adapter did not restore frame or callee-saved registers",
        ),
    ] {
        let mut wrapper = baseline.wrapper.to_vec();
        wrapper[offset] = byte;
        let changed = Image {
            wrapper: &wrapper,
            ..baseline
        };
        assert_eq!(replay(&changed, object, args, |p, _| Ok(p)), Err(error));
    }
    let mut main = baseline.main.to_vec();
    main[(0x4015ba - MAIN) as usize] ^= 1;
    let changed = Image {
        main: &main,
        ..baseline
    };
    assert_eq!(
        replay(&changed, object, args, |_, _| panic!(
            "unexpected target entry"
        )),
        Err("wrong indirect target")
    );
    main[(0x4016d8 - MAIN) as usize] ^= 1;
    assert_eq!(
        check_lifetime_bindings(&main),
        Err("changed lifetime call target")
    );

    let mut memory = Mapping::new(object - 32, 0xc3, 0xa5).unwrap();
    let config = pinned(
        case,
        &format!("{case}-positive-0-config.bin"),
        CONFIG_SHA[0],
    );
    for offset in [32, 40, 88] {
        let mut bad = config.clone();
        bad[offset] ^= 1;
        assert_eq!(
            positive_config(&bad),
            Err("outside positive caller configuration")
        );
    }
    let initial = memory.bytes;
    assert_eq!(
        memory.store(object, 0, 31, &[0, 0]),
        Err("store outside object")
    );
    assert_eq!(
        memory.store(object, 0, 32, &[0xc3]),
        Err("store outside object")
    );
    assert_eq!(
        memory.store(object - 1, 0, 0, &[0]),
        Err("store outside object")
    );
    assert_eq!(
        memory.store(object - 1, 1, 0, &[0xc3]),
        Err("store outside object")
    );
    assert_eq!(memory.bytes, initial);
    assert_eq!(
        memory.release(object - 32, 32),
        Err("invalid mapping release")
    );
    memory.release(object - 32, 96).unwrap();
    assert_eq!(
        memory.observe(0, 32),
        Err("observation outside mapping lifetime")
    );
    assert_eq!(
        memory.store(object, 0, 0, &[0]),
        Err("store outside mapping lifetime")
    );
    assert!(matches!(
        Mapping::new(u64::MAX - 31, 0xc3, 0xa5),
        Err("mapping wraps")
    ));
}
