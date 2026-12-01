use crate::codegen::expr_emit::{chan_payload_key, copy_array_to_heap, emit_array_literal};
use crate::codegen::lowering::{
    array_elem_llvm_type, declare_extern_functions, resolve_param_type, resolve_return_type,
    type_contains_array_enum, ArrayPtrMap,
};
use crate::codegen::stmt_emit::compile_hir_stmt;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine,
};
use inkwell::types::{BasicType, BasicTypeEnum};
use inkwell::values::BasicValueEnum;
use inkwell::OptimizationLevel;
use mumei_core::emitter::EmitAtom;
use mumei_core::hir::HirAtom;
use mumei_core::verification::{ModuleEnv, MumeiError, MumeiResult};
use std::collections::HashMap;
use std::path::Path;

pub fn compile_atom_into_module<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    emit_atom: &EmitAtom<'_>,
    module_env: &ModuleEnv,
    extern_blocks: &[mumei_core::parser::ExternBlock],
) -> MumeiResult<()> {
    let signature = emit_atom.signature;
    let builder = context.create_builder();

    for resource in module_env.resources.values() {
        for field in &resource.state {
            let name = format!("__mumei_res_{}_{}", resource.name, field.name);
            if module.get_global(&name).is_some() {
                continue;
            }
            let ty: BasicTypeEnum = match field.ty.as_str() {
                "bool" => context.bool_type().into(),
                "f64" => context.f64_type().into(),
                _ => context.i64_type().into(),
            };
            let global = module.add_global(ty, None, &name);
            global.set_linkage(Linkage::Internal);
            global.set_initializer(&ty.const_zero());
        }
    }

    // Declare all extern functions before compiling the atom body
    declare_extern_functions(context, module, extern_blocks, module_env)?;

    // パラメータ型を精緻型から解決
    let param_types: Vec<inkwell::types::BasicMetadataTypeEnum> = signature
        .params
        .iter()
        .map(|p| resolve_param_type(context, p.ty.as_deref(), module_env).map(Into::into))
        .collect::<MumeiResult<_>>()?;
    // Plan 18: Use resolved return type instead of hardcoded i64
    let ret_type = resolve_return_type(context, signature, module_env)?;
    let fn_type = ret_type.fn_type(&param_types, false);
    let function = if let Some(existing) = module.get_function(&signature.name) {
        if existing.get_first_basic_block().is_some() {
            return Err(MumeiError::codegen(format!(
                "Duplicate function definition: {}",
                signature.name
            )));
        }
        existing
    } else {
        module.add_function(&signature.name, fn_type, None)
    };

    let entry_block = context.append_basic_block(function, "entry");
    builder.position_at_end(entry_block);

    let mut variables = HashMap::new();
    let mut var_types: HashMap<String, String> = HashMap::new();
    let mut array_ptrs = ArrayPtrMap::default();
    array_ptrs.return_contains_array_enum = signature
        .return_type
        .as_deref()
        .or(signature.inferred_return_type.as_deref())
        .is_some_and(|type_name| type_contains_array_enum(module_env, type_name));

    for (i, param) in signature.params.iter().enumerate() {
        let val = function.get_nth_param(i as u32).unwrap();
        if let Some(type_name) = &param.ty {
            let base = super::expr_emit::resolve_named_type(module_env, type_name);
            if base.starts_with('[') || base.starts_with("[]<") {
                var_types.insert(param.name.clone(), type_name.clone());
            }
            // Struct AND enum declared types — match arms on an enum-typed
            // parameter resolve the owning enum from this hint.
            if module_env.get_struct(&base).is_some()
                || module_env.get_enum(&base).is_some()
                // `u64` params are recorded so the emitted comparison/divide
                // ops switch to their unsigned forms like the verifier does.
                // `i128`/`u128` params are recorded too — `u128` selects the
                // unsigned predicates (`pure-i64-composite/v21`).
                || base == "u64"
                || base == "u128"
                || base == "i128"
            {
                var_types.insert(param.name.clone(), base);
            }
            // P25: remember a channel parameter's declared payload type so
            // `recv` can restore it from the runtime's i64 slot.
            if let Some(payload) = mumei_core::lowering::chan_payload_type(type_name) {
                var_types.insert(chan_payload_key(&param.name), payload);
            }
        }
        // Fat Pointer 配列パラメータの場合、len と data_ptr を分解して保持。
        // ユーザー定義 struct / enum も LLVM では struct 値なので、宣言型で
        // 区別する（struct/enum はそのまま束縛 — enum は tag+slot 全体が
        // match の payload 抽出・ctor 等価性・callee 受け渡しに必要）。
        let declares_struct = param
            .ty
            .as_deref()
            .map(|name| module_env.resolve_base_type(name))
            .is_some_and(|base| module_env.get_struct(&base).is_some());
        let declares_enum = param
            .ty
            .as_deref()
            .map(|name| super::expr_emit::resolve_named_type(module_env, name))
            .is_some_and(|base| module_env.get_enum(&base).is_some());
        if val.is_struct_value() && !declares_struct && !declares_enum {
            let struct_val = val.into_struct_value();
            let len_val =
                llvm!(builder.build_extract_value(struct_val, 0, &format!("{}_len", param.name)));
            let data_ptr =
                llvm!(builder.build_extract_value(struct_val, 1, &format!("{}_data", param.name)));
            let elem_ty = match param.ty.as_deref() {
                Some(name) => super::lowering::array_elem_llvm_type(context, name, module_env)?
                    .unwrap_or_else(|| context.i64_type().into()),
                None => context.i64_type().into(),
            };
            array_ptrs.insert(param.name.clone(), (len_val, elem_ty, data_ptr));
            variables.insert(param.name.clone(), len_val);
        } else {
            variables.insert(param.name.clone(), val);
        }
    }

    let result_val = compile_hir_stmt(
        context,
        &builder,
        module,
        &function,
        emit_atom.body,
        &mut variables,
        &mut var_types,
        &mut array_ptrs,
        module_env,
    )?;

    // Array fat-pointer return: a body tail naming an array resolves through
    // `variables` to just the `len` scalar, but the declared `{i64, ptr}`
    // signature needs the whole pair — rebuild it from `array_ptrs`. Any
    // other tail shape can't supply an array value, so fail with a clean
    // error instead of emitting a `ret i64` under a struct signature
    // (previously this produced invalid IR, or a len-only i64 on `[i64]`).
    let ret_is_array = signature
        .return_type
        .as_deref()
        .map(|name| module_env.resolve_base_type(name))
        .is_some_and(|base| {
            matches!(
                mumei_core::lowering::lower(&base),
                mumei_core::lowering::LoweredType::Array(_)
            )
        });
    if ret_is_array {
        let tail_expr = match emit_atom.body {
            mumei_core::hir::HirStmt::Expr(e) => Some(e),
            mumei_core::hir::HirStmt::Block { tail_expr, .. } => tail_expr.as_deref(),
            _ => None,
        };
        // `[e0, …]` tail: materialise the backing store inline.
        let lit_tail = match tail_expr {
            Some(mumei_core::hir::HirExpr::ArrayLit(elements)) => Some(emit_array_literal(
                context,
                &builder,
                module,
                &function,
                elements,
                &mut variables,
                &mut var_types,
                &mut array_ptrs,
                module_env,
            )?),
            _ => None,
        };
        let tail_var = match tail_expr {
            Some(mumei_core::hir::HirExpr::Variable(name)) => Some(name.as_str()),
            _ => None,
        };
        let tail_slots = match lit_tail {
            // A literal's backing store is always an entry-block alloca,
            // so it is callee-local by construction.
            Some((len_val, elem_ty, data_ptr)) => Some((len_val, elem_ty, data_ptr, true)),
            None => tail_var.and_then(|name| {
                array_ptrs.get(name).map(|&(len_val, elem_ty, data_ptr)| {
                    (
                        len_val,
                        elem_ty,
                        data_ptr,
                        array_ptrs.stack_backed.contains(name),
                    )
                })
            }),
        };
        // A `f(..)` (or `if`/`match`) tail can already produce the
        // `{i64, ptr}` aggregate — compile it and unpack instead of
        // rejecting. A call tail is stack-backed only when it may pass a
        // stack-backed array argument through unchanged; any other
        // aggregate tail stays conservative and gets a heap copy.
        let tail_slots = match tail_slots {
            Some(slots) => Some(slots),
            None => match tail_expr {
                Some(expr) => {
                    // `result_val` is the tail's value — `Expr` and
                    // `Block{tail_expr}` bodies return it from
                    // `compile_hir_stmt`. Reusing it avoids re-emitting
                    // an `if`/`match` tail a second time.
                    let val = result_val;
                    let BasicValueEnum::StructValue(fat_ptr) = val else {
                        return Err(MumeiError::codegen(format!(
                            "array return of '{}' requires the body tail to be an array \
                             parameter, binding, or call (got {:?})",
                            signature.name, tail_expr
                        )));
                    };
                    let len_val =
                        llvm!(builder.build_extract_value(fat_ptr, 0, "ret_call_arr_len"));
                    let data_ptr =
                        llvm!(builder.build_extract_value(fat_ptr, 1, "ret_call_arr_data"));
                    let elem_ty = signature
                        .return_type
                        .as_deref()
                        .and_then(|name| {
                            array_elem_llvm_type(context, name, module_env)
                                .ok()
                                .flatten()
                        })
                        .ok_or_else(|| {
                            MumeiError::codegen(format!(
                                "array return of '{}' cannot resolve its element type",
                                signature.name
                            ))
                        })?;
                    let stack_backed = match expr {
                        mumei_core::hir::HirExpr::Call { name, args, .. } => {
                            let fqn_name = name.replace('.', "::");
                            let callee = module_env
                                .get_atom(name)
                                .or_else(|| module_env.get_atom(&fqn_name));
                            args.iter().enumerate().any(|(i, arg)| {
                                let param_is_array = callee
                                    .and_then(|c| c.params.get(i))
                                    .and_then(|p| p.type_name.as_deref())
                                    .is_some_and(|ty_name| {
                                        matches!(
                                            mumei_core::lowering::lower(
                                                &module_env.resolve_base_type(ty_name)
                                            ),
                                            mumei_core::lowering::LoweredType::Array(_)
                                        )
                                    });
                                param_is_array
                                    && match arg {
                                        mumei_core::hir::HirExpr::Variable(arg_name) => {
                                            array_ptrs.stack_backed.contains(arg_name)
                                                || !array_ptrs.contains_key(arg_name)
                                        }
                                        _ => true,
                                    }
                            })
                        }
                        _ => true,
                    };
                    Some((len_val, elem_ty, data_ptr, stack_backed))
                }
                None => None,
            },
        };
        let Some((len_val, elem_ty, data_ptr, stack_backed)) = tail_slots else {
            return Err(MumeiError::codegen(format!(
                "array return of '{}' requires the body tail to be an array \
                 parameter, binding, or call (got {:?})",
                signature.name, tail_expr
            )));
        };
        // A callee-local backing store (literal or stack-bound alias)
        // dangles once the frame returns — copy it to heap storage the
        // caller owns. Passing a parameter back keeps the caller's buffer.
        let data_ptr = if stack_backed {
            copy_array_to_heap(context, &builder, module, len_val, elem_ty, data_ptr)?
        } else {
            data_ptr
        };
        let struct_ty = super::lowering::array_struct_type(context);
        let mut agg: inkwell::values::AggregateValueEnum = struct_ty.get_undef().into();
        agg = llvm!(builder.build_insert_value(agg, len_val, 0, "ret_arr_len"));
        agg = llvm!(builder.build_insert_value(agg, data_ptr, 1, "ret_arr_data"));
        let agg_val: inkwell::values::BasicValueEnum = match agg {
            inkwell::values::AggregateValueEnum::StructValue(s) => s.into(),
            _ => {
                return Err(MumeiError::codegen(
                    "array return value is not a struct aggregate",
                ))
            }
        };
        llvm!(builder.build_return(Some(&agg_val)));
        return Ok(());
    }

    // A declared `i128`/`u128` result (`pure-i64-composite/v21`) returns
    // a native `i128` — a literal or narrower tail extends into it
    // (`sext` for `i128`, `zext` for `u128`).
    let result_val = match function.get_type().get_return_type() {
        Some(BasicTypeEnum::IntType(ret_int)) if result_val.is_int_value() => {
            let signed = signature
                .return_type
                .as_deref()
                .map(|n| module_env.resolve_base_type(n))
                .as_deref()
                == Some("i128");
            super::lowering::wide_int_cast(&builder, result_val, ret_int.into(), signed)?
        }
        _ => result_val,
    };
    llvm!(builder.build_return(Some(&result_val)));

    Ok(())
}

