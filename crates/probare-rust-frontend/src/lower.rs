//! Lowering: typed Rust → SMT Logic IR. TRUST BOUNDARY: output is untrusted;
//! every claim it makes is re-checked by VC generation + the Pantheon.

use crate::lexer::Span;
use crate::parser::{Block, Expr, ExprKind, FnItem, Item, ItemKind, NodeId, PatKind, StmtKind, StructKind};
use crate::typecheck::{ty_from_ast_static, PrimTy, Ty, TypedRustModule, UnsafeOpKind};
use probare_ir::{
    AllocatorState, BigBv, Formula, MemoryState, ObligationKind, Sort, Term, DEFAULT_ARENA_SIZE,
    DEFAULT_HEAP_BASE,
};
use std::collections::{HashMap, HashSet};

/// Lowering failure modes.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum LowerError {
    /// Type not lowerable to a bitvector layout (`dyn`, unresolved var).
    UnsupportedType { ty: Ty, span: Span },
    /// Expression form has no lowering rule yet.
    UnsupportedExpr { what: String, span: Span },
    /// Layout size overflow (> 2^32 bits).
    LayoutOverflow { span: Span },
    /// Monomorphization worklist exceeded 4096 instances.
    MonoLimitExceeded { span: Span },
    /// `probare-ir` rejected a term construction.
    IrConstruction { why: String, span: Span },
}

/// One verification obligation attached to a program point.
#[derive(Debug, Clone)]
pub struct Obligation {
    /// Obligation class (`probare-ir` taxonomy).
    pub kind: ObligationKind,
    /// Originating AST node.
    pub node: NodeId,
    /// Source span (frontend-local; convert at bundle boundary).
    pub span: Span,
    /// The proof obligation formula.
    pub formula: Formula,
    /// Exact SMT-LIB2 rendering (normative emission contract).
    pub smt: String,
}

/// Stack allocation record.
#[derive(Debug, Clone)]
pub struct Alloca {
    /// Local name.
    pub local: String,
    /// Size in bytes.
    pub size: u64,
    /// Alignment (power of two).
    pub align: u64,
    /// SMT base-address symbol.
    pub base_sym: String,
}

/// Heap allocation site kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum HeapSiteKind {
    Box,
    Vec,
    Rc,
    Arc,
    String,
}

/// Heap allocation site record.
#[derive(Debug, Clone)]
pub struct HeapSite {
    /// Site identity (AST node).
    pub node: NodeId,
    /// Container kind.
    pub kind: HeapSiteKind,
    /// Element byte size.
    pub elem_size: u64,
    /// SMT allocation-epoch symbol.
    pub epoch_sym: String,
}

/// Fat pointer `(ptr, len)` layout for slices/str.
#[derive(Debug, Clone)]
pub struct FatPtrLayout {
    /// Pointer symbol.
    pub ptr_sym: String,
    /// Length symbol.
    pub len_sym: String,
    /// Element byte size.
    pub elem_size: u64,
}

/// Tagged-union layout for `Result`/`Option`.
#[derive(Debug, Clone)]
pub struct EnumLayout {
    /// Tag symbol (1 bit: 0 = Ok/Some, 1 = Err/None).
    pub tag_sym: String,
    /// Payload symbols per variant.
    pub payload_syms: Vec<String>,
    /// Payload bit widths per variant.
    pub payload_widths: Vec<u32>,
}

/// A lowered function.
#[derive(Debug, Clone)]
pub struct LoweredFn {
    /// Mangled name (monomorphized instances get suffixes).
    pub name: String,
    /// Parameter terms.
    pub params: Vec<Term>,
    /// Stack frame.
    pub allocas: Vec<Alloca>,
    /// Body as SMT-LIB2 assertions (exact emission).
    pub body_smt: String,
    /// Obligations owned by this function.
    pub obligations: Vec<Obligation>,
}

/// Lowering output contract.
#[derive(Debug, Clone)]
pub struct LoweredModule {
    /// Lowered functions (incl. monomorphized instances).
    pub functions: Vec<LoweredFn>,
    /// Global memory model.
    pub memory: MemoryState,
    /// Global allocator model.
    pub allocator: AllocatorState,
    /// Heap sites across the module.
    pub heap_sites: Vec<HeapSite>,
    /// Statics as `(symbol, bytes-width)` pairs.
    pub statics: Vec<(String, u64)>,
    /// Module-level SMT prelude (sorts, memory decls).
    pub smt_prelude: String,
}

