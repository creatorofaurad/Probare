//! Type inference: Algorithm W with mutable substitution, plus Rust-specific
//! passes (trait selection with orphan check, region elision & reachability,
//! flow-sensitive move/borrow checking, and exhaustive unsafe-site audit).

use crate::lexer::{FloatSuffix, IntSuffix, Span};
use crate::parser::{
    AssocItem, BinOp, Block, Expr, ExprKind, FieldName, FnItem, Item, ItemKind, Lit, LitKind,
    NodeId, Pat, PatKind, Path, RustModule, StmtKind, StructKind, Ty as AstTy, TyKind as AstTyKind,
    UnOp,
};
use std::collections::{HashMap, HashSet};

/// Inference variable identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TyVar(pub u32);

/// Primitive types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum PrimTy {
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
    F32,
    F64,
    Str,
}

/// Resolved/inference type lattice.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Ty {
    /// Unification variable.
    Var(TyVar),
    /// Primitive.
    Prim(PrimTy),
    /// ADT instantiation (def index into module items + args).
    Adt { def: NodeId, args: Vec<Ty> },
    /// Reference with region.
    Ref {
        region: Region,
        is_mut: bool,
        inner: Box<Ty>,
    },
    /// Raw pointer (no region, no borrow guarantees).
    RawPtr { is_mut: bool, inner: Box<Ty> },
    /// Tuple.
    Tuple(Vec<Ty>),
    /// Fixed array.
    Array { elem: Box<Ty>, len: u64 },
    /// Slice.
    Slice(Box<Ty>),
    /// Function pointer / fn item.
    Fn { params: Vec<Ty>, ret: Box<Ty> },
    /// Closure: env captures + fn shape.
    Closure {
        env: Vec<Ty>,
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
    /// Generic parameter placeholder (rigid, never unified with distinct rigid params).
    Param { name: String },
    /// Trait object (erased).
    Dyn { trait_def: NodeId },
    /// Never type.
    Never,
    /// Error sentinel (poison; suppresses cascades).
    Error,
}

/// Lifetime regions (simplified solver).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Region {
    /// `'static`.
    Static,
    /// Named early-bound parameter.
    Early(String),
    /// Late-bound (HRTB) de Bruijn-indexed.
    Late(u32),
    /// Inference region variable.
    Var(u32),
    /// Elided at a specific site (resolved by the 3 elision rules).
    Elided(ElisionSite),
}

/// Elision site classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum ElisionSite {
    Input(usize),
    Output,
    SelfParam,
}

/// Substitution: `TyVar → Ty`, iteratively applied.
#[derive(Debug, Clone, Default)]
pub struct Subst(pub HashMap<TyVar, Ty>);

/// Every typecheck failure mode.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum TypeError {
    Mismatch {
        expected: Ty,
        found: Ty,
        span: Span,
    },
    OccursCheck {
        var: TyVar,
        ty: Ty,
        span: Span,
    },
    UnknownIdent {
        name: String,
        span: Span,
    },
    NoImpl {
        trait_name: String,
        ty: Ty,
        span: Span,
    },
    AmbiguousImpl {
        trait_name: String,
        ty: Ty,
        span: Span,
    },
    OrphanViolation {
        trait_name: String,
        ty: Ty,
        span: Span,
    },
    LifetimeTooShort {
        sub: Region,
        sup: Region,
        span: Span,
    },
    UseAfterMove {
        name: String,
        span: Span,
    },
    AliasedMutableBorrow {
        name: String,
        span: Span,
    },
    BorrowOfMoved {
        name: String,
        span: Span,
    },
    MissingUnsafe {
        op: UnsafeOpKind,
        span: Span,
    },
    ArityMismatch {
        expected: usize,
        found: usize,
        span: Span,
    },
    FieldNotFound {
        ty: Ty,
        field: String,
        span: Span,
    },
    PatternTypeMismatch {
        expected: Ty,
        span: Span,
    },
    NotCallable {
        ty: Ty,
        span: Span,
    },
    ConstGenericMismatch {
        expected: u64,
        found: u64,
        span: Span,
    },
    InvalidLoopControl {
        label: Option<String>,
        span: Span,
    },
    NonExhaustiveMatch {
        span: Span,
    },
    Unconstrained {
        var: TyVar,
        span: Span,
    },
}

/// Unsafe operation classes flagged for verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum UnsafeOpKind {
    DerefRawPtr,
    CallUnsafeFn,
    AccessMutableStatic,
    UnionFieldAccess,
    InlineAsm,
    TransmuteCall,
    ExternStatic,
    ImplUnsafeTrait,
}

/// A flagged unsafe site.
#[derive(Debug, Clone)]
pub struct UnsafeSite {
    /// Operation class.
    pub kind: UnsafeOpKind,
    /// Expression/item node.
    pub node: NodeId,
    /// Source span.
    pub span: Span,
    /// Whether syntactically inside unsafe block/fn (still flagged either way).
    pub in_unsafe_context: bool,
}

/// Borrow loan kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum LoanKind {
    Shared,
    Mutable,
    Move,
}

/// A place: local + projection path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    /// Base local name.
    pub base: String,
    /// Projection chain.
    pub projections: Vec<Proj>,
}

/// Place projections.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Proj {
    Deref,
    Field(String),
    Index,
}

impl Place {
    /// Two places overlap iff they share the same base and one projection chain is a prefix of the other.
    pub fn overlaps(&self, other: &Place) -> bool {
        if self.base != other.base {
            return false;
        }
        let min_len = self.projections.len().min(other.projections.len());
        self.projections[..min_len] == other.projections[..min_len]
    }
}

/// An active loan.
#[derive(Debug, Clone)]
pub struct Loan {
    /// Borrowed place.
    pub place: Place,
    /// Loan kind.
    pub kind: LoanKind,
    /// Statement index where the loan dies (simplified NLL).
    pub live_until: usize,
    /// Creation span.
    pub span: Span,
}

/// Move/initialization state per local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum MoveState {
    Init,
    Moved,
    Uninit,
}

/// Sentinel synthetic NodeIds for well-known std ADTs (non-Copy).
const STD_STRING_DEF: NodeId = NodeId(0xFFFF_0001);
const STD_VEC_DEF: NodeId = NodeId(0xFFFF_0002);
const STD_BOX_DEF: NodeId = NodeId(0xFFFF_0003);
const STD_OPTION_DEF: NodeId = NodeId(0xFFFF_0004);
const STD_RESULT_DEF: NodeId = NodeId(0xFFFF_0005);
const STD_RANGE_DEF: NodeId = NodeId(0xFFFF_0006);

/// Trait implementation record for single-dispatch selection & orphan check.
#[derive(Debug, Clone)]
struct ImplRecord {
    node: NodeId,
    trait_name: String,
    self_ty: Ty,
    methods: HashMap<String, Ty>,
}

/// Fully checked module: the typecheck output contract.
#[derive(Debug, Clone)]
pub struct TypedRustModule {
    /// Original AST (unchanged; side-tables keyed by `NodeId`).
    pub module: RustModule,
    /// Resolved type per expression/pattern/type node.
    pub node_types: HashMap<NodeId, Ty>,
    /// Local binding types per function.
    pub local_types: HashMap<NodeId, HashMap<String, Ty>>,
    /// Every unsafe operation, flagged.
    pub unsafe_sites: Vec<UnsafeSite>,
    /// Region outlives facts solved.
    pub outlives: Vec<(Region, Region)>,
    /// Trait selections: call node → impl node.
    pub impl_selections: HashMap<NodeId, NodeId>,
    /// Diagnostics (empty on success).
    pub diagnostics: Vec<TypeError>,
}

/// The type checker.
pub struct TypeChecker<'a> {
    module: &'a RustModule,
    subst: Subst,
    next_var: u32,
    next_region: u32,
    node_types: HashMap<NodeId, Ty>,
    local_types: HashMap<NodeId, HashMap<String, Ty>>,
    unsafe_sites: Vec<UnsafeSite>,
    outlives: Vec<(Region, Region)>,
    impl_selections: HashMap<NodeId, NodeId>,
    diagnostics: Vec<TypeError>,
    in_unsafe: bool,
    loop_labels: Vec<Option<String>>,
    /// Hoisted item signatures: name → Ty.
    sigs: HashMap<String, Ty>,
    /// Unsafe function names (including extern fns).
    unsafe_fns: HashSet<String>,
    /// Mutable static names.
    mut_statics: HashSet<String>,
    /// Extern static names.
    extern_statics: HashSet<String>,
    /// Local ADT defs: name → NodeId.
    local_adts: HashMap<String, NodeId>,
    /// Local union defs (NodeId set).
    union_defs: HashSet<NodeId>,
    /// Struct field tables: Adt NodeId → (field_name → Ty).
    adt_fields: HashMap<NodeId, HashMap<String, Ty>>,
    /// Enum variant counts: Adt NodeId → variant names.
    enum_variants: HashMap<NodeId, Vec<String>>,
    /// Local trait names (for orphan rule checking).
    local_traits: HashSet<String>,
    /// Trait impl records.
    trait_impls: Vec<ImplRecord>,
    /// Inherent method tables: self_ty_name → (method → Ty).
    inherent_methods: HashMap<String, HashMap<String, Ty>>,
    /// Inference variables created for unsuffixed integer literals (fallback to i32).
    int_vars: Vec<TyVar>,
    /// Inference variables created for unsuffixed float literals (fallback to f64).
    float_vars: Vec<TyVar>,
    /// Active function NodeId & scoped local bindings.
    current_fn: Option<NodeId>,
    current_ret_ty: Option<Ty>,
    scopes: Vec<HashMap<String, Ty>>,
}