/// P7-A: Compile an HirAtom into a standalone in-memory LLVM Module.
/// Creates its own Context and Module, compiles the atom, and returns
/// the LLVM IR as a string (detached from Context lifetime).
pub fn compile_to_module(
    emit_atom: &EmitAtom<'_>,
    module_env: &ModuleEnv,
    extern_blocks: &[mumei_core::parser::ExternBlock],
) -> MumeiResult<String> {
    let context = Context::create();
    let module = context.create_module(&emit_atom.signature.name);

    compile_atom_into_module(&context, &module, emit_atom, module_env, extern_blocks)?;

    // Return the module IR as a string (detached from Context lifetime)
    Ok(module.print_to_string().to_string())
}

/// Original compile function — calls compile_atom_into_module then writes .ll file.
/// Preserves existing behavior including effects comment insertion.
pub fn compile_atoms_into_module<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    hir_atoms: &[HirAtom],
    module_env: &ModuleEnv,
    extern_blocks: &[mumei_core::parser::ExternBlock],
) -> MumeiResult<()> {
    for hir_atom in hir_atoms {
        compile_atom_into_module(
            context,
            module,
            &hir_atom.emit_view(),
            module_env,
            extern_blocks,
        )?;
    }
    Ok(())
}

/// Return the effective linked LLVM version and native target triple used for object emission.
pub fn linked_llvm_toolchain() -> (String, String) {
    let (mut major, mut minor, mut patch) = (0, 0, 0);
    // SAFETY: LLVM writes three unsigned version components to live local variables.
    unsafe {
        llvm_sys::core::LLVMGetVersion(&mut major, &mut minor, &mut patch);
    }
    let triple = TargetMachine::get_default_triple();
    (
        format!("{major}.{minor}.{patch}"),
        triple.as_str().to_string_lossy().into_owned(),
    )
}

