use super::{compare, replay_stores, ByteMemory, Bytes, Rejection, Span, Store};
use mumei_core::native_bundle::sha256;
use object::{Architecture, Object, ObjectSection, ObjectSymbol};

#[path = "machine_tv_pinned_f0_paths.rs"]
mod all_paths;

const EVIDENCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/"
);
const OBJECT_SHA: &str = "ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855";
const TAIL: usize = 0x5b;
const RET_END: usize = 0x6b;
const OBJECT_SIZE: u8 = 32;
const CONFIG_SHA: [&str; 4] = [
    "0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b",
    "321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2",
    "0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7",
    "36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07",
];
const CASES: [(&str, &str, [&str; 4]); 2] = [
    (
        "py03-d01",
        "3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241",
        [
            "f3fb88919e6531867cef01e9f347bf87f2b21b7c028d5b6affc475d997765db6",
            "d0371db570398902f15e3d6b759b2089a91ac9428435ead77e8e94c697c33e5e",
            "0c42f53baea947ee7e30ad4f471d8e79d50b1c1319452cbee7297546d64303d6",
            "16824691e8cbdfc4cebda8a9c476f699bd4ecb426cbba9d1cf7cf68bf7e3bd27",
        ],
    ),
    (
        "py03-d06",
        "d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f",
        [
            "b353b481f81ded0cc7b075b86bdd6b020351b5f852e1a70f9f2238570d8ddeac",
            "f5d394bf9e4bc697efd51e60780c85b955075f513a6755b6e419a44b865feddb",
            "0872eb0f52cdaf427eca84b3fc4489214e2367879bc2e606d7532fcda556ce31",
            "55ee48d353c199849258cc01a82daed1385d3795fc8a150a17b1d19ac167c1d5",
        ],
    ),
];

fn pinned(case: &str, file: &str, digest: &str) -> Vec<u8> {
    let bytes = std::fs::read(format!("{EVIDENCE}{case}/{file}")).unwrap();
    verify_pin(bytes, digest)
        .unwrap_or_else(|actual| panic!("{case}/{file}: expected SHA-256 {digest}, got {actual}"))
}

fn verify_pin(bytes: Vec<u8>, expected: &str) -> Result<Vec<u8>, String> {
    let digest = sha256(&bytes);
    if digest == expected {
        Ok(bytes)
    } else {
        Err(digest)
    }
}

fn transfer_tail(object: &[u8]) -> &[u8] {
    &transfer_bytes(object)[TAIL..RET_END]
}

fn transfer_bytes(object: &[u8]) -> &[u8] {
    let file = object::File::parse(object).unwrap();
    assert_eq!(file.architecture(), Architecture::X86_64);
    let symbol = file.symbols().find(|s| s.name() == Ok("transfer")).unwrap();
    assert_eq!(symbol.size(), 139);
    let section = file
        .section_by_index(symbol.section_index().unwrap())
        .unwrap();
    section
        .data_range(symbol.address(), symbol.size())
        .unwrap()
        .unwrap()
}

