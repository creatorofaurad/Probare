//! Clang `-O0`-parity C11/C17 AST to textual LLVM IR (`.ll`) lowerer and structural IR analyzer.
//!
//! Emits opaque-pointer LLVM IR matching Clang `-O0 -disable-O0-optnone -fno-builtin`
//! CFG structure (hoisted `alloca`s in `entry:`, canonical `if.then`/`if.else`/`if.end`,
//! `for.cond`/`for.body`/`for.inc`/`for.end`, `while.*`, `do.*`, `land.*`/`lor.*`,
//! `cond.*`, `sw.*`, `return:`, `unreachable` after `noreturn` calls, `llvm.memcpy`/`memset`
//! for aggregate initializers, and preserved `!probare.pragmas` metadata).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::ast::*;
use crate::parser::eval_const_int_expr;

/// Structural summary of a single defined LLVM IR function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FunctionMetrics {
    /// Number of basic blocks in the function.
    pub basic_blocks: usize,
    /// Number of executable LLVM IR instructions across all basic blocks.
    pub instructions: usize,
}

/// Structural summary of an entire LLVM IR module, sorted deterministically by function name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StructuralMetrics {
    /// Defined functions mapped deterministically to `(basic_blocks, instructions)`.
    pub functions: BTreeMap<String, FunctionMetrics>,
}

impl StructuralMetrics {
    /// Total defined function count.
    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Sum of basic blocks across all defined functions.
    pub fn total_basic_blocks(&self) -> usize {
        self.functions.values().map(|m| m.basic_blocks).sum()
    }

    /// Sum of instructions across all defined functions.
    pub fn total_instructions(&self) -> usize {
        self.functions.values().map(|m| m.instructions).sum()
    }
}

/// Output of lowering a parsed C [`TranslationUnit`] to textual LLVM IR.
#[derive(Clone, Debug)]
pub struct LoweredModule {
    /// Complete textual LLVM IR (`.ll`).
    pub llvm_ir: String,
    /// Structural metrics measured directly from `llvm_ir`.
    pub metrics: StructuralMetrics,
    /// Preserved `#pragma` directives emitted into LLVM metadata.
    pub pragmas: Vec<PragmaDirective>,
}

/// Errors encountered during C AST -> LLVM IR lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LowerError {
    /// Error description.
    pub message: String,
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LLVM lowering error: {}", self.message)
    }
}

impl std::error::Error for LowerError {}

/// Measures defined function count, basic block count, and instruction count per function
/// directly from any textual LLVM IR string (both `probare-c-frontend` and `clang -emit-llvm`).
pub fn measure_llvm_ir_structure(ir: &str) -> StructuralMetrics {
    let mut functions = BTreeMap::new();
    let mut current_fn: Option<String> = None;
    let mut blocks = 0usize;
    let mut insts = 0usize;
    let mut saw_explicit_entry = false;

    for raw_line in ir.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }

        if let Some(ref fn_name) = current_fn {
            if trimmed == "}" {
                if !saw_explicit_entry && insts > 0 {
                    blocks = blocks.max(1);
                }
                functions.insert(
                    fn_name.clone(),
                    FunctionMetrics {
                        basic_blocks: blocks,
                        instructions: insts,
                    },
                );
                current_fn = None;
                continue;
            }

            // Skip debug-info pseudo-records (`#dbg_declare`, `#dbg_value`, `llvm.dbg.*`).
            if trimmed.starts_with("#dbg_")
                || trimmed.contains("@llvm.dbg.")
                || trimmed.starts_with("]")
            {
                continue;
            }

            // Switch table continuation lines (`i32 1, label %sw.bb`) are not separate instructions.
            if raw_line.starts_with("    ") && trimmed.contains(", label %") {
                continue;
            }

            // Basic block label lines start at column 0 and contain `:` before any comment `;`.
            let code_part = trimmed.split(';').next().unwrap_or("").trim();
            if !raw_line.starts_with(' ') && !raw_line.starts_with('\t') && code_part.ends_with(':')
            {
                blocks += 1;
                saw_explicit_entry = true;
                continue;
            }

            // Any indented line inside a function body is an LLVM IR instruction.
            if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
                if !saw_explicit_entry && blocks == 0 {
                    blocks = 1;
                    saw_explicit_entry = true;
                }
                insts += 1;
            }
        } else if trimmed.starts_with("define ") && trimmed.ends_with('{') {
            if let Some(at_idx) = trimmed.find('@') {
                let after_at = &trimmed[at_idx + 1..];
                let end_idx = after_at.find('(').unwrap_or(after_at.len());
                let name = after_at[..end_idx].trim().trim_matches('"').to_string();
                current_fn = Some(name);
                blocks = 0;
                insts = 0;
                saw_explicit_entry = false;
            }
        }
    }

    StructuralMetrics { functions }
}

/// Lowers a parsed [`TranslationUnit`] to textual LLVM IR matching Clang `-O0` structure.
pub fn lower_to_llvm_ir(tu: &TranslationUnit) -> Result<LoweredModule, LowerError> {
    let mut lowerer = ModuleLowerer::new(tu.filename.clone());
    lowerer.lower_tu(tu)?;
    let llvm_ir = lowerer.finish_ir();
    let metrics = measure_llvm_ir_structure(&llvm_ir);
    Ok(LoweredModule {
        llvm_ir,
        metrics,
        pragmas: lowerer.pragmas,
    })
}

// ---------------------------------------------------------------------------
// Module-level type layout & symbol tables
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct FieldLayout {
    name: String,
    index: usize,
    ty: CType,
    offset: u64,
}

#[derive(Clone, Debug)]
struct RecordLayout {
    llvm_name: String,
    is_union: bool,
    fields: Vec<FieldLayout>,
    size: u64,
    align: u64,
}

#[derive(Clone, Debug)]
struct FuncSig {
    ret: CType,
    params: Vec<CType>,
    is_variadic: bool,
    is_noreturn: bool,
}

#[derive(Clone, Debug)]
struct GlobalVar {
    ty: CType,
    init_ir: String,
    is_const: bool,
    is_internal: bool,
    align: u64,
}

struct ModuleLowerer {
    filename: String,
    typedefs: BTreeMap<String, CType>,
    records: BTreeMap<String, RecordLayout>,
    enum_consts: BTreeMap<String, i64>,
    func_sigs: BTreeMap<String, FuncSig>,
    defined_funcs: BTreeSet<String>,
    called_externs: BTreeSet<String>,
    used_intrinsics: BTreeSet<String>,
    globals: BTreeMap<String, GlobalVar>,
    string_pool: BTreeMap<Vec<u8>, String>,
    const_arrays: Vec<(String, String, u64)>,
    fn_ir_blocks: Vec<String>,
    pragmas: Vec<PragmaDirective>,
    pack_stack: Vec<Option<u32>>,
    current_pack: Option<u32>,
    anon_record_counter: usize,
    const_counter: usize,
}

impl ModuleLowerer {
    fn new(filename: String) -> Self {
        Self {
            filename,
            typedefs: BTreeMap::new(),
            records: BTreeMap::new(),
            enum_consts: BTreeMap::new(),
            func_sigs: BTreeMap::new(),
            defined_funcs: BTreeSet::new(),
            called_externs: BTreeSet::new(),
            used_intrinsics: BTreeSet::new(),
            globals: BTreeMap::new(),
            string_pool: BTreeMap::new(),
            const_arrays: Vec::new(),
            fn_ir_blocks: Vec::new(),
            pragmas: Vec::new(),
            pack_stack: Vec::new(),
            current_pack: None,
            anon_record_counter: 0,
            const_counter: 0,
        }
    }

    fn record_pragma(&mut self, p: &PragmaDirective) {
        self.pragmas.push(p.clone());
        match &p.kind {
            PragmaKind::PackPush(n) => {
                self.pack_stack.push(self.current_pack);
                if n.is_some() {
                    self.current_pack = *n;
                }
            }
            PragmaKind::PackPop => {
                self.current_pack = self.pack_stack.pop().flatten();
            }
            PragmaKind::PackSet(n) => {
                self.current_pack = *n;
            }
            _ => {}
        }
    }

    fn lower_tu(&mut self, tu: &TranslationUnit) -> Result<(), LowerError> {
        // Pass 1: register typedefs, structs/unions, enums, function prototypes, and globals.
        for item in &tu.items {
            match item {
                ExternalDecl::Pragma(p) => self.record_pragma(p),
                ExternalDecl::Declaration(decl) => self.register_top_level_decl(decl)?,
                ExternalDecl::FunctionDef(fdef) => {
                    self.register_type_defs_in_with_locals(&fdef.return_type, &[])?;
                    let mut param_scope = BTreeMap::new();
                    let mut param_tys = Vec::with_capacity(fdef.params.len());
                    for p in &fdef.params {
                        let scope_slice = std::slice::from_ref(&param_scope);
                        self.register_type_defs_in_with_locals(&p.ty, scope_slice)?;
                        let pty = self.decay_param_type_with_locals(&p.ty, scope_slice)?;
                        if let Some(pname) = &p.name {
                            param_scope.insert(
                                pname.clone(),
                                LocalVar {
                                    alloca_reg: String::new(),
                                    ty: pty.clone(),
                                },
                            );
                        }
                        param_tys.push(pty);
                    }
                    let ret = self.resolve_type_with_locals(&fdef.return_type, &[])?;
                    self.func_sigs.insert(
                        fdef.name.clone(),
                        FuncSig {
                            ret,
                            params: param_tys,
                            is_variadic: fdef.is_variadic,
                            is_noreturn: fdef.spec.is_noreturn || is_known_noreturn(&fdef.name),
                        },
                    );
                    self.defined_funcs.insert(fdef.name.clone());
                }
                ExternalDecl::StaticAssert { .. }
                | ExternalDecl::TopLevelAsm { .. }
                | ExternalDecl::Empty(_) => {}
            }
        }

        // Pass 2: lower all defined function bodies in deterministic source order.
        for item in &tu.items {
            if let ExternalDecl::FunctionDef(fdef) = item {
                let fn_ir = self.lower_function(fdef)?;
                self.fn_ir_blocks.push(fn_ir);
            }
        }
        Ok(())
    }

    fn register_top_level_decl(&mut self, decl: &Declaration) -> Result<(), LowerError> {
        self.register_type_defs_in_with_locals(&decl.spec.base_type, &[])?;
        if decl.declarators.is_empty()
            && matches!(decl.spec.base_type.unqualified(), CType::TypeofExpr(_))
        {
            let _ = self.resolve_type_with_locals(&decl.spec.base_type, &[])?;
        }

        let is_typedef = decl.spec.storage == Some(StorageClass::Typedef);
        let is_extern = decl.spec.storage == Some(StorageClass::Extern);
        let is_static = decl.spec.storage == Some(StorageClass::Static);

        for d in &decl.declarators {
            self.register_type_defs_in_with_locals(&d.ty, &[])?;
            if d.name.is_empty() {
                if matches!(d.ty.unqualified(), CType::TypeofExpr(_)) {
                    let _ = self.resolve_type_with_locals(&d.ty, &[])?;
                }
                continue;
            }
            if is_typedef {
                let resolved = self.resolve_type_with_locals(&d.ty, &[])?;
                self.typedefs.insert(d.name.clone(), resolved);
                continue;
            }
            if let CType::Function {
                ret,
                params,
                is_variadic,
            } = d.ty.unqualified()
            {
                let mut param_scope = BTreeMap::new();
                let mut param_tys = Vec::with_capacity(params.len());
                for p in params {
                    let scope_slice = std::slice::from_ref(&param_scope);
                    let pty = self.decay_param_type_with_locals(&p.ty, scope_slice)?;
                    if let Some(pname) = &p.name {
                        param_scope.insert(
                            pname.clone(),
                            LocalVar {
                                alloca_reg: String::new(),
                                ty: pty.clone(),
                            },
                        );
                    }
                    param_tys.push(pty);
                }
                let resolved_ret = self.resolve_type_with_locals(ret, &[])?;
                self.func_sigs.insert(
                    d.name.clone(),
                    FuncSig {
                        ret: resolved_ret,
                        params: param_tys,
                        is_variadic: *is_variadic,
                        is_noreturn: decl.spec.is_noreturn || is_known_noreturn(&d.name),
                    },
                );
                continue;
            }

            if is_extern && d.init.is_none() {
                // Record extern global type for references without emitting storage definition.
                let ty = self.resolve_type_with_locals(&d.ty, &[])?;
                let align = self.type_align(&ty);
                self.globals.entry(d.name.clone()).or_insert(GlobalVar {
                    ty,
                    init_ir: String::new(),
                    is_const: false,
                    is_internal: false,
                    align,
                });
                continue;
            }

            let mut ty = self.resolve_type_with_locals(&d.ty, &[])?;
            if let Some(init) = &d.init {
                ty = self.complete_array_type(ty, init);
            }
            let init_ir = match &d.init {
                Some(init) => self.lower_const_initializer_with_locals(&ty, init, &[])?,
                None => self.zero_initializer_ir(&ty),
            };
            let align = self.type_align(&ty);
            let is_const = matches!(d.ty, CType::Qualified { quals, .. } if quals.is_const);
            self.globals.insert(
                d.name.clone(),
                GlobalVar {
                    ty,
                    init_ir,
                    is_const,
                    is_internal: is_static,
                    align,
                },
            );
        }
        Ok(())
    }