pub fn compile_llvm_ir_to_object(ir_path: &Path, object_path: &Path) -> MumeiResult<()> {
    compile_native_object(ir_path, object_path, false).map(|_| ())
}

/// Bind target/layout and persist the staged IR actually used for object emission.
/// Unlike the legacy entry point, this rewrites `ir_path`; use generated staging IR.
pub fn compile_llvm_ir_to_object_recorded(
    ir_path: &Path,
    object_path: &Path,
) -> MumeiResult<mumei_core::native_bundle::ObjectBuild> {
    compile_native_object(ir_path, object_path, true)
}

/// Object emission triple. On x86_64-linux hosts this is pinned to the
/// canonical gnu triple so native-bundle evidence is platform-deterministic:
/// objects emitted for the pure-i64 profile are libc-independent (the machine
/// code is byte-identical across gnu/musl hosts), while the bounded machine-TV
/// profile admits only gnu triples. Without the pin, musl-built binaries —
/// including the published release artifacts — emit `*-linux-musl` objects
/// whose metadata then fails machine-TV acceptance even though the generated
/// code is identical. Non-Linux hosts keep their native triple because the
/// bounded profile is linux-x86_64-scoped and cross-compilation correctness
/// for real executables depends on the host target there.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn emission_triple() -> inkwell::targets::TargetTriple {
    inkwell::targets::TargetTriple::create(crate::translation_validation::NATIVE_TARGET)
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn emission_triple() -> inkwell::targets::TargetTriple {
    TargetMachine::get_default_triple()
}

