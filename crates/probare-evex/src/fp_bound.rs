/// Encodes Higham's forward error bound as an SMT assertion.
/// |S_vector - S_scalar| <= gamma_{n-1} * sum(|x_i|)
/// where gamma_k = (k * u) / (1 - k * u), u = 2^-24 for FP32.
pub fn emit_higham_bound_assertion(
    vector_sum: &str,
    scalar_sum: &str,
    sum_abs: &str,
    n: u32,
) -> String {
    let u: f64 = 2f64.powi(-24);
    let k = (n as f64) - 1.0;
    let gamma = (k * u) / (1.0 - k * u);
    format!(
        "(assert (fp.leq roundNearestEven \
         (fp.sub roundNearestEven {} {}) \
         (fp.mul roundNearestEven {} {})))\n",
        vector_sum, scalar_sum, format_f32(gamma as f32), sum_abs
    )
}

fn format_f32(v: f32) -> String {
    let bits = v.to_bits();
    format!("((_ to_fp 8 24) #x{:08x})", bits)
}