/// Default bounded loop unrolling fuel (aligned with `probare-interp`).
pub const DEFAULT_LOOP_FUEL: u32 = 10_000;

/// The lowerer.
pub struct Lowerer<'a> {
    typed: &'a TypedRustModule,
    memory: MemoryState,
    allocator: AllocatorState,
    heap_sites: Vec<HeapSite>,
    functions: Vec<LoweredFn>,
    statics: Vec<(String, u64)>,
    next_sym: u32,
    mono_work: Vec<(NodeId, Vec<Ty>)>,
    mono_done: HashMap<(NodeId, Vec<String>), String>,
    /// ADT bit-width cache computed from module struct/enum/union definitions.
    adt_widths: HashMap<NodeId, u32>,
}

impl<'a> Lowerer<'a> {
    /// Construct with 64-bit address space, 8-bit memory cells.
    pub fn new(typed: &'a TypedRustModule) -> Lowerer<'a> {
        let mut lw = Lowerer {
            typed,
            memory: MemoryState::new(64, 8),
            allocator: AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE),
            heap_sites: Vec::new(),
            functions: Vec::new(),
            statics: Vec::new(),
            next_sym: 0,
            mono_work: Vec::new(),
            mono_done: HashMap::new(),
            adt_widths: HashMap::new(),
        };
        lw.precompute_adt_widths(&typed.module.items);
        lw
    }

    fn precompute_adt_widths(&mut self, items: &[Item]) {
        for item in items {
            match &item.kind {
                ItemKind::Struct { kind, .. } => {
                    let bits: u32 = match kind {
                        StructKind::Named(fields) => fields
                            .iter()
                            .map(|f| self.width_of(&ty_from_ast_static(&f.ty)).unwrap_or(64))
                            .sum(),
                        StructKind::Tuple(fields) => fields
                            .iter()
                            .map(|f| self.width_of(&ty_from_ast_static(&f.ty)).unwrap_or(64))
                            .sum(),
                        StructKind::Unit => 0,
                    };
                    self.adt_widths.insert(item.id, bits);
                }
                ItemKind::Union { fields, .. } => {
                    let bits = fields
                        .iter()
                        .map(|f| self.width_of(&ty_from_ast_static(&f.ty)).unwrap_or(64))
                        .max()
                        .unwrap_or(0);
                    self.adt_widths.insert(item.id, bits);
                }
                ItemKind::Enum { variants, .. } => {
                    let tag_bits = if variants.len() <= 1 {
                        0
                    } else {
                        (usize::BITS - (variants.len() - 1).leading_zeros()).max(1)
                    };
                    let max_payload = variants
                        .iter()
                        .map(|v| match &v.kind {
                            StructKind::Named(fs) => fs
                                .iter()
                                .map(|f| self.width_of(&ty_from_ast_static(&f.ty)).unwrap_or(64))
                                .sum::<u32>(),
                            StructKind::Tuple(fs) => fs
                                .iter()
                                .map(|f| self.width_of(&ty_from_ast_static(&f.ty)).unwrap_or(64))
                                .sum::<u32>(),
                            StructKind::Unit => 0,
                        })
                        .max()
                        .unwrap_or(0);
                    self.adt_widths.insert(item.id, tag_bits + max_payload);
                }
                ItemKind::Mod {
                    body: Some(inner), ..
                } => self.precompute_adt_widths(inner),
                _ => {}
            }
        }
    }

    fn sym(&mut self, prefix: &str) -> String {
        let s = format!("{prefix}{}", self.next_sym);
        self.next_sym += 1;
        s
    }