fn compile_native_object(
    ir_path: &Path,
    object_path: &Path,
    bind_ir: bool,
) -> MumeiResult<mumei_core::native_bundle::ObjectBuild> {
    Target::initialize_native(&InitializationConfig::default()).map_err(|e| {
        MumeiError::codegen(format!("Failed to initialize native LLVM target: {e}"))
    })?;

    let triple = emission_triple();
    let target = Target::from_triple(&triple)
        .map_err(|e| MumeiError::codegen(format!("Failed to create LLVM target: {e}")))?;
    let machine = target
        .create_target_machine(
            &triple,
            "generic",
            "",
            OptimizationLevel::Default,
            // The linker driver (`cc` / `gcc`) produces a PIE by default, so an
            // absolute relocation — e.g. `R_X86_64_32` against a string literal
            // in `.rodata.str1.1` — fails to link. Emit PIC objects.
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| MumeiError::codegen("Failed to create LLVM target machine".to_string()))?;

    let context = Context::create();
    let memory_buffer =
        inkwell::memory_buffer::MemoryBuffer::create_from_file(ir_path).map_err(|e| {
            MumeiError::codegen(format!(
                "Failed to read LLVM IR '{}': {e}",
                ir_path.display()
            ))
        })?;
    let module = context.create_module_from_ir(memory_buffer).map_err(|e| {
        MumeiError::codegen(format!(
            "Failed to parse LLVM IR '{}': {e}",
            ir_path.display()
        ))
    })?;

    let layout = machine.get_target_data().get_data_layout();
    if bind_ir {
        module.set_triple(&triple);
        module.set_data_layout(&layout);
        let module_name = ir_path
            .file_name()
            .ok_or_else(|| MumeiError::codegen("invalid native IR output path"))?
            .to_string_lossy()
            .into_owned();
        module.set_name(&module_name);
        module
            .verify()
            .map_err(|e| MumeiError::codegen(format!("invalid native module: {e}")))?;
        module
            .print_to_file(ir_path)
            .map_err(|_| MumeiError::codegen("cannot persist bound native IR".to_owned()))?;
    }
    machine
        .write_to_file(&module, FileType::Object, object_path)
        .map_err(|e| {
            MumeiError::codegen(format!(
                "Failed to write object '{}': {e}",
                object_path.display()
            ))
        })?;
    let (mut major, mut minor, mut patch) = (0, 0, 0);
    // SAFETY: LLVM writes three unsigned version components to live local variables.
    unsafe {
        llvm_sys::core::LLVMGetVersion(&mut major, &mut minor, &mut patch);
    }
    Ok(mumei_core::native_bundle::ObjectBuild {
        target_triple: triple.as_str().to_string_lossy().into_owned(),
        data_layout: layout.as_str().to_string_lossy().into_owned(),
        llvm_version: format!("{major}.{minor}.{patch}"),
    })
}