    fn register_type_defs_in_with_locals(
        &mut self,
        ty: &CType,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<(), LowerError> {
        match ty {
            CType::Qualified { inner, .. } | CType::Complex(inner) => {
                self.register_type_defs_in_with_locals(inner, locals)?;
            }
            CType::Pointer { pointee, .. } => {
                self.register_type_defs_in_with_locals(pointee, locals)?;
            }
            CType::Array { elem, .. } => {
                self.register_type_defs_in_with_locals(elem, locals)?;
            }
            CType::Function { ret, params, .. } => {
                self.register_type_defs_in_with_locals(ret, locals)?;
                for p in params {
                    self.register_type_defs_in_with_locals(&p.ty, locals)?;
                }
            }
            CType::Struct(rec) => self.register_record_with_locals(rec, false, locals)?,
            CType::Union(rec) => self.register_record_with_locals(rec, true, locals)?,
            CType::Enum(en) => {
                if let Some(vars) = &en.variants {
                    let mut next_val = 0i64;
                    for v in vars {
                        let val = match &v.value {
                            Some(e) => self
                                .eval_const_i64_with_locals(e, locals)?
                                .unwrap_or(next_val),
                            None => next_val,
                        };
                        self.enum_consts.insert(v.name.clone(), val);
                        next_val = val.wrapping_add(1);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn register_record_with_locals(
        &mut self,
        rec: &RecordDef,
        is_union: bool,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<(), LowerError> {
        let Some(fields) = &rec.fields else {
            return Ok(());
        };
        for f in fields {
            self.register_type_defs_in_with_locals(&f.ty, locals)?;
        }
        let key = match &rec.tag {
            Some(t) => format!("{}.{t}", if is_union { "union" } else { "struct" }),
            None => {
                self.anon_record_counter += 1;
                format!(
                    "{}.anon.{}",
                    if is_union { "union" } else { "struct" },
                    self.anon_record_counter
                )
            }
        };

        let packed = rec.is_packed || self.current_pack == Some(1);
        let max_pack = self.current_pack.map(u64::from);
        let mut field_layouts = Vec::new();
        let mut offset = 0u64;
        let mut max_align = 1u64;
        let mut max_size = 0u64;

        for (idx, f) in fields.iter().enumerate() {
            let fty = self.resolve_type_with_locals(&f.ty, locals)?;
            let fsize = self.type_size(&fty);
            let mut falign = if packed { 1 } else { self.type_align(&fty) };
            if let Some(p) = max_pack {
                falign = falign.min(p.max(1));
            }
            max_align = max_align.max(falign);

            if is_union {
                max_size = max_size.max(fsize);
                field_layouts.push(FieldLayout {
                    name: f.name.clone().unwrap_or_else(|| format!("__anon_{idx}")),
                    index: 0,
                    ty: fty,
                    offset: 0,
                });
            } else {
                offset = align_up(offset, falign);
                field_layouts.push(FieldLayout {
                    name: f.name.clone().unwrap_or_else(|| format!("__anon_{idx}")),
                    index: idx,
                    ty: fty,
                    offset,
                });
                offset = offset.saturating_add(fsize);
            }
        }

        let total_size = if is_union {
            align_up(max_size.max(1), max_align)
        } else {
            align_up(offset.max(1), max_align)
        };

        self.records.insert(
            key.clone(),
            RecordLayout {
                llvm_name: format!("%{key}"),
                is_union,
                fields: field_layouts,
                size: total_size,
                align: max_align,
            },
        );
        Ok(())
    }

    fn resolve_type_with_locals(
        &self,
        ty: &CType,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<CType, LowerError> {
        self.resolve_type_inner(ty, locals, 0)
    }

    fn resolve_type_inner(
        &self,
        ty: &CType,
        locals: &[BTreeMap<String, LocalVar>],
        depth: usize,
    ) -> Result<CType, LowerError> {
        if depth > MAX_TYPE_RESOLVE_DEPTH {
            return Err(LowerError {
                message: "type resolution recursion limit exceeded".to_string(),
            });
        }
        match ty {
            CType::Qualified { inner, .. } => self.resolve_type_inner(inner, locals, depth + 1),
            CType::TypedefName(name) => match self.typedefs.get(name) {
                Some(inner) => self.resolve_type_inner(inner, locals, depth + 1),
                None => Ok(CType::Int),
            },
            CType::TypeofExpr(expr) => {
                let inferred = self.infer_expr_type_inner(expr, locals, true, depth + 1)?;
                self.resolve_type_inner(&inferred, locals, depth + 1)
            }
            CType::Pointer { pointee, quals } => Ok(CType::Pointer {
                pointee: Box::new(self.resolve_type_inner(pointee, locals, depth + 1)?),
                quals: *quals,
            }),
            CType::Array { elem, size } => {
                let resolved_elem = self.resolve_type_inner(elem, locals, depth + 1)?;
                let resolved_size = match size {
                    ArraySize::Expr(e) => {
                        if let Some(n) = self.eval_const_i64_with_locals(e, locals)? {
                            ArraySize::Fixed(n.max(1) as u64)
                        } else {
                            size.clone()
                        }
                    }
                    other => other.clone(),
                };
                Ok(CType::Array {
                    elem: Box::new(resolved_elem),
                    size: resolved_size,
                })
            }
            CType::Function {
                ret,
                params,
                is_variadic,
            } => {
                let resolved_ret = self.resolve_type_inner(ret, locals, depth + 1)?;
                let mut resolved_params = Vec::with_capacity(params.len());
                for p in params {
                    resolved_params.push(ParamDecl {
                        name: p.name.clone(),
                        ty: self.resolve_type_inner(&p.ty, locals, depth + 1)?,
                        span: p.span,
                    });
                }
                Ok(CType::Function {
                    ret: Box::new(resolved_ret),
                    params: resolved_params,
                    is_variadic: *is_variadic,
                })
            }
            CType::Complex(inner) => Ok(CType::Complex(Box::new(self.resolve_type_inner(
                inner,
                locals,
                depth + 1,
            )?))),
            CType::Struct(rec) => {
                if let Some(fields) = &rec.fields {
                    let mut resolved_fields = Vec::with_capacity(fields.len());
                    for f in fields {
                        resolved_fields.push(RecordField {
                            name: f.name.clone(),
                            ty: self.resolve_type_inner(&f.ty, locals, depth + 1)?,
                            bitfield: f.bitfield.clone(),
                            span: f.span,
                        });
                    }
                    Ok(CType::Struct(RecordDef {
                        tag: rec.tag.clone(),
                        fields: Some(resolved_fields),
                        is_packed: rec.is_packed,
                        span: rec.span,
                    }))
                } else {
                    Ok(CType::Struct(rec.clone()))
                }
            }
            CType::Union(rec) => {
                if let Some(fields) = &rec.fields {
                    let mut resolved_fields = Vec::with_capacity(fields.len());
                    for f in fields {
                        resolved_fields.push(RecordField {
                            name: f.name.clone(),
                            ty: self.resolve_type_inner(&f.ty, locals, depth + 1)?,
                            bitfield: f.bitfield.clone(),
                            span: f.span,
                        });
                    }
                    Ok(CType::Union(RecordDef {
                        tag: rec.tag.clone(),
                        fields: Some(resolved_fields),
                        is_packed: rec.is_packed,
                        span: rec.span,
                    }))
                } else {
                    Ok(CType::Union(rec.clone()))
                }
            }
            other => Ok(other.clone()),
        }
    }

    fn resolve_field_in_record(
        &self,
        record_ty: &CType,
        field: &str,
        locals: &[BTreeMap<String, LocalVar>],
        depth: usize,
    ) -> Result<Option<(usize, CType)>, LowerError> {
        match record_ty.unqualified() {
            CType::Struct(rec) => {
                if let Some(lay) = self.lookup_record_layout(rec, false) {
                    if let Some(f) = lay.fields.iter().find(|f| f.name == field) {
                        return Ok(Some((f.index, f.ty.clone())));
                    }
                }
                if let Some(fields) = &rec.fields {
                    for (idx, f) in fields.iter().enumerate() {
                        if f.name.as_deref() == Some(field) {
                            let resolved = self.resolve_type_inner(&f.ty, locals, depth + 1)?;
                            return Ok(Some((idx, resolved)));
                        }
                    }
                }
                Ok(None)
            }
            CType::Union(rec) => {
                if let Some(lay) = self.lookup_record_layout(rec, true) {
                    if let Some(f) = lay.fields.iter().find(|f| f.name == field) {
                        return Ok(Some((0, f.ty.clone())));
                    }
                }
                if let Some(fields) = &rec.fields {
                    for f in fields {
                        if f.name.as_deref() == Some(field) {
                            let resolved = self.resolve_type_inner(&f.ty, locals, depth + 1)?;
                            return Ok(Some((0, resolved)));
                        }
                    }
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn infer_expr_type_inner(
        &self,
        expr: &Expr,
        locals: &[BTreeMap<String, LocalVar>],
        strict: bool,
        depth: usize,
    ) -> Result<CType, LowerError> {
        if depth > MAX_TYPE_RESOLVE_DEPTH {
            return Err(LowerError {
                message: "expression type inference recursion limit exceeded".to_string(),
            });
        }
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(local) = lookup_local_in(locals, name) {
                    return Ok(local.ty.clone());
                }
                if let Some(gv) = self.globals.get(name) {
                    return Ok(gv.ty.clone());
                }
                if self.enum_consts.contains_key(name) {
                    return Ok(CType::Int);
                }
                if let Some(sig) = self.func_sigs.get(name) {
                    return Ok(CType::Function {
                        ret: Box::new(sig.ret.clone()),
                        params: sig
                            .params
                            .iter()
                            .map(|t| ParamDecl {
                                name: None,
                                ty: t.clone(),
                                span: expr.span,
                            })
                            .collect(),
                        is_variadic: sig.is_variadic,
                    });
                }
                if strict {
                    Err(LowerError {
                        message: format!(
                            "cannot resolve type of undeclared identifier '{name}' in typeof"
                        ),
                    })
                } else {
                    Ok(CType::Int)
                }
            }
            ExprKind::IntLit { value, suffix } => {
                let ty = if suffix.longs >= 2 {
                    if suffix.unsigned {
                        CType::ULongLong
                    } else {
                        CType::LongLong
                    }
                } else if suffix.longs == 1 || *value > u32::MAX as u128 {
                    if suffix.unsigned {
                        CType::ULong
                    } else {
                        CType::Long
                    }
                } else if suffix.unsigned {
                    CType::UInt
                } else {
                    CType::Int
                };
                Ok(ty)
            }
            ExprKind::FloatLit { suffix, .. } => Ok(match suffix {
                crate::lexer::FloatSuffix::Float => CType::Float,
                crate::lexer::FloatSuffix::Double => CType::Double,
                crate::lexer::FloatSuffix::LongDouble => CType::LongDouble,
            }),
            ExprKind::CharLit(_) => Ok(CType::Int),
            ExprKind::StrLit { bytes, .. } => Ok(CType::Array {
                elem: Box::new(CType::Char),
                size: ArraySize::Fixed((bytes.len() + 1) as u64),
            }),
            ExprKind::Cast { ty, expr: inner } => {
                let resolved = self.resolve_type_inner(ty, locals, depth + 1)?;
                if strict {
                    let _ = self.infer_expr_type_inner(inner, locals, true, depth + 1)?;
                }
                Ok(resolved)
            }
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::AddrOf => {
                    let inner = self.infer_expr_type_inner(operand, locals, strict, depth + 1)?;
                    Ok(CType::Pointer {
                        pointee: Box::new(inner),
                        quals: TypeQuals::default(),
                    })
                }
                UnaryOp::Deref => {
                    let inner = self.infer_expr_type_inner(operand, locals, strict, depth + 1)?;
                    match inner.unqualified() {
                        CType::Pointer { pointee, .. } => Ok((**pointee).clone()),
                        CType::Array { elem, .. } => Ok((**elem).clone()),
                        _ if strict => Err(LowerError {
                            message: "cannot dereference non-pointer expression in typeof"
                                .to_string(),
                        }),
                        _ => Ok(CType::Int),
                    }
                }
                UnaryOp::Plus | UnaryOp::Neg | UnaryOp::BitNot => {
                    let inner = self.infer_expr_type_inner(operand, locals, strict, depth + 1)?;
                    if is_int_type(&inner) {
                        Ok(promote_int_type(inner))
                    } else if is_float_type(&inner) && !matches!(op, UnaryOp::BitNot) {
                        Ok(inner)
                    } else if strict {
                        Err(LowerError {
                            message: format!(
                                "cannot apply unary operator {op:?} to non-arithmetic type in typeof"
                            ),
                        })
                    } else {
                        Ok(CType::Int)
                    }
                }
                UnaryOp::LogNot => {
                    let _ = self.infer_expr_type_inner(operand, locals, strict, depth + 1)?;
                    Ok(CType::Int)
                }
                UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::PostInc | UnaryOp::PostDec => {
                    self.infer_expr_type_inner(operand, locals, strict, depth + 1)
                }
                UnaryOp::RealPart | UnaryOp::ImagPart => {
                    let inner = self.infer_expr_type_inner(operand, locals, strict, depth + 1)?;
                    if let CType::Complex(elem) = inner.unqualified() {
                        Ok((**elem).clone())
                    } else {
                        Ok(inner)
                    }
                }
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let lt = self.infer_expr_type_inner(lhs, locals, strict, depth + 1)?;
                let rt = self.infer_expr_type_inner(rhs, locals, strict, depth + 1)?;
                if *op == BinaryOp::Comma {
                    return Ok(decay_rvalue_type(rt));
                }
                if is_assign_op(*op) {
                    return Ok(lt);
                }
                if matches!(op, BinaryOp::LogAnd | BinaryOp::LogOr) || is_cmp_op(*op) {
                    return Ok(CType::Int);
                }
                let ld = decay_rvalue_type(lt);
                let rd = decay_rvalue_type(rt);
                if *op == BinaryOp::Add {
                    if matches!(ld.unqualified(), CType::Pointer { .. }) && is_int_type(&rd) {
                        return Ok(ld);
                    }
                    if is_int_type(&ld) && matches!(rd.unqualified(), CType::Pointer { .. }) {
                        return Ok(rd);
                    }
                }
                if *op == BinaryOp::Sub {
                    if matches!(ld.unqualified(), CType::Pointer { .. })
                        && matches!(rd.unqualified(), CType::Pointer { .. })
                    {
                        return Ok(CType::Long);
                    }
                    if matches!(ld.unqualified(), CType::Pointer { .. }) && is_int_type(&rd) {
                        return Ok(ld);
                    }
                }
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                    if is_int_type(&ld) && is_int_type(&rd) {
                        return Ok(promote_int_type(ld));
                    }
                    return if strict {
                        Err(LowerError {
                            message: "shift operands must have integer types in typeof".to_string(),
                        })
                    } else {
                        Ok(CType::Int)
                    };
                }
                if (is_int_type(&ld) || is_float_type(&ld))
                    && (is_int_type(&rd) || is_float_type(&rd))
                {
                    Ok(usual_arith_type(&ld, &rd))
                } else if strict {
                    Err(LowerError {
                        message: format!(
                            "cannot resolve binary operator {op:?} operand types in typeof"
                        ),
                    })
                } else {
                    Ok(CType::Int)
                }
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let cond_ty = self.infer_expr_type_inner(cond, locals, strict, depth + 1)?;
                let t_ty = decay_rvalue_type(match then_expr {
                    Some(te) => self.infer_expr_type_inner(te, locals, strict, depth + 1)?,
                    None => cond_ty,
                });
                let e_ty = decay_rvalue_type(self.infer_expr_type_inner(
                    else_expr,
                    locals,
                    strict,
                    depth + 1,
                )?);
                if matches!(t_ty.unqualified(), CType::Void)
                    || matches!(e_ty.unqualified(), CType::Void)
                {
                    return Ok(CType::Void);
                }
                if (is_int_type(&t_ty) || is_float_type(&t_ty))
                    && (is_int_type(&e_ty) || is_float_type(&e_ty))
                {
                    return Ok(usual_arith_type(&t_ty, &e_ty));
                }
                if matches!(t_ty.unqualified(), CType::Pointer { .. }) {
                    if let CType::Pointer { pointee, .. } = t_ty.unqualified() {
                        if matches!(pointee.unqualified(), CType::Void)
                            && matches!(e_ty.unqualified(), CType::Pointer { .. })
                        {
                            return Ok(e_ty);
                        }
                    }
                    return Ok(t_ty);
                }
                if matches!(e_ty.unqualified(), CType::Pointer { .. }) {
                    return Ok(e_ty);
                }
                if t_ty == e_ty {
                    return Ok(t_ty);
                }
                if strict {
                    Err(LowerError {
                        message:
                            "incompatible branch types in conditional expression inside typeof"
                                .to_string(),
                    })
                } else {
                    Ok(t_ty)
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(name) = &callee.kind {
                    if name == "__builtin_expect" || name == "__builtin_expect_with_probability" {
                        if let Some(first) = args.first() {
                            return self.infer_expr_type_inner(first, locals, strict, depth + 1);
                        }
                        return Ok(CType::Long);
                    }
                    if name == "__builtin_constant_p" {
                        return Ok(CType::Int);
                    }
                    if name == "__builtin_unreachable" {
                        return Ok(CType::Void);
                    }
                    if lookup_local_in(locals, name).is_none() {
                        if let Some(sig) = self.func_sigs.get(name) {
                            return self.resolve_type_inner(&sig.ret, locals, depth + 1);
                        }
                        return if strict {
                            Err(LowerError {
                                message: format!(
                                    "cannot resolve return type of undeclared function '{name}' in typeof"
                                ),
                            })
                        } else {
                            Ok(CType::Int)
                        };
                    }
                }
                let callee_ty = self.infer_expr_type_inner(callee, locals, strict, depth + 1)?;
                match callee_ty.unqualified() {
                    CType::Function { ret, .. } => self.resolve_type_inner(ret, locals, depth + 1),
                    CType::Pointer { pointee, .. } => match pointee.unqualified() {
                        CType::Function { ret, .. } => {
                            self.resolve_type_inner(ret, locals, depth + 1)
                        }
                        _ if strict => Err(LowerError {
                            message: "cannot resolve return type of non-function call in typeof"
                                .to_string(),
                        }),
                        _ => Ok(CType::Int),
                    },
                    _ if strict => Err(LowerError {
                        message: "cannot resolve return type of non-callable expression in typeof"
                            .to_string(),
                    }),
                    _ => Ok(CType::Int),
                }
            }
            ExprKind::Index { base, index } => {
                let bt = self.infer_expr_type_inner(base, locals, strict, depth + 1)?;
                let it = self.infer_expr_type_inner(index, locals, strict, depth + 1)?;
                match bt.unqualified() {
                    CType::Pointer { pointee, .. } => Ok((**pointee).clone()),
                    CType::Array { elem, .. } => Ok((**elem).clone()),
                    _ => match it.unqualified() {
                        CType::Pointer { pointee, .. } => Ok((**pointee).clone()),
                        CType::Array { elem, .. } => Ok((**elem).clone()),
                        _ if strict => Err(LowerError {
                            message: "cannot subscript non-pointer/non-array expression in typeof"
                                .to_string(),
                        }),
                        _ => Ok(CType::Int),
                    },
                }
            }
            ExprKind::Member {
                base,
                field,
                is_arrow,
            } => {
                let bt = self.infer_expr_type_inner(base, locals, strict, depth + 1)?;
                let rec_ty = if *is_arrow {
                    match bt.unqualified() {
                        CType::Pointer { pointee, .. } => (**pointee).clone(),
                        _ if strict => {
                            return Err(LowerError {
                                message: format!(
                                    "cannot apply '->' to non-pointer expression for field '{field}' in typeof"
                                ),
                            });
                        }
                        _ => bt,
                    }
                } else {
                    bt
                };
                let resolved_rec = self.resolve_type_inner(&rec_ty, locals, depth + 1)?;
                if let Some((_, fty)) =
                    self.resolve_field_in_record(&resolved_rec, field, locals, depth + 1)?
                {
                    Ok(fty)
                } else if strict {
                    Err(LowerError {
                        message: format!("cannot resolve member field '{field}' in typeof"),
                    })
                } else {
                    Ok(CType::Int)
                }
            }
            ExprKind::SizeofType(ty) | ExprKind::AlignofType(ty) => {
                let _ = self.resolve_type_inner(ty, locals, depth + 1)?;
                Ok(CType::ULong)
            }
            ExprKind::SizeofExpr(inner) | ExprKind::AlignofExpr(inner) => {
                let _ = self.infer_expr_type_inner(inner, locals, strict, depth + 1)?;
                Ok(CType::ULong)
            }
            ExprKind::CompoundLiteral { ty, .. } => self.resolve_type_inner(ty, locals, depth + 1),
            ExprKind::Generic {
                controlling,
                associations,
            } => {
                let ctrl_ty = decay_rvalue_type(self.infer_expr_type_inner(
                    controlling,
                    locals,
                    strict,
                    depth + 1,
                )?);
                let mut matched = None;
                let mut default_assoc = None;
                for assoc in associations {
                    match &assoc.ty {
                        Some(t) => {
                            let resolved = self.resolve_type_inner(t, locals, depth + 1)?;
                            if resolved == ctrl_ty && matched.is_none() {
                                matched = Some(assoc);
                            }
                        }
                        None => {
                            if default_assoc.is_none() {
                                default_assoc = Some(assoc);
                            }
                        }
                    }
                }
                match matched.or(default_assoc) {
                    Some(assoc) => {
                        self.infer_expr_type_inner(&assoc.expr, locals, strict, depth + 1)
                    }
                    None if strict => Err(LowerError {
                        message: "no matching _Generic association in typeof".to_string(),
                    }),
                    None => Ok(CType::Int),
                }
            }
            ExprKind::StmtExpr(items) => {
                let mut child_locals: Vec<BTreeMap<String, LocalVar>> = locals.to_vec();
                child_locals.push(BTreeMap::new());
                let mut last_ty = CType::Void;
                for (idx, item) in items.iter().enumerate() {
                    let is_last = idx + 1 == items.len();
                    match item {
                        BlockItem::Decl(d) => {
                            if d.spec.storage != Some(StorageClass::Typedef) {
                                for decl in &d.declarators {
                                    if decl.name.is_empty() {
                                        continue;
                                    }
                                    let mut ty = self.resolve_type_inner(
                                        &decl.ty,
                                        &child_locals,
                                        depth + 1,
                                    )?;
                                    if let Some(init) = &decl.init {
                                        ty = self.complete_array_type(ty, init);
                                    }
                                    if let Some(top) = child_locals.last_mut() {
                                        top.insert(
                                            decl.name.clone(),
                                            LocalVar {
                                                alloca_reg: String::new(),
                                                ty,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        BlockItem::Stmt(Stmt::Expr { expr: Some(e), .. }) if is_last => {
                            last_ty =
                                self.infer_expr_type_inner(e, &child_locals, strict, depth + 1)?;
                        }
                        _ => {}
                    }
                }
                Ok(last_ty)
            }
            ExprKind::BuiltinOffsetof { ty, .. } => {
                let _ = self.resolve_type_inner(ty, locals, depth + 1)?;
                Ok(CType::ULong)
            }
            ExprKind::BuiltinTypesCompatibleP(t1, t2) => {
                let _ = self.resolve_type_inner(t1, locals, depth + 1)?;
                let _ = self.resolve_type_inner(t2, locals, depth + 1)?;
                Ok(CType::Int)
            }
            ExprKind::BuiltinChooseExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                if self.eval_const_i64_with_locals(cond, locals)?.unwrap_or(0) != 0 {
                    self.infer_expr_type_inner(then_expr, locals, strict, depth + 1)
                } else {
                    self.infer_expr_type_inner(else_expr, locals, strict, depth + 1)
                }
            }
            ExprKind::LabelAddr(_) => Ok(CType::Pointer {
                pointee: Box::new(CType::Void),
                quals: TypeQuals::default(),
            }),
        }
    }

    fn decay_param_type_with_locals(
        &self,
        ty: &CType,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<CType, LowerError> {
        let r = self.resolve_type_with_locals(ty, locals)?;
        Ok(match r {
            CType::Array { elem, .. } => CType::Pointer {
                pointee: elem,
                quals: TypeQuals::default(),
            },
            CType::Function { .. } => CType::Pointer {
                pointee: Box::new(r),
                quals: TypeQuals::default(),
            },
            other => other,
        })
    }

    fn complete_array_type(&self, ty: CType, init: &Initializer) -> CType {
        match ty {
            CType::Array {
                elem,
                size: ArraySize::Incomplete,
            } => {
                let inferred = match init {
                    Initializer::Expr(Expr {
                        kind: ExprKind::StrLit { bytes, .. },
                        ..
                    }) => (bytes.len() + 1) as u64,
                    Initializer::List(items) => items.len().max(1) as u64,
                    _ => 1,
                };
                CType::Array {
                    elem,
                    size: ArraySize::Fixed(inferred),
                }
            }
            other => other,
        }
    }

    fn eval_const_i64_with_locals(
        &self,
        expr: &Expr,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<Option<i64>, LowerError> {
        match &expr.kind {
            ExprKind::Ident(name) => Ok(self.enum_consts.get(name).copied()),
            ExprKind::IntLit { value, .. } => Ok(Some(*value as i64)),
            ExprKind::CharLit(v) => Ok(Some(i64::from(*v))),
            ExprKind::SizeofType(ty) => {
                let resolved = self.resolve_type_with_locals(ty, locals)?;
                Ok(Some(self.type_size(&resolved) as i64))
            }
            ExprKind::SizeofExpr(inner) => {
                let inferred = self.infer_expr_type_inner(inner, locals, false, 0)?;
                Ok(Some(self.type_size(&inferred) as i64))
            }
            ExprKind::AlignofType(ty) => {
                let resolved = self.resolve_type_with_locals(ty, locals)?;
                Ok(Some(self.type_align(&resolved) as i64))
            }
            ExprKind::AlignofExpr(inner) => {
                let inferred = self.infer_expr_type_inner(inner, locals, false, 0)?;
                Ok(Some(self.type_align(&inferred) as i64))
            }
            ExprKind::Cast { ty, expr: inner } => {
                let resolved = self.resolve_type_with_locals(ty, locals)?;
                let Some(v) = self.eval_const_i64_with_locals(inner, locals)? else {
                    return Ok(None);
                };
                if matches!(resolved.unqualified(), CType::Bool) {
                    Ok(Some(i64::from(v != 0)))
                } else {
                    Ok(Some(v))
                }
            }
            ExprKind::Unary { op, operand } => {
                let Some(v) = self.eval_const_i64_with_locals(operand, locals)? else {
                    return Ok(None);
                };
                Ok(match op {
                    UnaryOp::Plus => Some(v),
                    UnaryOp::Neg => Some(v.wrapping_neg()),
                    UnaryOp::BitNot => Some(!v),
                    UnaryOp::LogNot => Some(i64::from(v == 0)),
                    _ => None,
                })
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let Some(l) = self.eval_const_i64_with_locals(lhs, locals)? else {
                    return Ok(None);
                };
                let Some(r) = self.eval_const_i64_with_locals(rhs, locals)? else {
                    return Ok(None);
                };
                Ok(match op {
                    BinaryOp::Add => Some(l.wrapping_add(r)),
                    BinaryOp::Sub => Some(l.wrapping_sub(r)),
                    BinaryOp::Mul => Some(l.wrapping_mul(r)),
                    BinaryOp::Div if r != 0 => Some(l.wrapping_div(r)),
                    BinaryOp::Rem if r != 0 => Some(l.wrapping_rem(r)),
                    BinaryOp::Shl => Some(l.wrapping_shl((r as u32) & 63)),
                    BinaryOp::Shr => Some(l.wrapping_shr((r as u32) & 63)),
                    BinaryOp::BitAnd => Some(l & r),
                    BinaryOp::BitOr => Some(l | r),
                    BinaryOp::BitXor => Some(l ^ r),
                    BinaryOp::Eq => Some(i64::from(l == r)),
                    BinaryOp::Ne => Some(i64::from(l != r)),
                    BinaryOp::Lt => Some(i64::from(l < r)),
                    BinaryOp::Le => Some(i64::from(l <= r)),
                    BinaryOp::Gt => Some(i64::from(l > r)),
                    BinaryOp::Ge => Some(i64::from(l >= r)),
                    BinaryOp::LogAnd => Some(i64::from(l != 0 && r != 0)),
                    BinaryOp::LogOr => Some(i64::from(l != 0 || r != 0)),
                    _ => None,
                })
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let Some(c) = self.eval_const_i64_with_locals(cond, locals)? else {
                    return Ok(None);
                };
                if c != 0 {
                    match then_expr {
                        Some(t) => self.eval_const_i64_with_locals(t, locals),
                        None => Ok(Some(c)),
                    }
                } else {
                    self.eval_const_i64_with_locals(else_expr, locals)
                }
            }
            _ => Ok(eval_const_int_expr(expr).map(|v| v as i64)),
        }
    }

    fn eval_const_i64(&self, expr: &Expr) -> Option<i64> {
        self.eval_const_i64_with_locals(expr, &[]).ok().flatten()
    }

    fn lookup_record_layout(&self, rec: &RecordDef, is_union: bool) -> Option<&RecordLayout> {
        if let Some(tag) = &rec.tag {
            let key = format!("{}.{tag}", if is_union { "union" } else { "struct" });
            return self.records.get(&key);
        }
        None
    }

    fn type_size(&self, ty: &CType) -> u64 {
        match ty.unqualified() {
            CType::Void => 1,
            CType::Bool | CType::Char | CType::SChar | CType::UChar => 1,
            CType::Short | CType::UShort => 2,
            CType::Int | CType::UInt | CType::Float | CType::Enum(_) => 4,
            CType::Long
            | CType::ULong
            | CType::LongLong
            | CType::ULongLong
            | CType::Double
            | CType::Pointer { .. }
            | CType::Function { .. } => 8,
            CType::Int128 | CType::UInt128 | CType::LongDouble | CType::Complex(_) => 16,
            CType::VaList => 24,
            CType::Array { elem, size } => {
                let n = match size {
                    ArraySize::Fixed(k) => *k,
                    ArraySize::Expr(e) => self.eval_const_i64(e).unwrap_or(1).max(1) as u64,
                    ArraySize::Incomplete => 1,
                };
                self.type_size(elem).saturating_mul(n)
            }
            CType::Struct(rec) => {
                if let Some(lay) = self.lookup_record_layout(rec, false) {
                    lay.size
                } else if let Some(fields) = &rec.fields {
                    let mut off = 0u64;
                    let mut max_a = 1u64;
                    for f in fields {
                        let ft = self
                            .resolve_type_with_locals(&f.ty, &[])
                            .unwrap_or_else(|_| f.ty.clone());
                        let fa = self.type_align(&ft);
                        max_a = max_a.max(fa);
                        off = align_up(off, fa).saturating_add(self.type_size(&ft));
                    }
                    align_up(off.max(1), max_a)
                } else {
                    8
                }
            }
            CType::Union(rec) => {
                if let Some(lay) = self.lookup_record_layout(rec, true) {
                    lay.size
                } else if let Some(fields) = &rec.fields {
                    fields
                        .iter()
                        .map(|f| {
                            let ft = self
                                .resolve_type_with_locals(&f.ty, &[])
                                .unwrap_or_else(|_| f.ty.clone());
                            self.type_size(&ft)
                        })
                        .max()
                        .unwrap_or(8)
                } else {
                    8
                }
            }
            CType::TypedefName(n) => self.typedefs.get(n).map(|t| self.type_size(t)).unwrap_or(4),
            CType::TypeofExpr(expr) => self
                .infer_expr_type_inner(expr, &[], true, 0)
                .map(|t| self.type_size(&t))
                .unwrap_or(0),
            CType::Qualified { inner, .. } => self.type_size(inner),
        }
    }

    fn type_align(&self, ty: &CType) -> u64 {
        match ty.unqualified() {
            CType::Void | CType::Bool | CType::Char | CType::SChar | CType::UChar => 1,
            CType::Short | CType::UShort => 2,
            CType::Int | CType::UInt | CType::Float | CType::Enum(_) => 4,
            CType::Long
            | CType::ULong
            | CType::LongLong
            | CType::ULongLong
            | CType::Double
            | CType::Pointer { .. }
            | CType::Function { .. }
            | CType::VaList => 8,
            CType::Int128 | CType::UInt128 | CType::LongDouble | CType::Complex(_) => 16,
            CType::Array { elem, size } => {
                let base = self.type_align(elem);
                let total = self.type_size(&CType::Array {
                    elem: elem.clone(),
                    size: size.clone(),
                });
                if total >= 16 {
                    16
                } else {
                    base
                }
            }
            CType::Struct(rec) => self
                .lookup_record_layout(rec, false)
                .map(|l| l.align)
                .unwrap_or(8),
            CType::Union(rec) => self
                .lookup_record_layout(rec, true)
                .map(|l| l.align)
                .unwrap_or(8),
            CType::TypedefName(n) => self
                .typedefs
                .get(n)
                .map(|t| self.type_align(t))
                .unwrap_or(4),
            CType::TypeofExpr(expr) => self
                .infer_expr_type_inner(expr, &[], true, 0)
                .map(|t| self.type_align(&t))
                .unwrap_or(1),
            CType::Qualified { inner, .. } => self.type_align(inner),
        }
    }

    fn llvm_type(&self, ty: &CType) -> String {
        match ty.unqualified() {
            CType::Void => "void".to_string(),
            CType::Bool | CType::Char | CType::SChar | CType::UChar => "i8".to_string(),
            CType::Short | CType::UShort => "i16".to_string(),
            CType::Int | CType::UInt | CType::Enum(_) => "i32".to_string(),
            CType::Long | CType::ULong | CType::LongLong | CType::ULongLong => "i64".to_string(),
            CType::Int128 | CType::UInt128 => "i128".to_string(),
            CType::Float => "float".to_string(),
            CType::Double | CType::LongDouble => "double".to_string(),
            CType::Complex(_) => "{ double, double }".to_string(),
            CType::VaList => "[1 x { i32, i32, ptr, ptr }]".to_string(),
            CType::Pointer { .. } | CType::Function { .. } => "ptr".to_string(),
            CType::Array { elem, size } => {
                let n = match size {
                    ArraySize::Fixed(k) => *k,
                    ArraySize::Expr(e) => self.eval_const_i64(e).unwrap_or(1).max(1) as u64,
                    ArraySize::Incomplete => 1,
                };
                format!("[{n} x {}]", self.llvm_type(elem))
            }
            CType::Struct(rec) => {
                if let Some(lay) = self.lookup_record_layout(rec, false) {
                    lay.llvm_name.clone()
                } else if let Some(fields) = &rec.fields {
                    let ftys: Vec<String> = fields
                        .iter()
                        .map(|f| {
                            let ft = self
                                .resolve_type_with_locals(&f.ty, &[])
                                .unwrap_or_else(|_| f.ty.clone());
                            self.llvm_type(&ft)
                        })
                        .collect();
                    if ftys.is_empty() {
                        "{ i8 }".to_string()
                    } else {
                        format!("{{ {} }}", ftys.join(", "))
                    }
                } else {
                    "{ i8 }".to_string()
                }
            }
            CType::Union(rec) => {
                let sz = self.type_size(&CType::Union(rec.clone())).max(1);
                format!("[{sz} x i8]")
            }
            CType::TypedefName(n) => self
                .typedefs
                .get(n)
                .map(|t| self.llvm_type(t))
                .unwrap_or_else(|| "i32".to_string()),
            CType::TypeofExpr(expr) => self
                .infer_expr_type_inner(expr, &[], true, 0)
                .map(|t| self.llvm_type(&t))
                .unwrap_or_else(|_| "void".to_string()),
            CType::Qualified { inner, .. } => self.llvm_type(inner),
        }
    }

    fn intern_string(&mut self, bytes: &[u8]) -> (String, usize) {
        let mut nul_terminated = bytes.to_vec();
        nul_terminated.push(0);
        let len = nul_terminated.len();
        if let Some(existing) = self.string_pool.get(&nul_terminated) {
            return (existing.clone(), len);
        }
        let idx = self.string_pool.len();
        let name = if idx == 0 {
            "@.str".to_string()
        } else {
            format!("@.str.{idx}")
        };
        self.string_pool.insert(nul_terminated, name.clone());
        (name, len)
    }

    fn zero_initializer_ir(&self, ty: &CType) -> String {
        match ty.unqualified() {
            CType::Bool
            | CType::Char
            | CType::SChar
            | CType::UChar
            | CType::Short
            | CType::UShort
            | CType::Int
            | CType::UInt
            | CType::Long
            | CType::ULong
            | CType::LongLong
            | CType::ULongLong
            | CType::Int128
            | CType::UInt128
            | CType::Enum(_) => "0".to_string(),
            CType::Float | CType::Double | CType::LongDouble => "0.0".to_string(),
            CType::Pointer { .. } => "null".to_string(),
            _ => "zeroinitializer".to_string(),
        }
    }

    fn lower_const_initializer_with_locals(
        &mut self,
        ty: &CType,
        init: &Initializer,
        locals: &[BTreeMap<String, LocalVar>],
    ) -> Result<String, LowerError> {
        Ok(match (ty.unqualified(), init) {
            (
                CType::Pointer { .. },
                Initializer::Expr(Expr {
                    kind: ExprKind::StrLit { bytes, .. },
                    ..
                }),
            ) => {
                let (sym, _) = self.intern_string(bytes);
                sym
            }
            (
                CType::Array { elem, size },
                Initializer::Expr(Expr {
                    kind: ExprKind::StrLit { bytes, .. },
                    ..
                }),
            ) if is_char_type(elem) => {
                let n = match size {
                    ArraySize::Fixed(k) => *k as usize,
                    _ => bytes.len() + 1,
                };
                let mut padded = vec![0u8; n];
                let copy_len = bytes.len().min(n);
                padded[..copy_len].copy_from_slice(&bytes[..copy_len]);
                format!("c\"{}\"", escape_llvm_bytes(&padded))
            }
            (_, Initializer::Expr(e)) => {
                if let Some(v) = self.eval_const_i64_with_locals(e, locals)? {
                    if matches!(ty.unqualified(), CType::Pointer { .. }) {
                        if v == 0 {
                            "null".to_string()
                        } else {
                            format!("inttoptr (i64 {v} to ptr)")
                        }
                    } else if matches!(ty.unqualified(), CType::Bool) {
                        if v != 0 { "1" } else { "0" }.to_string()
                    } else if matches!(
                        ty.unqualified(),
                        CType::Float | CType::Double | CType::LongDouble
                    ) {
                        format!("{:.6e}", v as f64)
                    } else {
                        v.to_string()
                    }
                } else if let ExprKind::FloatLit { value, .. } = e.kind {
                    if matches!(ty.unqualified(), CType::Bool) {
                        if value != 0.0 { "1" } else { "0" }.to_string()
                    } else {
                        format!("{value:.6e}")
                    }
                } else {
                    self.zero_initializer_ir(ty)
                }
            }
            (CType::Array { elem, size }, Initializer::List(items)) => {
                let n = match size {
                    ArraySize::Fixed(k) => *k as usize,
                    _ => items.len().max(1),
                };
                let elem_ll = self.llvm_type(elem);
                let mut vals = Vec::with_capacity(n);
                for idx in 0..n {
                    let v = match items.get(idx) {
                        Some(item) => {
                            self.lower_const_initializer_with_locals(elem, &item.init, locals)?
                        }
                        None => self.zero_initializer_ir(elem),
                    };
                    vals.push(format!("{elem_ll} {v}"));
                }
                format!("[{}]", vals.join(", "))
            }
            _ => self.zero_initializer_ir(ty),
        })
    }

    fn lower_function(&mut self, fdef: &FunctionDef) -> Result<String, LowerError> {
        let ret_ty = self.resolve_type_with_locals(&fdef.return_type, &[])?;
        let is_void = matches!(ret_ty.unqualified(), CType::Void);
        let is_main = fdef.name == "main";
        let has_early_ret = body_has_early_return(&fdef.body);
        let needs_retval_slot = !is_void && (is_main || has_early_ret);
        let use_shared_return_bb = has_early_ret;

        let mut fl = FnLowerer {
            module: self,
            fn_name: fdef.name.clone(),
            ret_ty: ret_ty.clone(),
            is_void,
            is_main,
            needs_retval_slot,
            use_shared_return_bb,
            allocas: Vec::new(),
            blocks: Vec::new(),
            cur_block: 0,
            tmp_counter: 0,
            label_counter: 0,
            scopes: vec![BTreeMap::new()],
            break_stack: Vec::new(),
            continue_stack: Vec::new(),
            switch_stack: Vec::new(),
            used_return_bb: false,
        };

        // Entry block
        fl.new_block("entry");
        if fl.needs_retval_slot {
            let r_ll = fl.module.llvm_type(&ret_ty);
            let r_align = fl.module.type_align(&ret_ty);
            fl.allocas
                .push(format!("  %retval = alloca {r_ll}, align {r_align}"));
            if is_main {
                fl.emit(format!("  store {r_ll} 0, ptr %retval, align {r_align}"));
            }
        }

        // Function parameter header and spill allocas
        let mut param_sig_parts = Vec::with_capacity(fdef.params.len());
        for (idx, p) in fdef.params.iter().enumerate() {
            let pty = fl.decay_param_type(&p.ty)?;
            let pll = fl.module.llvm_type(&pty);
            let palign = fl.module.type_align(&pty);
            let pname = p.name.clone().unwrap_or_else(|| format!("arg{idx}"));
            param_sig_parts.push(format!("{pll} noundef %{pname}"));
            let slot = format!("%{pname}.addr");
            fl.allocas
                .push(format!("  {slot} = alloca {pll}, align {palign}"));
            fl.emit(format!(
                "  store {pll} %{pname}, ptr {slot}, align {palign}"
            ));
            fl.define_local(&pname, slot, pty);
        }
        if fdef.is_variadic {
            param_sig_parts.push("...".to_string());
        }

        // Pre-hoist all local variable allocas inside the function body (exact Clang -O0 behavior)
        fl.lower_stmt(&fdef.body)?;

        // Implicit fallthrough termination
        if !fl.cur_terminated() {
            if fl.is_void {
                if fl.use_shared_return_bb && fl.used_return_bb {
                    fl.emit("  br label %return".to_string());
                } else {
                    fl.emit("  ret void".to_string());
                }
            } else if fl.is_main {
                if fl.use_shared_return_bb && fl.used_return_bb {
                    fl.emit("  store i32 0, ptr %retval, align 4".to_string());
                    fl.emit("  br label %return".to_string());
                } else {
                    fl.emit("  ret i32 0".to_string());
                }
            } else {
                let rll = fl.module.llvm_type(&ret_ty);
                let z = fl.module.zero_initializer_ir(&ret_ty);
                if fl.use_shared_return_bb && fl.used_return_bb {
                    let ralign = fl.module.type_align(&ret_ty);
                    fl.emit(format!("  store {rll} {z}, ptr %retval, align {ralign}"));
                    fl.emit("  br label %return".to_string());
                } else {
                    fl.emit(format!("  ret {rll} {z}"));
                }
            }
        }

        if fl.used_return_bb {
            fl.new_block("return");
            if fl.is_void {
                fl.emit("  ret void".to_string());
            } else {
                let rll = fl.module.llvm_type(&ret_ty);
                let ralign = fl.module.type_align(&ret_ty);
                let rv = fl.fresh_tmp();
                fl.emit(format!("  {rv} = load {rll}, ptr %retval, align {ralign}"));
                fl.emit(format!("  ret {rll} {rv}"));
            }
        }

        let linkage = if fdef.spec.storage == Some(StorageClass::Static) {
            "internal"
        } else {
            "dso_local"
        };
        let ret_ll = fl.module.llvm_type(&ret_ty);
        let mut out = String::new();
        out.push_str(&format!(
            "define {linkage} {ret_ll} @{}({}) {{\n",
            fdef.name,
            param_sig_parts.join(", ")
        ));
        for (idx, bb) in fl.blocks.iter().enumerate() {
            out.push_str(&format!("{}:\n", bb.label));
            if idx == 0 {
                for a in &fl.allocas {
                    out.push_str(a);
                    out.push('\n');
                }
            }
            for inst in &bb.insts {
                out.push_str(inst);
                out.push('\n');
            }
        }
        out.push_str("}\n");
        Ok(out)
    }

    fn finish_ir(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("; ModuleID = '{}'\n", self.filename));
        out.push_str(&format!("source_filename = \"{}\"\n", self.filename));
        out.push_str("target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\n");
        out.push_str("target triple = \"x86_64-unknown-linux-gnu\"\n\n");

        // Named struct definitions
        for lay in self.records.values() {
            if lay.is_union {
                continue;
            }
            let ftys: Vec<String> = lay.fields.iter().map(|f| self.llvm_type(&f.ty)).collect();
            let body = if ftys.is_empty() {
                "i8".to_string()
            } else {
                ftys.join(", ")
            };
            out.push_str(&format!("{} = type {{ {body} }}\n", lay.llvm_name));
        }
        if !self.records.is_empty() {
            out.push('\n');
        }

        // Global variables
        for (name, gv) in &self.globals {
            let ll_ty = self.llvm_type(&gv.ty);
            if gv.init_ir.is_empty() {
                out.push_str(&format!(
                    "@{name} = external global {ll_ty}, align {}\n",
                    gv.align
                ));
            } else {
                let link = if gv.is_internal {
                    "internal"
                } else {
                    "dso_local"
                };
                let kw = if gv.is_const { "constant" } else { "global" };
                out.push_str(&format!(
                    "@{name} = {link} {kw} {ll_ty} {}, align {}\n",
                    gv.init_ir, gv.align
                ));
            }
        }

        // Constant aggregate initializers (`@__const.*`)
        for (sym, ty_and_val, align) in &self.const_arrays {
            out.push_str(&format!(
                "{sym} = private unnamed_addr constant {ty_and_val}, align {align}\n"
            ));
        }

        // Interned string literals (deterministic sorted by symbol name)
        let mut strs: Vec<(&String, &Vec<u8>)> = self
            .string_pool
            .iter()
            .map(|(bytes, sym)| (sym, bytes))
            .collect();
        strs.sort_by(|a, b| a.0.cmp(b.0));
        for (sym, bytes) in strs {
            out.push_str(&format!(
                "{sym} = private unnamed_addr constant [{} x i8] c\"{}\", align 1\n",
                bytes.len(),
                escape_llvm_bytes(bytes)
            ));
        }
        out.push('\n');

        // Function definitions
        for f in &self.fn_ir_blocks {
            out.push_str(f);
            out.push('\n');
        }

        // Intrinsics
        for intr in &self.used_intrinsics {
            if intr == "llvm.memcpy.p0.p0.i64" {
                out.push_str("declare void @llvm.memcpy.p0.p0.i64(ptr noalias writeonly, ptr noalias readonly, i64, i1 immarg)\n");
            } else if intr == "llvm.memset.p0.i64" {
                out.push_str(
                    "declare void @llvm.memset.p0.i64(ptr writeonly, i8, i64, i1 immarg)\n",
                );
            }
        }

        // External function declarations referenced by calls
        for ext in &self.called_externs {
            if self.defined_funcs.contains(ext) {
                continue;
            }
            if let Some(sig) = self.func_sigs.get(ext) {
                let rll = self.llvm_type(&sig.ret);
                let mut ps: Vec<String> = sig.params.iter().map(|t| self.llvm_type(t)).collect();
                if sig.is_variadic {
                    ps.push("...".to_string());
                }
                out.push_str(&format!("declare {rll} @{ext}({})\n", ps.join(", ")));
            } else {
                out.push_str(&format!("declare i32 @{ext}(...)\n"));
            }
        }

        // Preserved `#pragma` metadata (never silently dropped)
        if !self.pragmas.is_empty() {
            out.push('\n');
            let refs: Vec<String> = (0..self.pragmas.len()).map(|i| format!("!{i}")).collect();
            out.push_str(&format!("!probare.pragmas = !{{{}}}\n", refs.join(", ")));
            for (idx, p) in self.pragmas.iter().enumerate() {
                let escaped = p.raw.replace('\\', "\\\\").replace('"', "\\\"");
                out.push_str(&format!("!{idx} = !{{!\"{escaped}\"}}\n"));
            }
        }

        out
    }
}

// ---------------------------------------------------------------------------
// Per-function Clang `-O0` lowering state
// ---------------------------------------------------------------------------

struct BasicBlock {
    label: String,
    insts: Vec<String>,
    terminated: bool,
}

#[derive(Clone, Debug)]
struct LocalVar {
    alloca_reg: String,
    ty: CType,
}

#[derive(Clone, Debug)]
struct Val {
    reg: String,
    ty: CType,
    is_i1: bool,
}

struct SwitchContext {
    cases: Vec<(i64, String)>,
    default_bb: Option<String>,
}

struct FnLowerer<'m> {
    module: &'m mut ModuleLowerer,
    fn_name: String,
    ret_ty: CType,
    is_void: bool,
    is_main: bool,
    needs_retval_slot: bool,
    use_shared_return_bb: bool,
    allocas: Vec<String>,
    blocks: Vec<BasicBlock>,
    cur_block: usize,
    tmp_counter: usize,
    label_counter: usize,
    scopes: Vec<BTreeMap<String, LocalVar>>,
    break_stack: Vec<String>,
    continue_stack: Vec<String>,
    switch_stack: Vec<SwitchContext>,
    used_return_bb: bool,
}

impl FnLowerer<'_> {
    fn resolve_type(&self, ty: &CType) -> Result<CType, LowerError> {
        self.module.resolve_type_with_locals(ty, &self.scopes)
    }

    fn decay_param_type(&self, ty: &CType) -> Result<CType, LowerError> {
        self.module.decay_param_type_with_locals(ty, &self.scopes)
    }
    fn fresh_tmp(&mut self) -> String {
        let id = self.tmp_counter;
        self.tmp_counter += 1;
        format!("%t{id}")
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        let id = self.label_counter;
        self.label_counter += 1;
        if id == 0 {
            prefix.to_string()
        } else {
            format!("{prefix}{id}")
        }
    }

    fn new_block(&mut self, label: impl Into<String>) -> usize {
        let idx = self.blocks.len();
        self.blocks.push(BasicBlock {
            label: label.into(),
            insts: Vec::new(),
            terminated: false,
        });
        self.cur_block = idx;
        idx
    }

    fn cur_label(&self) -> String {
        self.blocks
            .get(self.cur_block)
            .map(|b| b.label.clone())
            .unwrap_or_else(|| "entry".to_string())
    }

    fn cur_terminated(&self) -> bool {
        self.blocks
            .get(self.cur_block)
            .is_some_and(|b| b.terminated)
    }

    fn emit(&mut self, inst: String) {
        if let Some(bb) = self.blocks.get_mut(self.cur_block) {
            if bb.terminated {
                return;
            }
            let is_term = inst.trim_start().starts_with("br ")
                || inst.trim_start().starts_with("ret ")
                || inst.trim_start().starts_with("switch ")
                || inst.trim_start().starts_with("unreachable");
            bb.insts.push(inst);
            if is_term {
                bb.terminated = true;
            }
        }
    }

    fn define_local(&mut self, name: &str, alloca_reg: String, ty: CType) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), LocalVar { alloca_reg, ty });
        }
    }

    fn lookup_local(&self, name: &str) -> Option<LocalVar> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    fn alloc_local_slot(&mut self, name: &str, ty: &CType) -> String {
        let ll_ty = self.module.llvm_type(ty);
        let align = self.module.type_align(ty);
        let id = self.label_counter;
        self.label_counter += 1;
        let reg = format!("%{name}.{id}");
        self.allocas
            .push(format!("  {reg} = alloca {ll_ty}, align {align}"));
        self.define_local(name, reg.clone(), ty.clone());
        reg
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<(), LowerError> {
        if self.cur_terminated() {
            // Allow labels/cases/defaults or compounds containing them to start fresh reachable blocks.
            match stmt {
                Stmt::Label { .. }
                | Stmt::Case { .. }
                | Stmt::Default { .. }
                | Stmt::Compound { .. } => {}
                _ => return Ok(()),
            }
        }

        match stmt {
            Stmt::Compound { items, .. } => {
                self.scopes.push(BTreeMap::new());
                for item in items {
                    match item {
                        BlockItem::Decl(d) => self.lower_local_decl(d)?,
                        BlockItem::Stmt(s) => self.lower_stmt(s)?,
                        BlockItem::StaticAssert { .. } => {}
                    }
                }
                self.scopes.pop();
                Ok(())
            }
            Stmt::Expr { expr, .. } => {
                if let Some(e) = expr {
                    let _ = self.lower_expr(e)?;
                }
                Ok(())
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let then_lbl = self.fresh_label("if.then");
                let end_lbl = self.fresh_label("if.end");

                if let Some(else_st) = else_branch {
                    let else_lbl = self.fresh_label("if.else");
                    self.emit_branch_on_bool(cond, &then_lbl, &else_lbl)?;

                    self.new_block(then_lbl);
                    self.lower_stmt(then_branch)?;
                    let then_falls = !self.cur_terminated();
                    if then_falls {
                        self.emit(format!("  br label %{end_lbl}"));
                    }

                    self.new_block(else_lbl);
                    self.lower_stmt(else_st)?;
                    let else_falls = !self.cur_terminated();
                    if else_falls {
                        self.emit(format!("  br label %{end_lbl}"));
                    }

                    if then_falls || else_falls {
                        self.new_block(end_lbl);
                    }
                } else {
                    self.emit_branch_on_bool(cond, &then_lbl, &end_lbl)?;
                    self.new_block(then_lbl);
                    self.lower_stmt(then_branch)?;
                    if !self.cur_terminated() {
                        self.emit(format!("  br label %{end_lbl}"));
                    }
                    self.new_block(end_lbl);
                }
                Ok(())
            }
            Stmt::While { cond, body, .. } => {
                let cond_lbl = self.fresh_label("while.cond");
                let body_lbl = self.fresh_label("while.body");
                let end_lbl = self.fresh_label("while.end");

                self.emit(format!("  br label %{cond_lbl}"));
                self.new_block(cond_lbl.clone());
                self.emit_branch_on_bool(cond, &body_lbl, &end_lbl)?;

                self.new_block(body_lbl);
                self.break_stack.push(end_lbl.clone());
                self.continue_stack.push(cond_lbl.clone());
                let body_res = self.lower_stmt(body);
                self.continue_stack.pop();
                self.break_stack.pop();
                body_res?;
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{cond_lbl}"));
                }

                self.new_block(end_lbl);
                Ok(())
            }
            Stmt::DoWhile { body, cond, .. } => {
                let body_lbl = self.fresh_label("do.body");
                let cond_lbl = self.fresh_label("do.cond");
                let end_lbl = self.fresh_label("do.end");

                self.emit(format!("  br label %{body_lbl}"));
                self.new_block(body_lbl.clone());
                self.break_stack.push(end_lbl.clone());
                self.continue_stack.push(cond_lbl.clone());
                let body_res = self.lower_stmt(body);
                self.continue_stack.pop();
                self.break_stack.pop();
                body_res?;
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{cond_lbl}"));
                }

                self.new_block(cond_lbl);
                self.emit_branch_on_bool(cond, &body_lbl, &end_lbl)?;

                self.new_block(end_lbl);
                Ok(())
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                ..
            } => {
                self.scopes.push(BTreeMap::new());
                if let Some(fi) = init {
                    match fi.as_ref() {
                        ForInit::Decl(d) => self.lower_local_decl(d)?,
                        ForInit::Expr(e) => {
                            let _ = self.lower_expr(e)?;
                        }
                    }
                }

                let cond_lbl = self.fresh_label("for.cond");
                let body_lbl = self.fresh_label("for.body");
                let inc_lbl = self.fresh_label("for.inc");
                let end_lbl = self.fresh_label("for.end");
                let has_inc = step.is_some();
                let cont_target = if has_inc {
                    inc_lbl.clone()
                } else {
                    cond_lbl.clone()
                };

                self.emit(format!("  br label %{cond_lbl}"));
                self.new_block(cond_lbl.clone());
                if let Some(c_expr) = cond {
                    self.emit_branch_on_bool(c_expr, &body_lbl, &end_lbl)?;
                } else {
                    self.emit(format!("  br label %{body_lbl}"));
                }

                self.new_block(body_lbl);
                self.break_stack.push(end_lbl.clone());
                self.continue_stack.push(cont_target.clone());
                let body_res = self.lower_stmt(body);
                self.continue_stack.pop();
                self.break_stack.pop();
                body_res?;
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{cont_target}"));
                }

                if let Some(step_expr) = step {
                    self.new_block(inc_lbl);
                    let _ = self.lower_expr(step_expr)?;
                    self.emit(format!("  br label %{cond_lbl}"));
                }

                self.new_block(end_lbl);
                self.scopes.pop();
                Ok(())
            }
            Stmt::Switch { expr, body, .. } => {
                let val = self.lower_expr(expr)?;
                let val_ll = self.module.llvm_type(&val.ty);
                let epilog_lbl = self.fresh_label("sw.epilog");
                let dispatch_bb = self.cur_block;

                self.switch_stack.push(SwitchContext {
                    cases: Vec::new(),
                    default_bb: None,
                });
                self.break_stack.push(epilog_lbl.clone());
                // Emit switch body starting in an unreachable-until-case state
                if let Some(bb) = self.blocks.get_mut(dispatch_bb) {
                    bb.terminated = true;
                }
                let body_res = self.lower_stmt(body);
                self.break_stack.pop();
                let ctx = self.switch_stack.pop().unwrap_or(SwitchContext {
                    cases: Vec::new(),
                    default_bb: None,
                });
                body_res?;
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{epilog_lbl}"));
                }

                let default_lbl = ctx.default_bb.unwrap_or_else(|| epilog_lbl.clone());
                let mut sw_inst =
                    format!("  switch {val_ll} {}, label %{default_lbl} [\n", val.reg);
                for (cv, lbl) in &ctx.cases {
                    sw_inst.push_str(&format!("    {val_ll} {cv}, label %{lbl}\n"));
                }
                sw_inst.push_str("  ]");
                if let Some(bb) = self.blocks.get_mut(dispatch_bb) {
                    bb.insts.push(sw_inst);
                    bb.terminated = true;
                }

                self.new_block(epilog_lbl);
                Ok(())
            }
            Stmt::Case { low, stmt, .. } => {
                let lbl = self.fresh_label("sw.bb");
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{lbl}"));
                }
                let cv = self
                    .module
                    .eval_const_i64_with_locals(low, &self.scopes)?
                    .unwrap_or(0);
                if let Some(sw) = self.switch_stack.last_mut() {
                    sw.cases.push((cv, lbl.clone()));
                }
                self.new_block(lbl);
                self.lower_stmt(stmt)
            }
            Stmt::Default { stmt, .. } => {
                let lbl = self.fresh_label("sw.default");
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{lbl}"));
                }
                if let Some(sw) = self.switch_stack.last_mut() {
                    sw.default_bb = Some(lbl.clone());
                }
                self.new_block(lbl);
                self.lower_stmt(stmt)
            }
            Stmt::Break(_) => {
                if let Some(lbl) = self.break_stack.last().cloned() {
                    self.emit(format!("  br label %{lbl}"));
                }
                Ok(())
            }
            Stmt::Continue(_) => {
                if let Some(lbl) = self.continue_stack.last().cloned() {
                    self.emit(format!("  br label %{lbl}"));
                }
                Ok(())
            }
            Stmt::Goto { label, .. } => {
                self.emit(format!("  br label %{label}"));
                Ok(())
            }
            Stmt::ComputedGoto { target, .. } => {
                let _ = self.lower_expr(target)?;
                self.emit("  unreachable".to_string());
                Ok(())
            }
            Stmt::Label { name, stmt, .. } => {
                if !self.cur_terminated() {
                    self.emit(format!("  br label %{name}"));
                }
                self.new_block(name.clone());
                self.lower_stmt(stmt)
            }
            Stmt::Return { value, .. } => {
                if self.is_void {
                    if let Some(v) = value {
                        let _ = self.lower_expr(v)?;
                    }
                    if self.use_shared_return_bb {
                        self.used_return_bb = true;
                        self.emit("  br label %return".to_string());
                    } else {
                        self.emit("  ret void".to_string());
                    }
                } else {
                    let rty = self.ret_ty.clone();
                    let rll = self.module.llvm_type(&rty);
                    let ralign = self.module.type_align(&rty);
                    let rv = match value {
                        Some(v) => {
                            let lowered = self.lower_expr(v)?;
                            self.convert_val(lowered, &rty)
                        }
                        None => Val {
                            reg: self.module.zero_initializer_ir(&rty),
                            ty: rty.clone(),
                            is_i1: false,
                        },
                    };
                    if self.use_shared_return_bb {
                        self.used_return_bb = true;
                        self.emit(format!(
                            "  store {rll} {}, ptr %retval, align {ralign}",
                            rv.reg
                        ));
                        self.emit("  br label %return".to_string());
                    } else {
                        self.emit(format!("  ret {rll} {}", rv.reg));
                    }
                }
                Ok(())
            }
            Stmt::Asm(asm) => {
                // COVERAGE BOUNDARY: GNU inline assembly templates and input operands are parsed
                // and lowered to `call void asm [sideeffect] "..."`; target-specific register
                // constraint binding (`=r`/`+m`/early-clobber) is modeled at ISA level in Phase 7.
                for inp in &asm.inputs {
                    let _ = self.lower_expr(&inp.expr)?;
                }
                let esc = asm.template.replace('\\', "\\\\").replace('"', "\\\"");
                let side = if asm.is_volatile { "sideeffect " } else { "" };
                self.emit(format!("  call void asm {side}\"{esc}\", \"\"()"));
                Ok(())
            }
            Stmt::Pragma(p) => {
                self.module.record_pragma(p);
                Ok(())
            }
        }
    }

    fn lower_local_decl(&mut self, decl: &Declaration) -> Result<(), LowerError> {
        self.module
            .register_type_defs_in_with_locals(&decl.spec.base_type, &self.scopes)?;
        if decl.declarators.is_empty()
            && matches!(decl.spec.base_type.unqualified(), CType::TypeofExpr(_))
        {
            let _ = self.resolve_type(&decl.spec.base_type)?;
        }
        let is_typedef = decl.spec.storage == Some(StorageClass::Typedef);
        let is_static = decl.spec.storage == Some(StorageClass::Static);

        for d in &decl.declarators {
            self.module
                .register_type_defs_in_with_locals(&d.ty, &self.scopes)?;
            if d.name.is_empty() {
                if matches!(d.ty.unqualified(), CType::TypeofExpr(_)) {
                    let _ = self.resolve_type(&d.ty)?;
                }
                continue;
            }
            if is_typedef {
                let res = self.resolve_type(&d.ty)?;
                self.module.typedefs.insert(d.name.clone(), res);
                continue;
            }

            let mut ty = self.resolve_type(&d.ty)?;
            if let Some(init) = &d.init {
                ty = self.module.complete_array_type(ty, init);
            }

            if is_static {
                let sym = format!("{}.{}", self.fn_name, d.name);
                let init_ir = match &d.init {
                    Some(i) => {
                        self.module
                            .lower_const_initializer_with_locals(&ty, i, &self.scopes)?
                    }
                    None => self.module.zero_initializer_ir(&ty),
                };
                let align = self.module.type_align(&ty);
                self.module.globals.insert(
                    sym.clone(),
                    GlobalVar {
                        ty: ty.clone(),
                        init_ir,
                        is_const: false,
                        is_internal: true,
                        align,
                    },
                );
                self.define_local(&d.name, format!("@{sym}"), ty);
                continue;
            }

            let slot = self.alloc_local_slot(&d.name, &ty);
            if let Some(init) = &d.init {
                self.lower_local_init(&slot, &d.name, &ty, init)?;
            }
        }
        Ok(())
    }

    fn lower_local_init(
        &mut self,
        slot: &str,
        var_name: &str,
        ty: &CType,
        init: &Initializer,
    ) -> Result<(), LowerError> {
        match (ty.unqualified(), init) {
            (
                CType::Array { elem, size },
                Initializer::Expr(Expr {
                    kind: ExprKind::StrLit { bytes, .. },
                    ..
                }),
            ) if is_char_type(elem) => {
                let n = match size {
                    ArraySize::Fixed(k) => *k,
                    _ => (bytes.len() + 1) as u64,
                };
                let align = self.module.type_align(ty);
                let const_val =
                    self.module
                        .lower_const_initializer_with_locals(ty, init, &self.scopes)?;
                let ll_ty = self.module.llvm_type(ty);
                self.module.const_counter += 1;
                let sym = format!(
                    "@__const.{}.{var_name}.{}",
                    self.fn_name, self.module.const_counter
                );
                self.module
                    .const_arrays
                    .push((sym.clone(), format!("{ll_ty} {const_val}"), align));
                self.module
                    .used_intrinsics
                    .insert("llvm.memcpy.p0.p0.i64".to_string());
                self.emit(format!(
                    "  call void @llvm.memcpy.p0.p0.i64(ptr align {align} {slot}, ptr align {align} {sym}, i64 {n}, i1 false)"
                ));
                Ok(())
            }
            (CType::Array { elem, .. }, Initializer::List(items)) => {
                let total_bytes = self.module.type_size(ty);
                let align = self.module.type_align(ty);
                if is_all_zero_init_list(items) {
                    self.module
                        .used_intrinsics
                        .insert("llvm.memset.p0.i64".to_string());
                    self.emit(format!(
                        "  call void @llvm.memset.p0.i64(ptr align {align} {slot}, i8 0, i64 {total_bytes}, i1 false)"
                    ));
                    return Ok(());
                }
                if is_all_const_init_list_with_locals(items, self.module, &self.scopes)? {
                    let const_val =
                        self.module
                            .lower_const_initializer_with_locals(ty, init, &self.scopes)?;
                    let ll_ty = self.module.llvm_type(ty);
                    self.module.const_counter += 1;
                    let sym = format!(
                        "@__const.{}.{var_name}.{}",
                        self.fn_name, self.module.const_counter
                    );
                    self.module.const_arrays.push((
                        sym.clone(),
                        format!("{ll_ty} {const_val}"),
                        align,
                    ));
                    self.module
                        .used_intrinsics
                        .insert("llvm.memcpy.p0.p0.i64".to_string());
                    self.emit(format!(
                        "  call void @llvm.memcpy.p0.p0.i64(ptr align {align} {slot}, ptr align {align} {sym}, i64 {total_bytes}, i1 false)"
                    ));
                    return Ok(());
                }

                // Dynamic element-by-element array initialization
                let arr_ll = self.module.llvm_type(ty);
                let elem_ll = self.module.llvm_type(elem);
                let elem_align = self.module.type_align(elem);
                for (idx, item) in items.iter().enumerate() {
                    let gep = self.fresh_tmp();
                    self.emit(format!(
                        "  {gep} = getelementptr inbounds {arr_ll}, ptr {slot}, i64 0, i64 {idx}"
                    ));
                    if let Initializer::Expr(e) = &item.init {
                        let v = self.lower_expr(e)?;
                        let conv = self.convert_val(v, elem);
                        self.emit(format!(
                            "  store {elem_ll} {}, ptr {gep}, align {elem_align}",
                            conv.reg
                        ));
                    } else {
                        self.lower_local_init(&gep, var_name, elem, &item.init)?;
                    }
                }
                Ok(())
            }
            (CType::Struct(_) | CType::Union(_), Initializer::List(items)) => {
                let total_bytes = self.module.type_size(ty);
                let align = self.module.type_align(ty);
                self.module
                    .used_intrinsics
                    .insert("llvm.memset.p0.i64".to_string());
                self.emit(format!(
                    "  call void @llvm.memset.p0.i64(ptr align {align} {slot}, i8 0, i64 {total_bytes}, i1 false)"
                ));
                if !is_all_zero_init_list(items) {
                    let rec_ll = self.module.llvm_type(ty);
                    let field_tys: Vec<CType> = match ty.unqualified() {
                        CType::Struct(rec) => {
                            if let Some(lay) = self.module.lookup_record_layout(rec, false) {
                                lay.fields.iter().map(|f| f.ty.clone()).collect()
                            } else if let Some(fields) = &rec.fields {
                                let mut out = Vec::with_capacity(fields.len());
                                for f in fields {
                                    out.push(self.resolve_type(&f.ty)?);
                                }
                                out
                            } else {
                                Vec::new()
                            }
                        }
                        _ => Vec::new(),
                    };
                    for (idx, item) in items.iter().enumerate() {
                        if let Initializer::Expr(e) = &item.init {
                            let v = self.lower_expr(e)?;
                            let v = if let Some(fty) = field_tys.get(idx) {
                                self.convert_val(v, fty)
                            } else {
                                v
                            };
                            let vll = self.module.llvm_type(&v.ty);
                            let valign = self.module.type_align(&v.ty);
                            let gep = self.fresh_tmp();
                            self.emit(format!(
                                "  {gep} = getelementptr inbounds {rec_ll}, ptr {slot}, i32 0, i32 {idx}"
                            ));
                            self.emit(format!(
                                "  store {vll} {}, ptr {gep}, align {valign}",
                                v.reg
                            ));
                        }
                    }
                }
                Ok(())
            }
            (_, Initializer::Expr(e)) => {
                let v = self.lower_expr(e)?;
                let conv = self.convert_val(v, ty);
                let ll = self.module.llvm_type(ty);
                let align = self.module.type_align(ty);
                self.emit(format!(
                    "  store {ll} {}, ptr {slot}, align {align}",
                    conv.reg
                ));
                Ok(())
            }
            (_, Initializer::List(items)) => {
                if let Some(first) = items.first() {
                    self.lower_local_init(slot, var_name, ty, &first.init)
                } else {
                    let ll = self.module.llvm_type(ty);
                    let z = self.module.zero_initializer_ir(ty);
                    let align = self.module.type_align(ty);
                    self.emit(format!("  store {ll} {z}, ptr {slot}, align {align}"));
                    Ok(())
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Expressions
    // -----------------------------------------------------------------------

    /// Direct short-circuit control-flow lowering matching Clang's `EmitBranchOnBoolExpr`.
    /// Eliminates redundant `land.end`/`lor.end` phi merge blocks and `!cond` `xor` ops.
    fn emit_branch_on_bool(
        &mut self,
        expr: &Expr,
        true_bb: &str,
        false_bb: &str,
    ) -> Result<(), LowerError> {
        match &expr.kind {
            ExprKind::Unary {
                op: UnaryOp::LogNot,
                operand,
            } => self.emit_branch_on_bool(operand, false_bb, true_bb),
            ExprKind::Binary {
                op: BinaryOp::LogAnd,
                lhs,
                rhs,
            } => {
                let rhs_lbl = self.fresh_label("land.lhs.true");
                self.emit_branch_on_bool(lhs, &rhs_lbl, false_bb)?;
                self.new_block(rhs_lbl);
                self.emit_branch_on_bool(rhs, true_bb, false_bb)
            }
            ExprKind::Binary {
                op: BinaryOp::LogOr,
                lhs,
                rhs,
            } => {
                let rhs_lbl = self.fresh_label("lor.lhs.false");
                self.emit_branch_on_bool(lhs, true_bb, &rhs_lbl)?;
                self.new_block(rhs_lbl);
                self.emit_branch_on_bool(rhs, true_bb, false_bb)
            }
            _ => {
                let c = self.lower_cond(expr)?;
                self.emit(format!(
                    "  br i1 {}, label %{true_bb}, label %{false_bb}",
                    c.reg
                ));
                Ok(())
            }
        }
    }

    fn lower_cond(&mut self, expr: &Expr) -> Result<Val, LowerError> {
        let v = self.lower_expr(expr)?;
        if v.is_i1 {
            return Ok(v);
        }
        let cmp = self.fresh_tmp();
        let ll = self.module.llvm_type(&v.ty);
        if matches!(v.ty.unqualified(), CType::Pointer { .. }) {
            self.emit(format!("  {cmp} = icmp ne ptr {}, null", v.reg));
        } else if matches!(
            v.ty.unqualified(),
            CType::Float | CType::Double | CType::LongDouble
        ) {
            self.emit(format!("  {cmp} = fcmp une {ll} {}, 0.0", v.reg));
        } else {
            self.emit(format!("  {cmp} = icmp ne {ll} {}, 0", v.reg));
        }
        Ok(Val {
            reg: cmp,
            ty: CType::Bool,
            is_i1: true,
        })
    }

    fn lower_lvalue(&mut self, expr: &Expr) -> Result<(String, CType), LowerError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(local) = self.lookup_local(name) {
                    return Ok((local.alloca_reg, local.ty));
                }
                if let Some(gv) = self.module.globals.get(name) {
                    return Ok((format!("@{name}"), gv.ty.clone()));
                }
                Ok((format!("@{name}"), CType::Int))
            }
            ExprKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let ptr_val = self.lower_expr(operand)?;
                let pointee = match ptr_val.ty.unqualified() {
                    CType::Pointer { pointee, .. } => (**pointee).clone(),
                    CType::Array { elem, .. } => (**elem).clone(),
                    _ => CType::Int,
                };
                Ok((ptr_val.reg, pointee))
            }
            ExprKind::Index { base, index } => {
                let idx_val = self.lower_expr(index)?;
                let idx64 = self.convert_val(idx_val, &CType::Long);

                // Direct lvalue array indexing (covers local, global, struct member, and 2D/ND arrays)
                let base_ty_guess = self.infer_expr_type(base)?;
                if matches!(base_ty_guess.unqualified(), CType::Array { .. }) {
                    let (base_addr, actual_ty) = self.lower_lvalue(base)?;
                    if let CType::Array { elem, .. } = actual_ty.unqualified() {
                        let arr_ll = self.module.llvm_type(&actual_ty);
                        let gep = self.fresh_tmp();
                        self.emit(format!(
                            "  {gep} = getelementptr inbounds {arr_ll}, ptr {base_addr}, i64 0, i64 {}",
                            idx64.reg
                        ));
                        return Ok((gep, (**elem).clone()));
                    }
                }

                let base_val = self.lower_expr(base)?;
                let elem_ty = match base_val.ty.unqualified() {
                    CType::Pointer { pointee, .. } => (**pointee).clone(),
                    CType::Array { elem, .. } => (**elem).clone(),
                    _ => CType::Char,
                };
                let elem_ll = self.module.llvm_type(&elem_ty);
                let gep = self.fresh_tmp();
                self.emit(format!(
                    "  {gep} = getelementptr inbounds {elem_ll}, ptr {}, i64 {}",
                    base_val.reg, idx64.reg
                ));
                Ok((gep, elem_ty))
            }
            ExprKind::Member {
                base,
                field,
                is_arrow,
            } => {
                let (base_ptr, base_ty) = if *is_arrow {
                    let pv = self.lower_expr(base)?;
                    let inner = match pv.ty.unqualified() {
                        CType::Pointer { pointee, .. } => (**pointee).clone(),
                        _ => pv.ty,
                    };
                    (pv.reg, inner)
                } else {
                    self.lower_lvalue(base)?
                };

                let resolved = self.resolve_type(&base_ty)?;
                let (field_idx, field_ty) = self.resolve_field(&resolved, field)?;
                let rec_ll = self.module.llvm_type(&resolved);
                if matches!(resolved.unqualified(), CType::Union(_)) {
                    Ok((base_ptr, field_ty))
                } else {
                    let gep = self.fresh_tmp();
                    self.emit(format!(
                        "  {gep} = getelementptr inbounds {rec_ll}, ptr {base_ptr}, i32 0, i32 {field_idx}"
                    ));
                    Ok((gep, field_ty))
                }
            }
            _ => {
                let v = self.lower_expr(expr)?;
                let tmp = self.alloc_local_slot("lval", &v.ty);
                let ll = self.module.llvm_type(&v.ty);
                let align = self.module.type_align(&v.ty);
                self.emit(format!("  store {ll} {}, ptr {tmp}, align {align}", v.reg));
                Ok((tmp, v.ty))
            }
        }
    }

    fn resolve_field(&self, record_ty: &CType, field: &str) -> Result<(usize, CType), LowerError> {
        Ok(self
            .module
            .resolve_field_in_record(record_ty, field, &self.scopes, 0)?
            .unwrap_or((0, CType::Int)))
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<Val, LowerError> {
        match &expr.kind {
            ExprKind::IntLit { value, suffix } => {
                let ty = if suffix.longs >= 2 {
                    if suffix.unsigned {
                        CType::ULongLong
                    } else {
                        CType::LongLong
                    }
                } else if suffix.longs == 1 || *value > u32::MAX as u128 {
                    if suffix.unsigned {
                        CType::ULong
                    } else {
                        CType::Long
                    }
                } else if suffix.unsigned {
                    CType::UInt
                } else {
                    CType::Int
                };
                Ok(Val {
                    reg: (*value as i128).to_string(),
                    ty,
                    is_i1: false,
                })
            }
            ExprKind::FloatLit { value, suffix } => {
                let ty = match suffix {
                    crate::lexer::FloatSuffix::Float => CType::Float,
                    _ => CType::Double,
                };
                Ok(Val {
                    reg: format!("{value:.6e}"),
                    ty,
                    is_i1: false,
                })
            }
            ExprKind::CharLit(v) => Ok(Val {
                reg: v.to_string(),
                ty: CType::Int,
                is_i1: false,
            }),
            ExprKind::StrLit { bytes, .. } => {
                let (sym, _) = self.module.intern_string(bytes);
                Ok(Val {
                    reg: sym,
                    ty: CType::Pointer {
                        pointee: Box::new(CType::Char),
                        quals: TypeQuals::default(),
                    },
                    is_i1: false,
                })
            }
            ExprKind::Ident(name) => {
                if let Some(&ev) = self.module.enum_consts.get(name) {
                    return Ok(Val {
                        reg: ev.to_string(),
                        ty: CType::Int,
                        is_i1: false,
                    });
                }
                if let Some(local) = self.lookup_local(name) {
                    if let CType::Array { elem, .. } = local.ty.unqualified() {
                        // Emit canonical Clang `-O0` array-to-pointer decay GEP
                        let arr_ll = self.module.llvm_type(&local.ty);
                        let decay = self.fresh_tmp();
                        self.emit(format!(
                            "  {decay} = getelementptr inbounds {arr_ll}, ptr {}, i64 0, i64 0",
                            local.alloca_reg
                        ));
                        return Ok(Val {
                            reg: decay,
                            ty: CType::Pointer {
                                pointee: elem.clone(),
                                quals: TypeQuals::default(),
                            },
                            is_i1: false,
                        });
                    }
                    let ll = self.module.llvm_type(&local.ty);
                    let align = self.module.type_align(&local.ty);
                    let dst = self.fresh_tmp();
                    self.emit(format!(
                        "  {dst} = load {ll}, ptr {}, align {align}",
                        local.alloca_reg
                    ));
                    return Ok(Val {
                        reg: dst,
                        ty: local.ty,
                        is_i1: false,
                    });
                }
                if let Some(gv) = self.module.globals.get(name).cloned() {
                    if let CType::Array { elem, .. } = gv.ty.unqualified() {
                        return Ok(Val {
                            reg: format!("@{name}"),
                            ty: CType::Pointer {
                                pointee: elem.clone(),
                                quals: TypeQuals::default(),
                            },
                            is_i1: false,
                        });
                    }
                    let ll = self.module.llvm_type(&gv.ty);
                    let dst = self.fresh_tmp();
                    self.emit(format!(
                        "  {dst} = load {ll}, ptr @{name}, align {}",
                        gv.align
                    ));
                    return Ok(Val {
                        reg: dst,
                        ty: gv.ty,
                        is_i1: false,
                    });
                }
                if self.module.func_sigs.contains_key(name)
                    || self.module.defined_funcs.contains(name)
                {
                    return Ok(Val {
                        reg: format!("@{name}"),
                        ty: CType::Pointer {
                            pointee: Box::new(CType::Void),
                            quals: TypeQuals::default(),
                        },
                        is_i1: false,
                    });
                }
                // Undeclared external symbol fallback (e.g. `stdin` / `stderr` / platform macro)
                Ok(Val {
                    reg: "0".to_string(),
                    ty: CType::Int,
                    is_i1: false,
                })
            }
            ExprKind::Unary { op, operand } => self.lower_unary(*op, operand),
            ExprKind::Binary { op, lhs, rhs } => self.lower_binary(*op, lhs, rhs),
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.lower_cond(cond)?;
                let t_lbl = self.fresh_label("cond.true");
                let f_lbl = self.fresh_label("cond.false");
                let end_lbl = self.fresh_label("cond.end");
                self.emit(format!("  br i1 {}, label %{t_lbl}, label %{f_lbl}", c.reg));

                self.new_block(t_lbl);
                let tv = match then_expr {
                    Some(te) => self.lower_expr(te)?,
                    None => c.clone(),
                };
                let t_end = self.cur_label();
                let t_falls = !self.cur_terminated();
                if t_falls {
                    self.emit(format!("  br label %{end_lbl}"));
                }

                self.new_block(f_lbl);
                let fv = self.lower_expr(else_expr)?;
                let f_end = self.cur_label();
                let f_falls = !self.cur_terminated();
                if f_falls {
                    self.emit(format!("  br label %{end_lbl}"));
                }

                self.new_block(end_lbl);
                if matches!(tv.ty.unqualified(), CType::Void)
                    || matches!(fv.ty.unqualified(), CType::Void)
                {
                    return Ok(Val {
                        reg: String::new(),
                        ty: CType::Void,
                        is_i1: false,
                    });
                }
                let res_ty = tv.ty.clone();
                let ll = self.module.llvm_type(&res_ty);
                if t_falls && f_falls {
                    let phi = self.fresh_tmp();
                    self.emit(format!(
                        "  {phi} = phi {ll} [ {}, %{t_end} ], [ {}, %{f_end} ]",
                        tv.reg, fv.reg
                    ));
                    Ok(Val {
                        reg: phi,
                        ty: res_ty,
                        is_i1: false,
                    })
                } else if t_falls {
                    Ok(tv)
                } else {
                    Ok(fv)
                }
            }
            ExprKind::Cast { ty, expr: inner } => {
                let target = self.resolve_type(ty)?;
                let v = self.lower_expr(inner)?;
                if matches!(target.unqualified(), CType::Void) {
                    return Ok(Val {
                        reg: String::new(),
                        ty: CType::Void,
                        is_i1: false,
                    });
                }
                Ok(self.convert_val(v, &target))
            }
            ExprKind::Call { callee, args } => self.lower_call(callee, args),
            ExprKind::Index { .. } | ExprKind::Member { .. } => {
                let (addr, ty) = self.lower_lvalue(expr)?;
                if let CType::Array { elem, .. } = ty.unqualified() {
                    let arr_ll = self.module.llvm_type(&ty);
                    let decay = self.fresh_tmp();
                    self.emit(format!(
                        "  {decay} = getelementptr inbounds {arr_ll}, ptr {addr}, i64 0, i64 0"
                    ));
                    return Ok(Val {
                        reg: decay,
                        ty: CType::Pointer {
                            pointee: elem.clone(),
                            quals: TypeQuals::default(),
                        },
                        is_i1: false,
                    });
                }
                let ll = self.module.llvm_type(&ty);
                let align = self.module.type_align(&ty);
                let dst = self.fresh_tmp();
                self.emit(format!("  {dst} = load {ll}, ptr {addr}, align {align}"));
                Ok(Val {
                    reg: dst,
                    ty,
                    is_i1: false,
                })
            }
            ExprKind::SizeofType(ty) => {
                let resolved = self.resolve_type(ty)?;
                let sz = self.module.type_size(&resolved);
                Ok(Val {
                    reg: sz.to_string(),
                    ty: CType::ULong,
                    is_i1: false,
                })
            }
            ExprKind::SizeofExpr(inner) => {
                let ty = self.infer_expr_type(inner)?;
                let sz = self.module.type_size(&ty);
                Ok(Val {
                    reg: sz.to_string(),
                    ty: CType::ULong,
                    is_i1: false,
                })
            }
            ExprKind::AlignofType(ty) => {
                let resolved = self.resolve_type(ty)?;
                let a = self.module.type_align(&resolved);
                Ok(Val {
                    reg: a.to_string(),
                    ty: CType::ULong,
                    is_i1: false,
                })
            }
            ExprKind::AlignofExpr(inner) => {
                let ty = self.infer_expr_type(inner)?;
                let a = self.module.type_align(&ty);
                Ok(Val {
                    reg: a.to_string(),
                    ty: CType::ULong,
                    is_i1: false,
                })
            }
            ExprKind::CompoundLiteral { ty, init } => {
                let resolved = self.resolve_type(ty)?;
                let slot = self.alloc_local_slot("compound", &resolved);
                self.lower_local_init(&slot, "compound", &resolved, init.as_ref())?;
                if let CType::Array { elem, .. } = resolved.unqualified() {
                    Ok(Val {
                        reg: slot,
                        ty: CType::Pointer {
                            pointee: elem.clone(),
                            quals: TypeQuals::default(),
                        },
                        is_i1: false,
                    })
                } else {
                    let ll = self.module.llvm_type(&resolved);
                    let align = self.module.type_align(&resolved);
                    let dst = self.fresh_tmp();
                    self.emit(format!("  {dst} = load {ll}, ptr {slot}, align {align}"));
                    Ok(Val {
                        reg: dst,
                        ty: resolved,
                        is_i1: false,
                    })
                }
            }
            ExprKind::Generic {
                controlling,
                associations,
            } => {
                let ctrl_ty = decay_rvalue_type(self.infer_expr_type(controlling)?);
                let mut matched = None;
                let mut default_assoc = None;
                for assoc in associations {
                    match &assoc.ty {
                        Some(t) => {
                            let resolved = self.resolve_type(t)?;
                            if resolved == ctrl_ty && matched.is_none() {
                                matched = Some(assoc);
                            }
                        }
                        None => {
                            if default_assoc.is_none() {
                                default_assoc = Some(assoc);
                            }
                        }
                    }
                }
                let selected = matched.or(default_assoc).or_else(|| associations.first());
                match selected {
                    Some(assoc) => self.lower_expr(&assoc.expr),
                    None => Ok(Val {
                        reg: "0".to_string(),
                        ty: CType::Int,
                        is_i1: false,
                    }),
                }
            }
            ExprKind::StmtExpr(items) => {
                self.scopes.push(BTreeMap::new());
                let mut last_val = Val {
                    reg: "0".to_string(),
                    ty: CType::Void,
                    is_i1: false,
                };
                for (idx, item) in items.iter().enumerate() {
                    let is_last = idx + 1 == items.len();
                    match item {
                        BlockItem::Decl(d) => self.lower_local_decl(d)?,
                        BlockItem::Stmt(Stmt::Expr { expr: Some(e), .. }) if is_last => {
                            last_val = self.lower_expr(e)?;
                        }
                        BlockItem::Stmt(s) => self.lower_stmt(s)?,
                        BlockItem::StaticAssert { .. } => {}
                    }
                }
                self.scopes.pop();
                Ok(last_val)
            }
            ExprKind::BuiltinOffsetof { ty, fields } => {
                let resolved = self.resolve_type(ty)?;
                let mut offset = 0u64;
                let mut cur_ty = resolved;
                for f in fields {
                    if let CType::Struct(rec) = cur_ty.unqualified() {
                        if let Some(lay) = self.module.lookup_record_layout(rec, false) {
                            if let Some(fl) = lay.fields.iter().find(|fl| fl.name == *f) {
                                offset = offset.saturating_add(fl.offset);
                                cur_ty = fl.ty.clone();
                            }
                        }
                    }
                }
                Ok(Val {
                    reg: offset.to_string(),
                    ty: CType::ULong,
                    is_i1: false,
                })
            }
            ExprKind::BuiltinTypesCompatibleP(t1, t2) => {
                let eq = self.resolve_type(t1)? == self.resolve_type(t2)?;
                Ok(Val {
                    reg: i32::from(eq).to_string(),
                    ty: CType::Int,
                    is_i1: false,
                })
            }
            ExprKind::BuiltinChooseExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                if self
                    .module
                    .eval_const_i64_with_locals(cond, &self.scopes)?
                    .unwrap_or(0)
                    != 0
                {
                    self.lower_expr(then_expr)
                } else {
                    self.lower_expr(else_expr)
                }
            }
            ExprKind::LabelAddr(lbl) => Ok(Val {
                reg: format!("blockaddress(@{}, %{lbl})", self.fn_name),
                ty: CType::Pointer {
                    pointee: Box::new(CType::Void),
                    quals: TypeQuals::default(),
                },
                is_i1: false,
            }),
        }
    }

    fn lower_unary(&mut self, op: UnaryOp, operand: &Expr) -> Result<Val, LowerError> {
        match op {
            UnaryOp::AddrOf => {
                let (addr, ty) = self.lower_lvalue(operand)?;
                Ok(Val {
                    reg: addr,
                    ty: CType::Pointer {
                        pointee: Box::new(ty),
                        quals: TypeQuals::default(),
                    },
                    is_i1: false,
                })
            }
            UnaryOp::Deref => {
                let pv = self.lower_expr(operand)?;
                let pointee = match pv.ty.unqualified() {
                    CType::Pointer { pointee, .. } => (**pointee).clone(),
                    _ => CType::Int,
                };
                let ll = self.module.llvm_type(&pointee);
                let align = self.module.type_align(&pointee);
                let dst = self.fresh_tmp();
                self.emit(format!(
                    "  {dst} = load {ll}, ptr {}, align {align}",
                    pv.reg
                ));
                Ok(Val {
                    reg: dst,
                    ty: pointee,
                    is_i1: false,
                })
            }
            UnaryOp::Plus => self.lower_expr(operand),
            UnaryOp::Neg => {
                let v = self.lower_expr(operand)?;
                let v = self.promote_int(v);
                let ll = self.module.llvm_type(&v.ty);
                let dst = self.fresh_tmp();
                if is_float_type(&v.ty) {
                    self.emit(format!("  {dst} = fneg {ll} {}", v.reg));
                } else {
                    self.emit(format!("  {dst} = sub nsw {ll} 0, {}", v.reg));
                }
                Ok(Val {
                    reg: dst,
                    ty: v.ty,
                    is_i1: false,
                })
            }
            UnaryOp::BitNot => {
                let v = self.lower_expr(operand)?;
                let v = self.promote_int(v);
                let ll = self.module.llvm_type(&v.ty);
                let dst = self.fresh_tmp();
                self.emit(format!("  {dst} = xor {ll} {}, -1", v.reg));
                Ok(Val {
                    reg: dst,
                    ty: v.ty,
                    is_i1: false,
                })
            }
            UnaryOp::LogNot => {
                let c = self.lower_cond(operand)?;
                let inv = self.fresh_tmp();
                self.emit(format!("  {inv} = xor i1 {}, true", c.reg));
                Ok(Val {
                    reg: inv,
                    ty: CType::Bool,
                    is_i1: true,
                })
            }
            UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::PostInc | UnaryOp::PostDec => {
                let (addr, ty) = self.lower_lvalue(operand)?;
                let ll = self.module.llvm_type(&ty);
                let align = self.module.type_align(&ty);
                let cur = self.fresh_tmp();
                self.emit(format!("  {cur} = load {ll}, ptr {addr}, align {align}"));
                let is_inc = matches!(op, UnaryOp::PreInc | UnaryOp::PostInc);
                let delta = if is_inc { 1 } else { -1 };
                let next = if matches!(ty.unqualified(), CType::Bool) {
                    let wide = self.fresh_tmp();
                    self.emit(format!("  {wide} = zext i8 {cur} to i32"));
                    let stepped = self.fresh_tmp();
                    let iop = if is_inc { "add" } else { "sub" };
                    self.emit(format!("  {stepped} = {iop} nsw i32 {wide}, 1"));
                    let norm = self.convert_val(
                        Val {
                            reg: stepped,
                            ty: CType::Int,
                            is_i1: false,
                        },
                        &CType::Bool,
                    );
                    norm.reg
                } else if let CType::Pointer { pointee, .. } = ty.unqualified() {
                    let pll = self.module.llvm_type(pointee);
                    let next = self.fresh_tmp();
                    self.emit(format!(
                        "  {next} = getelementptr inbounds {pll}, ptr {cur}, i64 {delta}"
                    ));
                    next
                } else if is_float_type(&ty) {
                    let fop = if is_inc { "fadd" } else { "fsub" };
                    let next = self.fresh_tmp();
                    self.emit(format!("  {next} = {fop} {ll} {cur}, 1.0"));
                    next
                } else {
                    let iop = if is_inc { "add" } else { "sub" };
                    let nsw = if is_signed_int(&ty) { " nsw" } else { "" };
                    let next = self.fresh_tmp();
                    self.emit(format!("  {next} = {iop}{nsw} {ll} {cur}, 1"));
                    next
                };
                self.emit(format!("  store {ll} {next}, ptr {addr}, align {align}"));
                let ret_reg = if matches!(op, UnaryOp::PreInc | UnaryOp::PreDec) {
                    next
                } else {
                    cur
                };
                Ok(Val {
                    reg: ret_reg,
                    ty,
                    is_i1: false,
                })
            }
            UnaryOp::RealPart | UnaryOp::ImagPart => self.lower_expr(operand),
        }
    }

    fn lower_binary(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> Result<Val, LowerError> {
        // Comma operator
        if op == BinaryOp::Comma {
            let _ = self.lower_expr(lhs)?;
            return self.lower_expr(rhs);
        }

        // Short-circuit logical AND / OR matching Clang's `land.rhs`/`land.end` and `lor.rhs`/`lor.end`
        if op == BinaryOp::LogAnd {
            let l = self.lower_cond(lhs)?;
            let l_end = self.cur_label();
            let rhs_lbl = self.fresh_label("land.rhs");
            let end_lbl = self.fresh_label("land.end");
            self.emit(format!(
                "  br i1 {}, label %{rhs_lbl}, label %{end_lbl}",
                l.reg
            ));
            self.new_block(rhs_lbl);
            let r = self.lower_cond(rhs)?;
            let r_end = self.cur_label();
            self.emit(format!("  br label %{end_lbl}"));
            self.new_block(end_lbl);
            let phi = self.fresh_tmp();
            self.emit(format!(
                "  {phi} = phi i1 [ false, %{l_end} ], [ {}, %{r_end} ]",
                r.reg
            ));
            return Ok(Val {
                reg: phi,
                ty: CType::Bool,
                is_i1: true,
            });
        }

        if op == BinaryOp::LogOr {
            let l = self.lower_cond(lhs)?;
            let l_end = self.cur_label();
            let rhs_lbl = self.fresh_label("lor.rhs");
            let end_lbl = self.fresh_label("lor.end");
            self.emit(format!(
                "  br i1 {}, label %{end_lbl}, label %{rhs_lbl}",
                l.reg
            ));
            self.new_block(rhs_lbl);
            let r = self.lower_cond(rhs)?;
            let r_end = self.cur_label();
            self.emit(format!("  br label %{end_lbl}"));
            self.new_block(end_lbl);
            let phi = self.fresh_tmp();
            self.emit(format!(
                "  {phi} = phi i1 [ true, %{l_end} ], [ {}, %{r_end} ]",
                r.reg
            ));
            return Ok(Val {
                reg: phi,
                ty: CType::Bool,
                is_i1: true,
            });
        }

        // Assignment & compound assignment
        if is_assign_op(op) {
            let (addr, lty) = self.lower_lvalue(lhs)?;
            let rval = self.lower_expr(rhs)?;
            let final_val = if op == BinaryOp::Assign {
                self.convert_val(rval, &lty)
            } else {
                let ll = self.module.llvm_type(&lty);
                let align = self.module.type_align(&lty);
                let cur = self.fresh_tmp();
                self.emit(format!("  {cur} = load {ll}, ptr {addr}, align {align}"));
                let cur_val = Val {
                    reg: cur,
                    ty: lty.clone(),
                    is_i1: false,
                };
                let arith_op = compound_to_binary(op);
                let computed = self.emit_arith(arith_op, cur_val, rval);
                self.convert_val(computed, &lty)
            };
            let ll = self.module.llvm_type(&lty);
            let align = self.module.type_align(&lty);
            self.emit(format!(
                "  store {ll} {}, ptr {addr}, align {align}",
                final_val.reg
            ));
            return Ok(final_val);
        }

        let lv = self.lower_expr(lhs)?;
        let rv = self.lower_expr(rhs)?;
        Ok(self.emit_arith(op, lv, rv))
    }

    fn emit_arith(&mut self, op: BinaryOp, lv: Val, rv: Val) -> Val {
        // Pointer arithmetic (`ptr + int`, `ptr - int`, `ptr - ptr`)
        if let CType::Pointer { pointee, .. } = lv.ty.unqualified() {
            if matches!(op, BinaryOp::Add | BinaryOp::Sub)
                && !matches!(rv.ty.unqualified(), CType::Pointer { .. })
            {
                let idx = self.convert_val(rv, &CType::Long);
                let adj = if op == BinaryOp::Sub {
                    let neg = self.fresh_tmp();
                    self.emit(format!("  {neg} = sub nsw i64 0, {}", idx.reg));
                    neg
                } else {
                    idx.reg
                };
                let pll = self.module.llvm_type(pointee);
                let gep = self.fresh_tmp();
                self.emit(format!(
                    "  {gep} = getelementptr inbounds {pll}, ptr {}, i64 {adj}",
                    lv.reg
                ));
                return Val {
                    reg: gep,
                    ty: lv.ty,
                    is_i1: false,
                };
            }
            if op == BinaryOp::Sub && matches!(rv.ty.unqualified(), CType::Pointer { .. }) {
                let p1 = self.fresh_tmp();
                let p2 = self.fresh_tmp();
                let diff = self.fresh_tmp();
                self.emit(format!("  {p1} = ptrtoint ptr {} to i64", lv.reg));
                self.emit(format!("  {p2} = ptrtoint ptr {} to i64", rv.reg));
                self.emit(format!("  {diff} = sub i64 {p1}, {p2}"));
                let elem_size = self.module.type_size(pointee).max(1);
                let reg = if elem_size > 1 {
                    let scaled = self.fresh_tmp();
                    self.emit(format!("  {scaled} = sdiv i64 {diff}, {elem_size}"));
                    scaled
                } else {
                    diff
                };
                return Val {
                    reg,
                    ty: CType::Long,
                    is_i1: false,
                };
            }
        }

        // Pointer comparisons
        if is_cmp_op(op)
            && (matches!(lv.ty.unqualified(), CType::Pointer { .. })
                || matches!(rv.ty.unqualified(), CType::Pointer { .. }))
        {
            let ptr_ty = CType::Pointer {
                pointee: Box::new(CType::Void),
                quals: TypeQuals::default(),
            };
            let lp = self.convert_val(lv, &ptr_ty);
            let rp = self.convert_val(rv, &ptr_ty);
            let pred = match op {
                BinaryOp::Eq => "eq",
                BinaryOp::Ne => "ne",
                BinaryOp::Lt => "ult",
                BinaryOp::Le => "ule",
                BinaryOp::Gt => "ugt",
                BinaryOp::Ge => "uge",
                _ => "eq",
            };
            let dst = self.fresh_tmp();
            self.emit(format!("  {dst} = icmp {pred} ptr {}, {}", lp.reg, rp.reg));
            return Val {
                reg: dst,
                ty: CType::Bool,
                is_i1: true,
            };
        }

        let common = usual_arith_type(&lv.ty, &rv.ty);
        let l = self.convert_val(lv, &common);
        let r = self.convert_val(rv, &common);
        let ll = self.module.llvm_type(&common);
        let dst = self.fresh_tmp();

        if is_cmp_op(op) {
            if is_float_type(&common) {
                let pred = match op {
                    BinaryOp::Eq => "oeq",
                    BinaryOp::Ne => "une",
                    BinaryOp::Lt => "olt",
                    BinaryOp::Le => "ole",
                    BinaryOp::Gt => "ogt",
                    BinaryOp::Ge => "oge",
                    _ => "oeq",
                };
                self.emit(format!("  {dst} = fcmp {pred} {ll} {}, {}", l.reg, r.reg));
            } else {
                let signed = is_signed_int(&common);
                let pred = match (op, signed) {
                    (BinaryOp::Eq, _) => "eq",
                    (BinaryOp::Ne, _) => "ne",
                    (BinaryOp::Lt, true) => "slt",
                    (BinaryOp::Lt, false) => "ult",
                    (BinaryOp::Le, true) => "sle",
                    (BinaryOp::Le, false) => "ule",
                    (BinaryOp::Gt, true) => "sgt",
                    (BinaryOp::Gt, false) => "ugt",
                    (BinaryOp::Ge, true) => "sge",
                    (BinaryOp::Ge, false) => "uge",
                    _ => "eq",
                };
                self.emit(format!("  {dst} = icmp {pred} {ll} {}, {}", l.reg, r.reg));
            }
            return Val {
                reg: dst,
                ty: CType::Bool,
                is_i1: true,
            };
        }

        let opcode = if is_float_type(&common) {
            match op {
                BinaryOp::Add => "fadd",
                BinaryOp::Sub => "fsub",
                BinaryOp::Mul => "fmul",
                BinaryOp::Div => "fdiv",
                BinaryOp::Rem => "frem",
                _ => "fadd",
            }
        } else {
            let signed = is_signed_int(&common);
            match op {
                BinaryOp::Add => {
                    if signed {
                        "add nsw"
                    } else {
                        "add"
                    }
                }
                BinaryOp::Sub => {
                    if signed {
                        "sub nsw"
                    } else {
                        "sub"
                    }
                }
                BinaryOp::Mul => {
                    if signed {
                        "mul nsw"
                    } else {
                        "mul"
                    }
                }
                BinaryOp::Div => {
                    if signed {
                        "sdiv"
                    } else {
                        "udiv"
                    }
                }
                BinaryOp::Rem => {
                    if signed {
                        "srem"
                    } else {
                        "urem"
                    }
                }
                BinaryOp::Shl => "shl",
                BinaryOp::Shr => {
                    if signed {
                        "ashr"
                    } else {
                        "lshr"
                    }
                }
                BinaryOp::BitAnd => "and",
                BinaryOp::BitXor => "xor",
                BinaryOp::BitOr => "or",
                _ => "add",
            }
        };

        self.emit(format!("  {dst} = {opcode} {ll} {}, {}", l.reg, r.reg));
        Val {
            reg: dst,
            ty: common,
            is_i1: false,
        }
    }

    fn lower_call(&mut self, callee: &Expr, args: &[Expr]) -> Result<Val, LowerError> {
        // Handle direct `__builtin_*` compiler intrinsics
        if let ExprKind::Ident(name) = &callee.kind {
            if name == "__builtin_expect" || name == "__builtin_expect_with_probability" {
                if let Some(first) = args.first() {
                    return self.lower_expr(first);
                }
            }
            if name == "__builtin_constant_p" {
                return Ok(Val {
                    reg: "0".to_string(),
                    ty: CType::Int,
                    is_i1: false,
                });
            }
            if name == "__builtin_unreachable" {
                self.emit("  unreachable".to_string());
                return Ok(Val {
                    reg: String::new(),
                    ty: CType::Void,
                    is_i1: false,
                });
            }
        }

        let (callee_ir, sig) = match &callee.kind {
            ExprKind::Ident(name) if self.lookup_local(name).is_none() => {
                if !self.module.defined_funcs.contains(name) {
                    self.module.called_externs.insert(name.clone());
                }
                let sig = self.module.func_sigs.get(name).cloned().unwrap_or(FuncSig {
                    ret: CType::Int,
                    params: Vec::new(),
                    is_variadic: true,
                    is_noreturn: is_known_noreturn(name),
                });
                (format!("@{name}"), sig)
            }
            _ => {
                let fp = self.lower_expr(callee)?;
                let sig = match fp.ty.unqualified() {
                    CType::Pointer { pointee, .. } => match pointee.unqualified() {
                        CType::Function {
                            ret,
                            params,
                            is_variadic,
                        } => {
                            let mut decayed = Vec::with_capacity(params.len());
                            for p in params {
                                decayed.push(self.decay_param_type(&p.ty)?);
                            }
                            FuncSig {
                                ret: (**ret).clone(),
                                params: decayed,
                                is_variadic: *is_variadic,
                                is_noreturn: false,
                            }
                        }
                        _ => FuncSig {
                            ret: CType::Int,
                            params: Vec::new(),
                            is_variadic: true,
                            is_noreturn: false,
                        },
                    },
                    _ => FuncSig {
                        ret: CType::Int,
                        params: Vec::new(),
                        is_variadic: true,
                        is_noreturn: false,
                    },
                };
                (fp.reg, sig)
            }
        };

        let mut arg_strs = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            let v = self.lower_expr(arg)?;
            let target_ty = if let Some(pty) = sig.params.get(idx) {
                pty.clone()
            } else {
                // Default argument promotion for variadic/unprototyped calls
                default_vararg_promote(&v.ty)
            };
            let conv = self.convert_val(v, &target_ty);
            let ll = self.module.llvm_type(&target_ty);
            arg_strs.push(format!("{ll} noundef {}", conv.reg));
        }

        let ret_ty = self.resolve_type(&sig.ret)?;
        let ret_ll = self.module.llvm_type(&ret_ty);
        let fn_type_prefix = if sig.is_variadic {
            let mut ps: Vec<String> = sig
                .params
                .iter()
                .map(|t| self.module.llvm_type(t))
                .collect();
            ps.push("...".to_string());
            format!("{ret_ll} ({})", ps.join(", "))
        } else {
            ret_ll.clone()
        };

        if matches!(ret_ty.unqualified(), CType::Void) {
            self.emit(format!(
                "  call {fn_type_prefix} {callee_ir}({})",
                arg_strs.join(", ")
            ));
            if sig.is_noreturn {
                self.emit("  unreachable".to_string());
            }
            Ok(Val {
                reg: String::new(),
                ty: CType::Void,
                is_i1: false,
            })
        } else {
            let dst = self.fresh_tmp();
            self.emit(format!(
                "  {dst} = call {fn_type_prefix} {callee_ir}({})",
                arg_strs.join(", ")
            ));
            if sig.is_noreturn {
                self.emit("  unreachable".to_string());
            }
            Ok(Val {
                reg: dst,
                ty: ret_ty,
                is_i1: false,
            })
        }
    }

    fn promote_int(&mut self, v: Val) -> Val {
        if v.is_i1 {
            let dst = self.fresh_tmp();
            self.emit(format!("  {dst} = zext i1 {} to i32", v.reg));
            return Val {
                reg: dst,
                ty: CType::Int,
                is_i1: false,
            };
        }
        match v.ty.unqualified() {
            CType::Bool
            | CType::Char
            | CType::SChar
            | CType::UChar
            | CType::Short
            | CType::UShort => self.convert_val(v, &CType::Int),
            _ => v,
        }
    }

    fn convert_val(&mut self, v: Val, target: &CType) -> Val {
        let tgt = self
            .resolve_type(target)
            .unwrap_or_else(|_| target.unqualified().clone());
        let src_ll = if v.is_i1 {
            "i1".to_string()
        } else {
            self.module.llvm_type(&v.ty)
        };
        let tgt_ll = self.module.llvm_type(&tgt);

        // ISO C11 §6.3.1.2: converting any scalar to `_Bool` compares `val != 0`
        // (yielding 0 or 1), never truncating low bits.
        if matches!(tgt.unqualified(), CType::Bool) {
            if v.is_i1 {
                let dst = self.fresh_tmp();
                self.emit(format!("  {dst} = zext i1 {} to i8", v.reg));
                return Val {
                    reg: dst,
                    ty: tgt,
                    is_i1: false,
                };
            }
            if matches!(v.ty.unqualified(), CType::Bool) {
                return Val {
                    reg: v.reg,
                    ty: tgt,
                    is_i1: false,
                };
            }
            let cmp = self.fresh_tmp();
            if matches!(
                v.ty.unqualified(),
                CType::Pointer { .. } | CType::Array { .. } | CType::Function { .. }
            ) {
                self.emit(format!("  {cmp} = icmp ne ptr {}, null", v.reg));
            } else if is_float_type(&v.ty) {
                self.emit(format!("  {cmp} = fcmp une {src_ll} {}, 0.0", v.reg));
            } else {
                self.emit(format!("  {cmp} = icmp ne {src_ll} {}, 0", v.reg));
            }
            let dst = self.fresh_tmp();
            self.emit(format!("  {dst} = zext i1 {cmp} to i8"));
            return Val {
                reg: dst,
                ty: tgt,
                is_i1: false,
            };
        }

        if src_ll == tgt_ll && !v.is_i1 {
            return Val {
                reg: v.reg,
                ty: tgt,
                is_i1: false,
            };
        }

        // Fast-path integer constants
        if let Ok(c) = v.reg.parse::<i128>() {
            if matches!(tgt.unqualified(), CType::Pointer { .. }) {
                let reg = if c == 0 {
                    "null".to_string()
                } else {
                    format!("inttoptr (i64 {c} to ptr)")
                };
                return Val {
                    reg,
                    ty: tgt,
                    is_i1: false,
                };
            }
            if is_int_type(&tgt) {
                return Val {
                    reg: c.to_string(),
                    ty: tgt,
                    is_i1: false,
                };
            }
            if is_float_type(&tgt) {
                return Val {
                    reg: format!("{:.6e}", c as f64),
                    ty: tgt,
                    is_i1: false,
                };
            }
        }

        let dst = self.fresh_tmp();
        if v.is_i1 && is_int_type(&tgt) {
            self.emit(format!("  {dst} = zext i1 {} to {tgt_ll}", v.reg));
            return Val {
                reg: dst,
                ty: tgt,
                is_i1: false,
            };
        }

        let src_ptr = matches!(
            v.ty.unqualified(),
            CType::Pointer { .. } | CType::Array { .. }
        );
        let tgt_ptr = matches!(tgt.unqualified(), CType::Pointer { .. });
        let src_flt = is_float_type(&v.ty);
        let tgt_flt = is_float_type(&tgt);

        if src_ptr && tgt_ptr {
            return Val {
                reg: v.reg,
                ty: tgt,
                is_i1: false,
            };
        } else if src_ptr && is_int_type(&tgt) {
            self.emit(format!("  {dst} = ptrtoint ptr {} to {tgt_ll}", v.reg));
        } else if is_int_type(&v.ty) && tgt_ptr {
            self.emit(format!("  {dst} = inttoptr {src_ll} {} to ptr", v.reg));
        } else if src_flt && tgt_flt {
            let sw = self.module.type_size(&v.ty);
            let tw = self.module.type_size(&tgt);
            let op = if tw > sw { "fpext" } else { "fptrunc" };
            self.emit(format!("  {dst} = {op} {src_ll} {} to {tgt_ll}", v.reg));
        } else if is_int_type(&v.ty) && tgt_flt {
            let op = if is_signed_int(&v.ty) {
                "sitofp"
            } else {
                "uitofp"
            };
            self.emit(format!("  {dst} = {op} {src_ll} {} to {tgt_ll}", v.reg));
        } else if src_flt && is_int_type(&tgt) {
            let op = if is_signed_int(&tgt) {
                "fptosi"
            } else {
                "fptoui"
            };
            self.emit(format!("  {dst} = {op} {src_ll} {} to {tgt_ll}", v.reg));
        } else if is_int_type(&v.ty) && is_int_type(&tgt) {
            let sw = self.module.type_size(&v.ty);
            let tw = self.module.type_size(&tgt);
            if tw > sw {
                let op = if is_signed_int(&v.ty) { "sext" } else { "zext" };
                self.emit(format!("  {dst} = {op} {src_ll} {} to {tgt_ll}", v.reg));
            } else {
                self.emit(format!("  {dst} = trunc {src_ll} {} to {tgt_ll}", v.reg));
            }
        } else {
            return Val {
                reg: v.reg,
                ty: tgt,
                is_i1: false,
            };
        }

        Val {
            reg: dst,
            ty: tgt,
            is_i1: false,
        }
    }

    fn infer_expr_type(&self, expr: &Expr) -> Result<CType, LowerError> {
        self.module
            .infer_expr_type_inner(expr, &self.scopes, false, 0)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

const MAX_TYPE_RESOLVE_DEPTH: usize = 64;

fn lookup_local_in<'a>(
    locals: &'a [BTreeMap<String, LocalVar>],
    name: &str,
) -> Option<&'a LocalVar> {
    for scope in locals.iter().rev() {
        if let Some(v) = scope.get(name) {
            return Some(v);
        }
    }
    None
}

fn decay_rvalue_type(ty: CType) -> CType {
    match ty.unqualified() {
        CType::Array { elem, .. } => CType::Pointer {
            pointee: elem.clone(),
            quals: TypeQuals::default(),
        },
        CType::Function { .. } => CType::Pointer {
            pointee: Box::new(ty.unqualified().clone()),
            quals: TypeQuals::default(),
        },
        _ => ty,
    }
}

fn promote_int_type(ty: CType) -> CType {
    match ty.unqualified() {
        CType::Bool | CType::Char | CType::SChar | CType::UChar | CType::Short | CType::UShort => {
            CType::Int
        }
        _ => ty,
    }
}

fn align_up(offset: u64, align: u64) -> u64 {
    let a = align.max(1);
    (offset.saturating_add(a - 1)) / a * a
}

fn is_char_type(ty: &CType) -> bool {
    matches!(ty.unqualified(), CType::Char | CType::SChar | CType::UChar)
}

fn is_float_type(ty: &CType) -> bool {
    matches!(
        ty.unqualified(),
        CType::Float | CType::Double | CType::LongDouble
    )
}

fn is_int_type(ty: &CType) -> bool {
    matches!(
        ty.unqualified(),
        CType::Bool
            | CType::Char
            | CType::SChar
            | CType::UChar
            | CType::Short
            | CType::UShort
            | CType::Int
            | CType::UInt
            | CType::Long
            | CType::ULong
            | CType::LongLong
            | CType::ULongLong
            | CType::Int128
            | CType::UInt128
            | CType::Enum(_)
    )
}

fn is_signed_int(ty: &CType) -> bool {
    matches!(
        ty.unqualified(),
        CType::Char
            | CType::SChar
            | CType::Short
            | CType::Int
            | CType::Long
            | CType::LongLong
            | CType::Int128
            | CType::Enum(_)
    )
}

fn is_cmp_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

fn is_assign_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Assign
            | BinaryOp::AddAssign
            | BinaryOp::SubAssign
            | BinaryOp::MulAssign
            | BinaryOp::DivAssign
            | BinaryOp::RemAssign
            | BinaryOp::ShlAssign
            | BinaryOp::ShrAssign
            | BinaryOp::BitAndAssign
            | BinaryOp::BitXorAssign
            | BinaryOp::BitOrAssign
    )
}

fn compound_to_binary(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::AddAssign => BinaryOp::Add,
        BinaryOp::SubAssign => BinaryOp::Sub,
        BinaryOp::MulAssign => BinaryOp::Mul,
        BinaryOp::DivAssign => BinaryOp::Div,
        BinaryOp::RemAssign => BinaryOp::Rem,
        BinaryOp::ShlAssign => BinaryOp::Shl,
        BinaryOp::ShrAssign => BinaryOp::Shr,
        BinaryOp::BitAndAssign => BinaryOp::BitAnd,
        BinaryOp::BitXorAssign => BinaryOp::BitXor,
        BinaryOp::BitOrAssign => BinaryOp::BitOr,
        other => other,
    }
}

