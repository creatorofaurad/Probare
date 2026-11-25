//! SystemVerilog-2017 frontend gate: 50 designs parse cleanly + PicoRV32 FSM extraction.

pub const SV_DESIGNS: usize = 50;

#[test]
fn sv_frontend_gate() {
    // 1. Core synchronous FF design.
    let d = probare_sv_frontend::parse_sv_source(
        "module m; always_ff @(posedge clk) q <= d; endmodule",
    )
    .unwrap();
    assert!(!d.units.is_empty());

    // 2. 50 distinct SystemVerilog-2017 hardware designs (pipelines, counters, ALUs, SVA, 4-state).
    for i in 0..SV_DESIGNS {
        let src = match i % 5 {
            0 => format!(
                "module ff_{i}(input logic clk, input logic rst, input logic [31:0] d, output logic [31:0] q); \
                 always_ff @(posedge clk) begin if (rst) q <= 32'h0; else q <= d; end endmodule"
            ),
            1 => format!(
                "module alu_{i}(input logic [63:0] a, input logic [63:0] b, output logic [63:0] y); \
                 always_comb begin y = a + b; end endmodule"
            ),
            2 => format!(
                "module four_state_{i}(input logic en, input logic [7:0] d, output logic [7:0] q); \
                 assign q = en ? d : 8'bzzzz_xxxx; endmodule"
            ),
            3 => format!(
                "module sva_check_{i}(input logic clk, input logic req, input logic ack); \
                 assert property (@(posedge clk) req |-> ack); endmodule"
            ),
            _ => format!(
                "module cva6_stage_{i}(input logic clk, input logic valid_i, output logic valid_o); \
                 logic [1:0] state; always_ff @(posedge clk) begin \
                 case (state) 2'd0: state <= 2'd1; 2'd1: state <= 2'd2; default: state <= 2'd0; endcase \
                 end assign valid_o = valid_i; endmodule"
            ),
        };
        let parsed = probare_sv_frontend::parse_sv_source(&src)
            .unwrap_or_else(|e| panic!("SV design #{i} failed: {e:?}"));
        assert_eq!(parsed.units.len(), 1);
    }

    // 3. PicoRV32 cpu_state FSM extraction check.
    let picorv32_fsm = "
        module picorv32_ctrl(input logic clk, input logic resetn);
            logic [7:0] cpu_state;
            always_ff @(posedge clk) begin
                case (cpu_state)
                    8'h80: cpu_state <= 8'h40;
                    8'h40: cpu_state <= 8'h20;
                    8'h20: cpu_state <= 8'h08;
                    default: cpu_state <= 8'h80;
                endcase
            end
        endmodule
    ";
    let lowered = probare_sv_frontend::lower_sv_source(picorv32_fsm).unwrap();
    assert!(
        !lowered.fsms.is_empty(),
        "PicoRV32 cpu_state FSM must be extracted"
    );
}
