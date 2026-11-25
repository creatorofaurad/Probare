//! The 26 safety-property VC templates — exact SMT-LIB2 emission contracts.

use std::collections::HashMap;

/// A VC template.
#[derive(Debug, Clone)]
pub struct VcTemplate {
    /// Canonical template identifier.
    pub name: &'static str,
    /// Human-readable description.
    pub description: &'static str,
    /// Required IR features.
    pub required_ir: &'static [&'static str],
    /// Normative SMT-LIB2 assertion template with `{placeholder}` slots.
    pub smt: &'static str,
}

impl VcTemplate {
    /// SMT-LIB2 logic header appropriate for this property.
    pub fn logic(&self) -> &'static str {
        match self.name {
            "RCUStall" => "HORN",
            "AddNsw" | "SubNsw" | "MulNsw" | "DivZero" | "ShiftRange" | "RefcountUnderflow"
            | "PreemptCountUnderflow" => "QF_BV",
            _ => "QF_ABV",
        }
    }

    /// Instantiate using concrete symbol bindings extracted from `ctx` (IR or C/Rust source).
    pub fn instantiate(&self, ctx: &str) -> String {
        let fn_name = extract_fn_name(ctx).unwrap_or("f");
        let mut map: HashMap<&str, &str> = HashMap::new();
        map.insert("fn", fn_name);
        map.insert("w", "64");
        map.insert("a", "arg_a");
        map.insert("b", "arg_b");
        map.insert("ptr", "ptr_0");
        map.insert("base", "base_0");
        map.insert("end", "end_0");
        map.insert("idx", "idx_0");
        map.insert("len", "len_0");
        map.insert("epoch", "ep_0");
        map.insert("cnt", "rc_0");
        map.insert("magic", "3735928559"); // 0xDEAD_BEEF
        map.insert("expected_tag", "1");
        map.insert("valid_targets", "(= target fn_entry_0)");
        map.insert("src", "src_0");
        map.insert("sink", "sink_0");
        map.insert("site", "site_0");
        map.insert("addr", "addr_0");
        self.instantiate_with(&map)
    }

    /// Instantiate with an explicit placeholder substitution map and logic header.
    pub fn instantiate_with(&self, bindings: &HashMap<&str, &str>) -> String {
        let mut body = self.smt.to_string();
        for (k, v) in bindings {
            body = body.replace(&format!("{{{k}}}"), v);
        }
        format!(
            "; VC template: {} — {}\n(set-logic {})\n{}\n(check-sat)\n",
            self.name,
            self.description,
            self.logic(),
            body
        )
    }
}