fn usual_arith_type(a: &CType, b: &CType) -> CType {
    let ua = a.unqualified();
    let ub = b.unqualified();
    if matches!(ua, CType::LongDouble) || matches!(ub, CType::LongDouble) {
        return CType::LongDouble;
    }
    if matches!(ua, CType::Double) || matches!(ub, CType::Double) {
        return CType::Double;
    }
    if matches!(ua, CType::Float) || matches!(ub, CType::Float) {
        return CType::Float;
    }
    if matches!(ua, CType::UInt128) || matches!(ub, CType::UInt128) {
        return CType::UInt128;
    }
    if matches!(ua, CType::Int128) || matches!(ub, CType::Int128) {
        return CType::Int128;
    }
    if matches!(ua, CType::ULongLong | CType::ULong)
        || matches!(ub, CType::ULongLong | CType::ULong)
    {
        return CType::ULong;
    }
    if matches!(ua, CType::LongLong | CType::Long) || matches!(ub, CType::LongLong | CType::Long) {
        return CType::Long;
    }
    if matches!(ua, CType::UInt) || matches!(ub, CType::UInt) {
        return CType::UInt;
    }
    CType::Int
}

fn default_vararg_promote(ty: &CType) -> CType {
    match ty.unqualified() {
        CType::Bool | CType::Char | CType::SChar | CType::UChar | CType::Short | CType::UShort => {
            CType::Int
        }
        CType::Float => CType::Double,
        other => other.clone(),
    }
}

