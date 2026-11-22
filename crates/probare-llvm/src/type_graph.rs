//! Struct / `container_of` type-compatibility graph and CFI helpers (`type_graph.rs`, Primitive 3).
//!
//! Constructs an UNCONTAINED-style static `TypeGraph` over C / LLVM struct layouts
//! (`!DICompositeType` DWARF definitions + `%struct.*` IR types) and lowers
//! `container_of` downcasts and indirect-call signatures into quantifier-free
//! [`probare_ir::SafetyPredicate::TypeConfusion`] and [`probare_ir::SafetyPredicate::CfiViolation`]
//! obligations.

use std::collections::HashMap;

use probare_core::mutant;
use probare_ir::{Formula, Term};

use crate::ir::{Inst, Module, Operand, Type};

/// Field metadata within a [`TypeNode`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldInfo {
    /// Field identifier.
    pub name: String,
    /// Byte offset from the start of the enclosing struct.
    pub offset: u64,
    /// Embedded struct `type_id` (`0` for primitive non-struct fields).
    pub type_id: u32,
    /// Field size in bytes.
    pub size: u64,
}

/// Struct node in the [`TypeGraph`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeNode {
    /// Deterministic 1-based struct type identifier.
    pub type_id: u32,
    /// Unqualified C struct name (e.g., `"list_head"`, `"usb_device"`).
    pub name: String,
    /// Total byte size (`sizeof(struct)`).
    pub size: u64,
    /// Ordered field descriptors.
    pub fields: Vec<FieldInfo>,
}

/// Static `container_of` type-compatibility graph extracted from an LLVM [`Module`].
#[derive(Debug, Clone, Default)]
pub struct TypeGraph {
    /// Mapping `type_id -> TypeNode`.
    pub types: HashMap<u32, TypeNode>,
    /// Mapping from struct name (`"foo"` or `"%struct.foo"`) to `type_id`.
    pub name_to_id: HashMap<String, u32>,
    /// Index `(field_type_id, byte_offset) -> Vec<enclosing_type_id>`.
    pub field_index: HashMap<(u32, u64), Vec<u32>>,
    /// Discovered `(source_type, target_type, field_type, offset)` downcast edges.
    pub edges: Vec<(u32, u32, u32, u64)>,
}

impl TypeGraph {
    /// Resolves a struct type name (`"%struct.foo"` or `"foo"`) to its `type_id`, if known.
    pub fn resolve_struct_id(&self, raw_name: &str) -> Option<u32> {
        if let Some(&id) = self.name_to_id.get(raw_name) {
            return Some(id);
        }
        let stripped = raw_name
            .trim_start_matches('%')
            .trim_start_matches("struct.")
            .trim_start_matches("union.");
        self.name_to_id.get(stripped).copied()
    }

    /// Computes the UNCONTAINED field-compatibility formula:
    /// `OR_{tid in field_index[(field_type_id, offset)]} (actual_type == tid)`.
    pub fn check_compatibility(
        &self,
        actual_type: Term,
        field_type_id: u32,
        offset: u64,
    ) -> Formula {
        if mutant!("M315", true, false) {
            return Formula::False;
        }
        let lookup_offset = if mutant!("M317", true, false) {
            offset.saturating_sub(8)
        } else {
            offset
        };
        let compatible_types = self
            .field_index
            .get(&(field_type_id, lookup_offset))
            .cloned()
            .unwrap_or_default();
        if compatible_types.is_empty() {
            Formula::False
        } else {
            let disjuncts: Vec<Formula> = compatible_types
                .into_iter()
                .map(|tid| Formula::eq(actual_type.clone(), Term::bv_lit(u128::from(tid), 32)))
                .collect();
            Formula::or(disjuncts)
        }
    }
}

