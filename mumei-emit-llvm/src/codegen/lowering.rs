use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum};
use inkwell::values::{BasicValueEnum, FunctionValue, InstructionValue};
use inkwell::AddressSpace;
use mumei_core::hir::HirTypeRef;
use mumei_core::lowering::{lower, LoweredType};
use mumei_core::parser::parse_type_ref;
use mumei_core::verification::{ModuleEnv, MumeiError, MumeiResult};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

pub(crate) fn array_struct_type(context: &Context) -> inkwell::types::StructType<'_> {
    let i64_type = context.i64_type();
    let ptr_type = context.ptr_type(AddressSpace::default());
    context.struct_type(&[i64_type.into(), ptr_type.into()], false)
}

/// An array fat pointer unpacked for codegen: `(len, element_type, data)`.
/// `element_type` is the LLVM type used for GEP/load/store on `data`.
pub(crate) type ArrayPtr<'a> = (BasicValueEnum<'a>, BasicTypeEnum<'a>, BasicValueEnum<'a>);

#[derive(Clone, Default)]
pub(crate) struct ArrayPtrMap<'a> {
    pointers: HashMap<String, ArrayPtr<'a>>,
    pub(crate) stack_backed: HashSet<String>,
    pub(crate) return_contains_array_enum: bool,
    // Branch lowering clones the locals, but receives in all arms belong to one wrapper.
    pub(crate) cancellable_receives: Option<Rc<RefCell<Vec<InstructionValue<'a>>>>>,
}

impl ArrayPtrMap<'_> {
    pub(crate) fn for_task(cancellable: bool) -> Self {
        Self {
            cancellable_receives: cancellable.then(Default::default),
            ..Self::default()
        }
    }
}

impl<'a> Deref for ArrayPtrMap<'a> {
    type Target = HashMap<String, ArrayPtr<'a>>;

    fn deref(&self) -> &Self::Target {
        &self.pointers
    }
}

impl<'a> DerefMut for ArrayPtrMap<'a> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.pointers
    }
}

fn array_element_name(type_name: &str, module_env: &ModuleEnv) -> Option<String> {
    let base = module_env.resolve_base_type(type_name);
    base.strip_prefix("[]<")
        .and_then(|inner| inner.strip_suffix('>'))
        .or_else(|| {
            base.strip_prefix('[')
                .and_then(|inner| inner.strip_suffix(']'))
        })
        .map(str::trim)
        .filter(|inner| !inner.is_empty())
        .map(str::to_owned)
}

fn scalar_array_element(type_name: &str, module_env: &ModuleEnv) -> bool {
    let base = module_env.resolve_base_type(type_name);
    matches!(
        lower(&base),
        LoweredType::I64
            | LoweredType::I32
            | LoweredType::U64
            | LoweredType::U32
            | LoweredType::Bool
            | LoweredType::F64
            | LoweredType::Str
    )
}

pub(crate) fn type_contains_array_enum(module_env: &ModuleEnv, type_name: &str) -> bool {
    fn visit(
        module_env: &ModuleEnv,
        type_name: &str,
        inside_enum_payload: bool,
        visiting: &mut HashSet<String>,
    ) -> bool {
        if let Some(element) = array_element_name(type_name, module_env) {
            return inside_enum_payload || visit(module_env, &element, false, visiting);
        }
        let base = module_env.resolve_base_type(type_name);
        if let Some(enum_def) = module_env.get_enum(&base) {
            if !visiting.insert(enum_def.name.clone()) {
                return true;
            }
            let contains = enum_def.variants.iter().any(|variant| {
                variant
                    .field_types
                    .iter()
                    .any(|field| visit(module_env, &field.display_name(), true, visiting))
            });
            visiting.remove(&enum_def.name);
            return contains;
        }
        if let Some(struct_def) = module_env.get_struct(&base) {
            if !visiting.insert(struct_def.name.clone()) {
                return true;
            }
            let contains = struct_def
                .fields
                .iter()
                .any(|field| visit(module_env, &field.type_name, inside_enum_payload, visiting));
            visiting.remove(&struct_def.name);
            return contains;
        }
        false
    }

    visit(module_env, type_name, false, &mut HashSet::new())
}