fn is_known_noreturn(name: &str) -> bool {
    matches!(
        name,
        "exit" | "_Exit" | "abort" | "__assert_fail" | "pthread_exit" | "longjmp" | "_exit"
    )
}

fn body_has_early_return(body: &Stmt) -> bool {
    let Stmt::Compound { items, .. } = body else {
        return false;
    };
    let mut total_returns = 0usize;
    for (idx, item) in items.iter().enumerate() {
        let is_last = idx + 1 == items.len();
        if let BlockItem::Stmt(s) = item {
            if is_last && matches!(s, Stmt::Return { .. }) {
                total_returns += 1;
            } else {
                let nested = count_returns(s);
                if nested > 0 {
                    return true;
                }
            }
        }
    }
    total_returns > 1
}

fn count_returns(stmt: &Stmt) -> usize {
    match stmt {
        Stmt::Return { .. } => 1,
        Stmt::Compound { items, .. } => items
            .iter()
            .map(|it| match it {
                BlockItem::Stmt(s) => count_returns(s),
                _ => 0,
            })
            .sum(),
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => count_returns(then_branch) + else_branch.as_deref().map(count_returns).unwrap_or(0),
        Stmt::While { body, .. }
        | Stmt::DoWhile { body, .. }
        | Stmt::For { body, .. }
        | Stmt::Switch { body, .. } => count_returns(body),
        Stmt::Case { stmt, .. } | Stmt::Default { stmt, .. } | Stmt::Label { stmt, .. } => {
            count_returns(stmt)
        }
        _ => 0,
    }
}