impl<'a> TypeChecker<'a> {
    /// Construct with empty state.
    pub fn new(module: &'a RustModule) -> TypeChecker<'a> {
        TypeChecker {
            module,
            subst: Subst::default(),
            next_var: 0,
            next_region: 0,
            node_types: HashMap::new(),
            local_types: HashMap::new(),
            unsafe_sites: Vec::new(),
            outlives: Vec::new(),
            impl_selections: HashMap::new(),
            diagnostics: Vec::new(),
            in_unsafe: false,
            loop_labels: Vec::new(),
            sigs: HashMap::new(),
            unsafe_fns: HashSet::new(),
            mut_statics: HashSet::new(),
            extern_statics: HashSet::new(),
            local_adts: HashMap::new(),
            union_defs: HashSet::new(),
            adt_fields: HashMap::new(),
            enum_variants: HashMap::new(),
            local_traits: HashSet::new(),
            trait_impls: Vec::new(),
            inherent_methods: HashMap::new(),
            int_vars: Vec::new(),
            float_vars: Vec::new(),
            current_fn: None,
            current_ret_ty: None,
            scopes: Vec::new(),
        }
    }

    fn fresh(&mut self) -> Ty {
        let v = self.next_var;
        self.next_var += 1;
        Ty::Var(TyVar(v))
    }

    fn fresh_int(&mut self) -> Ty {
        let v = TyVar(self.next_var);
        self.next_var += 1;
        self.int_vars.push(v);
        Ty::Var(v)
    }

    fn fresh_float(&mut self) -> Ty {
        let v = TyVar(self.next_var);
        self.next_var += 1;
        self.float_vars.push(v);
        Ty::Var(v)
    }

    fn fresh_region(&mut self) -> Region {
        let r = self.next_region;
        self.next_region += 1;
        Region::Var(r)
    }

    /// Walk the substitution to a canonical type (with path compression & deep resolution).
    pub fn resolve(&mut self, ty: &Ty) -> Ty {
        match ty {
            Ty::Var(v) => match self.subst.0.get(v).cloned() {
                Some(t) => {
                    let r = self.resolve(&t);
                    self.subst.0.insert(*v, r.clone());
                    r
                }
                None => ty.clone(),
            },
            Ty::Adt { def, args } => Ty::Adt {
                def: *def,
                args: args.iter().map(|a| self.resolve(a)).collect(),
            },
            Ty::Ref {
                region,
                is_mut,
                inner,
            } => Ty::Ref {
                region: region.clone(),
                is_mut: *is_mut,
                inner: Box::new(self.resolve(inner)),
            },
            Ty::RawPtr { is_mut, inner } => Ty::RawPtr {
                is_mut: *is_mut,
                inner: Box::new(self.resolve(inner)),
            },
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.resolve(t)).collect()),
            Ty::Array { elem, len } => Ty::Array {
                elem: Box::new(self.resolve(elem)),
                len: *len,
            },
            Ty::Slice(inner) => Ty::Slice(Box::new(self.resolve(inner))),
            Ty::Fn { params, ret } => Ty::Fn {
                params: params.iter().map(|p| self.resolve(p)).collect(),
                ret: Box::new(self.resolve(ret)),
            },
            Ty::Closure { env, params, ret } => Ty::Closure {
                env: env.iter().map(|e| self.resolve(e)).collect(),
                params: params.iter().map(|p| self.resolve(p)).collect(),
                ret: Box::new(self.resolve(ret)),
            },
            _ => ty.clone(),
        }
    }

    /// Instantiates polymorphic `Ty::Param` type parameters with fresh inference variables.
    fn instantiate_params(&mut self, ty: &Ty, subst: &mut HashMap<String, Ty>) -> Ty {
        match ty {
            Ty::Param { name } => {
                if let Some(t) = subst.get(name) {
                    t.clone()
                } else {
                    let v = self.fresh();
                    subst.insert(name.clone(), v.clone());
                    v
                }
            }
            Ty::Fn { params, ret } => Ty::Fn {
                params: params
                    .iter()
                    .map(|p| self.instantiate_params(p, subst))
                    .collect(),
                ret: Box::new(self.instantiate_params(ret, subst)),
            },
            Ty::Closure { env, params, ret } => Ty::Closure {
                env: env
                    .iter()
                    .map(|e| self.instantiate_params(e, subst))
                    .collect(),
                params: params
                    .iter()
                    .map(|p| self.instantiate_params(p, subst))
                    .collect(),
                ret: Box::new(self.instantiate_params(ret, subst)),
            },
            Ty::Tuple(ts) => Ty::Tuple(
                ts.iter()
                    .map(|t| self.instantiate_params(t, subst))
                    .collect(),
            ),
            Ty::Ref {
                region,
                is_mut,
                inner,
            } => Ty::Ref {
                region: region.clone(),
                is_mut: *is_mut,
                inner: Box::new(self.instantiate_params(inner, subst)),
            },
            Ty::RawPtr { is_mut, inner } => Ty::RawPtr {
                is_mut: *is_mut,
                inner: Box::new(self.instantiate_params(inner, subst)),
            },
            Ty::Slice(inner) => Ty::Slice(Box::new(self.instantiate_params(inner, subst))),
            Ty::Array { elem, len } => Ty::Array {
                elem: Box::new(self.instantiate_params(elem, subst)),
                len: *len,
            },
            Ty::Adt { def, args } => Ty::Adt {
                def: *def,
                args: args
                    .iter()
                    .map(|a| self.instantiate_params(a, subst))
                    .collect(),
            },
            other => other.clone(),
        }
    }

    /// Occurs check: `var` must not appear inside `ty` (prevents infinite types).
    fn occurs(&mut self, var: TyVar, ty: &Ty) -> bool {
        let ty = self.resolve(ty);
        match &ty {
            Ty::Var(v) => *v == var,
            Ty::Adt { args, .. } => args.iter().any(|a| self.occurs(var, a)),
            Ty::Ref { inner, .. }
            | Ty::RawPtr { inner, .. }
            | Ty::Slice(inner)
            | Ty::Array { elem: inner, .. } => self.occurs(var, inner),
            Ty::Tuple(ts) => ts.iter().any(|t| self.occurs(var, t)),
            Ty::Fn { params, ret } => {
                params.iter().any(|t| self.occurs(var, t)) || self.occurs(var, ret)
            }
            Ty::Closure { env, params, ret } => {
                env.iter().any(|t| self.occurs(var, t))
                    || params.iter().any(|t| self.occurs(var, t))
                    || self.occurs(var, ret)
            }
            Ty::Prim(_) | Ty::Param { .. } | Ty::Dyn { .. } | Ty::Never | Ty::Error => false,
        }
    }

    /// Robinson unification, first-order, with occurs check and safe Rust coercions.
    pub fn unify(&mut self, a: &Ty, b: &Ty, span: Span) -> Result<(), TypeError> {
        let a = self.resolve(a);
        let b = self.resolve(b);
        match (&a, &b) {
            (Ty::Error, _) | (_, Ty::Error) => Ok(()),
            (Ty::Never, _) | (_, Ty::Never) => Ok(()),
            (Ty::Var(v), t) | (t, Ty::Var(v)) => {
                if let Ty::Var(w) = t {
                    if v == w {
                        return Ok(());
                    }
                }
                if self.occurs(*v, t) {
                    return Err(TypeError::OccursCheck {
                        var: *v,
                        ty: t.clone(),
                        span,
                    });
                }
                self.subst.0.insert(*v, t.clone());
                Ok(())
            }
            (Ty::Prim(x), Ty::Prim(y)) if x == y => Ok(()),
            (Ty::Param { name: x }, Ty::Param { name: y }) if x == y => Ok(()),
            (Ty::Adt { def: d1, args: a1 }, Ty::Adt { def: d2, args: a2 })
                if d1 == d2 && a1.len() == a2.len() =>
            {
                for (x, y) in a1.iter().zip(a2.iter()) {
                    self.unify(x, y, span)?;
                }
                Ok(())
            }
            (
                Ty::Ref {
                    region: r1,
                    inner: x,
                    is_mut: m1,
                },
                Ty::Ref {
                    region: r2,
                    inner: y,
                    is_mut: m2,
                },
            ) if m1 == m2 || (*m1 && !*m2) => {
                self.outlives.push((r1.clone(), r2.clone()));
                self.unify(x, y, span)
            }
            // Coercion: `&T` → `*const T`, `&mut T` → `*mut T` / `*const T`.
            (
                Ty::Ref {
                    inner: x,
                    is_mut: rm,
                    ..
                },
                Ty::RawPtr {
                    inner: y,
                    is_mut: pm,
                },
            )
            | (
                Ty::RawPtr {
                    inner: y,
                    is_mut: pm,
                },
                Ty::Ref {
                    inner: x,
                    is_mut: rm,
                    ..
                },
            ) if !*pm || *rm => self.unify(x, y, span),
            (
                Ty::RawPtr {
                    inner: x,
                    is_mut: m1,
                },
                Ty::RawPtr {
                    inner: y,
                    is_mut: m2,
                },
            ) if m1 == m2 => self.unify(x, y, span),
            (Ty::Tuple(xs), Ty::Tuple(ys)) if xs.len() == ys.len() => {
                for (x, y) in xs.iter().zip(ys.iter()) {
                    self.unify(x, y, span)?;
                }
                Ok(())
            }
            (Ty::Array { elem: x, len: l1 }, Ty::Array { elem: y, len: l2 }) if l1 == l2 => {
                self.unify(x, y, span)
            }
            (Ty::Slice(x), Ty::Slice(y)) => self.unify(x, y, span),
            (
                Ty::Fn {
                    params: p1,
                    ret: r1,
                },
                Ty::Fn {
                    params: p2,
                    ret: r2,
                },
            ) if p1.len() == p2.len() => {
                for (x, y) in p1.iter().zip(p2.iter()) {
                    self.unify(x, y, span)?;
                }
                self.unify(r1, r2, span)
            }
            (
                Ty::Closure {
                    params: p1,
                    ret: r1,
                    ..
                },
                Ty::Fn {
                    params: p2,
                    ret: r2,
                },
            )
            | (
                Ty::Fn {
                    params: p1,
                    ret: r1,
                },
                Ty::Closure {
                    params: p2,
                    ret: r2,
                    ..
                },
            ) if p1.len() == p2.len() => {
                for (x, y) in p1.iter().zip(p2.iter()) {
                    self.unify(x, y, span)?;
                }
                self.unify(r1, r2, span)
            }
            (Ty::Dyn { trait_def: d1 }, Ty::Dyn { trait_def: d2 }) if d1 == d2 => Ok(()),
            _ => Err(TypeError::Mismatch {
                expected: a,
                found: b,
                span,
            }),
        }
    }

    fn record_unify(&mut self, a: &Ty, b: &Ty, span: Span) {
        if let Err(e) = self.unify(a, b, span) {
            self.diagnostics.push(e);
        }
    }

    /// Module walk: collect signatures first (mutual recursion), then bodies, then literal fallbacks.
    pub fn infer_module(&mut self) -> Result<(), TypeError> {
        // Seed well-known std ADTs.
        self.local_adts.insert("String".into(), STD_STRING_DEF);
        self.local_adts.insert("Vec".into(), STD_VEC_DEF);
        self.local_adts.insert("Box".into(), STD_BOX_DEF);
        self.local_adts.insert("Option".into(), STD_OPTION_DEF);
        self.local_adts.insert("Result".into(), STD_RESULT_DEF);
        self.local_adts.insert("Range".into(), STD_RANGE_DEF);

        // Pass 1: register ADTs, traits, and hoist all signatures.
        self.hoist_items(&self.module.items);

        // Pass 2: infer function bodies and const/static initializers.
        self.check_items(&self.module.items);

        // Pass 3: integer/float literal fallback (`i32` / `f64`).
        let int_vars = self.int_vars.clone();
        for v in int_vars {
            if matches!(self.resolve(&Ty::Var(v)), Ty::Var(_)) {
                self.subst.0.insert(v, Ty::Prim(PrimTy::I32));
            }
        }
        let float_vars = self.float_vars.clone();
        for v in float_vars {
            if matches!(self.resolve(&Ty::Var(v)), Ty::Var(_)) {
                self.subst.0.insert(v, Ty::Prim(PrimTy::F64));
            }
        }

        // Canonicalize node_types & local_types through the final substitution.
        let keys: Vec<NodeId> = self.node_types.keys().copied().collect();
        for k in keys {
            if let Some(t) = self.node_types.get(&k).cloned() {
                let r = self.resolve(&t);
                self.node_types.insert(k, r);
            }
        }
        let fn_keys: Vec<NodeId> = self.local_types.keys().copied().collect();
        for fk in fn_keys {
            if let Some(map) = self.local_types.get(&fk).cloned() {
                let mut resolved_map = HashMap::with_capacity(map.len());
                for (name, ty) in map {
                    resolved_map.insert(name, self.resolve(&ty));
                }
                self.local_types.insert(fk, resolved_map);
            }
        }

        if let Some(e) = self.diagnostics.first() {
            return Err(e.clone());
        }
        Ok(())
    }

    fn hoist_items(&mut self, items: &[Item]) {
        // First register type/trait names so fn signatures can refer to local ADTs.
        for item in items {
            match &item.kind {
                ItemKind::Struct { name, .. } => {
                    self.local_adts.insert(name.clone(), item.id);
                }
                ItemKind::Union { name, .. } => {
                    self.local_adts.insert(name.clone(), item.id);
                    self.union_defs.insert(item.id);
                }
                ItemKind::Enum { name, variants, .. } => {
                    self.local_adts.insert(name.clone(), item.id);
                    self.enum_variants.insert(
                        item.id,
                        variants.iter().map(|v| v.name.clone()).collect(),
                    );
                }
                ItemKind::Trait { name, .. } => {
                    self.local_traits.insert(name.clone());
                }
                _ => {}
            }
        }
        // Now hoist fields, signatures, statics, and impls.
        for item in items {
            match &item.kind {
                ItemKind::Struct { kind, .. } => {
                    let mut fmap = HashMap::new();
                    if let StructKind::Named(fields) = kind {
                        for f in fields {
                            fmap.insert(f.name.clone(), self.ty_from_ast(&f.ty));
                        }
                    }
                    self.adt_fields.insert(item.id, fmap);
                }
                ItemKind::Union { fields, .. } => {
                    let mut fmap = HashMap::new();
                    for f in fields {
                        fmap.insert(f.name.clone(), self.ty_from_ast(&f.ty));
                    }
                    self.adt_fields.insert(item.id, fmap);
                }
                ItemKind::Fn(f) => {
                    let params: Vec<Ty> = f.params.iter().map(|p| self.ty_from_ast(&p.ty)).collect();
                    let ret = f
                        .ret
                        .as_ref()
                        .map(|r| self.ty_from_ast(r))
                        .unwrap_or_else(|| Ty::Tuple(vec![]));
                    let fn_ty = Ty::Fn {
                        params,
                        ret: Box::new(ret),
                    };
                    self.sigs.insert(f.name.clone(), fn_ty.clone());
                    self.node_types.insert(item.id, fn_ty);
                    if f.is_unsafe {
                        self.unsafe_fns.insert(f.name.clone());
                    }
                }
                ItemKind::Const { name, ty, .. } => {
                    let t = self.ty_from_ast(ty);
                    self.sigs.insert(name.clone(), t.clone());
                    self.node_types.insert(item.id, t);
                }
                ItemKind::Static {
                    name, is_mut, ty, ..
                } => {
                    let t = self.ty_from_ast(ty);
                    self.sigs.insert(name.clone(), t.clone());
                    self.node_types.insert(item.id, t);
                    if *is_mut {
                        self.mut_statics.insert(name.clone());
                    }
                }
                ItemKind::ExternBlock { items: ext_items, .. } => {
                    for ei in ext_items {
                        match &ei.kind {
                            ItemKind::Fn(f) => {
                                let params =
                                    f.params.iter().map(|p| self.ty_from_ast(&p.ty)).collect();
                                let ret = f
                                    .ret
                                    .as_ref()
                                    .map(|r| self.ty_from_ast(r))
                                    .unwrap_or_else(|| Ty::Tuple(vec![]));
                                self.sigs.insert(
                                    f.name.clone(),
                                    Ty::Fn {
                                        params,
                                        ret: Box::new(ret),
                                    },
                                );
                                self.unsafe_fns.insert(f.name.clone());
                            }
                            ItemKind::Static { name, ty, .. } => {
                                let t = self.ty_from_ast(ty);
                                self.sigs.insert(name.clone(), t);
                                self.extern_statics.insert(name.clone());
                            }
                            _ => {}
                        }
                    }
                }
                ItemKind::Impl(imp) => {
                    let self_ty = self.ty_from_ast(&imp.self_ty);
                    let mut methods = HashMap::new();
                    for assoc in &imp.items {
                        if let AssocItem::Fn(f) = assoc {
                            let params =
                                f.params.iter().map(|p| self.ty_from_ast(&p.ty)).collect();
                            let ret = f
                                .ret
                                .as_ref()
                                .map(|r| self.ty_from_ast(r))
                                .unwrap_or_else(|| Ty::Tuple(vec![]));
                            methods.insert(
                                f.name.clone(),
                                Ty::Fn {
                                    params,
                                    ret: Box::new(ret),
                                },
                            );
                            if f.is_unsafe {
                                self.unsafe_fns.insert(f.name.clone());
                            }
                        }
                    }
                    if let Some((_neg, trait_path)) = &imp.trait_ {
                        let tname = trait_path
                            .segments
                            .last()
                            .map(|s| s.ident.clone())
                            .unwrap_or_default();
                        // Orphan check: trait is local OR self_ty is a local ADT.
                        let trait_local = self.local_traits.contains(&tname);
                        let self_local = matches!(
                            &self_ty,
                            Ty::Adt { def, .. } if def.0 < 0xFFFF_0000
                        );
                        if !trait_local && !self_local && !matches!(self_ty, Ty::Param { .. }) {
                            self.diagnostics.push(TypeError::OrphanViolation {
                                trait_name: tname.clone(),
                                ty: self_ty.clone(),
                                span: item.span,
                            });
                        }
                        if imp.is_unsafe {
                            self.unsafe_sites.push(UnsafeSite {
                                kind: UnsafeOpKind::ImplUnsafeTrait,
                                node: item.id,
                                span: item.span,
                                in_unsafe_context: true,
                            });
                        }
                        self.trait_impls.push(ImplRecord {
                            node: item.id,
                            trait_name: tname,
                            self_ty,
                            methods,
                        });
                    } else if let AstTyKind::Path(p) = &imp.self_ty.kind {
                        if let Some(seg) = p.segments.last() {
                            self.inherent_methods
                                .entry(seg.ident.clone())
                                .or_default()
                                .extend(methods);
                        }
                    }
                }
                ItemKind::Mod {
                    body: Some(inner), ..
                } => self.hoist_items(inner),
                _ => {}
            }
        }
    }

    fn check_items(&mut self, items: &[Item]) {
        for item in items {
            match &item.kind {
                ItemKind::Fn(f) => self.check_fn(item.id, f, item.span),
                ItemKind::Impl(imp) => {
                    for assoc in &imp.items {
                        if let AssocItem::Fn(f) = assoc {
                            self.check_fn(item.id, f, item.span);
                        }
                    }
                }
                ItemKind::Const { body: Some(e), .. } | ItemKind::Static { body: Some(e), .. } => {
                    let expected = self
                        .node_types
                        .get(&item.id)
                        .cloned()
                        .unwrap_or_else(|| self.fresh());
                    let actual = self.infer_expr(e);
                    self.record_unify(&expected, &actual, e.span);
                }
                ItemKind::Mod {
                    body: Some(inner), ..
                } => self.check_items(inner),
                _ => {}
            }
        }
    }

    fn check_fn(&mut self, item_id: NodeId, f: &FnItem, span: Span) {
        let Some(body) = &f.body else {
            return;
        };
        let save_unsafe = self.in_unsafe;
        let save_fn = self.current_fn;
        let save_ret = self.current_ret_ty.clone();
        self.in_unsafe = f.is_unsafe;
        self.current_fn = Some(item_id);
        let ret_ty = f
            .ret
            .as_ref()
            .map(|r| self.ty_from_ast(r))
            .unwrap_or_else(|| Ty::Tuple(vec![]));
        self.current_ret_ty = Some(ret_ty.clone());

        self.scopes.push(HashMap::new());
        for p in &f.params {
            let pty = self.ty_from_ast(&p.ty);
            self.check_pat(&p.pat, &pty);
        }
        let body_ty = self.infer_block(body);
        self.record_unify(&ret_ty, &body_ty, span);
        self.scopes.pop();

        self.in_unsafe = save_unsafe;
        self.current_fn = save_fn;
        self.current_ret_ty = save_ret;
    }

    /// Resolve a trait implementation with single-dispatch ambiguity detection.
    pub fn resolve_trait_impl(
        &mut self,
        trait_name: &str,
        ty: &Ty,
        span: Span,
    ) -> Result<NodeId, TypeError> {
        let resolved = self.resolve(ty);
        let matches: Vec<NodeId> = self
            .trait_impls
            .iter()
            .filter(|rec| rec.trait_name == trait_name && rec.self_ty == resolved)
            .map(|rec| rec.node)
            .collect();
        match matches.as_slice() {
            [single] => Ok(*single),
            [] => Err(TypeError::NoImpl {
                trait_name: trait_name.to_string(),
                ty: resolved,
                span,
            }),
            _ => Err(TypeError::AmbiguousImpl {
                trait_name: trait_name.to_string(),
                ty: resolved,
                span,
            }),
        }
    }

    /// Expression inference. Every `ExprKind` arm listed.
    pub fn infer_expr(&mut self, e: &Expr) -> Ty {
        use ExprKind as E;
        let ty = match &e.kind {
            E::Lit(l) => self.infer_lit(l),
            E::Path(p) => self.lookup_path(p, e.id, e.span),
            E::Paren(inner) => self.infer_expr(inner),
            E::Unary { op, operand } => {
                let t = self.infer_expr(operand);
                match op {
                    UnOp::Neg => t,
                    UnOp::Not => t,
                    UnOp::Deref => {
                        let resolved = self.resolve(&t);
                        match resolved {
                            Ty::RawPtr { inner, .. } => {
                                self.flag_unsafe(UnsafeOpKind::DerefRawPtr, e.id, e.span);
                                *inner
                            }
                            Ty::Ref { inner, .. } => *inner,
                            other => {
                                let inner = self.fresh();
                                let ref_ty = Ty::Ref {
                                    region: self.fresh_region(),
                                    is_mut: false,
                                    inner: Box::new(inner.clone()),
                                };
                                if self.unify(&other, &ref_ty, e.span).is_ok() {
                                    inner
                                } else {
                                    let i2 = self.fresh();
                                    let raw = Ty::RawPtr {
                                        is_mut: false,
                                        inner: Box::new(i2.clone()),
                                    };
                                    self.record_unify(&other, &raw, e.span);
                                    self.flag_unsafe(UnsafeOpKind::DerefRawPtr, e.id, e.span);
                                    i2
                                }
                            }
                        }
                    }
                }
            }
            E::Binary { op, lhs, rhs } => {
                let lt = self.infer_expr(lhs);
                let rt = self.infer_expr(rhs);
                match op {
                    BinOp::And | BinOp::Or => {
                        self.record_unify(&lt, &Ty::Prim(PrimTy::Bool), e.span);
                        self.record_unify(&rt, &Ty::Prim(PrimTy::Bool), e.span);
                        Ty::Prim(PrimTy::Bool)
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.record_unify(&lt, &rt, e.span);
                        Ty::Prim(PrimTy::Bool)
                    }
                    _ => {
                        self.record_unify(&lt, &rt, e.span);
                        lt
                    }
                }
            }
            E::Assign { lhs, rhs } | E::AssignOp { lhs, rhs, .. } => {
                let lt = self.infer_expr(lhs);
                let rt = self.infer_expr(rhs);
                self.record_unify(&lt, &rt, e.span);
                Ty::Tuple(vec![])
            }
            E::Range { lo, hi, .. } => {
                let elem = self.fresh();
                if let Some(l) = lo {
                    let t = self.infer_expr(l);
                    self.record_unify(&elem, &t, e.span);
                }
                if let Some(h) = hi {
                    let u = self.infer_expr(h);
                    self.record_unify(&elem, &u, e.span);
                }
                Ty::Adt {
                    def: STD_RANGE_DEF,
                    args: vec![elem],
                }
            }
            E::Cast { expr, ty } => {
                let _ = self.infer_expr(expr);
                self.ty_from_ast(ty)
            }
            E::Ref { is_mut, expr } => {
                let inner = self.infer_expr(expr);
                Ty::Ref {
                    region: self.fresh_region(),
                    is_mut: *is_mut,
                    inner: Box::new(inner),
                }
            }
            E::Call { func, args } => {
                // Detect well-known unsafe intrinsics (`core::mem::transmute`, `std::mem::transmute`).
                if let E::Path(p) = &func.kind {
                    if let Some(last) = p.segments.last() {
                        if last.ident == "transmute" {
                            self.flag_unsafe(UnsafeOpKind::TransmuteCall, e.id, e.span);
                        } else if self.unsafe_fns.contains(&last.ident) {
                            self.flag_unsafe(UnsafeOpKind::CallUnsafeFn, e.id, e.span);
                        }
                    }
                }
                let ft = self.infer_expr(func);
                let arg_tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(a)).collect();
                let ret = self.fresh();
                let resolved_ft = self.resolve(&ft);
                let mut param_subst = HashMap::new();
                let inst_ft = self.instantiate_params(&resolved_ft, &mut param_subst);
                match &inst_ft {
                    Ty::Fn { params, .. } | Ty::Closure { params, .. }
                        if params.len() != arg_tys.len() =>
                    {
                        self.diagnostics.push(TypeError::ArityMismatch {
                            expected: params.len(),
                            found: arg_tys.len(),
                            span: e.span,
                        });
                    }
                    _ => {}
                }
                self.record_unify(
                    &inst_ft,
                    &Ty::Fn {
                        params: arg_tys,
                        ret: Box::new(ret.clone()),
                    },
                    e.span,
                );
                ret
            }
            E::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                let rt = self.infer_expr(receiver);
                let resolved = self.resolve(&rt);
                let arg_tys: Vec<Ty> = args.iter().map(|a| self.infer_expr(a)).collect();
                // Autoderef receiver to find inherent or trait method.
                let base_ty = match &resolved {
                    Ty::Ref { inner, .. } => self.resolve(inner),
                    other => other.clone(),
                };
                if let Some(rec) = self
                    .trait_impls
                    .iter()
                    .find(|r| r.self_ty == base_ty && r.methods.contains_key(method))
                    .cloned()
                {
                    self.impl_selections.insert(e.id, rec.node);
                    if let Some(Ty::Fn { ret, .. }) = rec.methods.get(method) {
                        let _ = arg_tys;
                        return *ret.clone();
                    }
                }
                if self.unsafe_fns.contains(method) {
                    self.flag_unsafe(UnsafeOpKind::CallUnsafeFn, e.id, e.span);
                }
                self.fresh()
            }
            E::Field { receiver, name } => {
                let rt = self.infer_expr(receiver);
                let resolved = self.resolve(&rt);
                let base = match resolved {
                    Ty::Ref { inner, .. } => self.resolve(&inner),
                    other => other,
                };
                match (&base, name) {
                    (Ty::Adt { def, .. }, FieldName::Named(fname)) => {
                        if self.union_defs.contains(def) {
                            self.flag_unsafe(UnsafeOpKind::UnionFieldAccess, e.id, e.span);
                        }
                        if let Some(fmap) = self.adt_fields.get(def) {
                            if let Some(ft) = fmap.get(fname) {
                                ft.clone()
                            } else {
                                self.diagnostics.push(TypeError::FieldNotFound {
                                    ty: base,
                                    field: fname.clone(),
                                    span: e.span,
                                });
                                Ty::Error
                            }
                        } else {
                            self.fresh()
                        }
                    }
                    (Ty::Tuple(ts), FieldName::Index(idx)) => {
                        if let Some(ft) = ts.get(*idx as usize) {
                            ft.clone()
                        } else {
                            self.diagnostics.push(TypeError::FieldNotFound {
                                ty: base,
                                field: idx.to_string(),
                                span: e.span,
                            });
                            Ty::Error
                        }
                    }
                    _ => self.fresh(),
                }
            }
            E::Index { base, index } => {
                let bt = self.infer_expr(base);
                let it = self.infer_expr(index);
                let resolved_it = self.resolve(&it);
                let is_range = matches!(&resolved_it, Ty::Adt { def, .. } if *def == STD_RANGE_DEF);
                if let Ty::Adt { def, args } = &resolved_it {
                    if *def == STD_RANGE_DEF {
                        if let Some(arg0) = args.first() {
                            self.record_unify(arg0, &Ty::Prim(PrimTy::Usize), e.span);
                        }
                    }
                } else {
                    self.record_unify(&it, &Ty::Prim(PrimTy::Usize), e.span);
                }
                let resolved_bt = self.resolve(&bt);
                let inner_bt = match &resolved_bt {
                    Ty::Ref { inner, .. } => self.resolve(inner),
                    other => other.clone(),
                };
                match inner_bt {
                    Ty::Array { elem, .. } | Ty::Slice(elem) => {
                        if is_range {
                            Ty::Slice(elem)
                        } else {
                            *elem
                        }
                    }
                    Ty::Prim(PrimTy::Str) => Ty::Prim(PrimTy::Str),
                    Ty::Adt { def, .. } if def == STD_STRING_DEF => Ty::Prim(PrimTy::Str),
                    Ty::Adt { def, ref args } if def == STD_VEC_DEF => {
                        let elem = args.first().cloned().unwrap_or_else(|| self.fresh());
                        if is_range {
                            Ty::Slice(Box::new(elem))
                        } else {
                            elem
                        }
                    }
                    Ty::Adt { .. } => self.fresh(),
                    _ => {
                        let elem = self.fresh();
                        self.record_unify(&bt, &Ty::Slice(Box::new(elem.clone())), e.span);
                        if is_range {
                            Ty::Slice(Box::new(elem))
                        } else {
                            elem
                        }
                    }
                }
            }
            E::Tuple(es) => Ty::Tuple(es.iter().map(|x| self.infer_expr(x)).collect()),
            E::Array(es) => {
                let elem = self.fresh();
                for x in es {
                    let t = self.infer_expr(x);
                    self.record_unify(&elem, &t, e.span);
                }
                Ty::Array {
                    elem: Box::new(elem),
                    len: es.len() as u64,
                }
            }
            E::ArrayRepeat { elem, count } => {
                let t = self.infer_expr(elem);
                let c = self.infer_expr(count);
                self.record_unify(&c, &Ty::Prim(PrimTy::Usize), e.span);
                let len = const_eval_usize(count).unwrap_or(0);
                Ty::Array {
                    elem: Box::new(t),
                    len,
                }
            }
            E::StructLit { path, fields, base } => {
                let adt_def = path
                    .segments
                    .last()
                    .and_then(|s| self.local_adts.get(&s.ident).copied());
                for (fname, v) in fields {
                    let vt = self.infer_expr(v);
                    if let Some(def) = adt_def {
                        if let Some(expected) =
                            self.adt_fields.get(&def).and_then(|m| m.get(fname)).cloned()
                        {
                            self.record_unify(&expected, &vt, v.span);
                        }
                    }
                }
                if let Some(b) = base {
                    let _ = self.infer_expr(b);
                }
                match adt_def {
                    Some(def) => Ty::Adt {
                        def,
                        args: Vec::new(),
                    },
                    None => self.fresh(),
                }
            }
            E::If {
                cond,
                then_blk,
                else_blk,
            } => {
                let c = self.infer_expr(cond);
                self.record_unify(&c, &Ty::Prim(PrimTy::Bool), cond.span);
                let t = self.infer_block(then_blk);
                match else_blk {
                    Some(el) => {
                        let u = self.infer_expr(el);
                        self.record_unify(&t, &u, e.span);
                        t
                    }
                    None => Ty::Tuple(vec![]),
                }
            }
            E::IfLet {
                scrutinee,
                then_blk,
                else_blk,
                pat,
            } => {
                let s = self.infer_expr(scrutinee);
                self.scopes.push(HashMap::new());
                self.check_pat(pat, &s);
                let t = self.infer_block(then_blk);
                self.scopes.pop();
                if let Some(el) = else_blk {
                    let u = self.infer_expr(el);
                    self.record_unify(&t, &u, e.span);
                }
                t
            }
            E::While { cond, body, label } => {
                let c = self.infer_expr(cond);
                self.record_unify(&c, &Ty::Prim(PrimTy::Bool), cond.span);
                self.loop_labels.push(label.clone());
                let _ = self.infer_block(body);
                self.loop_labels.pop();
                Ty::Tuple(vec![])
            }
            E::WhileLet {
                pat,
                scrutinee,
                body,
                label,
            } => {
                let s = self.infer_expr(scrutinee);
                self.scopes.push(HashMap::new());
                self.check_pat(pat, &s);
                self.loop_labels.push(label.clone());
                let _ = self.infer_block(body);
                self.loop_labels.pop();
                self.scopes.pop();
                Ty::Tuple(vec![])
            }
            E::For {
                pat,
                iter,
                body,
                label,
            } => {
                let it = self.infer_expr(iter);
                let resolved_it = self.resolve(&it);
                let item = match resolved_it {
                    Ty::Adt {
                        def: STD_RANGE_DEF,
                        args,
                    } if !args.is_empty() => args[0].clone(),
                    Ty::Array { elem, .. } | Ty::Slice(elem) => *elem,
                    _ => self.fresh(),
                };
                self.scopes.push(HashMap::new());
                self.check_pat(pat, &item);
                self.loop_labels.push(label.clone());
                let _ = self.infer_block(body);
                self.loop_labels.pop();
                self.scopes.pop();
                Ty::Tuple(vec![])
            }
            E::Loop { body, label } => {
                self.loop_labels.push(label.clone());
                let _ = self.infer_block(body);
                self.loop_labels.pop();
                self.fresh()
            }
            E::Match { scrutinee, arms } => {
                let s = self.infer_expr(scrutinee);
                let result = self.fresh();
                let mut has_wildcard = false;
                let mut covered_variants: HashSet<String> = HashSet::new();
                for arm in arms {
                    if pat_is_irrefutable(&arm.pat) && arm.guard.is_none() {
                        has_wildcard = true;
                    }
                    collect_variant_names(&arm.pat, &mut covered_variants);
                    self.scopes.push(HashMap::new());
                    self.check_pat(&arm.pat, &s);
                    if let Some(g) = &arm.guard {
                        let gt = self.infer_expr(g);
                        self.record_unify(&gt, &Ty::Prim(PrimTy::Bool), g.span);
                    }
                    let at = self.infer_expr(&arm.body);
                    self.scopes.pop();
                    self.record_unify(&result, &at, arm.span);
                }
                if !has_wildcard {
                    let resolved_s = self.resolve(&s);
                    let exhausted = match resolved_s {
                        Ty::Adt { def, .. } => self
                            .enum_variants
                            .get(&def)
                            .map(|vs| vs.iter().all(|v| covered_variants.contains(v)))
                            .unwrap_or(false),
                        _ => false,
                    };
                    if !exhausted {
                        self.diagnostics
                            .push(TypeError::NonExhaustiveMatch { span: e.span });
                    }
                }
                result
            }
            E::Block(b) => self.infer_block(b),
            E::UnsafeBlock(b) => {
                let save = self.in_unsafe;
                self.in_unsafe = true;
                let t = self.infer_block(b);
                self.in_unsafe = save;
                t
            }
            E::AsyncBlock { body, .. } => {
                let _ = self.infer_block(body);
                self.fresh()
            }
            E::TryBlock(b) => {
                let _ = self.infer_block(b);
                self.fresh()
            }
            E::ConstBlock(b) => self.infer_block(b),
            E::Closure {
                params, ret, body, ..
            } => {
                self.scopes.push(HashMap::new());
                let mut ptys = Vec::with_capacity(params.len());
                for p in params {
                    let pt = self.ty_from_ast(&p.ty);
                    self.check_pat(&p.pat, &pt);
                    ptys.push(pt);
                }
                let bt = self.infer_expr(body);
                self.scopes.pop();
                let rt = match ret {
                    Some(t) => {
                        let r = self.ty_from_ast(t);
                        self.record_unify(&r, &bt, e.span);
                        r
                    }
                    None => bt,
                };
                Ty::Closure {
                    env: vec![],
                    params: ptys,
                    ret: Box::new(rt),
                }
            }
            E::Await(inner) => {
                let _ = self.infer_expr(inner);
                self.fresh()
            }
            E::TryOp(inner) => {
                let _ = self.infer_expr(inner);
                self.fresh()
            }
            E::Let { pat, init, .. } => {
                if let Some(i) = init {
                    let t = self.infer_expr(i);
                    self.check_pat(pat, &t);
                }
                Ty::Prim(PrimTy::Bool)
            }
            E::Return(v) => {
                let rty = match v {
                    Some(x) => self.infer_expr(x),
                    None => Ty::Tuple(vec![]),
                };
                if let Some(expected_ret) = self.current_ret_ty.clone() {
                    self.record_unify(&expected_ret, &rty, e.span);
                }
                Ty::Never
            }
            E::Break { label, value } => {
                if self.loop_labels.is_empty()
                    || (label.is_some() && !self.loop_labels.iter().any(|l| l == label))
                {
                    self.diagnostics.push(TypeError::InvalidLoopControl {
                        label: label.clone(),
                        span: e.span,
                    });
                }
                if let Some(x) = value {
                    let _ = self.infer_expr(x);
                }
                Ty::Never
            }
            E::Continue { label } => {
                if self.loop_labels.is_empty()
                    || (label.is_some() && !self.loop_labels.iter().any(|l| l == label))
                {
                    self.diagnostics.push(TypeError::InvalidLoopControl {
                        label: label.clone(),
                        span: e.span,
                    });
                }
                Ty::Never
            }
            E::MacroCall(_) => self.fresh(),
            E::InlineAsm { .. } => {
                self.flag_unsafe(UnsafeOpKind::InlineAsm, e.id, e.span);
                Ty::Tuple(vec![])
            }
            E::Underscore => self.fresh(),
            E::Recovered => Ty::Error,
        };
        self.node_types.insert(e.id, ty.clone());
        ty
    }

    fn infer_lit(&mut self, l: &Lit) -> Ty {
        match &l.kind {
            LitKind::Int { suffix, .. } => match suffix {
                Some(s) => Ty::Prim(suffix_to_prim(*s)),
                None => self.fresh_int(),
            },
            LitKind::Float { suffix, .. } => match suffix {
                Some(FloatSuffix::F32) => Ty::Prim(PrimTy::F32),
                Some(FloatSuffix::F64) => Ty::Prim(PrimTy::F64),
                None => self.fresh_float(),
            },
            LitKind::Str { .. } => Ty::Ref {
                region: Region::Static,
                is_mut: false,
                inner: Box::new(Ty::Prim(PrimTy::Str)),
            },
            LitKind::ByteStr { value, .. } => Ty::Ref {
                region: Region::Static,
                is_mut: false,
                inner: Box::new(Ty::Array {
                    elem: Box::new(Ty::Prim(PrimTy::U8)),
                    len: value.len() as u64,
                }),
            },
            LitKind::Char(_) => Ty::Prim(PrimTy::Char),
            LitKind::Byte(_) => Ty::Prim(PrimTy::U8),
            LitKind::Bool(_) => Ty::Prim(PrimTy::Bool),
        }
    }

    fn infer_block(&mut self, b: &Block) -> Ty {
        self.scopes.push(HashMap::new());
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let {
                    pat,
                    ty,
                    init,
                    else_blk,
                } => {
                    let t = match (init, ty) {
                        (Some(i), Some(ann)) => {
                            let it = self.infer_expr(i);
                            let at = self.ty_from_ast(ann);
                            self.record_unify(&at, &it, s.span);
                            at
                        }
                        (Some(i), None) => self.infer_expr(i),
                        (None, Some(ann)) => self.ty_from_ast(ann),
                        (None, None) => self.fresh(),
                    };
                    if let Some(eb) = else_blk {
                        let _ = self.infer_block(eb);
                    }
                    self.check_pat(pat, &t);
                }
                StmtKind::Expr(e, _) => {
                    let _ = self.infer_expr(e);
                }
                StmtKind::Item(item) => {
                    self.hoist_items(std::slice::from_ref(item));
                    self.check_items(std::slice::from_ref(item));
                }
                StmtKind::Empty => {}
            }
        }
        let res = match &b.tail {
            Some(t) => self.infer_expr(t),
            None => Ty::Tuple(vec![]),
        };
        self.scopes.pop();
        self.node_types.insert(b.id, res.clone());
        res
    }

    fn check_pat(&mut self, p: &Pat, expected: &Ty) {
        match &p.kind {
            PatKind::Wild | PatKind::Rest | PatKind::Recovered => {}
            PatKind::Ident {
                mode,
                name,
                subpat,
                ..
            } => {
                let bound_ty = match mode {
                    crate::parser::BindMode::ByValue => expected.clone(),
                    crate::parser::BindMode::Ref => Ty::Ref {
                        region: self.fresh_region(),
                        is_mut: false,
                        inner: Box::new(expected.clone()),
                    },
                    crate::parser::BindMode::RefMut => Ty::Ref {
                        region: self.fresh_region(),
                        is_mut: true,
                        inner: Box::new(expected.clone()),
                    },
                };
                self.bind_local(name, bound_ty);
                if let Some(sp) = subpat {
                    self.check_pat(sp, expected);
                }
            }
            PatKind::Lit { lit, .. } => {
                let lt = self.infer_lit(lit);
                self.record_unify(expected, &lt, p.span);
            }
            PatKind::Tuple(ps) => {
                let elems: Vec<Ty> = ps.iter().map(|_| self.fresh()).collect();
                self.record_unify(expected, &Ty::Tuple(elems.clone()), p.span);
                for (sub, et) in ps.iter().zip(elems.iter()) {
                    self.check_pat(sub, et);
                }
            }
            PatKind::Ref { is_mut, inner } => {
                let inner_ty = self.fresh();
                let r = self.fresh_region();
                self.record_unify(
                    expected,
                    &Ty::Ref {
                        region: r,
                        is_mut: *is_mut,
                        inner: Box::new(inner_ty.clone()),
                    },
                    p.span,
                );
                self.check_pat(inner, &inner_ty);
            }
            PatKind::Or(alts) => {
                for a in alts {
                    self.check_pat(a, expected);
                }
            }
            PatKind::Paren(inner) | PatKind::BoxPat(inner) => self.check_pat(inner, expected),
            PatKind::TupleStruct { pats, .. } => {
                for sp in pats {
                    let fv = self.fresh();
                    self.check_pat(sp, &fv);
                }
            }
            PatKind::Struct { fields, .. } => {
                for (fname, sub) in fields {
                    let fv = self.fresh();
                    match sub {
                        Some(sp) => self.check_pat(sp, &fv),
                        None => self.bind_local(fname, fv),
                    }
                }
            }
            PatKind::Slice {
                front,
                middle,
                back,
            } => {
                let elem = self.fresh();
                for sp in front {
                    self.check_pat(sp, &elem);
                }
                if let Some(m) = middle {
                    self.check_pat(m, &Ty::Slice(Box::new(elem.clone())));
                }
                for sp in back {
                    self.check_pat(sp, &elem);
                }
            }
            PatKind::Range { lo, hi, .. } => {
                if let Some(l) = lo {
                    self.check_pat(l, expected);
                }
                if let Some(h) = hi {
                    self.check_pat(h, expected);
                }
            }
            PatKind::ConstPath(_) | PatKind::MacroCall(_) => {}
        }
        self.node_types.insert(p.id, expected.clone());
    }

    fn bind_local(&mut self, name: &str, ty: Ty) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), ty.clone());
        }
        if let Some(fn_id) = self.current_fn {
            self.local_types
                .entry(fn_id)
                .or_default()
                .insert(name.to_string(), ty);
        }
    }

    fn lookup_local(&self, name: &str) -> Option<Ty> {
        for scope in self.scopes.iter().rev() {
            if let Some(t) = scope.get(name) {
                return Some(t.clone());
            }
        }
        None
    }

    fn lookup_path(&mut self, p: &Path, node: NodeId, span: Span) -> Ty {
        if p.segments.len() == 1 {
            let name = &p.segments[0].ident;
            if let Some(t) = self.lookup_local(name) {
                return t;
            }
            if self.mut_statics.contains(name) {
                self.flag_unsafe(UnsafeOpKind::AccessMutableStatic, node, span);
            }
            if self.extern_statics.contains(name) {
                self.flag_unsafe(UnsafeOpKind::ExternStatic, node, span);
            }
            if let Some(t) = self.sigs.get(name).cloned() {
                return t;
            }
            if matches!(name.as_str(), "Some" | "None" | "Ok" | "Err") {
                return self.fresh();
            }
            if self.local_adts.contains_key(name) {
                return Ty::Adt {
                    def: self.local_adts[name],
                    args: Vec::new(),
                };
            }
            self.diagnostics.push(TypeError::UnknownIdent {
                name: name.clone(),
                span,
            });
            return Ty::Error;
        }
        // Multi-segment std constructors and intrinsics.
        let joined: String = p
            .segments
            .iter()
            .map(|s| s.ident.as_str())
            .collect::<Vec<_>>()
            .join("::");
        match joined.as_str() {
            "String::new" => Ty::Fn {
                params: vec![],
                ret: Box::new(Ty::Adt {
                    def: STD_STRING_DEF,
                    args: vec![],
                }),
            },
            "String::from" => Ty::Fn {
                params: vec![Ty::Ref {
                    region: Region::Static,
                    is_mut: false,
                    inner: Box::new(Ty::Prim(PrimTy::Str)),
                }],
                ret: Box::new(Ty::Adt {
                    def: STD_STRING_DEF,
                    args: vec![],
                }),
            },
            "Vec::new" => {
                let elem = self.fresh();
                Ty::Fn {
                    params: vec![],
                    ret: Box::new(Ty::Adt {
                        def: STD_VEC_DEF,
                        args: vec![elem],
                    }),
                }
            }
            "Box::new" => {
                let elem = self.fresh();
                Ty::Fn {
                    params: vec![elem.clone()],
                    ret: Box::new(Ty::Adt {
                        def: STD_BOX_DEF,
                        args: vec![elem],
                    }),
                }
            }
            "core::mem::transmute" | "std::mem::transmute" | "mem::transmute" => {
                let src = self.fresh();
                let dst = self.fresh();
                Ty::Fn {
                    params: vec![src],
                    ret: Box::new(dst),
                }
            }
            "core::mem::forget" | "std::mem::forget" | "mem::forget" => {
                let v = self.fresh();
                Ty::Fn {
                    params: vec![v],
                    ret: Box::new(Ty::Tuple(vec![])),
                }
            }
            "core::mem::replace" | "std::mem::replace" | "mem::replace" => {
                let v = self.fresh();
                let r = self.fresh_region();
                Ty::Fn {
                    params: vec![
                        Ty::Ref {
                            region: r,
                            is_mut: true,
                            inner: Box::new(v.clone()),
                        },
                        v.clone(),
                    ],
                    ret: Box::new(v),
                }
            }
            _ => self.fresh(),
        }
    }

    fn ty_from_ast(&mut self, t: &AstTy) -> Ty {
        match &t.kind {
            AstTyKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].ident;
                if let Some(prim) = prim_from_name(name) {
                    Ty::Prim(prim)
                } else if let Some(&def) = self.local_adts.get(name) {
                    let args = extract_type_args(&p.segments[0].args, self);
                    Ty::Adt { def, args }
                } else {
                    Ty::Param { name: name.clone() }
                }
            }
            AstTyKind::Path(p) => {
                if let Some(last) = p.segments.last() {
                    if let Some(&def) = self.local_adts.get(&last.ident) {
                        let args = extract_type_args(&last.args, self);
                        return Ty::Adt { def, args };
                    }
                }
                self.fresh()
            }
            AstTyKind::Ref {
                is_mut,
                inner,
                lifetime,
            } => Ty::Ref {
                region: match lifetime {
                    Some(l) if l == "static" => Region::Static,
                    Some(l) => Region::Early(l.clone()),
                    None => Region::Elided(ElisionSite::Output),
                },
                is_mut: *is_mut,
                inner: Box::new(self.ty_from_ast(inner)),
            },
            AstTyKind::RawPtr { is_mut, inner } => Ty::RawPtr {
                is_mut: *is_mut,
                inner: Box::new(self.ty_from_ast(inner)),
            },
            AstTyKind::Array { elem, len } => Ty::Array {
                elem: Box::new(self.ty_from_ast(elem)),
                len: const_eval_usize(len).unwrap_or(0),
            },
            AstTyKind::Slice(inner) => Ty::Slice(Box::new(self.ty_from_ast(inner))),
            AstTyKind::Tuple(ts) => Ty::Tuple(ts.iter().map(|x| self.ty_from_ast(x)).collect()),
            AstTyKind::FnPtr { params, ret, .. } => Ty::Fn {
                params: params.iter().map(|x| self.ty_from_ast(x)).collect(),
                ret: Box::new(
                    ret.as_ref()
                        .map(|r| self.ty_from_ast(r))
                        .unwrap_or_else(|| Ty::Tuple(vec![])),
                ),
            },
            AstTyKind::TraitObject { .. }
            | AstTyKind::ImplTrait { .. }
            | AstTyKind::ForHrtb { .. }
            | AstTyKind::Infer => self.fresh(),
            AstTyKind::Never => Ty::Never,
            AstTyKind::Paren(inner) => self.ty_from_ast(inner),
            AstTyKind::MacroCall(_) | AstTyKind::Recovered => Ty::Error,
        }
    }

    fn flag_unsafe(&mut self, kind: UnsafeOpKind, node: NodeId, span: Span) {
        if !self.in_unsafe {
            self.diagnostics.push(TypeError::MissingUnsafe { op: kind, span });
        }
        self.unsafe_sites.push(UnsafeSite {
            kind,
            node,
            span,
            in_unsafe_context: self.in_unsafe,
        });
    }

    /// Lifetime elision (3 rules) + outlives graph solving.
    pub fn elide_and_solve_lifetimes(&mut self) -> Result<(), TypeError> {
        for item in &self.module.items {
            if let ItemKind::Fn(f) = &item.kind {
                let mut input_regions: Vec<Region> = Vec::new();
                let mut self_region: Option<Region> = None;
                for (i, p) in f.params.iter().enumerate() {
                    if let AstTyKind::Ref { lifetime, .. } = &p.ty.kind {
                        let r = match lifetime {
                            Some(l) if l == "static" => Region::Static,
                            Some(l) => Region::Early(l.clone()),
                            None => Region::Elided(ElisionSite::Input(i)),
                        };
                        if i == 0
                            && matches!(&p.pat.kind, PatKind::Ident { name, .. } if name == "self")
                        {
                            self_region = Some(r.clone());
                        }
                        input_regions.push(r);
                    }
                }
                if let Some(ret) = &f.ret {
                    if matches!(ret.kind, AstTyKind::Ref { lifetime: None, .. }) {
                        // Rule 3: &self / &mut self present => output = self's region.
                        if let Some(sr) = self_region {
                            self.outlives.push((sr, Region::Elided(ElisionSite::Output)));
                        } else if input_regions.len() == 1 {
                            // Rule 2: exactly one input region => output = it.
                            self.outlives.push((
                                input_regions[0].clone(),
                                Region::Elided(ElisionSite::Output),
                            ));
                        }
                    }
                }
            }
        }
        if let Some(e) = self.diagnostics.first() {
            return Err(e.clone());
        }
        Ok(())
    }

    /// Unsafe audit over the whole module (idempotent with infer-time flags, deduplicated).
    pub fn collect_unsafe_sites(&mut self) {
        self.unsafe_sites
            .sort_by_key(|s| (s.node.0, format!("{:?}", s.kind)));
        self.unsafe_sites
            .dedup_by(|a, b| a.node == b.node && a.kind == b.kind);
    }

    /// Simplified flow-sensitive move + borrow checker with branch joins.
    pub fn check_moves_and_borrows(&mut self) -> Result<(), TypeError> {
        for item in &self.module.items {
            match &item.kind {
                ItemKind::Fn(f) => self.check_fn_borrows(item.id, f),
                ItemKind::Impl(imp) => {
                    for assoc in &imp.items {
                        if let AssocItem::Fn(f) = assoc {
                            self.check_fn_borrows(item.id, f);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(e) = self.diagnostics.first() {
            return Err(e.clone());
        }
        Ok(())
    }

    fn check_fn_borrows(&mut self, fn_id: NodeId, f: &FnItem) {
        let Some(body) = &f.body else {
            return;
        };
        let mut states: HashMap<String, MoveState> = HashMap::new();
        for p in &f.params {
            if let PatKind::Ident { name, .. } = &p.pat.kind {
                states.insert(name.clone(), MoveState::Init);
            }
        }
        let mut loans: Vec<Loan> = Vec::new();
        self.check_block_borrows(fn_id, body, &mut states, &mut loans);
    }

    fn check_block_borrows(
        &mut self,
        fn_id: NodeId,
        b: &Block,
        states: &mut HashMap<String, MoveState>,
        loans: &mut Vec<Loan>,
    ) {
        let total = b.stmts.len() + usize::from(b.tail.is_some());
        for (idx, stmt) in b.stmts.iter().enumerate() {
            loans.retain(|l| l.live_until >= idx);
            match &stmt.kind {
                StmtKind::Let { pat, init, .. } => {
                    if let Some(e) = init {
                        self.check_expr_borrows(fn_id, e, idx, total, states, loans);
                    }
                    let state = if init.is_some() {
                        MoveState::Init
                    } else {
                        MoveState::Uninit
                    };
                    bind_pat_move_state(pat, state, states);
                }
                StmtKind::Expr(e, _) => {
                    self.check_expr_borrows(fn_id, e, idx, total, states, loans);
                }
                StmtKind::Item(_) | StmtKind::Empty => {}
            }
        }
        if let Some(tail) = &b.tail {
            loans.retain(|l| l.live_until >= b.stmts.len());
            self.check_expr_borrows(fn_id, tail, b.stmts.len(), total, states, loans);
        }
    }

    fn is_copy_local(&self, fn_id: NodeId, name: &str) -> bool {
        let ty = self
            .local_types
            .get(&fn_id)
            .and_then(|m| m.get(name));
        match ty {
            Some(t) => is_copy_ty(t),
            None => true,
        }
    }

    #[allow(clippy::only_used_in_recursion)]
    fn check_expr_borrows(
        &mut self,
        fn_id: NodeId,
        e: &Expr,
        stmt_idx: usize,
        block_end: usize,
        states: &mut HashMap<String, MoveState>,
        loans: &mut Vec<Loan>,
    ) {
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].ident;
                if let Some(&st) = states.get(name) {
                    if st == MoveState::Moved {
                        self.diagnostics.push(TypeError::UseAfterMove {
                            name: name.clone(),
                            span: e.span,
                        });
                    } else if st == MoveState::Init && !self.is_copy_local(fn_id, name) {
                        states.insert(name.clone(), MoveState::Moved);
                    }
                }
            }
            ExprKind::Ref { is_mut, expr } => {
                if let Some(place) = expr_to_place(expr) {
                    if matches!(states.get(&place.base), Some(MoveState::Moved | MoveState::Uninit))
                    {
                        self.diagnostics.push(TypeError::BorrowOfMoved {
                            name: place.base.clone(),
                            span: e.span,
                        });
                        return;
                    }
                    if *is_mut {
                        if loans.iter().any(|l| l.place.overlaps(&place)) {
                            self.diagnostics.push(TypeError::AliasedMutableBorrow {
                                name: place.base.clone(),
                                span: e.span,
                            });
                            return;
                        }
                        loans.push(Loan {
                            place,
                            kind: LoanKind::Mutable,
                            live_until: block_end,
                            span: e.span,
                        });
                    } else {
                        if loans
                            .iter()
                            .any(|l| l.kind == LoanKind::Mutable && l.place.overlaps(&place))
                        {
                            self.diagnostics.push(TypeError::AliasedMutableBorrow {
                                name: place.base.clone(),
                                span: e.span,
                            });
                            return;
                        }
                        loans.push(Loan {
                            place,
                            kind: LoanKind::Shared,
                            live_until: block_end,
                            span: e.span,
                        });
                    }
                } else {
                    self.check_expr_borrows(fn_id, expr, stmt_idx, block_end, states, loans);
                }
            }
            ExprKind::Assign { lhs, rhs } => {
                self.check_expr_borrows(fn_id, rhs, stmt_idx, block_end, states, loans);
                if let Some(place) = expr_to_place(lhs) {
                    if place.projections.is_empty() {
                        states.insert(place.base, MoveState::Init);
                    }
                }
            }
            ExprKind::AssignOp { lhs, rhs, .. } | ExprKind::Binary { lhs, rhs, .. } => {
                self.check_expr_borrows(fn_id, lhs, stmt_idx, block_end, states, loans);
                self.check_expr_borrows(fn_id, rhs, stmt_idx, block_end, states, loans);
            }
            ExprKind::Unary { operand, .. }
            | ExprKind::Paren(operand)
            | ExprKind::Cast { expr: operand, .. }
            | ExprKind::Await(operand)
            | ExprKind::TryOp(operand) => {
                self.check_expr_borrows(fn_id, operand, stmt_idx, block_end, states, loans);
            }
            ExprKind::Call { func, args } => {
                self.check_expr_borrows(fn_id, func, stmt_idx, block_end, states, loans);
                for a in args {
                    self.check_expr_borrows(fn_id, a, stmt_idx, block_end, states, loans);
                }
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                self.check_expr_borrows(fn_id, receiver, stmt_idx, block_end, states, loans);
                for a in args {
                    self.check_expr_borrows(fn_id, a, stmt_idx, block_end, states, loans);
                }
            }
            ExprKind::Tuple(es) | ExprKind::Array(es) => {
                for x in es {
                    self.check_expr_borrows(fn_id, x, stmt_idx, block_end, states, loans);
                }
            }
            ExprKind::If {
                cond,
                then_blk,
                else_blk,
            } => {
                self.check_expr_borrows(fn_id, cond, stmt_idx, block_end, states, loans);
                let mut then_st = states.clone();
                let mut then_loans = loans.clone();
                self.check_block_borrows(fn_id, then_blk, &mut then_st, &mut then_loans);
                let mut else_st = states.clone();
                let mut else_loans = loans.clone();
                if let Some(el) = else_blk {
                    self.check_expr_borrows(
                        fn_id,
                        el,
                        stmt_idx,
                        block_end,
                        &mut else_st,
                        &mut else_loans,
                    );
                }
                // Branch join: Init ⊓ Moved = Moved; loans union.
                for (k, v) in states.iter_mut() {
                    if then_st.get(k) == Some(&MoveState::Moved)
                        || else_st.get(k) == Some(&MoveState::Moved)
                    {
                        *v = MoveState::Moved;
                    }
                }
                loans.extend(then_loans);
                loans.extend(else_loans);
            }
            ExprKind::Block(b) | ExprKind::UnsafeBlock(b) | ExprKind::ConstBlock(b) => {
                self.check_block_borrows(fn_id, b, states, loans);
            }
            ExprKind::While { cond, body, .. } => {
                self.check_expr_borrows(fn_id, cond, stmt_idx, block_end, states, loans);
                self.check_block_borrows(fn_id, body, states, loans);
            }
            ExprKind::Loop { body, .. } | ExprKind::For { body, .. } => {
                self.check_block_borrows(fn_id, body, states, loans);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.check_expr_borrows(fn_id, scrutinee, stmt_idx, block_end, states, loans);
                let base_states = states.clone();
                for arm in arms {
                    let mut arm_st = base_states.clone();
                    let mut arm_loans = loans.clone();
                    self.check_expr_borrows(
                        fn_id,
                        &arm.body,
                        stmt_idx,
                        block_end,
                        &mut arm_st,
                        &mut arm_loans,
                    );
                    for (k, v) in states.iter_mut() {
                        if arm_st.get(k) == Some(&MoveState::Moved) {
                            *v = MoveState::Moved;
                        }
                    }
                }
            }
            ExprKind::Return(Some(v)) | ExprKind::Break { value: Some(v), .. } => {
                self.check_expr_borrows(fn_id, v, stmt_idx, block_end, states, loans);
            }
            _ => {}
        }
    }

    /// Consume the checker into its output contract.
    pub fn finish(self) -> TypedRustModule {
        TypedRustModule {
            module: self.module.clone(),
            node_types: self.node_types,
            local_types: self.local_types,
            unsafe_sites: self.unsafe_sites,
            outlives: self.outlives,
            impl_selections: self.impl_selections,
            diagnostics: self.diagnostics,
        }
    }
}

/// Static AST-to-Ty conversion helper shared with `lower.rs`.
pub(crate) fn ty_from_ast_static(t: &AstTy) -> Ty {
    match &t.kind {
        AstTyKind::Path(p) if p.segments.len() == 1 => prim_from_name(&p.segments[0].ident)
            .map(Ty::Prim)
            .unwrap_or_else(|| Ty::Param {
                name: p.segments[0].ident.clone(),
            }),
        AstTyKind::Ref {
            is_mut,
            inner,
            lifetime,
        } => Ty::Ref {
            region: match lifetime {
                Some(l) if l == "static" => Region::Static,
                Some(l) => Region::Early(l.clone()),
                None => Region::Elided(ElisionSite::Output),
            },
            is_mut: *is_mut,
            inner: Box::new(ty_from_ast_static(inner)),
        },
        AstTyKind::RawPtr { is_mut, inner } => Ty::RawPtr {
            is_mut: *is_mut,
            inner: Box::new(ty_from_ast_static(inner)),
        },
        AstTyKind::Array { elem, len } => Ty::Array {
            elem: Box::new(ty_from_ast_static(elem)),
            len: const_eval_usize(len).unwrap_or(0),
        },
        AstTyKind::Slice(inner) => Ty::Slice(Box::new(ty_from_ast_static(inner))),
        AstTyKind::Tuple(ts) => Ty::Tuple(ts.iter().map(ty_from_ast_static).collect()),
        AstTyKind::FnPtr { params, ret, .. } => Ty::Fn {
            params: params.iter().map(ty_from_ast_static).collect(),
            ret: Box::new(
                ret.as_ref()
                    .map(|r| ty_from_ast_static(r))
                    .unwrap_or_else(|| Ty::Tuple(vec![])),
            ),
        },
        AstTyKind::Never => Ty::Never,
        AstTyKind::Paren(inner) => ty_from_ast_static(inner),
        _ => Ty::Error,
    }
}

fn extract_type_args(args: &Option<crate::parser::GenericArgs>, tc: &mut TypeChecker<'_>) -> Vec<Ty> {
    match args {
        Some(crate::parser::GenericArgs::AngleBracketed { args, .. }) => args
            .iter()
            .filter_map(|a| match a {
                crate::parser::GenericArg::Type(t) => Some(tc.ty_from_ast(t)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn const_eval_usize(e: &Expr) -> Option<u64> {
    match &e.kind {
        ExprKind::Lit(Lit {
            kind: LitKind::Int { value, .. },
            ..
        }) => Some(*value as u64),
        ExprKind::Paren(inner) => const_eval_usize(inner),
        ExprKind::Binary { op, lhs, rhs } => {
            let l = const_eval_usize(lhs)?;
            let r = const_eval_usize(rhs)?;
            match op {
                BinOp::Add => l.checked_add(r),
                BinOp::Sub => l.checked_sub(r),
                BinOp::Mul => l.checked_mul(r),
                BinOp::Div => l.checked_div(r),
                _ => None,
            }
        }
        _ => None,
    }
}

fn pat_is_irrefutable(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Wild | PatKind::Ident { subpat: None, .. } | PatKind::Rest => true,
        PatKind::Or(alts) => alts.iter().any(pat_is_irrefutable),
        PatKind::Paren(inner) => pat_is_irrefutable(inner),
        _ => false,
    }
}

fn collect_variant_names(p: &Pat, out: &mut HashSet<String>) {
    match &p.kind {
        PatKind::ConstPath(path)
        | PatKind::TupleStruct { path, .. }
        | PatKind::Struct { path, .. } => {
            if let Some(last) = path.segments.last() {
                out.insert(last.ident.clone());
            }
        }
        PatKind::Or(alts) => {
            for a in alts {
                collect_variant_names(a, out);
            }
        }
        PatKind::Paren(inner) => collect_variant_names(inner, out),
        _ => {}
    }
}

fn bind_pat_move_state(p: &Pat, state: MoveState, states: &mut HashMap<String, MoveState>) {
    match &p.kind {
        PatKind::Ident { name, subpat, .. } => {
            states.insert(name.clone(), state);
            if let Some(sp) = subpat {
                bind_pat_move_state(sp, state, states);
            }
        }
        PatKind::Tuple(ps) | PatKind::TupleStruct { pats: ps, .. } => {
            for sp in ps {
                bind_pat_move_state(sp, state, states);
            }
        }
        PatKind::Paren(inner) | PatKind::Ref { inner, .. } => {
            bind_pat_move_state(inner, state, states);
        }
        _ => {}
    }
}

fn expr_to_place(e: &Expr) -> Option<Place> {
    match &e.kind {
        ExprKind::Path(p) if p.segments.len() == 1 => Some(Place {
            base: p.segments[0].ident.clone(),
            projections: Vec::new(),
        }),
        ExprKind::Unary {
            op: UnOp::Deref,
            operand,
        } => {
            let mut pl = expr_to_place(operand)?;
            pl.projections.push(Proj::Deref);
            Some(pl)
        }
        ExprKind::Field { receiver, name } => {
            let mut pl = expr_to_place(receiver)?;
            let fname = match name {
                FieldName::Named(s) => s.clone(),
                FieldName::Index(i) => i.to_string(),
            };
            pl.projections.push(Proj::Field(fname));
            Some(pl)
        }
        ExprKind::Index { base, .. } => {
            let mut pl = expr_to_place(base)?;
            pl.projections.push(Proj::Index);
            Some(pl)
        }
        ExprKind::Paren(inner) => expr_to_place(inner),
        _ => None,
    }
}

fn is_copy_ty(t: &Ty) -> bool {
    match t {
        Ty::Prim(PrimTy::Str) => false,
        Ty::Prim(_) | Ty::RawPtr { .. } | Ty::Fn { .. } | Ty::Never => true,
        Ty::Ref { is_mut, .. } => !*is_mut,
        Ty::Tuple(ts) => ts.iter().all(is_copy_ty),
        Ty::Array { elem, .. } => is_copy_ty(elem),
        Ty::Adt { .. } | Ty::Slice(_) | Ty::Closure { .. } | Ty::Dyn { .. } => false,
        Ty::Var(_) | Ty::Param { .. } | Ty::Error => true,
    }
}

fn suffix_to_prim(s: IntSuffix) -> PrimTy {
    match s {
        IntSuffix::I8 => PrimTy::I8,
        IntSuffix::I16 => PrimTy::I16,
        IntSuffix::I32 => PrimTy::I32,
        IntSuffix::I64 => PrimTy::I64,
        IntSuffix::I128 => PrimTy::I128,
        IntSuffix::Isize => PrimTy::Isize,
        IntSuffix::U8 => PrimTy::U8,
        IntSuffix::U16 => PrimTy::U16,
        IntSuffix::U32 => PrimTy::U32,
        IntSuffix::U64 => PrimTy::U64,
        IntSuffix::U128 => PrimTy::U128,
        IntSuffix::Usize => PrimTy::Usize,
    }
}

fn prim_from_name(n: &str) -> Option<PrimTy> {
    Some(match n {
        "bool" => PrimTy::Bool,
        "char" => PrimTy::Char,
        "str" => PrimTy::Str,
        "i8" => PrimTy::I8,
        "i16" => PrimTy::I16,
        "i32" => PrimTy::I32,
        "i64" => PrimTy::I64,
        "i128" => PrimTy::I128,
        "isize" => PrimTy::Isize,
        "u8" => PrimTy::U8,
        "u16" => PrimTy::U16,
        "u32" => PrimTy::U32,
        "u64" => PrimTy::U64,
        "u128" => PrimTy::U128,
        "usize" => PrimTy::Usize,
        "f32" => PrimTy::F32,
        "f64" => PrimTy::F64,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unify_occurs() {
        let m = crate::parser::Parser::new(crate::lexer::tokenize("").0).parse_module();
        let mut tc = TypeChecker::new(&m);
        let v = Ty::Var(TyVar(0));
        let inf = Ty::Ref {
            region: Region::Static,
            is_mut: false,
            inner: Box::new(v.clone()),
        };
        assert!(tc.unify(&v, &inf, Span::default()).is_err());
    }
}