pub(crate) fn type_cycle_path(module_env: &ModuleEnv, type_name: &str) -> Option<Vec<String>> {
    fn array_type(element: HirTypeRef) -> HirTypeRef {
        HirTypeRef {
            name: "[]".to_string(),
            type_args: vec![element],
            effect_set: None,
            capability: None,
        }
    }

    fn parse_type_name(type_name: &str) -> HirTypeRef {
        let type_name = type_name.trim();
        if let Some(inner) = type_name
            .strip_prefix("[]<")
            .and_then(|inner| inner.strip_suffix('>'))
        {
            array_type(HirTypeRef::from(parse_type_ref(inner)))
        } else {
            HirTypeRef::from(parse_type_ref(type_name))
        }
    }

    fn array_element_type(type_ref: &HirTypeRef) -> Option<&HirTypeRef> {
        if type_ref.name == "[]" && type_ref.type_args.len() == 1 {
            type_ref.type_args.first()
        } else {
            None
        }
    }

    fn substitute_type_ref(
        type_ref: &HirTypeRef,
        substitutions: &std::collections::HashMap<String, HirTypeRef>,
    ) -> HirTypeRef {
        if let Some(replacement) = substitutions.get(&type_ref.name) {
            let mut result = replacement.clone();
            if !type_ref.type_args.is_empty() {
                result.type_args = type_ref
                    .type_args
                    .iter()
                    .map(|arg| substitute_type_ref(arg, substitutions))
                    .collect();
            }
            if type_ref.effect_set.is_some() {
                result.effect_set = type_ref.effect_set.clone();
            }
            result
        } else {
            HirTypeRef {
                name: type_ref.name.clone(),
                type_args: type_ref
                    .type_args
                    .iter()
                    .map(|arg| substitute_type_ref(arg, substitutions))
                    .collect(),
                effect_set: type_ref.effect_set.clone(),
                capability: type_ref.capability.clone(),
            }
        }
    }

    fn contains_unbound_type_param(
        type_ref: &HirTypeRef,
        type_params: &[String],
        substitutions: &std::collections::HashMap<String, HirTypeRef>,
    ) -> bool {
        (type_params.iter().any(|param| param == &type_ref.name)
            && !substitutions.contains_key(&type_ref.name))
            || type_ref
                .type_args
                .iter()
                .any(|arg| contains_unbound_type_param(arg, type_params, substitutions))
    }

    fn visit(
        module_env: &ModuleEnv,
        type_ref: &HirTypeRef,
        owner: Option<&HirTypeRef>,
        path: &mut Vec<(String, String)>,
        completed: &mut std::collections::HashSet<String>,
    ) -> Option<Vec<String>> {
        let type_ref = if type_ref.name == "Self" {
            owner?.clone()
        } else {
            type_ref.clone()
        };
        let type_name = type_ref.display_name();
        let base = module_env.resolve_base_type(&type_name);
        let type_ref = if base == type_name {
            type_ref
        } else {
            parse_type_name(&base)
        };
        if let Some(element) = array_element_type(&type_ref) {
            return visit(module_env, element, owner, path, completed);
        }

        let name = type_ref.name.clone();
        let display_name = type_ref.display_name();
        let enum_def = module_env
            .get_enum(&display_name)
            .or_else(|| module_env.get_enum(&name));
        let struct_def = module_env
            .get_struct(&display_name)
            .or_else(|| module_env.get_struct(&name));
        if enum_def.is_none() && struct_def.is_none() {
            return None;
        }
        if let Some(index) = path.iter().position(|(entry, _)| entry == &name) {
            let mut cycle: Vec<String> = path[index..]
                .iter()
                .map(|(_, display_name)| display_name.clone())
                .collect();
            cycle.push(display_name);
            return Some(cycle);
        }
        if completed.contains(&display_name) {
            return None;
        }

        let (type_params, fields): (&[String], Vec<HirTypeRef>) = if let Some(enum_def) = enum_def {
            (
                &enum_def.type_params,
                enum_def
                    .variants
                    .iter()
                    .flat_map(|variant| variant.field_types.iter())
                    .map(|field| HirTypeRef::from(field.clone()))
                    .collect(),
            )
        } else {
            let struct_def = struct_def?;
            (
                &struct_def.type_params,
                struct_def
                    .fields
                    .iter()
                    .map(|field| HirTypeRef::from(field.type_ref.clone()))
                    .collect(),
            )
        };
        let substitutions: std::collections::HashMap<String, HirTypeRef> = type_params
            .iter()
            .zip(type_ref.type_args.iter())
            .map(|(param, arg)| (param.clone(), arg.clone()))
            .collect();
        path.push((name, display_name.clone()));
        for field in fields {
            let field = substitute_type_ref(&field, &substitutions);
            if contains_unbound_type_param(&field, type_params, &substitutions) {
                continue;
            }
            if let Some(cycle) = visit(module_env, &field, Some(&type_ref), path, completed) {
                path.pop();
                return Some(cycle);
            }
        }
        path.pop();
        completed.insert(display_name);
        None
    }

    let type_ref = parse_type_name(type_name);
    visit(
        module_env,
        &type_ref,
        None,
        &mut Vec::new(),
        &mut std::collections::HashSet::new(),
    )
}

pub(crate) fn ensure_type_acyclic(module_env: &ModuleEnv, type_name: &str) -> MumeiResult<()> {
    if let Some(cycle) = type_cycle_path(module_env, type_name) {
        return Err(MumeiError::codegen(format!(
            "type '{type_name}' is recursive ({}); recursive types are not supported in LLVM codegen",
            cycle.join(" -> ")
        )));
    }
    Ok(())
}

