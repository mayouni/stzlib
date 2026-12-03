//! Equations and ranges on doubles: the root of a linear equation, the discriminant and the two roots of a quadratic
//! one, linear interpolation and its inverse, clamping, and mapping a value from one range to another.
//!
//! Ported from `engine/src/solver.zig` at stzlib 9f08c4dec, function for function, with the same operations in the
//! same order, so every answer is the same double (Rust does not fuse a multiply and an add, nor does Zig by default).
//! NaN is an answer here, as in Zig: "no root" (a linear equation with a = 0, a quadratic with a negative
//! discriminant). `clamp` is Zig's `@max(min, @min(max, val))`, and Rust's `f64::max` and `f64::min` read a NaN as Zig's
//! `@max` and `@min` do: the other operand is the answer.
//!
//! The Zig file also has bisection, Newton's method, Simpson's rule and polynomial evaluation over a C array of
//! coefficients. No registered name reaches them (they are C exports only), so they are not part of this library.

pub fn linear(a: f64, b: f64) -> f64 {
    if a == 0.0 {
        return f64::NAN;
    }
    -b / a
}

pub fn quadratic_discriminant(a: f64, b: f64, c: f64) -> f64 {
    b * b - 4.0 * a * c
}

pub fn quadratic_root1(a: f64, b: f64, c: f64) -> f64 {
    if a == 0.0 {
        return linear(b, c);
    }
    let d = b * b - 4.0 * a * c;
    if d < 0.0 {
        return f64::NAN;
    }
    (-b + d.sqrt()) / (2.0 * a)
}

pub fn quadratic_root2(a: f64, b: f64, c: f64) -> f64 {
    if a == 0.0 {
        return linear(b, c);
    }
    let d = b * b - 4.0 * a * c;
    if d < 0.0 {
        return f64::NAN;
    }
    (-b - d.sqrt()) / (2.0 * a)
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn inverse_lerp(a: f64, b: f64, v: f64) -> f64 {
    if a == b {
        return 0.0;
    }
    (v - a) / (b - a)
}

pub fn clamp(val: f64, min_val: f64, max_val: f64) -> f64 {
    min_val.max(max_val.min(val))
}

pub fn map_range(val: f64, in_min: f64, in_max: f64, out_min: f64, out_max: f64) -> f64 {
    let t = inverse_lerp(in_min, in_max, val);
    lerp(out_min, out_max, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    // the Zig file's test blocks for the registered functions
    #[test]
    fn the_zig_test_blocks() {
        assert_eq!(linear(3.0, 6.0), -2.0);
        assert_eq!(linear(1.0, -5.0), 5.0);
        assert!(linear(0.0, 5.0).is_nan());
        assert_eq!(quadratic_discriminant(1.0, -2.0, 1.0), 0.0);
        assert_eq!(quadratic_root1(1.0, -3.0, 2.0), 2.0);
        assert_eq!(quadratic_root2(1.0, -3.0, 2.0), 1.0);
        assert!(quadratic_root1(1.0, 0.0, 1.0).is_nan());
        assert_eq!(lerp(0.0, 10.0, 0.5), 5.0);
        assert_eq!(inverse_lerp(0.0, 10.0, 5.0), 0.5);
        assert_eq!(clamp(5.0, 0.0, 10.0), 5.0);
        assert_eq!(clamp(-5.0, 0.0, 10.0), 0.0);
        assert_eq!(clamp(15.0, 0.0, 10.0), 10.0);
        assert_eq!(clamp(f64::NAN, 0.0, 10.0), 10.0);
        assert_eq!(map_range(5.0, 0.0, 10.0, 0.0, 100.0), 50.0);
    }
}
