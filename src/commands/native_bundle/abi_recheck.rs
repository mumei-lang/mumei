use crate::commands::input::read_regular_no_symlinks;
use mumei_core::{
    machine_tv_abi::{
        load_pinned_abi_inputs, parse_abi_assumption_descriptor, recheck_abi_assumptions,
        AbiRecheckExpected, AbiRecheckMismatch, AbiRecheckReport,
    },
    native_bundle::{BundleError, BundleFile},
};
use mumei_emit_llvm::{
    codegen::{compile_llvm_ir_to_object_recorded, linked_llvm_toolchain},
    translation_validation::check_native_main_abi,
};
use object::{Architecture, BinaryFormat, Object, ObjectKind};
use std::{fs, io::Write, path::Path};

pub(super) fn run(
    bundle: &Path,
    expected_build_id: &str,
    descriptor: Option<&Path>,
    expected_target: Option<&str>,
    json: bool,
) -> Result<(), BundleError> {
    let (_, linked_target) = linked_llvm_toolchain();
    let report = recheck(
        bundle,
        expected_build_id,
        descriptor,
        expected_target.unwrap_or(&linked_target),
    )
    .unwrap_or_else(|error| AbiRecheckReport::rejected(error.dimension, error.reason));
    if json {
        let mut output = std::io::stdout().lock();
        serde_json::to_writer_pretty(&mut output, &report)
            .map_err(|_| BundleError("cannot write ABI recheck report"))?;
        writeln!(output).map_err(|_| BundleError("cannot write ABI recheck report"))?;
    } else if report.accepted {
        println!("Native ABI recheck accepted within the bounded Linux/x86-64 GNU LP64 profile.");
        println!("Checked: pinned IR/object identity, object reproduction and static ABI/runtime prerequisites.");
        println!("Assumed: hardware, LLVM backend, OS/linker, and system CRT/stack behavior.");
        println!("Not checked: Machine-TV verdict, machine/runtime semantics, source, certificate, or linked executable.");
        println!("Unsupported: other targets and multi-atom, multifile, memory or experimental bundle profiles.");
    } else {
        for mismatch in &report.mismatches {
            eprintln!("{}: {}", mismatch.dimension, mismatch.reason);
        }
    }
    if report.accepted {
        Ok(())
    } else {
        Err(BundleError("Native ABI recheck rejected."))
    }
}

fn recheck(
    bundle: &Path,
    expected_build_id: &str,
    descriptor: Option<&Path>,
    expected_target: &str,
) -> Result<AbiRecheckReport, AbiRecheckMismatch> {
    let descriptor = descriptor
        .map(|path| {
            let bytes = read_regular_no_symlinks(path, 1024 * 1024).map_err(|reason| {
                AbiRecheckMismatch {
                    dimension: "descriptor",
                    reason,
                }
            })?;
            parse_abi_assumption_descriptor(&bytes).map_err(|reason| AbiRecheckMismatch {
                dimension: "descriptor",
                reason,
            })
        })
        .transpose()?;
    let inputs = load_pinned_abi_inputs(bundle, expected_build_id, read_regular_no_symlinks)
        .map_err(|BundleError(reason)| AbiRecheckMismatch {
            dimension: "bundle",
            reason,
        })?;
    if inputs.object_build.target_triple != expected_target {
        return Err(AbiRecheckMismatch {
            dimension: "target_triple",
            reason: "pinned object target differs from the consumer target",
        });
    }
    check_native_main_abi(
        &inputs.llvm_ir,
        expected_target,
        &inputs.object_build.data_layout,
    )
    .map_err(|error| AbiRecheckMismatch {
        dimension: "llvm_ir_abi",
        reason: error.0,
    })?;

    let invalid_object = AbiRecheckMismatch {
        dimension: "object_abi",
        reason: "expected a little-endian relocatable ELF64 x86-64 object",
    };
    let file = object::File::parse(inputs.object.as_slice()).map_err(|_| invalid_object.clone())?;
    if file.format() != BinaryFormat::Elf
        || file.architecture() != Architecture::X86_64
        || file.kind() != ObjectKind::Relocatable
        || !file.is_64()
        || !file.is_little_endian()
    {
        return Err(invalid_object);
    }
    if file
        .symbols()
        .any(|symbol| object::ObjectSymbol::is_undefined(&symbol))
    {
        return Err(AbiRecheckMismatch {
            dimension: "ffi_boundary",
            reason: "undefined object symbols are outside the bounded ABI profile",
        });
    }
    let staging_error = || AbiRecheckMismatch {
        dimension: "object_reproduction",
        reason: "cannot stage or read fresh LLVM object",
    };
    let stage = tempfile::tempdir().map_err(|_| staging_error())?;
    let ir_path = stage.path().join(BundleFile::LlvmIr.file_name());
    let object_path = stage.path().join(BundleFile::Object.file_name());
    fs::write(&ir_path, &inputs.llvm_ir).map_err(|_| staging_error())?;
    let fresh_build = compile_llvm_ir_to_object_recorded(&ir_path, &object_path).map_err(|_| {
        AbiRecheckMismatch {
            dimension: "object_reproduction",
            reason: "LLVM could not reproduce the pinned object",
        }
    })?;
    if fresh_build != inputs.object_build {
        return Err(AbiRecheckMismatch {
            dimension: "object_toolchain",
            reason: "local LLVM target, layout or version differs from the pinned object build",
        });
    }
    let fresh_object = read_regular_no_symlinks(&object_path, super::MAX_COMPONENT_BYTES)
        .map_err(|_| staging_error())?;
    if fresh_object != inputs.object {
        return Err(AbiRecheckMismatch {
            dimension: "object_reproduction",
            reason: "fresh LLVM object differs from the pinned object",
        });
    }
    let expected = AbiRecheckExpected::for_checked_artifacts(
        inputs.object_build.target_triple,
        inputs.digest_binding,
    );
    Ok(recheck_abi_assumptions(
        descriptor.as_ref().unwrap_or_else(|| expected.descriptor()),
        &expected,
    ))
}