fn basic_type_rank<'a>(ty: BasicTypeEnum<'a>) -> (u32, bool, bool) {
    match ty {
        BasicTypeEnum::FloatType(float_ty) => {
            let name = float_ty.print_to_string().to_string();
            let bits = match name.as_str() {
                "float" => 32,
                "double" => 64,
                "half" => 16,
                "fp128" | "quad" => 128,
                _ => 64,
            };
            (bits, true, false)
        }
        BasicTypeEnum::IntType(int_ty) => (int_ty.get_bit_width(), false, false),
        BasicTypeEnum::PointerType(_) => (64, false, true),
        _ => (64, false, false),
    }
}

fn float_type_bit_width<'a>(ty: inkwell::types::FloatType<'a>) -> u32 {
    match ty.print_to_string().to_string().as_str() {
        "float" => 32,
        "double" => 64,
        "half" => 16,
        "fp128" | "quad" => 128,
        _ => 64,
    }
}

fn union_slot_type<'a>(a: BasicTypeEnum<'a>, b: BasicTypeEnum<'a>) -> BasicTypeEnum<'a> {
    if a == b {
        return a;
    }

    let (a_bits, a_is_float, a_is_ptr) = basic_type_rank(a);
    let (b_bits, b_is_float, b_is_ptr) = basic_type_rank(b);

    if a_bits != b_bits {
        return if a_bits > b_bits { a } else { b };
    }

    if a_is_float != b_is_float {
        return if a_is_float { a } else { b };
    }

    if a_is_ptr != b_is_ptr {
        return if a_is_ptr { b } else { a };
    }

    a
}

/// Generate LLVM struct type for an enum (tagged union).
/// Layout: { i64 tag, payload_slot_0, payload_slot_1, ... }
/// Each payload slot uses the largest type needed by any variant at that
/// position, preferring floating-point types on equal bit-widths.
pub(crate) fn enum_llvm_type<'a>(
    context: &'a Context,
    enum_def: &mumei_core::parser::EnumDef,
    module_env: &ModuleEnv,
) -> MumeiResult<inkwell::types::StructType<'a>> {
    ensure_type_acyclic(module_env, &enum_def.name)?;
    if !enum_def.type_params.is_empty() {
        return Err(MumeiError::codegen(format!(
            "generic enum '{}' is not supported by LLVM codegen",
            enum_def.name
        )));
    }
    for variant in &enum_def.variants {
        for field in &variant.field_types {
            let field_name = field.display_name();
            let field_type = module_env.resolve_base_type(&field_name);
            let Some(element_type) = array_element_name(&field_type, module_env) else {
                continue;
            };
            if !scalar_array_element(&element_type, module_env) {
                return Err(MumeiError::codegen(format!(
                    "enum '{}' struct-element array payloads are not supported by LLVM codegen (payload arrays require a supported scalar element type)",
                    enum_def.name,
                )));
            }
        }
    }
    let max_fields = enum_def
        .variants
        .iter()
        .map(|v| v.fields.len())
        .max()
        .unwrap_or(0);
    let mut field_types: Vec<inkwell::types::BasicTypeEnum> = vec![context.i64_type().into()]; // tag
    for slot in 0..max_fields {
        // Plan 9: Resolve actual field types from EnumDef.variants[*].field_types
        // Collect the type names across all variants at this slot position
        let mut resolved_type: Option<inkwell::types::BasicTypeEnum> = None;
        let mut array_type: Option<inkwell::types::BasicTypeEnum> = None;
        let mut array_source_type: Option<String> = None;
        let mut source_types = HashSet::new();
        for variant in &enum_def.variants {
            if slot < variant.field_types.len() {
                let type_name = variant.field_types[slot].display_name();
                let resolved_name = module_env.resolve_base_type(&type_name);
                let slot_type = match lower(type_name.as_str()) {
                    LoweredType::F64 => context.f64_type().into(),
                    LoweredType::Str => context.ptr_type(inkwell::AddressSpace::default()).into(),
                    _ => resolve_param_type(context, Some(type_name.as_str()), module_env)?,
                };
                if array_element_name(&type_name, module_env).is_some() {
                    if source_types
                        .iter()
                        .any(|existing| existing != &resolved_name)
                    {
                        return Err(MumeiError::codegen(format!(
                            "enum '{}' array payload conflicts with another variant at slot {}",
                            enum_def.name, slot
                        )));
                    }
                    if let Some(array_type) = array_type {
                        if array_type != slot_type {
                            return Err(MumeiError::codegen(format!(
                                "enum '{}' has incompatible array payload types at slot {}",
                                enum_def.name, slot
                            )));
                        }
                    } else if let Some(existing) = resolved_type {
                        if existing != slot_type {
                            return Err(MumeiError::codegen(format!(
                                "enum '{}' array payload conflicts with another variant at slot {}",
                                enum_def.name, slot
                            )));
                        }
                    }
                    array_type = Some(slot_type);
                    array_source_type = Some(resolved_name.clone());
                } else if let Some(array_type) = array_type {
                    if array_type != slot_type || array_source_type.as_ref() != Some(&resolved_name)
                    {
                        return Err(MumeiError::codegen(format!(
                            "enum '{}' array payload conflicts with another variant at slot {}",
                            enum_def.name, slot
                        )));
                    }
                }
                source_types.insert(resolved_name);
                match resolved_type {
                    None => resolved_type = Some(slot_type),
                    Some(existing) if array_type.is_some() && existing != slot_type => {
                        return Err(MumeiError::codegen(format!(
                            "enum '{}' array payload conflicts with another variant at slot {}",
                            enum_def.name, slot
                        )));
                    }
                    Some(existing) => resolved_type = Some(union_slot_type(existing, slot_type)),
                }
            }
        }
        field_types.push(resolved_type.unwrap_or(context.i64_type().into()));
    }
    Ok(context.struct_type(&field_types, false))
}