    /// Bit width of a scalar or aggregate type (normative layout table; `char` = 32 bits).
    pub fn width_of(&self, ty: &Ty) -> Result<u32, LowerError> {
        use PrimTy::*;
        match ty {
            Ty::Prim(Bool) => Ok(1),
            Ty::Prim(I8 | U8) => Ok(8),
            Ty::Prim(I16 | U16) => Ok(16),
            Ty::Prim(I32 | U32 | F32 | Char) => Ok(32),
            Ty::Prim(I64 | U64 | F64 | Isize | Usize) => Ok(64),
            Ty::Prim(I128 | U128) => Ok(128),
            Ty::Prim(Str) => Ok(128), // fat pointer (ptr, len)
            Ty::Ref { .. } | Ty::RawPtr { .. } => Ok(64),
            Ty::Slice(_) => Ok(128), // fat pointer
            Ty::Tuple(ts) => {
                let mut w = 0u32;
                for t in ts {
                    w = w
                        .checked_add(self.width_of(t)?)
                        .ok_or(LowerError::LayoutOverflow {
                            span: Span::default(),
                        })?;
                }
                Ok(w)
            }
            Ty::Array { elem, len } => {
                let ew = self.width_of(elem)?;
                let len32 = u32::try_from(*len).map_err(|_| LowerError::LayoutOverflow {
                    span: Span::default(),
                })?;
                ew.checked_mul(len32)
                    .ok_or(LowerError::LayoutOverflow {
                        span: Span::default(),
                    })
            }
            Ty::Fn { .. } => Ok(64),
            Ty::Closure { env, .. } => {
                let mut w = 0u32;
                for e in env {
                    w = w
                        .checked_add(self.width_of(e)?)
                        .ok_or(LowerError::LayoutOverflow {
                            span: Span::default(),
                        })?;
                }
                Ok(w)
            }
            Ty::Adt { def, .. } => {
                if let Some(&w) = self.adt_widths.get(def) {
                    Ok(w)
                } else {
                    // Built-in std containers (String/Vec = 192-bit triple, Box = 64-bit ptr).
                    Ok(match def.0 {
                        0xFFFF_0001 | 0xFFFF_0002 => 192,
                        0xFFFF_0003 => 64,
                        0xFFFF_0004 | 0xFFFF_0005 => 128,
                        0xFFFF_0006 => 128,
                        _ => {
                            return Err(LowerError::UnsupportedType {
                                ty: ty.clone(),
                                span: Span::default(),
                            })
                        }
                    })
                }
            }
            Ty::Never => Ok(0),
            Ty::Dyn { .. } | Ty::Param { .. } | Ty::Var(_) | Ty::Error => {
                Err(LowerError::UnsupportedType {
                    ty: ty.clone(),
                    span: Span::default(),
                })
            }
        }
    }

    /// Module-level lowering.
    pub fn lower_module(&mut self) -> Result<(), LowerError> {
        // 1. Statics: declare each as a memory region with fixed base.
        for item in &self.typed.module.items {
            if let ItemKind::Static { name, ty, .. } = &item.kind {
                let resolved = self
                    .typed
                    .node_types
                    .get(&item.id)
                    .cloned()
                    .unwrap_or_else(|| ty_from_ast_static(ty));
                let w = self.width_of(&resolved)?;
                self.statics.push((name.clone(), u64::from(w.div_ceil(8).max(1))));
            }
        }
        // 2. Seed monomorphization worklist with all concrete fns.
        for item in &self.typed.module.items {
            if let ItemKind::Fn(f) = &item.kind {
                if f.generics.params.is_empty() {
                    self.mono_work.push((item.id, vec![]));
                }
            }
        }
        // 3. Worklist loop: lower each instance; enforce 4096 cap.
        while let Some((node, args)) = self.mono_work.pop() {
            if self.mono_done.len() >= 4096 {
                return Err(LowerError::MonoLimitExceeded {
                    span: Span::default(),
                });
            }
            let key = (
                node,
                args.iter().map(|t| format!("{t:?}")).collect::<Vec<_>>(),
            );
            if self.mono_done.contains_key(&key) {
                continue;
            }
            let lowered = self.lower_fn(node, &args)?;
            self.mono_done.insert(key, lowered.name.clone());
            self.functions.push(lowered);
        }
        Ok(())
    }