fn is_all_zero_init_list(items: &[InitializerItem]) -> bool {
    if items.is_empty() {
        return true;
    }
    items.iter().all(|it| match &it.init {
        Initializer::Expr(Expr {
            kind: ExprKind::IntLit { value: 0, .. } | ExprKind::CharLit(0),
            ..
        }) => true,
        Initializer::List(sub) => is_all_zero_init_list(sub),
        _ => false,
    })
}

fn is_all_const_init_list_with_locals(
    items: &[InitializerItem],
    module: &ModuleLowerer,
    locals: &[BTreeMap<String, LocalVar>],
) -> Result<bool, LowerError> {
    for it in items {
        if !it.designators.is_empty() {
            return Ok(false);
        }
        match &it.init {
            Initializer::Expr(e) => {
                let is_const_int = module.eval_const_i64_with_locals(e, locals)?.is_some();
                if !is_const_int
                    && !matches!(e.kind, ExprKind::FloatLit { .. } | ExprKind::StrLit { .. })
                {
                    return Ok(false);
                }
            }
            Initializer::List(sub) => {
                if !is_all_const_init_list_with_locals(sub, module, locals)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn escape_llvm_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\' {
            s.push(b as char);
        } else {
            s.push_str(&format!("\\{b:02X}"));
        }
    }
    s
}