pub(crate) fn bitpreserve_cast<'a>(
    builder: &Builder<'a>,
    value: BasicValueEnum<'a>,
    target_ty: inkwell::types::BasicTypeEnum<'a>,
) -> mumei_core::verification::MumeiResult<BasicValueEnum<'a>> {
    let source_ty = value.get_type();
    if source_ty == target_ty {
        return Ok(value);
    }

    match (value, target_ty) {
        (BasicValueEnum::IntValue(int_val), inkwell::types::BasicTypeEnum::IntType(target_int)) => {
            let source_bits = int_val.get_type().get_bit_width();
            let target_bits = target_int.get_bit_width();
            if source_bits < target_bits {
                Ok(llvm!(builder.build_int_z_extend(int_val, target_int, "payload_zext")).into())
            } else if source_bits > target_bits {
                Ok(llvm!(builder.build_int_truncate(int_val, target_int, "payload_trunc")).into())
            } else {
                Ok(llvm!(builder.build_bit_cast(
                    int_val,
                    target_int,
                    "payload_cast"
                )))
            }
        }
        (
            BasicValueEnum::IntValue(int_val),
            inkwell::types::BasicTypeEnum::FloatType(target_float),
        ) => {
            if int_val.get_type().get_bit_width() == float_type_bit_width(target_float) {
                Ok(llvm!(builder.build_bit_cast(
                    int_val,
                    target_float,
                    "payload_cast"
                )))
            } else {
                Err(mumei_core::verification::MumeiError::codegen(
                    "unsupported int-to-float payload cast with mismatched width".to_string(),
                ))
            }
        }
        (
            BasicValueEnum::FloatValue(float_val),
            inkwell::types::BasicTypeEnum::IntType(target_int),
        ) => {
            if float_type_bit_width(float_val.get_type()) == target_int.get_bit_width() {
                Ok(llvm!(builder.build_bit_cast(
                    float_val,
                    target_int,
                    "payload_cast"
                )))
            } else {
                Err(mumei_core::verification::MumeiError::codegen(
                    "unsupported float-to-int payload cast with mismatched width".to_string(),
                ))
            }
        }
        (
            BasicValueEnum::PointerValue(ptr_val),
            inkwell::types::BasicTypeEnum::IntType(target_int),
        ) => Ok(llvm!(builder.build_ptr_to_int(ptr_val, target_int, "payload_ptr_to_int")).into()),
        (
            BasicValueEnum::IntValue(int_val),
            inkwell::types::BasicTypeEnum::PointerType(target_ptr),
        ) => Ok(llvm!(builder.build_int_to_ptr(int_val, target_ptr, "payload_int_to_ptr")).into()),
        (
            BasicValueEnum::PointerValue(ptr_val),
            inkwell::types::BasicTypeEnum::PointerType(target_ptr),
        ) => Ok(llvm!(builder.build_bit_cast(
            ptr_val,
            target_ptr,
            "payload_ptr_cast"
        ))),
        (value, target_ty) => Err(mumei_core::verification::MumeiError::codegen(format!(
            "unsupported payload cast from {:?} to {:?}",
            value.get_type(),
            target_ty
        ))),
    }
}

/// `bitpreserve_cast` with signedness: widening a signed 128-bit leaf
/// (`i128`, `pure-i64-composite/v21`) sign-extends so a `-1` literal or
/// narrower signed operand stays `-1`; unsigned targets keep `zext`.
pub(crate) fn wide_int_cast<'a>(
    builder: &Builder<'a>,
    value: BasicValueEnum<'a>,
    target_ty: inkwell::types::BasicTypeEnum<'a>,
    signed: bool,
) -> mumei_core::verification::MumeiResult<BasicValueEnum<'a>> {
    if value.get_type() == target_ty {
        return Ok(value);
    }
    if let (BasicValueEnum::IntValue(int_val), inkwell::types::BasicTypeEnum::IntType(target_int)) =
        (value, target_ty)
    {
        if signed && int_val.get_type().get_bit_width() < target_int.get_bit_width() {
            return Ok(
                llvm!(builder.build_int_s_extend(int_val, target_int, "payload_sext")).into(),
            );
        }
    }
    bitpreserve_cast(builder, value, target_ty)
}

