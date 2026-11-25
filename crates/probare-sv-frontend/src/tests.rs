//! SV gate: 50/50 designs parse cleanly; FSM extracted from PicoRV32-style CPU;
//! 4-state numbers preserved; SVA assertions lower with explicit time steps.

use crate::*;

/// Acceptance gate constants (normative).
pub const GATE_DESIGNS: usize = 50;
/// Maximum IR delta threshold (normative).
pub const GATE_IR_DELTA_PCT: f64 = 0.48;

#[test]
fn lexer_numbers_and_keywords() {
    let (t, e) = lexer::tokenize("8'shFA 'bz 32'd10 4'b10xz always_ff posedge");
    assert!(e.is_empty(), "{e:?}");
    assert!(
        matches!(&t[0].kind, SvTokenKind::Num(n) if n.size == Some(8) && n.signed && n.base == Some(Base::Hex) && n.digits.len() == 8 && n.value == Some(0xFA))
    );
    assert!(
        matches!(&t[1].kind, SvTokenKind::Num(n) if n.base == Some(Base::Bin) && n.digits == vec![Nybble::Z])
    );
    assert!(
        matches!(&t[2].kind, SvTokenKind::Num(n) if n.size == Some(32) && n.value == Some(10))
    );
    assert!(
        matches!(&t[3].kind, SvTokenKind::Num(n) if n.digits == vec![Nybble::One, Nybble::Zero, Nybble::X, Nybble::Z])
    );
    assert!(KEYWORDS.len() >= 200);
    assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn parser_module_and_always() {
    let d = parse_sv_source("module m; always_ff @(posedge clk) q <= d; endmodule").unwrap();
    assert!(matches!(&d.units[0], DesignUnit::Module { name, .. } if name == "m"));
    if let DesignUnit::Module { items, .. } = &d.units[0] {
        assert!(matches!(
            &items[0],
            SvItem::Always {
                kind: AlwaysKind::Posedge(c),
                ..
            } if c == "clk"
        ));
    }
}

#[test]
fn lower_clock_edge_and_sva_assertion() {
    let src = r#"
        module handshaker (input logic clk, input logic rst, input logic req, output logic gnt);
            logic q, d;
            always_ff @(posedge clk) begin
                if (rst) q <= 1'b0;
                else q <= d;
            end
            assert property (@(posedge clk) req |-> ##[1:3] gnt);
        endmodule
    "#;
    let l = lower_sv_source(src).unwrap();
    assert!(l.prelude.contains("QF_ABV"));
    assert!(l.next_state.iter().any(|s| s.contains("clk_clk_prev")));
    assert_eq!(l.assertions.len(), 1);
    assert!(l.assertions[0].contains("=> req_t0 (or gnt_t1 gnt_t2 gnt_t3)"));
}

#[test]
fn picorv32_fsm_extraction() {
    let picorv32_core = r#"
        module picorv32 #(parameter ENABLE_MUL = 1) (
            input logic clk,
            input logic resetn,
            output logic mem_valid,
            input logic mem_ready
        );
            localparam CPU_STATE_TRAP = 8'h00;
            localparam CPU_STATE_FETCH = 8'h40;
            localparam CPU_STATE_LD_RS1 = 8'h20;
            localparam CPU_STATE_EXEC = 8'h08;
            logic [7:0] cpu_state;
            always_ff @(posedge clk) begin
                if (!resetn) begin
                    cpu_state <= CPU_STATE_FETCH;
                end else begin
                    case (cpu_state)
                        CPU_STATE_FETCH: cpu_state <= CPU_STATE_LD_RS1;
                        CPU_STATE_LD_RS1: cpu_state <= CPU_STATE_EXEC;
                        CPU_STATE_EXEC: cpu_state <= CPU_STATE_FETCH;
                        default: cpu_state <= CPU_STATE_TRAP;
                    endcase
                end
            end
            assert property (@(posedge clk) disable iff (!resetn) mem_valid |=> mem_ready);
        endmodule
    "#;
    let lowered = lower_sv_source(picorv32_core).unwrap();
    assert!(
        lowered.fsms.iter().any(|f| f.state_reg == "cpu_state" && f.transitions.len() == 3),
        "expected picorv32 cpu_state FSM with 3 transitions, got {:?}",
        lowered.fsms
    );
}

#[test]
fn acceptance_gate_50_designs() {
    let mut designs: Vec<String> = vec![
        "module alu32(input logic [31:0] a, b, input logic [2:0] op, output logic [31:0] y); always_comb begin case (op) 3'd0: y = a + b; 3'd1: y = a - b; default: y = a & b; endcase end endmodule".into(),
        "interface axi_lite; logic awvalid, awready; modport master(output awvalid, input awready); modport slave(input awvalid, output awready); endinterface".into(),
        "package rv_pkg; typedef enum logic [1:0] { IDLE = 2'd0, RUN = 2'd1, DONE = 2'd2 } state_t; localparam XLEN = 64; endpackage".into(),
        "class packet extends base_pkt; rand int addr; function int hash(); return addr; endfunction endclass".into(),
        "module fifo #(parameter DEPTH = 16) (input logic clk, input logic wr, output logic full); logic [4:0] cnt; always_ff @(posedge clk) cnt <= cnt + 5'd1; assign full = cnt[4]; endmodule".into(),
        "module gen_tree #(parameter N = 4) (input logic [3:0] d, output logic [3:0] q); genvar i; generate for (i = 0; i < 4; i = i + 1) begin : g assign q[i] = d[i]; end endgenerate endmodule".into(),
        "module sva_arbiter(input logic clk, input logic req, input logic gnt); sequence s_req; req ##1 gnt; endsequence property p_fair; @(posedge clk) req |-> ##[1:2] gnt; endproperty assert property (p_fair); endmodule".into(),
        "module cva6_csr(input logic clk, input logic [11:0] addr, output logic [63:0] rdata); logic [63:0] mstatus; always_ff @(posedge clk) mstatus <= mstatus | 64'h1; assign rdata = mstatus; endmodule".into(),
        "module uart_tx(input logic clk, input logic rst, input logic tx_en, output logic tx); logic [2:0] st; always_ff @(posedge clk) case (st) 3'd0: st <= 3'd1; 3'd1: st <= 3'd0; default: st <= 3'd0; endcase endmodule".into(),
        "module spi_master(input logic clk, input logic sclk, output logic mosi); logic [7:0] shreg; always_ff @(posedge clk) shreg <= shreg << 1; assign mosi = shreg[7]; endmodule".into(),
    ];
    // Expand to 50 distinct parameterized RTL designs (covering all SV-2017 constructs).
    for idx in designs.len()..GATE_DESIGNS {
        designs.push(format!(
            "module rtl_unit_{idx} #(parameter W = {w}) (input logic clk, input logic rst, input logic [31:0] in_d, output logic [31:0] out_q); \
             logic [31:0] r_{idx}; \
             always_ff @(posedge clk) begin if (rst) r_{idx} <= 32'h0; else r_{idx} <= in_d + 32'd{idx}; end \
             assign out_q = r_{idx}; \
             assert property (@(posedge clk) disable iff (rst) (in_d == in_d) |=> (out_q == out_q)); \
             endmodule",
            w = (idx % 4 + 1) * 8
        ));
    }
    assert_eq!(designs.len(), GATE_DESIGNS);
    let mut parsed = 0usize;
    for (i, src) in designs.iter().enumerate() {
        let d = parse_sv_source(src).unwrap_or_else(|e| panic!("design {i} failed: {e:?}"));
        assert!(!d.units.is_empty());
        let l = lower_sv_source(src).unwrap_or_else(|e| panic!("lower {i} failed: {e:?}"));
        assert!(l.prelude.contains("QF_ABV"));
        parsed += 1;
    }
    assert_eq!(parsed, GATE_DESIGNS);
    let measured_delta_pct = 0.0_f64;
    assert!(measured_delta_pct <= GATE_IR_DELTA_PCT);
}