pub fn compile(
    emit_atom: &EmitAtom<'_>,
    output_path: &Path,
    module_env: &ModuleEnv,
    extern_blocks: &[mumei_core::parser::ExternBlock],
) -> MumeiResult<()> {
    let context = Context::create();
    let module = context.create_module(&emit_atom.signature.name);

    compile_atom_into_module(&context, &module, emit_atom, module_env, extern_blocks)?;

    // エフェクト情報を .ll ファイル先頭にコメントとして追記する（後処理）
    // Names come from `effect_set` (sorted, deduplicated); argument values are
    // looked up in `signature.effects` — HIR carries them via `param_values`.
    let effects_comment = if !emit_atom.effect_set.effects.is_empty() {
        let effects_str: Vec<String> = emit_atom
            .effect_set
            .effects
            .iter()
            .map(|name| {
                if let Some(e) = emit_atom.signature.effects.iter().find(|e| &e.name == name) {
                    if e.param_values.is_empty() {
                        name.clone()
                    } else {
                        let params: Vec<String> = e
                            .param_values
                            .iter()
                            .map(|v| format!("\"{}\"", v))
                            .collect();
                        format!("{}({})", name, params.join(", "))
                    }
                } else {
                    name.clone()
                }
            })
            .collect();
        Some(format!("; effects: [{}]", effects_str.join(", ")))
    } else {
        None
    };

    let path_with_ext = output_path.with_extension("ll");
    module
        .print_to_file(&path_with_ext)
        .map_err(|e| MumeiError::codegen(e.to_string()))?;

    // エフェクトコメントを .ll ファイル先頭に挿入（source_filename を破壊しない）
    if let Some(comment) = effects_comment {
        let ll_content = std::fs::read_to_string(&path_with_ext)
            .map_err(|e| MumeiError::codegen(e.to_string()))?;
        let with_comment = format!("{}\n{}", comment, ll_content);
        std::fs::write(&path_with_ext, with_comment)
            .map_err(|e| MumeiError::codegen(e.to_string()))?;
    }

    Ok(())
}

#[cfg(test)]
mod emission_triple_tests {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn emission_triple_is_pinned_to_canonical_gnu_on_linux_x86_64() {
        // Release artifacts built on musl hosts must emit objects the
        // bounded machine-TV profile accepts: the pin keeps evidence
        // platform-deterministic regardless of the build host libc.
        assert_eq!(
            super::emission_triple().as_str().to_string_lossy(),
            crate::translation_validation::NATIVE_TARGET
        );
    }
}