fn declare_malloc<'a>(
    context: &'a Context,
    module: &Module<'a>,
) -> inkwell::values::FunctionValue<'a> {
    module.get_function("malloc").unwrap_or_else(|| {
        let ptr_type = context.ptr_type(AddressSpace::default());
        let fn_type = ptr_type.fn_type(&[context.i64_type().into()], false);
        module.add_function("malloc", fn_type, Some(inkwell::module::Linkage::External))
    })
}

fn declare_free<'a>(
    context: &'a Context,
    module: &Module<'a>,
) -> inkwell::values::FunctionValue<'a> {
    module.get_function("free").unwrap_or_else(|| {
        let ptr_type = context.ptr_type(AddressSpace::default());
        let fn_type = context.void_type().fn_type(&[ptr_type.into()], false);
        module.add_function("free", fn_type, Some(inkwell::module::Linkage::External))
    })
}

/// Declare `__mumei_payload_box_alloc_failed(size: i64)`, the runtime's
/// fatal path (message + `abort`) for a boxed payload whose `malloc` returned
/// null.
fn declare_payload_box_alloc_failed<'a>(
    context: &'a Context,
    module: &Module<'a>,
) -> inkwell::values::FunctionValue<'a> {
    module
        .get_function("__mumei_payload_box_alloc_failed")
        .unwrap_or_else(|| {
            let fn_type = context
                .void_type()
                .fn_type(&[context.i64_type().into()], false);
            let f = module.add_function(
                "__mumei_payload_box_alloc_failed",
                fn_type,
                Some(inkwell::module::Linkage::External),
            );
            f.add_attribute(
                inkwell::attributes::AttributeLoc::Function,
                context.create_enum_attribute(
                    inkwell::attributes::Attribute::get_named_enum_kind_id("noreturn"),
                    0,
                ),
            );
            f
        })
}

/// Whether a value of `ty` has to be boxed to fit the runtime's i64 slot.
/// Scalars and pointers are bit-preserved in place by `bitpreserve_cast`;
/// aggregates (struct values, enum tagged unions, array fat pointers) do not
/// fit and are transported by address instead.
pub(crate) fn payload_needs_box(ty: BasicTypeEnum<'_>) -> bool {
    match ty {
        BasicTypeEnum::StructType(_)
        | BasicTypeEnum::ArrayType(_)
        | BasicTypeEnum::VectorType(_) => true,
        // A scalar wider than the 64-bit slot truncates under
        // `bitpreserve_cast`: box it into a heap slot like an
        // aggregate (`pure-i64-composite/v21`).
        BasicTypeEnum::IntType(int) => int.get_bit_width() > 64,
        _ => false,
    }
}

/// Encode `value` into a runtime i64 slot without losing bits. Scalars and
/// pointers go through `bitpreserve_cast`; aggregates are copied into a fresh
/// `malloc` allocation whose address is stored as `ptrtoint`. Ownership of the
/// allocation moves with the slot: exactly one `unbox_payload_from_i64` on the
/// receiving side loads the value back and frees it.
pub(crate) fn box_payload_to_i64<'a>(
    context: &'a Context,
    builder: &Builder<'a>,
    module: &Module<'a>,
    value: BasicValueEnum<'a>,
) -> mumei_core::verification::MumeiResult<inkwell::values::IntValue<'a>> {
    let i64_type = context.i64_type();
    if !payload_needs_box(value.get_type()) {
        return Ok(bitpreserve_cast(builder, value, i64_type.into())?.into_int_value());
    }
    let size = value.get_type().size_of().ok_or_else(|| {
        MumeiError::codegen(format!(
            "payload of type {} has no static size and cannot be boxed",
            value.get_type()
        ))
    })?;
    let size_i64 =
        llvm!(builder.build_int_z_extend_or_bit_cast(size, i64_type, "payload_box_size"));
    let malloc_fn = declare_malloc(context, module);
    let box_ptr = llvm!(builder.build_call(malloc_fn, &[size_i64.into()], "payload_box"))
        .try_as_basic_value()
        .left()
        .ok_or_else(|| MumeiError::codegen("malloc returned void".to_string()))?
        .into_pointer_value();

    let function = builder
        .get_insert_block()
        .and_then(|bb| bb.get_parent())
        .ok_or_else(|| MumeiError::codegen("payload box outside of a function".to_string()))?;
    let fail_bb = context.append_basic_block(function, "payload_box_alloc_failed");
    let store_bb = context.append_basic_block(function, "payload_box_store");
    let is_null = llvm!(builder.build_is_null(box_ptr, "payload_box_is_null"));
    llvm!(builder.build_conditional_branch(is_null, fail_bb, store_bb));

    builder.position_at_end(fail_bb);
    let fail_fn = declare_payload_box_alloc_failed(context, module);
    llvm!(builder.build_call(fail_fn, &[size_i64.into()], ""));
    llvm!(builder.build_unreachable());

    builder.position_at_end(store_bb);
    llvm!(builder.build_store(box_ptr, value));
    Ok(llvm!(builder.build_ptr_to_int(
        box_ptr,
        i64_type,
        "payload_box_addr"
    )))
}