/// Builds the [`TypeGraph`] from `module`'s DWARF struct metadata, IR `%struct.*` layouts,
/// and `container_of` call sites.
pub fn build_type_graph(module: &Module) -> TypeGraph {
    let mut types: HashMap<u32, TypeNode> = HashMap::new();
    let mut name_to_id: HashMap<String, u32> = HashMap::new();
    let mut field_index: HashMap<(u32, u64), Vec<u32>> = HashMap::new();
    let mut next_tid: u32 = 1;

    // 1. Register DWARF struct definitions in deterministic C declaration order.
    for ds in &module.debug_info.dwarf_structs {
        let tid = next_tid;
        next_tid += 1;
        name_to_id.insert(ds.name.clone(), tid);
        name_to_id.insert(format!("%struct.{}", ds.name), tid);
    }

    // 2. Register any IR `%struct.*` definitions absent from DWARF metadata.
    for (ir_name, _) in &module.structs {
        let clean = ir_name
            .trim_start_matches('%')
            .trim_start_matches("struct.")
            .trim_start_matches("union.")
            .to_string();
        if !name_to_id.contains_key(ir_name) && !name_to_id.contains_key(&clean) {
            let tid = next_tid;
            next_tid += 1;
            name_to_id.insert(clean, tid);
            name_to_id.insert(ir_name.clone(), tid);
        } else if let Some(&existing) = name_to_id.get(&clean) {
            name_to_id.insert(ir_name.clone(), existing);
        }
    }

    // 3. Populate `TypeNode`s and `(field_type_id, offset)` index from DWARF structs.
    for ds in &module.debug_info.dwarf_structs {
        let Some(&tid) = name_to_id.get(&ds.name) else {
            continue;
        };
        let mut fields = Vec::new();
        for df in &ds.fields {
            let ftid = df
                .target_struct_name
                .as_ref()
                .and_then(|sn| name_to_id.get(sn).copied())
                .unwrap_or(0);
            if ftid != 0 {
                field_index
                    .entry((ftid, df.offset_bytes))
                    .or_default()
                    .push(tid);
            }
            fields.push(FieldInfo {
                name: df.name.clone(),
                offset: df.offset_bytes,
                type_id: ftid,
                size: df.size_bytes,
            });
        }
        types.insert(
            tid,
            TypeNode {
                type_id: tid,
                name: ds.name.clone(),
                size: ds.size_bytes,
                fields,
            },
        );
    }

    // 4. Fill in any IR-only structs not already populated by DWARF.
    for (ir_name, layout) in &module.structs {
        let Some(&tid) = name_to_id.get(ir_name) else {
            continue;
        };
        if types.contains_key(&tid) {
            continue;
        }
        let clean = ir_name
            .trim_start_matches('%')
            .trim_start_matches("struct.")
            .trim_start_matches("union.")
            .to_string();
        let mut fields = Vec::new();
        for (fidx, (fty, foff)) in layout.fields.iter().enumerate() {
            let ftid = match fty {
                Type::Other(sub_s) => name_to_id.get(sub_s).copied().unwrap_or(0),
                _ => 0,
            };
            if ftid != 0 {
                field_index.entry((ftid, *foff)).or_default().push(tid);
            }
            fields.push(FieldInfo {
                name: format!("field_{fidx}"),
                offset: *foff,
                type_id: ftid,
                size: 8,
            });
        }
        types.insert(
            tid,
            TypeNode {
                type_id: tid,
                name: clean,
                size: layout.size,
                fields,
            },
        );
    }

    // 5. Discover static `container_of` downcast edges across functions.
    let mut edges: Vec<(u32, u32, u32, u64)> = Vec::new();
    for func in &module.functions {
        let mut local_types: HashMap<String, u32> = HashMap::new();
        for block in &func.blocks {
            for inst in &block.insts {
                match inst {
                    Inst::Alloca {
                        ty: Type::Other(sname),
                        result,
                    } => {
                        if let Some(&tid) = name_to_id.get(sname) {
                            local_types.insert(result.clone(), tid);
                        }
                    }
                    Inst::GetElementPtr {
                        base: Operand::Local(b),
                        result,
                        ..
                    } => {
                        if let Some(&tid) = local_types.get(b) {
                            local_types.insert(result.clone(), tid);
                        }
                    }
                    Inst::Call {
                        callee,
                        args,
                        result,
                        ..
                    } => {
                        if callee.ends_with("kmem_cache_alloc_typed") {
                            if let (Some((Operand::ConstInt(tid), _)), Some(res)) =
                                (args.first(), result)
                            {
                                local_types.insert(res.clone(), *tid as u32);
                            }
                        } else if callee.ends_with("__probare_container_of") && args.len() >= 4 {
                            if let (
                                Operand::Local(ptr_s),
                                Operand::ConstInt(target_tid),
                                Operand::ConstInt(field_tid),
                                Operand::ConstInt(off),
                            ) = (&args[0].0, &args[1].0, &args[2].0, &args[3].0)
                            {
                                let t_tid = *target_tid as u32;
                                let f_tid = *field_tid as u32;
                                let o_u64 = *off as u64;
                                if let Some(&src_tid) = local_types.get(ptr_s) {
                                    edges.push((src_tid, t_tid, f_tid, o_u64));
                                }
                                if let Some(res) = result {
                                    local_types.insert(res.clone(), t_tid);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    TypeGraph {
        types,
        name_to_id,
        field_index,
        edges,
    }
}