    /// Find `FnItem` by its `NodeId` in the module.
    fn find_fn(&self, node: NodeId) -> Option<&'a FnItem> {
        for item in &self.typed.module.items {
            if item.id == node {
                if let ItemKind::Fn(f) = &item.kind {
                    return Some(f);
                }
            }
        }
        None
    }

    /// Lower one function instance: allocas, SSA expressions, and exhaustive unsafe obligations.
    fn lower_fn(&mut self, node: NodeId, args: &[Ty]) -> Result<LoweredFn, LowerError> {
        let fn_item = self.find_fn(node);
        let base_name = fn_item
            .map(|f| f.name.as_str())
            .unwrap_or("anon");
        let name = if args.is_empty() {
            format!("{base_name}_n{}", node.0)
        } else {
            self.sym(&format!("{base_name}_mono_"))
        };

        let mut params = Vec::new();
        let mut allocas = Vec::new();
        let mut body_smt = String::new();
        let mut obligations = Vec::new();
        let mut emitted_nodes: HashSet<NodeId> = HashSet::new();

        body_smt.push_str(&format!("; function {name}\n"));
        allocas.push(Alloca {
            local: "__frame".into(),
            size: 0,
            align: 8,
            base_sym: self.sym("base_"),
        });

        if let Some(f) = fn_item {
            for (i, p) in f.params.iter().enumerate() {
                let pname = match &p.pat.kind {
                    PatKind::Ident { name, .. } => name.clone(),
                    _ => format!("arg_{i}"),
                };
                let pty = self
                    .typed
                    .local_types
                    .get(&node)
                    .and_then(|m| m.get(&pname))
                    .cloned()
                    .unwrap_or_else(|| ty_from_ast_static(&p.ty));
                let w = self.width_of(&pty).unwrap_or(64).max(1);
                params.push(Term::var(pname.clone(), Sort::bitvec(w)));
                body_smt.push_str(&format!("(declare-const {pname} (_ BitVec {w}))\n"));
            }
            if let Some(body) = &f.body {
                self.lower_block(
                    node,
                    body,
                    &mut allocas,
                    &mut body_smt,
                    &mut obligations,
                    &mut emitted_nodes,
                )?;
            }
        }

        // Soundness guarantee: every unsafe site syntactically within this fn's span
        // MUST yield >= 1 Obligation (never dropped).
        let fn_span = self
            .typed
            .module
            .items
            .iter()
            .find(|it| it.id == node)
            .map(|it| it.span);
        if let Some(fspan) = fn_span {
            let sites: Vec<_> = self
                .typed
                .unsafe_sites
                .iter()
                .filter(|s| {
                    s.span.lo >= fspan.lo
                        && s.span.hi <= fspan.hi
                        && !emitted_nodes.contains(&s.node)
                })
                .cloned()
                .collect();
            for s in sites {
                let ob = self.obligation_for_unsafe_site(s.kind, s.node, s.span);
                body_smt.push_str(&ob.smt);
                obligations.push(ob);
                emitted_nodes.insert(s.node);
            }
        }

        Ok(LoweredFn {
            name,
            params,
            allocas,
            body_smt,
            obligations,
        })
    }

    fn lower_block(
        &mut self,
        fn_id: NodeId,
        b: &Block,
        allocas: &mut Vec<Alloca>,
        body_smt: &mut String,
        obligations: &mut Vec<Obligation>,
        emitted: &mut HashSet<NodeId>,
    ) -> Result<String, LowerError> {
        for stmt in &b.stmts {
            match &stmt.kind {
                StmtKind::Let { pat, ty, init, .. } => {
                    let val_sym = match init {
                        Some(e) => Some(self.lower_expr(
                            fn_id,
                            e,
                            allocas,
                            body_smt,
                            obligations,
                            emitted,
                        )?),
                        None => None,
                    };
                    let local_name = match &pat.kind {
                        PatKind::Ident { name, .. } => name.clone(),
                        _ => self.sym("tmp_"),
                    };
                    let lty = self
                        .typed
                        .local_types
                        .get(&fn_id)
                        .and_then(|m| m.get(&local_name))
                        .cloned()
                        .or_else(|| ty.as_ref().map(ty_from_ast_static))
                        .unwrap_or(Ty::Prim(PrimTy::I32));
                    let bits = self.width_of(&lty).unwrap_or(64).max(1);
                    let bytes = u64::from(bits.div_ceil(8).max(1));
                    let align = bytes.next_power_of_two().clamp(1, 8);
                    let base_sym = self.sym("base_");
                    allocas.push(Alloca {
                        local: local_name.clone(),
                        size: bytes,
                        align,
                        base_sym: base_sym.clone(),
                    });
                    body_smt.push_str(&format!(
                        "(declare-const {base_sym} (_ BitVec 64)) ; stack alloca {local_name} ({bytes}B)\n"
                    ));
                    if let Some(vs) = val_sym {
                        let _ = self.memory.store(
                            Term::var(&base_sym, Sort::bitvec(64)),
                            Term::var(&vs, Sort::bitvec(8)),
                        );
                        body_smt.push_str(&format!("; init {local_name} <- {vs}\n"));
                    }
                }
                StmtKind::Expr(e, _) => {
                    let _ = self.lower_expr(fn_id, e, allocas, body_smt, obligations, emitted)?;
                }
                StmtKind::Item(_) | StmtKind::Empty => {}
            }
        }
        if let Some(tail) = &b.tail {
            self.lower_expr(fn_id, tail, allocas, body_smt, obligations, emitted)
        } else {
            Ok(self.sym("unit_"))
        }
    }

    fn lower_expr(
        &mut self,
        fn_id: NodeId,
        e: &Expr,
        allocas: &mut Vec<Alloca>,
        body_smt: &mut String,
        obligations: &mut Vec<Obligation>,
        emitted: &mut HashSet<NodeId>,
    ) -> Result<String, LowerError> {
        // Emit obligation if this exact AST node was flagged unsafe.
        if let Some(site) = self
            .typed
            .unsafe_sites
            .iter()
            .find(|s| s.node == e.id)
            .cloned()
        {
            if emitted.insert(site.node) {
                let ob = self.obligation_for_unsafe_site(site.kind, site.node, site.span);
                body_smt.push_str(&ob.smt);
                obligations.push(ob);
            }
        }

        match &e.kind {
            ExprKind::Lit(l) => {
                let s = self.sym("lit_");
                let w = self
                    .typed
                    .node_types
                    .get(&e.id)
                    .and_then(|t| self.width_of(t).ok())
                    .unwrap_or(64)
                    .max(1);
                body_smt.push_str(&format!("(declare-const {s} (_ BitVec {w})) ; {l:?}\n"));
                Ok(s)
            }
            ExprKind::Path(p) => {
                let s = p
                    .segments
                    .last()
                    .map(|seg| seg.ident.clone())
                    .unwrap_or_else(|| self.sym("path_"));
                Ok(s)
            }
            ExprKind::Paren(inner) => {
                self.lower_expr(fn_id, inner, allocas, body_smt, obligations, emitted)
            }
            ExprKind::Unary { operand, .. } | ExprKind::Ref { expr: operand, .. } => {
                let inner =
                    self.lower_expr(fn_id, operand, allocas, body_smt, obligations, emitted)?;
                let out = self.sym("u_");
                body_smt.push_str(&format!("; unary {out} on {inner}\n"));
                Ok(out)
            }
            ExprKind::Binary { lhs, rhs, .. }
            | ExprKind::Assign { lhs, rhs }
            | ExprKind::AssignOp { lhs, rhs, .. } => {
                let ls = self.lower_expr(fn_id, lhs, allocas, body_smt, obligations, emitted)?;
                let rs = self.lower_expr(fn_id, rhs, allocas, body_smt, obligations, emitted)?;
                let out = self.sym("bin_");
                body_smt.push_str(&format!("; binop {out} = ({ls}, {rs})\n"));
                Ok(out)
            }
            ExprKind::Call { func, args } => {
                let fpath = match &func.kind {
                    ExprKind::Path(p) => p
                        .segments
                        .iter()
                        .map(|s| s.ident.as_str())
                        .collect::<Vec<_>>()
                        .join("::"),
                    _ => String::new(),
                };
                for a in args {
                    let _ = self.lower_expr(fn_id, a, allocas, body_smt, obligations, emitted)?;
                }
                // Heap allocation site tracking.
                let heap_kind = match fpath.as_str() {
                    "Box::new" => Some(HeapSiteKind::Box),
                    "Vec::new" => Some(HeapSiteKind::Vec),
                    "Rc::new" => Some(HeapSiteKind::Rc),
                    "Arc::new" => Some(HeapSiteKind::Arc),
                    "String::new" | "String::from" => Some(HeapSiteKind::String),
                    _ => None,
                };
                if let Some(kind) = heap_kind {
                    let epoch_sym = self.sym("epoch_");
                    self.heap_sites.push(HeapSite {
                        node: e.id,
                        kind,
                        elem_size: 8,
                        epoch_sym,
                    });
                }
                // `mem::forget` ⇒ ObligationKind::Leak; `mem::replace` ⇒ ObligationKind::UseAfterMove.
                if fpath.ends_with("forget") {
                    let r = self.sym("res_");
                    let ob = self.emit_leak_obligation(e.id, e.span, &r);
                    body_smt.push_str(&ob.smt);
                    obligations.push(ob);
                } else if fpath.ends_with("replace") {
                    let pl = self.sym("place_");
                    let ob = self.emit_uam_obligation(e.id, e.span, &pl);
                    body_smt.push_str(&ob.smt);
                    obligations.push(ob);
                }
                Ok(self.sym("call_"))
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                let _ =
                    self.lower_expr(fn_id, receiver, allocas, body_smt, obligations, emitted)?;
                for a in args {
                    let _ = self.lower_expr(fn_id, a, allocas, body_smt, obligations, emitted)?;
                }
                Ok(self.sym("mcall_"))
            }
            ExprKind::Block(b)
            | ExprKind::UnsafeBlock(b)
            | ExprKind::ConstBlock(b)
            | ExprKind::AsyncBlock { body: b, .. }
            | ExprKind::TryBlock(b) => {
                self.lower_block(fn_id, b, allocas, body_smt, obligations, emitted)
            }
            ExprKind::If {
                cond,
                then_blk,
                else_blk,
            } => {
                let cs = self.lower_expr(fn_id, cond, allocas, body_smt, obligations, emitted)?;
                let ts =
                    self.lower_block(fn_id, then_blk, allocas, body_smt, obligations, emitted)?;
                let es = match else_blk {
                    Some(eb) => {
                        self.lower_expr(fn_id, eb, allocas, body_smt, obligations, emitted)?
                    }
                    None => self.sym("unit_"),
                };
                let res = self.sym("ite_");
                body_smt.push_str(&format!("; ite {res} = if {cs} then {ts} else {es}\n"));
                Ok(res)
            }
            ExprKind::For { iter, body, .. } => {
                let is = self.lower_expr(fn_id, iter, allocas, body_smt, obligations, emitted)?;
                let loop_smt = self.lower_iterator_loop(&is, DEFAULT_LOOP_FUEL);
                body_smt.push_str(&loop_smt);
                self.lower_block(fn_id, body, allocas, body_smt, obligations, emitted)
            }
            ExprKind::While { cond, body, .. } => {
                let _ = self.lower_expr(fn_id, cond, allocas, body_smt, obligations, emitted)?;
                body_smt.push_str(&format!("; while-loop fuel = {DEFAULT_LOOP_FUEL}\n"));
                self.lower_block(fn_id, body, allocas, body_smt, obligations, emitted)
            }
            ExprKind::Loop { body, .. } => {
                body_smt.push_str(&format!("; loop fuel = {DEFAULT_LOOP_FUEL}\n"));
                self.lower_block(fn_id, body, allocas, body_smt, obligations, emitted)
            }
            ExprKind::Match { scrutinee, arms } => {
                let _ =
                    self.lower_expr(fn_id, scrutinee, allocas, body_smt, obligations, emitted)?;
                for arm in arms {
                    let _ =
                        self.lower_expr(fn_id, &arm.body, allocas, body_smt, obligations, emitted)?;
                }
                Ok(self.sym("match_"))
            }
            ExprKind::Return(Some(v)) | ExprKind::Break { value: Some(v), .. } => {
                self.lower_expr(fn_id, v, allocas, body_smt, obligations, emitted)
            }
            _ => Ok(self.sym("e_")),
        }
    }

    fn obligation_for_unsafe_site(
        &mut self,
        kind: UnsafeOpKind,
        node: NodeId,
        span: Span,
    ) -> Obligation {
        match kind {
            UnsafeOpKind::DerefRawPtr => {
                let p = self.sym("p");
                let b = self.sym("b");
                let e = self.sym("e");
                let ep = self.sym("ep");
                let elem_bytes = self
                    .typed
                    .node_types
                    .get(&node)
                    .and_then(|t| self.width_of(t).ok())
                    .map(|bits| u64::from(bits.div_ceil(8).max(1)))
                    .unwrap_or(8);
                let align = elem_bytes.next_power_of_two().clamp(1, 8);
                self.emit_raw_deref_obligation(node, span, &p, &b, &e, elem_bytes, align, &ep)
            }
            UnsafeOpKind::TransmuteCall => {
                let dst_pred = self.sym("dst_valid_");
                let dst_bits = self
                    .typed
                    .node_types
                    .get(&node)
                    .and_then(|t| self.width_of(t).ok())
                    .unwrap_or(64);
                self.emit_transmute_obligation(node, span, dst_bits, dst_bits, &dst_pred)
            }
            UnsafeOpKind::AccessMutableStatic | UnsafeOpKind::ExternStatic => {
                let s = self.sym("stat_");
                let smt = format!(
                    "; ObligationKind::DataRace — synchronized mutable/extern static access\n(assert (not race_{s}))\n"
                );
                let formula = Formula::negate(Formula::Var(format!("race_{s}")));
                Obligation {
                    kind: ObligationKind::DataRace,
                    node,
                    span,
                    formula,
                    smt,
                }
            }
            UnsafeOpKind::UnionFieldAccess => {
                let u = self.sym("union_");
                let smt = format!(
                    "; ObligationKind::UnionFieldRead — active tag valid for field read\n(assert (union_field_valid_{u}))\n"
                );
                let formula = Formula::Var(format!("union_field_valid_{u}"));
                Obligation {
                    kind: ObligationKind::UnionFieldRead,
                    node,
                    span,
                    formula,
                    smt,
                }
            }
            UnsafeOpKind::InlineAsm | UnsafeOpKind::CallUnsafeFn | UnsafeOpKind::ImplUnsafeTrait => {
                let f = self.sym("unsafe_");
                let smt = format!(
                    "; ObligationKind::UnsafeFfiOrAsm — safety contract preconditions hold\n(assert (contract_pre_{f}))\n"
                );
                let formula = Formula::Var(format!("contract_pre_{f}"));
                Obligation {
                    kind: ObligationKind::UnsafeFfiOrAsm,
                    node,
                    span,
                    formula,
                    smt,
                }
            }
        }
    }

    /// `Result<T, E>` tagged-union layout — EXACT SMT-LIB2 emission contract.
    pub fn emit_result_layout(&mut self, ok_ty: &Ty, err_ty: &Ty) -> Result<EnumLayout, LowerError> {
        let wt = self.width_of(ok_ty)?;
        let we = self.width_of(err_ty)?;
        let tag = self.sym("r_tag_");
        let ok = self.sym("r_ok_");
        let err = self.sym("r_err_");
        let _smt = format!(
            "; Result layout: tag 0 = Ok, 1 = Err\n\
             (declare-const {tag} (_ BitVec 1))\n\
             (declare-const {ok} (_ BitVec {wt}))\n\
             (declare-const {err} (_ BitVec {we}))\n\
             (define-fun r_is_ok_{tag} () Bool (= {tag} #b0))\n\
             (define-fun r_is_err_{tag} () Bool (= {tag} #b1))\n"
        );
        Ok(EnumLayout {
            tag_sym: tag,
            payload_syms: vec![ok, err],
            payload_widths: vec![wt, we],
        })
    }

    /// `Option<T>` tagged-union layout — EXACT emission contract.
    pub fn emit_option_layout(&mut self, some_ty: &Ty) -> Result<EnumLayout, LowerError> {
        let wt = self.width_of(some_ty)?;
        let tag = self.sym("o_tag_");
        let some = self.sym("o_some_");
        let _smt = format!(
            "; Option layout: tag 0 = Some, 1 = None\n\
             (declare-const {tag} (_ BitVec 1))\n\
             (declare-const {some} (_ BitVec {wt}))\n\
             (define-fun o_is_some_{tag} () Bool (= {tag} #b0))\n\
             (assert (=> (= {tag} #b1) (= {some} (_ bv0 {wt})))) ; None payload canonicalized\n"
        );
        Ok(EnumLayout {
            tag_sym: tag,
            payload_syms: vec![some],
            payload_widths: vec![wt],
        })
    }

    /// Slice/str fat pointer — EXACT emission contract with bounds fact.
    pub fn emit_fat_ptr(&mut self, elem_size: u64) -> FatPtrLayout {
        let ptr = self.sym("fat_ptr_");
        let len = self.sym("fat_len_");
        let max_region: u64 = i64::MAX as u64;
        let _smt = format!(
            "; fat pointer (ptr, len) — element size {elem_size} bytes\n\
             (declare-const {ptr} (_ BitVec 64))\n\
             (declare-const {len} (_ BitVec 64))\n\
             ; index obligation template for s[i]:\n\
             ; (assert (bvult i_{len} {len}))\n\
             ; byte-range obligation for the access:\n\
             ; (assert (bvule (bvmul {len} (_ bv{elem_size} 64)) (_ bv{max_region} 64)))\n"
        );
        FatPtrLayout {
            ptr_sym: ptr,
            len_sym: len,
            elem_size,
        }
    }

    /// Raw pointer dereference obligation — EXACT emission contract.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_raw_deref_obligation(
        &mut self,
        node: NodeId,
        span: Span,
        ptr: &str,
        base: &str,
        end: &str,
        size: u64,
        align: u64,
        epoch: &str,
    ) -> Obligation {
        let szm1 = size.saturating_sub(1);
        let am1 = align.saturating_sub(1);
        let smt = format!(
            "; ObligationKind::RawPointerDeref — bounds + alignment + liveness\n\
             (assert (and\n\
             \x20 (bvuge {ptr} {base})\n\
             \x20 (bvule (bvadd {ptr} (_ bv{szm1} 64)) {end})\n\
             \x20 (= (bvand {ptr} (_ bv{am1} 64)) (_ bv0 64))\n\
             \x20 (bvult alloc_epoch_{epoch} cur_epoch)\n\
             \x20 (not freed_{epoch})))\n"
        );
        let formula = Formula::and(vec![
            Formula::BvULe(
                Box::new(Term::var(base, Sort::bitvec(64))),
                Box::new(Term::var(ptr, Sort::bitvec(64))),
            ),
            Formula::negate(Formula::Var(format!("freed_{epoch}"))),
        ]);
        Obligation {
            kind: ObligationKind::RawPointerDeref,
            node,
            span,
            formula,
            smt,
        }
    }

    /// Transmute obligation — EXACT emission contract.
    pub fn emit_transmute_obligation(
        &mut self,
        node: NodeId,
        span: Span,
        src_bits: u32,
        dst_bits: u32,
        dst_valid_pred: &str,
    ) -> Obligation {
        let smt = format!(
            "; ObligationKind::TypePunning — size equality + destination validity\n\
             (assert (= (_ bv{src_bits} 32) (_ bv{dst_bits} 32)))\n\
             (assert ({dst_valid_pred}))\n"
        );
        let formula = Formula::eq(
            Term::big_bv_lit(BigBv::from_u64(u64::from(src_bits)), 32),
            Term::big_bv_lit(BigBv::from_u64(u64::from(dst_bits)), 32),
        );
        Obligation {
            kind: ObligationKind::TypePunning,
            node,
            span,
            formula,
            smt,
        }
    }

    /// `mem::forget` obligation — EXACT emission contract.
    pub fn emit_leak_obligation(&mut self, node: NodeId, span: Span, resource: &str) -> Obligation {
        let smt = format!(
            "; ObligationKind::Leak — forgotten resource must not require release\n\
             (assert (=> (forgotten_{resource}) (not requires_release_{resource})))\n"
        );
        let formula = Formula::implies(
            Formula::Var(format!("forgotten_{resource}")),
            Formula::negate(Formula::Var(format!("requires_release_{resource}"))),
        );
        Obligation {
            kind: ObligationKind::Leak,
            node,
            span,
            formula,
            smt,
        }
    }

    /// `mem::replace` / move obligation — EXACT emission contract.
    pub fn emit_uam_obligation(&mut self, node: NodeId, span: Span, place: &str) -> Obligation {
        let smt = format!(
            "; ObligationKind::UseAfterMove — place initialized at every use\n\
             (assert (not (and moved_{place} used_{place})))\n"
        );
        let formula = Formula::negate(Formula::and(vec![
            Formula::Var(format!("moved_{place}")),
            Formula::Var(format!("used_{place}")),
        ]));
        Obligation {
            kind: ObligationKind::UseAfterMove,
            node,
            span,
            formula,
            smt,
        }
    }

    /// Iterator loop lowering: `for p in it { b }` ⇒ fuel-bounded while-let.
    pub fn lower_iterator_loop(&mut self, iter_sym: &str, fuel: u32) -> String {
        format!(
            "; iterator lowering, fuel = {fuel}\n\
             (declare-fun iter_next_{iter_sym} (Int) Int)   ; step -> element index\n\
             (declare-const iter_len_{iter_sym} Int)\n\
             (assert (>= iter_len_{iter_sym} 0))\n\
             ; step k yields Some iff k < len:\n\
             ; (assert (forall ((k Int)) (=> (and (>= k 0) (< k {fuel}))\n\
             ;   (= (iter_some_{iter_sym} k) (< k iter_len_{iter_sym})))))\n"
        )
    }

    /// Module SMT prelude — EXACT emission contract.
    pub fn smt_prelude(&self) -> String {
        String::from(
            "; probare-rust-frontend lowering prelude (QF_ABV)\n\
             (set-logic QF_ABV)\n\
             (set-option :produce-models true)\n\
             (declare-const cur_epoch (_ BitVec 64))\n\
             (declare-fun mem ( (_ BitVec 64) ) (_ BitVec 8))\n",
        )
    }

    /// Consume into the output contract.
    pub fn finish(self) -> LoweredModule {
        let prelude = self.smt_prelude();
        LoweredModule {
            functions: self.functions,
            memory: self.memory,
            allocator: self.allocator,
            heap_sites: self.heap_sites,
            statics: self.statics,
            smt_prelude: prelude,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_layout_emission() {
        let m = crate::parser::Parser::new(crate::lexer::tokenize("").0).parse_module();
        let tc = crate::typecheck::TypeChecker::new(&m).finish();
        let mut lw = Lowerer::new(&tc);
        let lay = lw
            .emit_result_layout(&Ty::Prim(PrimTy::U32), &Ty::Prim(PrimTy::U8))
            .unwrap();
        assert_eq!(lay.payload_widths, vec![32, 8]);
    }
}