/// Inverse of `box_payload_to_i64`: restore a value of `target_ty` from a
/// runtime i64 slot. Aggregates are loaded from the boxed address and the
/// allocation is released, completing the ownership transfer.
pub(crate) fn unbox_payload_from_i64<'a>(
    context: &'a Context,
    builder: &Builder<'a>,
    module: &Module<'a>,
    slot: inkwell::values::IntValue<'a>,
    target_ty: BasicTypeEnum<'a>,
) -> mumei_core::verification::MumeiResult<BasicValueEnum<'a>> {
    if !payload_needs_box(target_ty) {
        return bitpreserve_cast(builder, slot.into(), target_ty);
    }
    // A zero slot means the runtime handed back no box (a `recv` woken by
    // task-group cancellation), so yield a zeroed aggregate instead of
    // dereferencing null.
    let function = builder
        .get_insert_block()
        .and_then(|bb| bb.get_parent())
        .ok_or_else(|| {
            mumei_core::verification::MumeiError::codegen(
                "payload unbox outside of a function".to_string(),
            )
        })?;
    let load_bb = context.append_basic_block(function, "payload_unbox_load");
    let join_bb = context.append_basic_block(function, "payload_unbox_join");
    let empty_bb = builder.get_insert_block().unwrap();
    let is_null = llvm!(builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        slot,
        context.i64_type().const_zero(),
        "payload_unbox_is_null"
    ));
    llvm!(builder.build_conditional_branch(is_null, join_bb, load_bb));

    builder.position_at_end(load_bb);
    let ptr_type = context.ptr_type(AddressSpace::default());
    let box_ptr = llvm!(builder.build_int_to_ptr(slot, ptr_type, "payload_unbox_ptr"));
    let value = llvm!(builder.build_load(target_ty, box_ptr, "payload_unbox"));
    let free_fn = declare_free(context, module);
    llvm!(builder.build_call(free_fn, &[box_ptr.into()], "payload_unbox_free"));
    llvm!(builder.build_unconditional_branch(join_bb));

    builder.position_at_end(join_bb);
    let phi = llvm!(builder.build_phi(target_ty, "payload_unbox_value"));
    phi.add_incoming(&[(&target_ty.const_zero(), empty_bb), (&value, load_bb)]);
    Ok(phi.as_basic_value())
}

/// Declare `__mumei_chan_send_owned(chan_id: i64, value: i64) -> i64`, the
/// runtime send that reports whether the value was actually enqueued (`1`) or
/// dropped because the current task group was cancelled (`0`). Used for boxed
/// payloads so a dropped box can be freed by the sender.
pub(crate) fn declare_chan_send_owned<'a>(
    context: &'a Context,
    module: &Module<'a>,
) -> FunctionValue<'a> {
    module
        .get_function("__mumei_chan_send_owned")
        .unwrap_or_else(|| {
            let i64_type = context.i64_type();
            module.add_function(
                "__mumei_chan_send_owned",
                i64_type.fn_type(&[i64_type.into(), i64_type.into()], false),
                Some(inkwell::module::Linkage::External),
            )
        })
}

/// Release a boxed payload that will never be unboxed (e.g. the result of a
/// `task_group:any` child that lost the race). No-op for unboxed types.
pub(crate) fn release_boxed_payload<'a>(
    context: &'a Context,
    builder: &Builder<'a>,
    module: &Module<'a>,
    slot: inkwell::values::IntValue<'a>,
    ty: BasicTypeEnum<'a>,
) -> mumei_core::verification::MumeiResult<()> {
    if !payload_needs_box(ty) {
        return Ok(());
    }
    let ptr_type = context.ptr_type(AddressSpace::default());
    let box_ptr = llvm!(builder.build_int_to_ptr(slot, ptr_type, "payload_release_ptr"));
    let free_fn = declare_free(context, module);
    llvm!(builder.build_call(free_fn, &[box_ptr.into()], "payload_release_free"));
    Ok(())
}

/// LLVM struct type for a user-defined struct, laid out in declaration order.
/// Matches the layout `HirExpr::StructInit` builds, so a struct value crosses a
/// function boundary unchanged.
pub(crate) fn struct_llvm_type<'a>(
    context: &'a Context,
    struct_def: &mumei_core::parser::StructDef,
    module_env: &ModuleEnv,
) -> MumeiResult<inkwell::types::StructType<'a>> {
    ensure_type_acyclic(module_env, &struct_def.name)?;
    let field_types: Vec<BasicTypeEnum> = struct_def
        .fields
        .iter()
        .map(|f| resolve_param_type(context, Some(f.type_name.as_str()), module_env))
        .collect::<MumeiResult<_>>()?;
    Ok(context.struct_type(&field_types, false))
}

