//! The solver group: stz_wasm_entry.zig's four wrappers, and the eight C-ABI functions solver.zig exports of its own.
//! The equations are the committed Rust port's (engine/rust/solver/src/solver.rs); the polynomial evaluation, which
//! that port leaves out (Haro registers no name for it), is solver.zig's evalPoly, carried here.

use crate::mem;
use crate::solver_port as s;

/// solver.zig's evalPoly: sum of coeffs[i] * x^i for i in 0..=degree, the power built by multiplication.
fn eval_poly(coeffs: *const f64, degree: usize, x: f64) -> f64 {
    let mut result = 0.0;
    let mut power = 1.0;
    // 0..degree + 1; a degree of usize's largest leaves nothing to sum (the Zig's bound wraps to 0)
    let n = degree.checked_add(1).unwrap_or(0);
    for i in 0..n {
        result += mem::f64_at(coeffs, i) * power;
        power *= x;
    }
    result
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solve_linear(a: f64, b: f64) -> f64 {
    s::linear(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_quad_root1(a: f64, b: f64, c: f64) -> f64 {
    s::quadratic_root1(a, b, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_quad_root2(a: f64, b: f64, c: f64) -> f64 {
    s::quadratic_root2(a, b, c)
}

/// The polynomial whose degree + 1 coefficients (lowest first) are at `ptr`, at x.
#[unsafe(no_mangle)]
pub extern "C" fn stz_poly_eval(ptr: u32, degree: usize, x: f64) -> f64 {
    eval_poly(mem::at(ptr), degree, x)
}

// ---- solver.zig's own exports ----------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_linear(a: f64, b: f64) -> f64 {
    s::linear(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_quadratic_discriminant(a: f64, b: f64, c: f64) -> f64 {
    s::quadratic_discriminant(a, b, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_quadratic_root1(a: f64, b: f64, c: f64) -> f64 {
    s::quadratic_root1(a, b, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_quadratic_root2(a: f64, b: f64, c: f64) -> f64 {
    s::quadratic_root2(a, b, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_lerp(a: f64, b: f64, t: f64) -> f64 {
    s::lerp(a, b, t)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_inverse_lerp(a: f64, b: f64, v: f64) -> f64 {
    s::inverse_lerp(a, b, v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_clamp(v: f64, mn: f64, mx: f64) -> f64 {
    s::clamp(v, mn, mx)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_solver_map_range(v: f64, imn: f64, imx: f64, omn: f64, omx: f64) -> f64 {
    s::map_range(v, imn, imx, omn, omx)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_polynomial_lowest_coefficient_first() {
        let c = [1.0_f64, 2.0, 3.0];
        // 1 + 2x + 3x^2 at x = 2: 1 + 4 + 12
        assert_eq!(super::eval_poly(c.as_ptr(), 2, 2.0), 17.0);
        assert_eq!(super::eval_poly(c.as_ptr(), 0, 5.0), 1.0);
    }
}