fn qword(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn initial_bytes(base: u64, object: &[u8], guard: u8) -> Bytes {
    let extent = u64::from(OBJECT_SIZE);
    let begin = base.checked_sub(extent).unwrap();
    let end = base.checked_add(2 * extent).unwrap();
    assert_eq!(object.len(), usize::from(OBJECT_SIZE));
    (begin..end)
        .map(|address| {
            let byte = if (base..base + extent).contains(&address) {
                object[(address - base) as usize]
            } else {
                guard
            };
            (address, byte)
        })
        .collect()
}

fn transfer_leaves(inputs: [i64; 6]) -> [u64; 4] {
    let [src, dst, house, exists, distinct, amount] = inputs;
    assert!(src >= 0 && (0..=1).contains(&exists) && (0..=1).contains(&distinct));
    let leaves =
        if amount > 0 && exists != 0 && distinct != 0 && src >= amount.checked_add(25).unwrap() {
            [
                1,
                src - amount - 25,
                dst.checked_add(amount).unwrap(),
                house.checked_add(25).unwrap(),
            ]
        } else {
            [0, src, dst, house]
        };
    leaves.map(|leaf| leaf as u64)
}

fn expected_trace(base: u64) -> [Store; 4] {
    [(0x5b, 0), (0x5e, 8), (0x62, 16), (0x66, 24)]
        .map(|(offset, displacement)| Store::new(offset, base + displacement, 8))
}

#[test]
fn pinned_f0_transfer_store_trace_matches_controlled_captures() {
    for (case, source_digest, result_digests) in CASES {
        pinned(case, "case.mm", source_digest);
        let object = pinned(case, "program.o", OBJECT_SHA);
        let code = transfer_tail(&object);
        for (index, (config_sha, result_sha)) in
            CONFIG_SHA.into_iter().zip(result_digests).enumerate()
        {
            let config = pinned(
                case,
                &format!("{case}-positive-{index}-config.bin"),
                config_sha,
            );
            let result = pinned(
                case,
                &format!("{case}-positive-{index}-result.bin"),
                result_sha,
            );
            assert_eq!(config.len(), 144);
            assert_eq!(&config[..8], b"MSRTCFG1");
            assert_eq!(
                [8, 16, 24, 32, 40, 48, 56, 80, 88].map(|pos| qword(&config, pos)),
                [1, 4, 32, 96, 32, 32, 32, 6, 0]
            );
            assert_eq!(result.len(), 224);
            assert_eq!(&result[..8], b"MSRTRES1");
            assert_eq!(
                [8, 16, 24, 48, 56, 64, 72, 80, 88].map(|pos| qword(&result, pos)),
                [1, 0, 1, 1, 32, 32, 32, 32, 6]
            );
            let base = qword(&result, 32);
            assert_eq!(base % 8, 0);
            assert_eq!(qword(&result, 40), base);
            let caller = base..base.checked_add(u64::from(OBJECT_SIZE)).unwrap();
            let before = &result[96..128];
            let init = u8::try_from(qword(&config, 72)).unwrap();
            let guard = u8::try_from(qword(&config, 64)).unwrap();
            assert_eq!(before, [init; 32]);
            let initial = initial_bytes(base, before, guard);
            let leaves = transfer_leaves(
                [96, 104, 112, 120, 128, 136].map(|pos| qword(&config, pos) as i64),
            );
            // The store block is evaluated conditional on these source-derived live-ins.
            let [ok, src, dst, house] = leaves;
            let sources = [(7, ok), (6, src), (2, dst), (1, house)];
            let (trace, post) =
                replay_stores(code, TAIL, &[(0, base)], &sources, initial.clone()).unwrap();
            assert_eq!(
                compare(&trace, &expected_trace(base), &caller, &(0..0)),
                Ok(())
            );
            let span = Span::new(base, OBJECT_SIZE);
            assert!(ByteMemory(initial).unchanged_outside(&ByteMemory(post.clone()), span));
            let captured: Bytes = (base - 32..base + 64)
                .zip(
                    result[160..192]
                        .iter()
                        .chain(&result[128..160])
                        .chain(&result[192..224])
                        .copied(),
                )
                .collect();
            assert_eq!(post, captured, "{case} invocation {index}");
        }
    }
}

#[test]
fn pinned_inputs_reject_byte_mutations_and_substituted_captures() {
    let (case, source_sha, result_sha) = CASES[0];
    for (file, digest) in [
        ("program.o", OBJECT_SHA),
        ("case.mm", source_sha),
        ("py03-d01-positive-0-config.bin", CONFIG_SHA[0]),
        ("py03-d01-positive-0-result.bin", result_sha[0]),
    ] {
        let mut bytes = pinned(case, file, digest);
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(verify_pin(bytes, digest).is_err(), "{file}");
    }
    let other_result = pinned(case, "py03-d01-positive-1-result.bin", result_sha[1]);
    assert!(verify_pin(other_result, result_sha[0]).is_err());
}

#[test]
fn pinned_object_trace_rejects_invisible_writes_and_changed_order() {
    let object = pinned("py03-d01", "program.o", OBJECT_SHA);
    let code = transfer_tail(&object);
    let base = 0x2000;
    let caller = base..base + u64::from(OBJECT_SIZE);
    let initial = initial_bytes(base, &[0xa5; 32], 0xc3);
    let sources = [
        (7, 1),
        (6, 875),
        (2, 2100),
        (1, 3025),
        (3, 0xc3c3_c3c3_c3c3_c3c3),
    ];
    let run = |code: &[u8], base| {
        replay_stores(code, TAIL, &[(0, base)], &sources, initial.clone()).unwrap()
    };
    let expected = expected_trace(base);
    let (trace, final_bytes) = run(code, base);
    assert_eq!(compare(&trace, &expected, &caller, &(0..0)), Ok(()));
    let outside = Store::new(0x6a, caller.end, 8);
    for (extra, same_final, rejection, extra_claim) in [
        (
            &[0x48, 0x89, 0x48, 0x18][..],
            true,
            Rejection::TraceMismatch,
            &[][..],
        ),
        (
            &[0x89, 0x48, 0x1c][..],
            false,
            Rejection::TraceMismatch,
            &[],
        ),
        (
            &[0x48, 0x89, 0x58, 0x20][..],
            true,
            Rejection::OutsideBuffer,
            &[outside],
        ),
        (
            &[0x48, 0x89, 0x48, 0x20, 0x48, 0x89, 0x58, 0x20][..],
            true,
            Rejection::OutsideBuffer,
            &[outside, Store::new(0x6e, caller.end, 8)],
        ),
        (
            &[0x48, 0x89, 0x48, 0x19][..],
            false,
            Rejection::OutsideBuffer,
            &[Store::new(0x6a, caller.end - 7, 8)],
        ),
    ] {
        let altered = [&code[..code.len() - 1], extra, &[0xc3]].concat();
        let (trace, post) = run(&altered, base);
        assert_eq!(post == final_bytes, same_final);
        let claimed = [&expected[..], extra_claim].concat();
        assert_eq!(compare(&trace, &claimed, &caller, &(0..0)), Err(rejection));
    }
    let reordered = [&code[3..7], &code[..3], &code[7..]].concat();
    let (trace, post) = run(&reordered, base);
    assert_eq!(post, final_bytes);
    assert_eq!(
        compare(&trace, &expected, &caller, &(0..0)),
        Err(Rejection::TraceMismatch)
    );
    let wrap_base = u64::MAX - 3;
    let (wrapped, _) = run(&[0x48, 0x89, 0x38, 0xc3], wrap_base);
    assert_eq!(
        compare(
            &wrapped,
            &[Store::new(TAIL, wrap_base, 8)],
            &caller,
            &(0..0)
        ),
        Err(Rejection::Wrap)
    );
}