/// LLVM element type for an array parameter's declared `inner` type.
/// The fat pointer layout is `{ i64 len, T* data }` regardless of `T`;
/// this resolves `T` so element loads/stores GEP at the right type.
/// Bool elements keep the codebase's bool-as-i64 convention.
pub(crate) fn array_elem_llvm_type<'a>(
    context: &'a Context,
    type_name: &str,
    module_env: &ModuleEnv,
) -> Result<Option<inkwell::types::BasicTypeEnum<'a>>, MumeiError> {
    ensure_type_acyclic(module_env, type_name)?;
    let base = module_env.resolve_base_type(type_name);
    let inner_name = if let Some(inner) = base
        .strip_prefix("[]<")
        .and_then(|inner| inner.strip_suffix('>'))
    {
        inner.trim()
    } else if base.starts_with('[') && base.ends_with(']') {
        base[1..base.len() - 1].trim()
    } else {
        return Ok(None);
    };
    let inner_base = module_env.resolve_base_type(inner_name);
    let inner = lower(&inner_base);
    let LoweredType::Other(enum_base) = &inner else {
        return Ok(Some(match inner {
            LoweredType::F64 => context.f64_type().into(),
            LoweredType::Str => context.ptr_type(inkwell::AddressSpace::default()).into(),
            _ => context.i64_type().into(),
        }));
    };
    fn has_array_payload(
        type_name: &str,
        module_env: &ModuleEnv,
        visiting: &mut std::collections::HashSet<String>,
    ) -> bool {
        let base = module_env.resolve_base_type(type_name);
        match lower(&base) {
            LoweredType::Array(_) => true,
            LoweredType::Other(name) => {
                if let Some(enum_def) = module_env.get_enum(&name) {
                    if type_cycle_path(module_env, &name).is_some()
                        || !enum_def.type_params.is_empty()
                        || !visiting.insert(enum_def.name.clone())
                    {
                        return true;
                    }
                    let has_array = enum_def.variants.iter().any(|variant| {
                        variant.field_types.iter().any(|field| {
                            has_array_payload(&field.display_name(), module_env, visiting)
                        })
                    });
                    visiting.remove(&enum_def.name);
                    has_array
                } else if let Some(struct_def) = module_env.get_struct(&name) {
                    if !visiting.insert(struct_def.name.clone()) {
                        return true;
                    }
                    let has_array = struct_def
                        .fields
                        .iter()
                        .any(|field| has_array_payload(&field.type_name, module_env, visiting));
                    visiting.remove(&struct_def.name);
                    has_array
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    if let Some(struct_def) = module_env.get_struct(&inner_base) {
        fn scalar_struct_element(
            type_name: &str,
            module_env: &ModuleEnv,
            visiting: &mut std::collections::HashSet<String>,
        ) -> bool {
            let base = module_env.resolve_base_type(type_name);
            let lowered = lower(&base);
            match lowered {
                LoweredType::I64
                | LoweredType::I32
                | LoweredType::U64
                | LoweredType::U32
                | LoweredType::F64
                | LoweredType::Bool
                | LoweredType::Str => true,
                LoweredType::Other(name) => {
                    if let Some(enum_def) = module_env.get_enum(&name) {
                        return type_cycle_path(module_env, &name).is_none()
                            && enum_def.type_params.is_empty()
                            && !has_array_payload(
                                &name,
                                module_env,
                                &mut std::collections::HashSet::new(),
                            );
                    }
                    let Some(definition) = module_env.get_struct(&name) else {
                        return false;
                    };
                    if !visiting.insert(definition.name.clone()) {
                        return false;
                    }
                    let valid = definition
                        .fields
                        .iter()
                        .all(|field| scalar_struct_element(&field.type_name, module_env, visiting));
                    visiting.remove(&definition.name);
                    valid
                }
                LoweredType::Array(_) | LoweredType::F32 => false,
            }
        }
        if !scalar_struct_element(
            &inner_base,
            module_env,
            &mut std::collections::HashSet::new(),
        ) {
            return Err(MumeiError::codegen(format!(
                "array element struct '{inner_base}' must have only scalar leaves"
            )));
        }
        return Ok(Some(
            struct_llvm_type(context, struct_def, module_env)?.into(),
        ));
    }
    if let Some(enum_def) = module_env.get_enum(enum_base) {
        if type_cycle_path(module_env, enum_base).is_some()
            || !enum_def.type_params.is_empty()
            || has_array_payload(enum_base, module_env, &mut std::collections::HashSet::new())
        {
            return Err(MumeiError::codegen(format!(
                "array element enum '{inner_base}' has an unsupported recursive, generic, or array-bearing payload"
            )));
        }
        for slot in 0..enum_def
            .variants
            .iter()
            .map(|variant| variant.field_types.len())
            .max()
            .unwrap_or(0)
        {
            let mut has_str = false;
            let mut has_f64 = false;
            for variant in &enum_def.variants {
                if let Some(field) = variant.field_types.get(slot) {
                    match lower(&module_env.resolve_base_type(&field.name)) {
                        LoweredType::Str => has_str = true,
                        LoweredType::F64 => has_f64 = true,
                        _ => {}
                    }
                }
            }
            if has_str && has_f64 {
                return Err(MumeiError::codegen(format!(
                    "array element enum '{inner_base}' has an unsupported mixed Str/f64 payload slot"
                )));
            }
        }
        Ok(Some(resolve_param_type(
            context,
            Some(&inner_base),
            module_env,
        )?))
    } else if let Some(generic_base) = inner_base.split('<').next() {
        if module_env.get_enum(generic_base).is_some() {
            return Err(MumeiError::codegen(format!(
                "array element enum '{inner_base}' has an unresolved generic instantiation"
            )));
        }
        Ok(Some(context.i64_type().into()))
    } else {
        Ok(Some(context.i64_type().into()))
    }
}

/// パラメータの LLVM 型を解決する
pub(crate) fn resolve_param_type<'a>(
    context: &'a Context,
    type_name: Option<&str>,
    module_env: &ModuleEnv,
) -> MumeiResult<inkwell::types::BasicTypeEnum<'a>> {
    match type_name {
        Some(name) => {
            ensure_type_acyclic(module_env, name)?;
            let base = module_env.resolve_base_type(name);
            // TODO(strict-preservation): `lower()` unifies `Str`/`String` into
            // `LoweredType::Str`, so `"String"` now maps to a pointer here.
            // Pre-P1-b the arm matched only `"Str"`, so `"String"` fell through
            // to `i64`. This unification is intentional (consistency with the
            // FFI emitters; no `.mm` fixture declares a `String` type today).
            // If exact legacy behavior is ever required, distinguish the Str
            // spelling from String at the `lower()` layer (e.g. a dedicated
            // variant) rather than re-adding a string match here. Same note
            // applies to `param_z3_value` in verification/translator.rs.
            // `i128`/`u128` (`pure-i64-composite/v21`): a native
            // 128-bit machine integer parameter — one LLVM `i128`
            // leaf, which the record's `leaf_widths` pairs back into
            // the two 64-bit ABI slots the source model uses.
            if base == "i128" || base == "u128" {
                return Ok(context.i128_type().into());
            }
            match lower(&base) {
                LoweredType::F64 => Ok(context.f64_type().into()),
                LoweredType::Str => Ok(context.ptr_type(inkwell::AddressSpace::default()).into()),
                LoweredType::Array(_) => Ok(array_struct_type(context).into()),
                _ => {
                    // Plan 14: Check if type is an enum
                    if let Some(enum_def) = module_env
                        .get_enum(name)
                        .or_else(|| module_env.get_enum(&base))
                    {
                        return Ok(enum_llvm_type(context, enum_def, module_env)?.into());
                    }
                    if let Some(struct_def) = module_env.get_struct(&base) {
                        return Ok(struct_llvm_type(context, struct_def, module_env)?.into());
                    }
                    Ok(context.i64_type().into())
                }
            }
        }
        None => Ok(context.i64_type().into()),
    }
}

/// Emit LLVM `declare` for each function in the extern blocks so that
/// call-site codegen can resolve them via `module.get_function(name)`.
pub fn declare_extern_functions<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    extern_blocks: &[mumei_core::parser::ExternBlock],
    module_env: &ModuleEnv,
) -> MumeiResult<()> {
    for eb in extern_blocks {
        for ext_fn in &eb.functions {
            // Skip if already declared (e.g. by a previous block)
            if module.get_function(&ext_fn.name).is_some() {
                continue;
            }
            let param_types: Vec<BasicMetadataTypeEnum> = ext_fn
                .param_types
                .iter()
                .map(|ty| {
                    resolve_param_type(context, Some(ty.as_str()), module_env).map(Into::into)
                })
                .collect::<MumeiResult<_>>()?;

            let ret_base = module_env.resolve_base_type(&ext_fn.return_type);
            let fn_type = match lower(&ret_base) {
                LoweredType::F64 => context.f64_type().fn_type(&param_types, false),
                // Plan 9: Str return type as pointer
                LoweredType::Str => context
                    .ptr_type(inkwell::AddressSpace::default())
                    .fn_type(&param_types, false),
                _ => context.i64_type().fn_type(&param_types, false),
            };
            // Both "C" and "Rust" FFI use the C calling convention
            module.add_function(
                &ext_fn.name,
                fn_type,
                Some(inkwell::module::Linkage::External),
            );
        }
    }
    Ok(())
}

/// Resolve the LLVM return type from the HIR signature: the declared
/// `return_type` when present, else the return type inferred during HIR
/// lowering (`signature.inferred_return_type`, which reproduces the old
/// `mir::infer_atom_return_type` result), else a conservative i64 fallback.
pub(crate) fn resolve_return_type<'a>(
    context: &'a Context,
    signature: &mumei_core::hir::HirSignature,
    module_env: &ModuleEnv,
) -> MumeiResult<inkwell::types::BasicTypeEnum<'a>> {
    if let Some(ref ret_type) = signature.return_type {
        resolve_param_type(context, Some(ret_type), module_env)
    } else if let Some(ref ret_type) = signature.inferred_return_type {
        resolve_param_type(context, Some(ret_type), module_env)
    } else {
        Ok(context.i64_type().into())
    }
}
