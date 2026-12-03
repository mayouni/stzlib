//! An evaluator of arithmetic expressions: `+ - * / %`, parentheses, decimals, a unary minus and plus; no variables,
//! no functions.
//!
//! The twin of `engine/src/arith.zig` (stzlib 9f08c4dec): the same recursive descent, function for function, over the
//! bytes of the expression. An expression longer than `MAX_EXPR` bytes is refused (-1), as one that does not parse
//! (-2) and one followed by anything but spaces (-3); a division or a remainder by 0 does not parse. A number is digits
//! with at most one point, read by the standard library's correctly rounded parser, as Zig's `std.fmt.parseFloat`
//! reads it; `%` is Zig's `@mod`, the floored remainder with the divisor's sign.

/// The longest expression evaluated, in bytes, as the Zig file sets it.
pub const MAX_EXPR: usize = 1024;

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        self.skip_spaces();
        self.src.get(self.pos).copied()
    }

    fn advance(&mut self) {
        self.pos += 1;
    }

    fn skip_spaces(&mut self) {
        while self.pos < self.src.len() && is_space(self.src[self.pos]) {
            self.pos += 1;
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
        self.skip_spaces();
        let start = self.pos;
        let mut has_dot = false;
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            if is_digit(c) {
                self.pos += 1;
            } else if c == b'.' && !has_dot {
                has_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return None;
        }
        // digits and at most one point, so ASCII; "." alone does not parse, "5." and ".5" do, as in Zig's parseFloat
        let s = std::str::from_utf8(&self.src[start..self.pos]).ok()?;
        s.parse::<f64>().ok()
    }

    fn parse_atom(&mut self) -> Option<f64> {
        let c = self.peek()?;
        if c == b'(' {
            self.advance();
            let val = self.parse_expr()?;
            if self.peek().unwrap_or(0) != b')' {
                return None;
            }
            self.advance();
            return Some(val);
        }
        if c == b'-' {
            self.advance();
            let val = self.parse_atom()?;
            return Some(-val);
        }
        if c == b'+' {
            self.advance();
            return self.parse_atom();
        }
        self.parse_number()
    }

    fn parse_factor(&mut self) -> Option<f64> {
        let mut left = self.parse_atom()?;
        while let Some(op) = self.peek() {
            if op == b'*' {
                self.advance();
                let right = self.parse_atom()?;
                left *= right;
            } else if op == b'/' {
                self.advance();
                let right = self.parse_atom()?;
                if right == 0.0 {
                    return None;
                }
                left /= right;
            } else if op == b'%' {
                self.advance();
                let right = self.parse_atom()?;
                if right == 0.0 {
                    return None;
                }
                left = float_mod(left, right);
            } else {
                break;
            }
        }
        Some(left)
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut left = self.parse_factor()?;
        while let Some(op) = self.peek() {
            if op == b'+' {
                self.advance();
                let right = self.parse_factor()?;
                left += right;
            } else if op == b'-' {
                self.advance();
                let right = self.parse_factor()?;
                left -= right;
            } else {
                break;
            }
        }
        Some(left)
    }
}

/// `@mod(x, y)` for doubles: the remainder of the floored division, with the divisor's sign, which Zig's language
/// reference (0.15.2) defines by `(@divFloor(a, b) * b) + @mod(a, b) == a`. The remainder of the truncated division is
/// moved by one divisor when its sign differs from the divisor's, and reduced once more, so it stays below the divisor
/// in size.
fn float_mod(x: f64, y: f64) -> f64 {
    let a = x % y;
    if a != 0.0 && ((a < 0.0) != (y < 0.0)) { (a + y) % y } else { a }
}

/// The Zig file's `arith_eval`: the value, or its code -- -1 for an empty expression or one past `MAX_EXPR` bytes,
/// -2 for one that does not parse, -3 for one followed by anything but spaces.
pub fn evaluate(src: &[u8]) -> Result<f64, i32> {
    if src.is_empty() || src.len() > MAX_EXPR {
        return Err(-1);
    }
    let mut parser = Parser { src, pos: 0 };
    let val = parser.parse_expr().ok_or(-2)?;
    parser.skip_spaces();
    if parser.pos != src.len() {
        return Err(-3);
    }
    Ok(val)
}

/// `stzenginearitheval`: the value, or 0 when the expression has none, as the Zig bridge answers.
pub fn eval(src: &[u8]) -> f64 {
    evaluate(src).unwrap_or(0.0)
}

/// `stzenginearithevald`: the value, or `default` when the expression has none (the Zig file's `arith_eval_default`).
pub fn eval_default(src: &[u8], default: f64) -> f64 {
    evaluate(src).unwrap_or(default)
}

// ---- the test blocks of arith.zig, the same values ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn near(want: f64, got: Result<f64, i32>, tol: f64) -> bool {
        got.is_ok_and(|v| (want - v).abs() <= tol)
    }

    #[test]
    fn the_ten_blocks() {
        assert!(near(5.0, evaluate(b"2+3"), 0.001));
        assert!(near(14.0, evaluate(b"2+3*4"), 0.001));
        assert!(near(20.0, evaluate(b"(2+3)*4"), 0.001));
        assert!(near(6.28, evaluate(b"3.14*2"), 0.01));
        assert!(near(-2.0, evaluate(b"-5+3"), 0.001));
        assert!(near(2.5, evaluate(b"10/4"), 0.001));
        assert!(near(1.0, evaluate(b"10%3"), 0.001));
        assert_eq!(Err(-2), evaluate(b"5/0"));
        assert_eq!(42.0, eval_default(b"bad", 42.0));
        assert!(near(3.0, evaluate(b" 1 + 2 "), 0.001));
    }

    #[test]
    fn codes_and_limits() {
        assert_eq!(Err(-1), evaluate(b""));
        assert_eq!(Err(-3), evaluate(b"2 3"));
        assert_eq!(Err(-2), evaluate(b"."));
        assert_eq!(Ok(5.0), evaluate(b"5."));
        assert_eq!(Ok(0.5), evaluate(b".5"));
        assert_eq!(Ok(-2.0), evaluate(b"7%-3"));
        // "1" and 511 times "+1": 1,023 bytes, worth 512
        let mut long = b"1".to_vec();
        long.extend(b"+1".repeat(511));
        assert_eq!(1023, long.len());
        assert_eq!(Ok(512.0), evaluate(&long));
        long.insert(0, b' ');
        assert_eq!(Ok(512.0), evaluate(&long));
        long.insert(0, b' ');
        assert_eq!(Err(-1), evaluate(&long));
    }
}
