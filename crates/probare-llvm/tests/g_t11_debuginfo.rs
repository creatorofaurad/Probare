//! Lane G integration and oracle tests for Task T11 (source mapping).
//! SPEC: T11.R001..T11.R010

use probare_llvm::debuginfo::{DebugInfoTable, SourceLocation};

#[test]
fn test_t11_parse_real_dilocations() {
    let ir = r#"
        define i32 @add(i32 %a, i32 %b) !dbg !6 {
        entry:
          %0 = add nsw i32 %a, %b, !dbg !10
          ret i32 %0, !dbg !11
        }

        !llvm.dbg.cu = !{!0}
        !llvm.module.flags = !{!3, !4, !5}

        !0 = distinct !DICompileUnit(language: DW_LANG_C99, file: !1)
        !1 = !DIFile(filename: "add.c", directory: "/home/user")
        !6 = distinct !DISubprogram(name: "add", scope: !1, file: !1, line: 1)
        !10 = !DILocation(line: 2, column: 12, scope: !6)
        !11 = !DILocation(line: 3, column: 5, scope: !6)
    "#;

    let dbg = DebugInfoTable::parse(ir);
    let loc10 = dbg.get_location(10);
    assert_eq!(
        loc10,
        Some(&SourceLocation {
            file: "add.c".into(),
            line: 2,
            col: 12,
        })
    );

    let loc11 = dbg.get_location(11);
    assert_eq!(
        loc11,
        Some(&SourceLocation {
            file: "add.c".into(),
            line: 3,
            col: 5,
        })
    );
}

#[test]
fn test_t11_missing_debug_metadata_returns_none() {
    // SPEC: T11.R003, T11.R008 (never fabricate)
    let ir = r#"
        define i32 @add(i32 %a, i32 %b) {
        entry:
          %0 = add nsw i32 %a, %b
          ret i32 %0
        }
    "#;

    let dbg = DebugInfoTable::parse(ir);
    assert!(dbg.get_location(1).is_none());
    assert!(dbg.locations.is_empty());
}

#[test]
fn test_t11_obligations_carry_dbg_source_line() {
    let ir = r#"
        define i32 @add_overflow(i32 %a, i32 %b) !dbg !6 {
        entry:
          %0 = add nsw i32 %a, %b, !dbg !10
          ret i32 %0, !dbg !11
        }

        !1 = !DIFile(filename: "add.c", directory: "/tmp")
        !6 = distinct !DISubprogram(name: "add_overflow", scope: !1, file: !1, line: 1)
        !10 = !DILocation(line: 47, column: 12, scope: !6)
        !11 = !DILocation(line: 48, column: 5, scope: !6)
    "#;

    let report = probare_llvm::verify_ll(ir);
    assert_eq!(report.outcome.code(), "refuted");
    assert_eq!(report.functions.len(), 1);
    assert_eq!(report.functions[0].obligations.len(), 1);
    assert_eq!(report.functions[0].obligations[0].dbg_id, Some(10));
    assert_eq!(report.functions[0].obligations[0].source_line, Some(47));
}