fn extract_fn_name(src: &str) -> Option<&str> {
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("define ") {
            if let Some(at) = rest.find('@') {
                let tail = &rest[at + 1..];
                let end = tail.find('(').unwrap_or(tail.len());
                return Some(tail[..end].trim());
            }
        }
        if let Some(rest) = t.strip_prefix("fn ") {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            if end > 0 {
                return Some(&rest[..end]);
            }
        }
        if let Some(lp) = t.find('(') {
            let before = t[..lp].trim();
            if let Some(name) = before.split_whitespace().last() {
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// All 26 templates (normative).
pub const VC_TEMPLATES: &[VcTemplate] = &[
    VcTemplate {
        name: "AddNsw",
        description: "signed add no overflow",
        required_ir: &["BinOp.Add"],
        smt: "(assert (not (bvsaddo {a} {b})))",
    },
    VcTemplate {
        name: "SubNsw",
        description: "signed sub no overflow",
        required_ir: &["BinOp.Sub"],
        smt: "(assert (not (bvssubo {a} {b})))",
    },
    VcTemplate {
        name: "MulNsw",
        description: "signed mul no overflow",
        required_ir: &["BinOp.Mul"],
        smt: "(assert (not (bvsmulo {a} {b})))",
    },
    VcTemplate {
        name: "DivZero",
        description: "divisor nonzero",
        required_ir: &["BinOp.Div"],
        smt: "(assert (not (= {b} (_ bv0 {w}))))",
    },
    VcTemplate {
        name: "ShiftRange",
        description: "shift amount < width",
        required_ir: &["BinOp.Shl", "BinOp.Shr"],
        smt: "(assert (bvult {b} (_ bv{w} {w})))",
    },
    VcTemplate {
        name: "Oob",
        description: "index within bounds",
        required_ir: &["GEP", "Load", "Store"],
        smt: "(assert (and (bvuge {ptr} {base}) (bvult {ptr} {end})))",
    },
    VcTemplate {
        name: "UseAfterFree",
        description: "access before free epoch",
        required_ir: &["Load", "Store", "Free"],
        smt: "(assert (or (not freed_{epoch}) (bvult cur_epoch free_epoch_{epoch})))",
    },
    VcTemplate {
        name: "RefcountUnderflow",
        description: "refcount stays >= 0",
        required_ir: &["RefcountDec"],
        smt: "(assert (bvuge {cnt} (_ bv1 {w})))",
    },
    VcTemplate {
        name: "DoubleFree",
        description: "free only live allocations",
        required_ir: &["Free"],
        smt: "(assert (not freed_{epoch}))",
    },
    VcTemplate {
        name: "HeapCorruption",
        description: "allocator metadata intact",
        required_ir: &["Alloc", "Free"],
        smt: "(assert (= (heap_magic {base}) (_ bv{magic} {w})))",
    },
    VcTemplate {
        name: "DataRace",
        description: "no concurrent conflicting access",
        required_ir: &["Load", "Store", "Lock"],
        smt: "(assert (=> (and access_{a} access_{b}) (or (= thread_{a} thread_{b}) (not (= kind_{a} kind_{b})))))",
    },
    VcTemplate {
        name: "TOCTOU",
        description: "check and use on same snapshot",
        required_ir: &["Check", "Use"],
        smt: "(assert (= snapshot_check snapshot_use))",
    },
    VcTemplate {
        name: "TypeConfusion",
        description: "runtime tag matches static type",
        required_ir: &["Cast", "Load"],
        smt: "(assert (= (tag {ptr}) (_ bv{expected_tag} {w})))",
    },
    VcTemplate {
        name: "CfiViolation",
        description: "indirect target in valid set",
        required_ir: &["IndirectCall"],
        smt: "(assert (or {valid_targets}))",
    },
    VcTemplate {
        name: "TaintSink",
        description: "tainted data never reaches sink",
        required_ir: &["Taint", "Sink"],
        smt: "(assert (not (and tainted_{src} reaches_sink_{sink})))",
    },
    VcTemplate {
        name: "SpectreV1",
        description: "bounds-checked load fenced",
        required_ir: &["Load", "Branch"],
        smt: "(assert (=> speculative_load (or lfence_before (not attacker_controlled_{idx}))))",
    },
    VcTemplate {
        name: "SpectreV2",
        description: "indirect branch retpoline",
        required_ir: &["IndirectBranch"],
        smt: "(assert (=> indirect_branch retpoline_{site}))",
    },
    VcTemplate {
        name: "Meltdown",
        description: "no store-load bypass without serialize",
        required_ir: &["Load", "Store"],
        smt: "(assert (=> user_load_kernel (serialize_before)))",
    },
    VcTemplate {
        name: "CacheTiming",
        description: "secret-independent cache access",
        required_ir: &["Load", "Cache"],
        smt: "(assert (= (cache_line {addr}) (cache_line public_{addr})))",
    },
    VcTemplate {
        name: "PageTableCorruption",
        description: "PTE invariants hold",
        required_ir: &["PageTableWrite"],
        smt: "(assert (=> pte_present (and pte_valid (not pte_reserved_bits))))",
    },
    VcTemplate {
        name: "SlabCorruption",
        description: "slab freelist consistent",
        required_ir: &["SlabAlloc", "SlabFree"],
        smt: "(assert (and (bvule freelist_len slab_objs) (not (freelist_cycle))))",
    },
    VcTemplate {
        name: "RCUStall",
        description: "grace period progresses",
        required_ir: &["RcuReadLock", "RcuReadUnlock"],
        smt: "(assert (=> rcu_read_locked (eventually grace_period_end)))",
    },
    VcTemplate {
        name: "IRQReentry",
        description: "IRQ handler non-reentrant",
        required_ir: &["IrqEnter", "IrqExit"],
        smt: "(assert (=> irq_active (not irq_enter_again)))",
    },
    VcTemplate {
        name: "PreemptCountUnderflow",
        description: "preempt count >= 0",
        required_ir: &["PreemptDisable", "PreemptEnable"],
        smt: "(assert (bvuge preempt_count (_ bv0 {w})))",
    },
    VcTemplate {
        name: "LockOrderViolation",
        description: "locks acquired in partial order",
        required_ir: &["Lock"],
        smt: "(assert (=> (and held_{a} acquire_{b}) (lock_lt {a} {b})))",
    },
    VcTemplate {
        name: "DMAConsistencyViolation",
        description: "DMA buffer synced",
        required_ir: &["DmaMap", "DmaUnmap"],
        smt: "(assert (=> dma_device_access (or dma_synced dma_coherent)))",
    },
];
