//! The expression language of the list group: a text such as `@item > 3 and isString(@item)` is compiled into a small
//! bytecode, then evaluated over one item at a time, for Map, Filter, Reduce, FindW and every ...W function. The Rust
//! twin of the engine's expr.zig (stzlib 9f08c4dec), with the same grammar, precedence, bytecode and coercions.
//!
//! The language, as expr.zig implements it:
//!
//! * literals: `42` (an integer; one larger than i64::MAX reads as 0), `3.14` and `3.` (a float; no exponent form),
//!   `"text"` or `'text'` (no
//!   escapes; an unclosed quote runs to the end of the text), `true`, `false`;
//! * placeholders, in any case: `@item`, `@i`, `@accumulator` (or `@value`), `@numberofitems`, `@char`; a word with
//!   further leading `@` is read without them, so `@isString(...)` is `isString(...)` and `@@item` is `@item`;
//! * `This[e]`: the list element at the 1-based index `e`, null outside the list or when no list is given;
//! * operators, loosest first: `or`; `and`; `not`; one comparison `= == != <> < > <= >=` (not chained); `+ -`;
//!   `* / %`; unary `-`; then calls, literals, placeholders and `( )`;
//! * functions, in any case: one argument -- isString isNumber isList isBool isNull isUppercase isLowercase isEven
//!   isOdd isPositive isNegative isLetter isDigit isSpace isAlphanumeric isVowel isConsonant isPunctuation isArabic
//!   (isArabicLetter) isLatin (isLatinLetter) len ascii (codepoint) lower upper abs type sqrt floor ceil round trim
//!   reversed number string; two -- min max contains startsWith endsWith left right repeat indexOf; three -- substr if
//!   replace.
//!
//! A text the grammar refuses compiles to None. Evaluation answers a value: a value of the wrong kind answers null,
//! false, 0 or the value unchanged, as each operation says -- except in the few places where Zig stops the host,
//! listed next.
//!
//! Where this file answers differently from expr.zig, on purpose (the desk's two kinds, each marked where it happens):
//!
//! * a text is answered whole. expr.zig builds the results of lower, upper, reversed, string, replace and repeat in an
//!   8,192-byte scratch buffer per evaluation, and answers the argument unchanged (or "") once it is full; string()
//!   of a float also empties past 32 bytes. Here every text is owned and complete;
//! * a stop of the host becomes a panic with a message, which the seam turns into a refusal: an infinite or
//!   out-of-range float read as an integer (Zig's @intFromFloat check; a NaN passes that check and reads as
//!   i64::MIN, here too, see `int_of_float`), `abs(i64::MIN)`, `i64::MIN / -1`, `i64::MIN % -1` (Zig never returns
//!   from that one), an overflowing repeat() length, a nesting deeper than [`MAX_DEPTH`] (Zig recurses until its
//!   stack ends), and a text result too large to allocate;
//! * `replace` with an old text longer than the text compares inside the text only; expr.zig reads past its end;
//! * number() of a decimal text with `_` separators that needs Zig's slow rounding path answers the nearest float,
//!   where Zig's misreads it (see `zig_parse_float`).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::c_int;

use crate::ffi;

// ─── The value ───

/// One value of the language. A text owns its bytes (Zig's points into the source, the item or the scratch buffer);
/// a list carries only its element count, as Zig's `initList`, which is what isList() and len() read of a `This[...]`
/// element.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    List(usize),
}

impl Val {
    /// Zig's `isTruthy`: null is false; a bool is itself; a number is true when it is not 0 (a NaN is true); a text
    /// when it is not empty; a list when it has elements.
    pub fn is_truthy(&self) -> bool {
        V::of(self).is_truthy()
    }

    /// Zig's `asFloat`: a number as a float, a bool as 1.0 or 0.0, anything else 0.0.
    pub fn as_float(&self) -> f64 {
        V::of(self).as_float()
    }

    /// Zig's `asInt`: an integer as itself, a float truncated toward zero (a NaN as i64::MIN, as Zig answers it), a
    /// bool as 1 or 0, anything else 0.
    ///
    /// # Panics
    /// On a float whose integer part no i64 holds (an infinity, or outside [-2^63, 2^63)), where Zig's
    /// `@intFromFloat` stops the host.
    pub fn as_int(&self) -> i64 {
        V::of(self).as_int()
    }
}

/// The value on the evaluation stack: a `Val` whose text may borrow from the program's source or from the context
/// (the item, the accumulator, the character), as Zig's slices do, so reading `@item` copies nothing.
#[derive(Clone, Debug)]
enum V<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Cow<'a, [u8]>),
    List(usize),
}

impl<'a> V<'a> {
    /// A borrowed view of a `Val`.
    fn of(v: &'a Val) -> V<'a> {
        match v {
            Val::Null => V::Null,
            Val::Bool(b) => V::Bool(*b),
            Val::Int(i) => V::Int(*i),
            Val::Float(f) => V::Float(*f),
            Val::Str(s) => V::Str(Cow::Borrowed(s)),
            Val::List(n) => V::List(*n),
        }
    }

    /// An owned `Val` taken onto the stack.
    fn owned(v: Val) -> V<'a> {
        match v {
            Val::Null => V::Null,
            Val::Bool(b) => V::Bool(b),
            Val::Int(i) => V::Int(i),
            Val::Float(f) => V::Float(f),
            Val::Str(s) => V::Str(Cow::Owned(s)),
            Val::List(n) => V::List(n),
        }
    }

    /// A constant text.
    fn text(s: &'static [u8]) -> V<'a> {
        V::Str(Cow::Borrowed(s))
    }

    /// The `Val` this value answers, its text copied out if it was borrowed.
    fn into_val(self) -> Val {
        match self {
            V::Null => Val::Null,
            V::Bool(b) => Val::Bool(b),
            V::Int(i) => Val::Int(i),
            V::Float(f) => Val::Float(f),
            V::Str(s) => Val::Str(s.into_owned()),
            V::List(n) => Val::List(n),
        }
    }

    /// An integer or a float (a bool is not a number here, as in Zig).
    fn is_num(&self) -> bool {
        matches!(self, V::Int(_) | V::Float(_))
    }

    fn is_truthy(&self) -> bool {
        match self {
            V::Null => false,
            V::Bool(b) => *b,
            V::Int(i) => *i != 0,
            V::Float(f) => *f != 0.0,
            V::Str(s) => !s.is_empty(),
            V::List(n) => *n != 0,
        }
    }

    fn as_float(&self) -> f64 {
        match self {
            // Zig's @floatFromInt: the nearest float, as `as` converts.
            V::Int(i) => *i as f64,
            V::Float(f) => *f,
            V::Bool(b) => f64::from(u8::from(*b)),
            _ => 0.0,
        }
    }

    fn as_int(&self) -> i64 {
        match self {
            V::Int(i) => *i,
            V::Float(f) => int_of_float(*f, "a float read as an integer"),
            V::Bool(b) => i64::from(*b),
            _ => 0,
        }
    }
}

/// Zig's `@intFromFloat`: the integer part of `f`, truncated toward zero. Where that part does not fit an i64 (an
/// infinity, or a float outside [-2^63, 2^63)) Zig's ReleaseSafe stops the host; here it is a panic, which the seam
/// turns into a refusal.
///
/// A NaN is the exception, measured on Zig 0.15.2 ReleaseSafe (the engine's build): its check lets a NaN through,
/// and the conversion answers what the x86-64 instruction answers for it, i64::MIN (the processor's "integer
/// indefinite"), for either sign. The host goes on, so this answers the same.
fn int_of_float(f: f64, what: &str) -> i64 {
    if f.is_nan() {
        return i64::MIN;
    }
    // -2^63 is exact in f64 and is i64::MIN; 2^63 is the first float past i64::MAX
    if !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&f) {
        panic!("expr: {what}: {f} has no integer part an i64 can hold");
    }
    // `as` is exact here: the check above leaves only floats whose integer part fits, and `as` truncates toward zero
    // as @intFromFloat does.
    f as i64
}

/// Zig's `@mod` on i64 (callers have refused b = 0): the remainder of the floored division, with the sign of `b`.
fn floored_mod(a: i64, b: i64) -> i64 {
    // checked_rem fails only for i64::MIN % -1, which Zig's @mod does not check: measured on Zig 0.15.2 ReleaseSafe,
    // the evaluation never returns (the process spins until it is killed). Here it is a panic.
    let r = a.checked_rem(b).unwrap_or_else(|| panic!("expr: {a} % {b} overflows an i64"));
    if r != 0 && ((r < 0) != (b < 0)) { r + b } else { r }
}

/// A length or a position as an i64 (Zig's @intCast); no text in memory is longer than i64::MAX bytes.
fn to_i64(n: usize) -> i64 {
    i64::try_from(n).expect("expr: a length fits an i64")
}

/// A count argument (left, right, repeat, substr's length) as Zig takes it: `@intCast(@max(n, 0))`.
fn count_of(n: i64) -> usize {
    usize::try_from(n.max(0)).expect("expr: a non-negative i64 fits a usize on this target")
}

// ─── Bytecode ───

/// The functions of the language (Zig's `fn_*` ops), each with the number of arguments the parser reads for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fun {
    IsString,
    IsNumber,
    IsList,
    IsBool,
    IsNull,
    IsUppercase,
    IsLowercase,
    IsEven,
    IsOdd,
    IsPositive,
    IsNegative,
    IsLetter,
    IsDigit,
    IsSpace,
    IsAlphanumeric,
    IsVowel,
    IsConsonant,
    IsPunctuation,
    IsArabic,
    IsLatin,
    Len,
    Ascii,
    Lower,
    Upper,
    Abs,
    Type,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Trim,
    Reversed,
    Number,
    String,
    Min,
    Max,
    Contains,
    StartsWith,
    EndsWith,
    Left,
    Right,
    Substr,
    If,
    Replace,
    Repeat,
    IndexOf,
}

impl Fun {
    /// The arguments Zig's parseCall reads: its one-, two- and three-argument groups.
    fn arity(self) -> usize {
        match self {
            Fun::Min
            | Fun::Max
            | Fun::Contains
            | Fun::StartsWith
            | Fun::EndsWith
            | Fun::Left
            | Fun::Right
            | Fun::Repeat
            | Fun::IndexOf => 2,
            Fun::Substr | Fun::If | Fun::Replace => 3,
            _ => 1,
        }
    }
}

/// One instruction (Zig's `Inst`, its operand carried by the variant). Zig's `push_null` is left out: its compiler
/// never emits it.
#[derive(Clone, Copy, Debug)]
enum Op {
    PushInt(i64),
    PushFloat(f64),
    /// a string literal: `len` bytes of the program's source from `start`
    PushStr {
        start: usize,
        len: usize,
    },
    PushTrue,
    PushFalse,
    LoadItem,
    LoadIndex,
    LoadAccum,
    LoadCount,
    LoadChar,
    /// pops a 1-based index, pushes that element of the list
    LoadThisAt,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    Eq,
    Neq,
    Lt,
    Gt,
    Lte,
    Gte,
    And,
    Or,
    Not,
    Call(Fun),
}

/// A compiled expression: its bytecode and the source its string literals are cut from (Zig's `Program`).
#[derive(Clone, Debug)]
pub struct Program {
    code: Vec<Op>,
    source: Vec<u8>,
}

// ─── Tokenizer ───

/// A token's kind (Zig's `TTag`); a number carries its value, a placeholder the load it compiles to, a function
/// name its function.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tag {
    IntLit(i64),
    FloatLit(f64),
    StrLit,
    True,
    False,
    And,
    Or,
    Not,
    Var(Placeholder),
    This,
    Fun(Fun),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    Neq,
    Lt,
    Gt,
    Lte,
    Gte,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eof,
    Err,
}

/// The placeholder a `Tag::Var` names (kept apart from `Op` so `Tag` can compare by value).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placeholder {
    Item,
    Index,
    Accum,
    Count,
    Char,
}

/// A token: its kind and, for a string literal, where its bytes lie in the source.
#[derive(Clone, Copy, Debug)]
struct Token {
    tag: Tag,
    start: usize,
    len: usize,
}

/// The placeholders, matched first and ignoring case (Zig's classifyWord).
const PLACEHOLDERS: &[(&[u8], Placeholder)] = &[
    (b"@item", Placeholder::Item),
    (b"@i", Placeholder::Index),
    (b"@accumulator", Placeholder::Accum),
    (b"@value", Placeholder::Accum),
    (b"@numberofitems", Placeholder::Count),
    (b"@char", Placeholder::Char),
];

/// The keywords and function names, ignoring case (Zig's classifyWord, in its order).
const NAMES: &[(&[u8], Tag)] = &[
    (b"this", Tag::This),
    (b"true", Tag::True),
    (b"false", Tag::False),
    (b"and", Tag::And),
    (b"or", Tag::Or),
    (b"not", Tag::Not),
    (b"isstring", Tag::Fun(Fun::IsString)),
    (b"isnumber", Tag::Fun(Fun::IsNumber)),
    (b"islist", Tag::Fun(Fun::IsList)),
    (b"isbool", Tag::Fun(Fun::IsBool)),
    (b"isnull", Tag::Fun(Fun::IsNull)),
    (b"isuppercase", Tag::Fun(Fun::IsUppercase)),
    (b"islowercase", Tag::Fun(Fun::IsLowercase)),
    (b"iseven", Tag::Fun(Fun::IsEven)),
    (b"isodd", Tag::Fun(Fun::IsOdd)),
    (b"ispositive", Tag::Fun(Fun::IsPositive)),
    (b"isnegative", Tag::Fun(Fun::IsNegative)),
    (b"isletter", Tag::Fun(Fun::IsLetter)),
    (b"isdigit", Tag::Fun(Fun::IsDigit)),
    (b"isspace", Tag::Fun(Fun::IsSpace)),
    (b"isalphanumeric", Tag::Fun(Fun::IsAlphanumeric)),
    (b"isvowel", Tag::Fun(Fun::IsVowel)),
    (b"isconsonant", Tag::Fun(Fun::IsConsonant)),
    (b"ispunctuation", Tag::Fun(Fun::IsPunctuation)),
    (b"isarabic", Tag::Fun(Fun::IsArabic)),
    (b"isarabicletter", Tag::Fun(Fun::IsArabic)),
    (b"islatin", Tag::Fun(Fun::IsLatin)),
    (b"islatinletter", Tag::Fun(Fun::IsLatin)),
    (b"len", Tag::Fun(Fun::Len)),
    (b"ascii", Tag::Fun(Fun::Ascii)),
    (b"codepoint", Tag::Fun(Fun::Ascii)),
    (b"lower", Tag::Fun(Fun::Lower)),
    (b"upper", Tag::Fun(Fun::Upper)),
    (b"abs", Tag::Fun(Fun::Abs)),
    (b"type", Tag::Fun(Fun::Type)),
    (b"sqrt", Tag::Fun(Fun::Sqrt)),
    (b"floor", Tag::Fun(Fun::Floor)),
    (b"ceil", Tag::Fun(Fun::Ceil)),
    (b"round", Tag::Fun(Fun::Round)),
    (b"trim", Tag::Fun(Fun::Trim)),
    (b"reversed", Tag::Fun(Fun::Reversed)),
    (b"number", Tag::Fun(Fun::Number)),
    (b"string", Tag::Fun(Fun::String)),
    (b"min", Tag::Fun(Fun::Min)),
    (b"max", Tag::Fun(Fun::Max)),
    (b"contains", Tag::Fun(Fun::Contains)),
    (b"startswith", Tag::Fun(Fun::StartsWith)),
    (b"endswith", Tag::Fun(Fun::EndsWith)),
    (b"left", Tag::Fun(Fun::Left)),
    (b"right", Tag::Fun(Fun::Right)),
    (b"substr", Tag::Fun(Fun::Substr)),
    (b"if", Tag::Fun(Fun::If)),
    (b"replace", Tag::Fun(Fun::Replace)),
    (b"repeat", Tag::Fun(Fun::Repeat)),
    (b"indexof", Tag::Fun(Fun::IndexOf)),
];

/// Zig's classifyWord. A placeholder is matched first; any other word starting with `@` is read again without that
/// `@` (Zig recurses; this loops, which ends the same way without a stack frame per `@`). Zig lowercases only the
/// first 32 bytes of the word; every name is shorter than that, so comparing the whole word ignoring case answers the
/// same.
fn classify_word(word: &[u8]) -> Tag {
    let mut w = word;
    loop {
        if let Some((_, v)) = PLACEHOLDERS.iter().find(|(name, _)| w.eq_ignore_ascii_case(name)) {
            return Tag::Var(*v);
        }
        if w.len() > 1 && w[0] == b'@' {
            w = &w[1..];
        } else {
            break;
        }
    }
    NAMES.iter().find(|(name, _)| w.eq_ignore_ascii_case(name)).map_or(Tag::Err, |(_, tag)| *tag)
}

/// Zig's isAlpha: an ASCII letter or `_`.
fn is_alpha(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

/// Zig's tokenize: the token at `*pos`, after blanks (space, tab, CR, LF); `*pos` moves past it.
fn next_token(src: &[u8], pos: &mut usize) -> Token {
    while *pos < src.len() && matches!(src[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
    let start = *pos;
    if start >= src.len() {
        return Token { tag: Tag::Eof, start, len: 0 };
    }
    let c = src[start];
    let tok = |tag: Tag, end: usize| Token { tag, start, len: end - start };
    let next_is = |at: usize, b: u8| at < src.len() && src[at] == b;

    // operators and delimiters
    let single = match c {
        b'+' => Some(Tag::Plus),
        b'*' => Some(Tag::Star),
        b'/' => Some(Tag::Slash),
        b'%' => Some(Tag::Percent),
        b'(' => Some(Tag::LParen),
        b')' => Some(Tag::RParen),
        b'[' => Some(Tag::LBracket),
        b']' => Some(Tag::RBracket),
        b',' => Some(Tag::Comma),
        b'-' => Some(Tag::Minus),
        _ => None,
    };
    if let Some(tag) = single {
        *pos += 1;
        return tok(tag, *pos);
    }
    match c {
        b'!' => {
            // `!=`; a lone `!` is an error token
            *pos += 1;
            if next_is(*pos, b'=') {
                *pos += 1;
                return tok(Tag::Neq, *pos);
            }
            return tok(Tag::Err, *pos);
        }
        b'<' => {
            *pos += 1;
            if next_is(*pos, b'=') {
                *pos += 1;
                return tok(Tag::Lte, *pos);
            }
            if next_is(*pos, b'>') {
                *pos += 1;
                return tok(Tag::Neq, *pos);
            }
            return tok(Tag::Lt, *pos);
        }
        b'>' => {
            *pos += 1;
            if next_is(*pos, b'=') {
                *pos += 1;
                return tok(Tag::Gte, *pos);
            }
            return tok(Tag::Gt, *pos);
        }
        b'=' => {
            // `=` and `==` are one operator
            *pos += 1;
            if next_is(*pos, b'=') {
                *pos += 1;
            }
            return tok(Tag::Eq, *pos);
        }
        _ => {}
    }

    // a string literal: the token is its content, without the quotes; an unclosed quote runs to the end
    if c == b'"' || c == b'\'' {
        *pos += 1;
        let s_start = *pos;
        while *pos < src.len() && src[*pos] != c {
            *pos += 1;
        }
        let s_end = *pos;
        if *pos < src.len() {
            *pos += 1;
        }
        return Token { tag: Tag::StrLit, start: s_start, len: s_end - s_start };
    }

    // a number: digits, then a float if a `.` follows (with or without digits after it). Zig answers 0 for a literal
    // its parsers refuse, which here is only an integer past i64.
    if c.is_ascii_digit() {
        let mut is_float = false;
        while *pos < src.len() && src[*pos].is_ascii_digit() {
            *pos += 1;
        }
        if next_is(*pos, b'.') {
            is_float = true;
            *pos += 1;
            while *pos < src.len() && src[*pos].is_ascii_digit() {
                *pos += 1;
            }
        }
        let text = &src[start..*pos];
        let tag = if is_float {
            Tag::FloatLit(zig_parse_float(text).unwrap_or(0.0))
        } else {
            Tag::IntLit(zig_parse_int(text).unwrap_or(0))
        };
        return tok(tag, *pos);
    }

    // a word: a placeholder, a keyword or a function name (letters, digits, `_` and `@`)
    if c == b'@' || is_alpha(c) {
        while *pos < src.len() && (is_alpha(src[*pos]) || src[*pos].is_ascii_digit() || src[*pos] == b'@') {
            *pos += 1;
        }
        return tok(classify_word(&src[start..*pos]), *pos);
    }

    *pos += 1;
    tok(Tag::Err, *pos)
}

// ─── Compiler (recursive descent to bytecode) ───

/// How deep the parser may nest (parentheses, function arguments, `This[...]`, `not` and unary `-` chains). Zig has
/// no bound and recurses until its stack ends, which stops the host; here a deeper text is refused with a panic.
/// Measured in a release build: 1000 levels of parentheses, calls or `This[...]` need at most 320 KiB of stack, and
/// `not` or `-` chains 96 KiB, so a 1 MiB thread holds the deepest text this accepts (the test
/// `deep_nesting_fits_a_small_stack` checks it).
pub const MAX_DEPTH: usize = 1000;

/// Zig's Compiler: the source, the token being looked at, the code so far, and whether an error was met.
struct Compiler<'s> {
    src: &'s [u8],
    pos: usize,
    cur: Token,
    code: Vec<Op>,
    had_error: bool,
    depth: usize,
}

// The grammar (Zig's):
//   expr       = or_expr
//   or_expr    = and_expr ('or' and_expr)*
//   and_expr   = not_expr ('and' not_expr)*
//   not_expr   = 'not' not_expr | comparison
//   comparison = addition (('='|'!='|'<'|'>'|'<='|'>=') addition)?
//   addition   = multiply (('+'|'-') multiply)*
//   multiply   = unary (('*'|'/'|'%') unary)*
//   unary      = '-' unary | call
//   call       = FUNC '(' expr (',' expr)* ')' | primary      -- as many arguments as the function takes
//   primary    = NUMBER | STRING | 'true' | 'false' | VAR | 'This' '[' expr ']' | '(' expr ')'
impl<'s> Compiler<'s> {
    fn new(src: &'s [u8]) -> Compiler<'s> {
        let mut pos = 0;
        let cur = next_token(src, &mut pos);
        Compiler { src, pos, cur, code: Vec::new(), had_error: false, depth: 0 }
    }

    fn advance(&mut self) {
        self.cur = next_token(self.src, &mut self.pos);
    }

    fn emit(&mut self, op: Op) {
        self.code.push(op);
    }

    fn check(&self, tag: Tag) -> bool {
        self.cur.tag == tag
    }

    fn accept(&mut self, tag: Tag) -> bool {
        if self.check(tag) {
            self.advance();
            return true;
        }
        false
    }

    fn expect(&mut self, tag: Tag) {
        if !self.accept(tag) {
            self.had_error = true;
        }
    }

    /// Runs one nested parse, counting its depth against [`MAX_DEPTH`].
    fn nested(&mut self, parse: fn(&mut Compiler<'s>)) {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            panic!("expr: the expression nests deeper than {MAX_DEPTH} levels");
        }
        parse(self);
        self.depth -= 1;
    }

    fn parse_expr(&mut self) {
        // Once an error is met the text compiles to None whatever follows (Zig parses on, and answers null at the
        // end); stopping here answers the same and does not descend further.
        if self.had_error {
            return;
        }
        self.nested(Compiler::parse_or);
    }

    fn parse_or(&mut self) {
        self.parse_and();
        while self.accept(Tag::Or) {
            self.parse_and();
            self.emit(Op::Or);
        }
    }

    fn parse_and(&mut self) {
        self.parse_not();
        while self.accept(Tag::And) {
            self.parse_not();
            self.emit(Op::And);
        }
    }

    fn parse_not(&mut self) {
        if self.accept(Tag::Not) {
            self.nested(Compiler::parse_not);
            self.emit(Op::Not);
            return;
        }
        self.parse_comparison();
    }

    fn parse_comparison(&mut self) {
        self.parse_addition();
        let op = match self.cur.tag {
            Tag::Eq => Op::Eq,
            Tag::Neq => Op::Neq,
            Tag::Lt => Op::Lt,
            Tag::Gt => Op::Gt,
            Tag::Lte => Op::Lte,
            Tag::Gte => Op::Gte,
            _ => return,
        };
        self.advance();
        self.parse_addition();
        self.emit(op);
    }

    fn parse_addition(&mut self) {
        self.parse_multiply();
        loop {
            let op = match self.cur.tag {
                Tag::Plus => Op::Add,
                Tag::Minus => Op::Sub,
                _ => break,
            };
            self.advance();
            self.parse_multiply();
            self.emit(op);
        }
    }

    fn parse_multiply(&mut self) {
        self.parse_unary();
        loop {
            let op = match self.cur.tag {
                Tag::Star => Op::Mul,
                Tag::Slash => Op::Div,
                Tag::Percent => Op::Mod,
                _ => break,
            };
            self.advance();
            self.parse_unary();
            self.emit(op);
        }
    }

    fn parse_unary(&mut self) {
        if self.accept(Tag::Minus) {
            self.nested(Compiler::parse_unary);
            self.emit(Op::Neg);
            return;
        }
        self.parse_call();
    }

    fn parse_call(&mut self) {
        if let Tag::Fun(f) = self.cur.tag {
            self.advance();
            self.expect(Tag::LParen);
            self.parse_expr();
            for _ in 1..f.arity() {
                self.expect(Tag::Comma);
                self.parse_expr();
            }
            self.expect(Tag::RParen);
            self.emit(Op::Call(f));
            return;
        }
        self.parse_primary();
    }

    fn parse_primary(&mut self) {
        let op = match self.cur.tag {
            Tag::IntLit(i) => Op::PushInt(i),
            Tag::FloatLit(f) => Op::PushFloat(f),
            Tag::StrLit => Op::PushStr { start: self.cur.start, len: self.cur.len },
            Tag::True => Op::PushTrue,
            Tag::False => Op::PushFalse,
            Tag::Var(Placeholder::Item) => Op::LoadItem,
            Tag::Var(Placeholder::Index) => Op::LoadIndex,
            Tag::Var(Placeholder::Accum) => Op::LoadAccum,
            Tag::Var(Placeholder::Count) => Op::LoadCount,
            Tag::Var(Placeholder::Char) => Op::LoadChar,
            Tag::This => {
                // This[<index expr>]: the list element at that 1-based index
                self.advance();
                self.expect(Tag::LBracket);
                self.parse_expr();
                self.expect(Tag::RBracket);
                self.emit(Op::LoadThisAt);
                return;
            }
            Tag::LParen => {
                self.advance();
                self.parse_expr();
                self.expect(Tag::RParen);
                return;
            }
            _ => {
                self.had_error = true;
                return;
            }
        };
        self.emit(op);
        self.advance();
    }
}

/// Zig's stripBraces: leading blanks, tabs and `{`, and trailing blanks, tabs and `}`, removed.
fn strip_braces(src: &[u8]) -> &[u8] {
    let mut s = src;
    while let [b' ' | b'\t' | b'{', rest @ ..] = s {
        s = rest;
    }
    while let [rest @ .., b' ' | b'\t' | b'}'] = s {
        s = rest;
    }
    s
}

/// Compiles an expression (Zig's `compile`): None for an empty text (after the braces are stripped) or one the
/// grammar refuses -- an unknown word or character, a missing `(` `,` `)` `]`, a function name with no call, or
/// anything left after the expression (a second comparison, say).
///
/// # Panics
/// On a text that nests deeper than [`MAX_DEPTH`], where Zig recurses until its stack ends and stops the host.
pub fn compile(src: &[u8]) -> Option<Program> {
    if src.is_empty() {
        return None;
    }
    let stripped = strip_braces(src);
    if stripped.is_empty() {
        return None;
    }
    let source = stripped.to_vec();
    let code = {
        let mut comp = Compiler::new(&source);
        comp.parse_expr();
        if comp.had_error || comp.cur.tag != Tag::Eof {
            return None;
        }
        comp.code
    };
    Some(Program { code, source })
}

// ─── Evaluator ───

/// What an evaluation reads (Zig's `EvalCtx`). `list_get` answers the element at a 0-based index of the list
/// `This[...]` reads, which has `list_len` elements; without it `This[...]` is null.
pub struct EvalCtx<'a> {
    pub item: Val,
    pub index: i64,
    pub count: i64,
    pub accum: Val,
    pub char_val: Val,
    pub list_len: usize,
    pub list_get: Option<&'a dyn Fn(usize) -> Val>,
}

impl<'a> EvalCtx<'a> {
    /// Every field as Zig's defaults: null values, zero numbers, no list.
    pub fn new() -> EvalCtx<'a> {
        EvalCtx {
            item: Val::Null,
            index: 0,
            count: 0,
            accum: Val::Null,
            char_val: Val::Null,
            list_len: 0,
            list_get: None,
        }
    }
}

impl Default for EvalCtx<'_> {
    fn default() -> Self {
        EvalCtx::new()
    }
}

/// Zig's STACK_MAX: the evaluation stack holds 64 values. Zig handles a fuller stack without failing -- a push onto
/// a full stack is dropped and a pop from an empty one answers null -- and this evaluator does the same, so an
/// expression that needs more than 64 values answers what Zig answers.
const STACK_MAX: usize = 64;

struct Stack<'a> {
    items: Vec<V<'a>>,
}

impl<'a> Stack<'a> {
    fn push(&mut self, v: V<'a>) {
        if self.items.len() < STACK_MAX {
            self.items.push(v);
        }
    }

    fn pop(&mut self) -> V<'a> {
        self.items.pop().unwrap_or(V::Null)
    }
}

/// Evaluates a compiled expression (Zig's `eval`): the value on top of the stack at the end, or null.
///
/// # Panics
/// Where Zig's ReleaseSafe stops the host: an infinite or out-of-range float read as an integer (an index, a count,
/// isEven/isOdd, floor/ceil/round), abs or division overflowing an i64 (`abs` of i64::MIN, `i64::MIN / -1`,
/// `i64::MIN % -1`), or repeat's length overflowing; and when a text result cannot be allocated.
pub fn eval(prog: &Program, ctx: &mut EvalCtx) -> Val {
    run(prog, ctx)
}

fn run<'a>(prog: &'a Program, ctx: &'a EvalCtx<'_>) -> Val {
    let mut st = Stack { items: Vec::with_capacity(STACK_MAX) };
    for op in &prog.code {
        match *op {
            Op::PushInt(i) => st.push(V::Int(i)),
            Op::PushFloat(f) => st.push(V::Float(f)),
            Op::PushStr { start, len } => {
                // Zig checks the literal lies inside the source (it always does: the tokenizer cut it from there)
                let s = start.checked_add(len).and_then(|end| prog.source.get(start..end));
                st.push(s.map_or(V::text(b""), |s| V::Str(Cow::Borrowed(s))));
            }
            Op::PushTrue => st.push(V::Bool(true)),
            Op::PushFalse => st.push(V::Bool(false)),
            Op::LoadItem => st.push(V::of(&ctx.item)),
            Op::LoadIndex => st.push(V::Int(ctx.index)),
            Op::LoadAccum => st.push(V::of(&ctx.accum)),
            Op::LoadCount => st.push(V::Int(ctx.count)),
            Op::LoadChar => st.push(V::of(&ctx.char_val)),
            Op::LoadThisAt => {
                let idx1 = st.pop().as_int(); // 1-based
                let v = match ctx.list_get {
                    Some(get) if idx1 >= 1 && usize::try_from(idx1).is_ok_and(|i| i <= ctx.list_len) => {
                        let at = usize::try_from(idx1 - 1).expect("expr: an index of 1 or more fits a usize");
                        V::owned(get(at))
                    }
                    _ => V::Null,
                };
                st.push(v);
            }
            Op::Add => binary(&mut st, add),
            Op::Sub => binary(&mut st, sub),
            Op::Mul => binary(&mut st, mul),
            Op::Div => binary(&mut st, div),
            Op::Mod => binary(&mut st, modulo),
            Op::Neg => {
                let a = st.pop();
                st.push(neg(a));
            }
            Op::Eq => binary(&mut st, |a, b| V::Bool(equal(&a, &b))),
            Op::Neq => binary(&mut st, |a, b| V::Bool(!equal(&a, &b))),
            Op::Lt => binary(&mut st, |a, b| V::Bool(compare(&a, &b) < 0)),
            Op::Gt => binary(&mut st, |a, b| V::Bool(compare(&a, &b) > 0)),
            Op::Lte => binary(&mut st, |a, b| V::Bool(compare(&a, &b) <= 0)),
            Op::Gte => binary(&mut st, |a, b| V::Bool(compare(&a, &b) >= 0)),
            Op::And => binary(&mut st, |a, b| V::Bool(a.is_truthy() && b.is_truthy())),
            Op::Or => binary(&mut st, |a, b| V::Bool(a.is_truthy() || b.is_truthy())),
            Op::Not => {
                let a = st.pop();
                st.push(V::Bool(!a.is_truthy()));
            }
            Op::Call(f) => call(f, &mut st),
        }
    }
    st.items.pop().map_or(Val::Null, V::into_val)
}

/// Pops b, then a, and pushes f(a, b).
fn binary<'a>(st: &mut Stack<'a>, f: impl FnOnce(V<'a>, V<'a>) -> V<'a>) {
    let b = st.pop();
    let a = st.pop();
    st.push(f(a, b));
}

// ─── Value operations (Zig's valAdd ... valCmp) ───

/// `+`: integers add with wraparound (Zig's `+%`); numbers mixing a float add as floats; two texts join; anything
/// else is null (as Zig, also when the joined text cannot be allocated).
fn add<'a>(a: V<'a>, b: V<'a>) -> V<'a> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => V::Int(x.wrapping_add(y)),
        (a, b) if a.is_num() && b.is_num() => V::Float(a.as_float() + b.as_float()),
        (V::Str(x), V::Str(y)) => {
            let mut joined = Vec::new();
            match x.len().checked_add(y.len()).map(|n| joined.try_reserve_exact(n)) {
                Some(Ok(())) => {
                    joined.extend_from_slice(&x);
                    joined.extend_from_slice(&y);
                    V::Str(Cow::Owned(joined))
                }
                _ => V::Null,
            }
        }
        _ => V::Null,
    }
}

/// `-`: integers subtract with wraparound (Zig's `-%`); numbers mixing a float as floats; else null.
fn sub<'a>(a: V<'a>, b: V<'a>) -> V<'a> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => V::Int(x.wrapping_sub(y)),
        (a, b) if a.is_num() && b.is_num() => V::Float(a.as_float() - b.as_float()),
        _ => V::Null,
    }
}

/// `*`: integers multiply with wraparound (Zig's `*%`); numbers mixing a float as floats; else null.
fn mul<'a>(a: V<'a>, b: V<'a>) -> V<'a> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => V::Int(x.wrapping_mul(y)),
        (a, b) if a.is_num() && b.is_num() => V::Float(a.as_float() * b.as_float()),
        _ => V::Null,
    }
}

/// `/`: integers divide truncating toward zero (Zig's @divTrunc), null on a zero divisor; numbers mixing a float
/// divide as floats, null when the divisor is 0.0 or -0.0; else null.
fn div<'a>(a: V<'a>, b: V<'a>) -> V<'a> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => {
            if y == 0 {
                return V::Null;
            }
            // Zig's @divTrunc stops the host on i64::MIN / -1 (safety-checked); here it is a panic.
            V::Int(x.checked_div(y).unwrap_or_else(|| panic!("expr: {x} / {y} overflows an i64")))
        }
        (a, b) if a.is_num() && b.is_num() => {
            let bf = b.as_float();
            if bf == 0.0 {
                return V::Null;
            }
            V::Float(a.as_float() / bf)
        }
        _ => V::Null,
    }
}

/// `%`: integers only, the floored remainder (Zig's @mod: its sign is the divisor's), null on a zero divisor;
/// anything else, floats included, is null.
fn modulo<'a>(a: V<'a>, b: V<'a>) -> V<'a> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => {
            if y == 0 {
                return V::Null;
            }
            V::Int(floored_mod(x, y))
        }
        _ => V::Null,
    }
}

/// Unary `-`: an integer negated with wraparound (Zig's `-%`), a float negated, anything else null.
fn neg(a: V<'_>) -> V<'_> {
    match a {
        V::Int(i) => V::Int(i.wrapping_neg()),
        V::Float(f) => V::Float(-f),
        _ => V::Null,
    }
}

/// `=` (Zig's valEq): two values of one kind compare by value (null equals null; a list by its count); an integer
/// and a float compare as floats; any other pair of kinds is unequal (a text never equals a number).
fn equal(a: &V<'_>, b: &V<'_>) -> bool {
    match (a, b) {
        (V::Null, V::Null) => true,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Int(x), V::Int(y)) => x == y,
        (V::Float(x), V::Float(y)) => x == y,
        (V::Str(x), V::Str(y)) => x == y,
        (V::List(x), V::List(y)) => x == y,
        _ => a.is_num() && b.is_num() && a.as_float() == b.as_float(),
    }
}

/// `<` `>` `<=` `>=`, `min`, `max` (Zig's valCmp): -1, 0 or 1. Two numbers compare as floats (two integers too, so
/// past 2^53 they may tie); two texts compare byte by byte, a prefix first; any other pair -- a text and a number,
/// a bool, a null -- answers 0, so `<=` and `>=` are true and `<` and `>` false.
fn compare(a: &V<'_>, b: &V<'_>) -> i32 {
    if a.is_num() && b.is_num() {
        let (af, bf) = (a.as_float(), b.as_float());
        if af < bf {
            return -1;
        }
        if af > bf {
            return 1;
        }
        return 0;
    }
    if let (V::Str(x), V::Str(y)) = (a, b) {
        return match x.as_ref().cmp(y.as_ref()) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        };
    }
    0
}

// ─── Functions ───

/// Zig's ascii.lower / ascii.upper: ASCII letters only; every other byte unchanged.
fn ascii_lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

fn ascii_upper(b: u8) -> u8 {
    if b.is_ascii_lowercase() { b & 0xDF } else { b }
}

fn is_vowel(lc: u8) -> bool {
    matches!(lc, b'a' | b'e' | b'i' | b'o' | b'u')
}

/// A slice of a text, kept borrowed when it was borrowed (Zig answers a sub-slice of the same bytes).
fn slice_text(s: Cow<'_, [u8]>, start: usize, end: usize) -> Cow<'_, [u8]> {
    match s {
        Cow::Borrowed(b) => Cow::Borrowed(&b[start..end]),
        Cow::Owned(mut v) => {
            v.truncate(end);
            v.drain(..start);
            Cow::Owned(v)
        }
    }
}

/// Room for a text result of `n` bytes, or a panic: a result Zig would cut short (its scratch is full) is answered
/// whole here, and one too large to allocate is refused rather than stopping the host.
fn room_for(n: usize, what: &str) -> Vec<u8> {
    let mut v = Vec::new();
    if v.try_reserve_exact(n).is_err() {
        panic!("expr: {what}: a text of {n} bytes cannot be allocated");
    }
    v
}

/// Pops a function's arguments (the last first, as Zig) and pushes its answer.
fn call<'a>(f: Fun, st: &mut Stack<'a>) {
    let v = match f {
        Fun::IsString => V::Bool(matches!(st.pop(), V::Str(_))),
        Fun::IsNumber => V::Bool(st.pop().is_num()),
        Fun::IsList => V::Bool(matches!(st.pop(), V::List(_))),
        Fun::IsBool => V::Bool(matches!(st.pop(), V::Bool(_))),
        Fun::IsNull => V::Bool(matches!(st.pop(), V::Null)),
        Fun::IsUppercase | Fun::IsLowercase => {
            // ASCII letters only: some of one case and none of the other
            let a = st.pop();
            let (mut upper, mut lower) = (false, false);
            if let V::Str(s) = &a {
                upper = s.iter().any(u8::is_ascii_uppercase);
                lower = s.iter().any(u8::is_ascii_lowercase);
            }
            V::Bool(if f == Fun::IsUppercase { upper && !lower } else { lower && !upper })
        }
        Fun::IsEven | Fun::IsOdd => {
            // a number, read as an integer (a float truncated; Zig's asInt), then its floored remainder by 2
            let a = st.pop();
            let even = |a: &V<'_>| floored_mod(a.as_int(), 2) == 0;
            V::Bool(a.is_num() && (if f == Fun::IsEven { even(&a) } else { !even(&a) }))
        }
        Fun::IsPositive => {
            let a = st.pop();
            V::Bool(a.is_num() && a.as_float() > 0.0)
        }
        Fun::IsNegative => {
            let a = st.pop();
            V::Bool(a.is_num() && a.as_float() < 0.0)
        }
        Fun::IsLetter => V::Bool(all_chars_are(&st.pop(), Kind::Letter)),
        Fun::IsDigit => V::Bool(all_chars_are(&st.pop(), Kind::Digit)),
        Fun::IsAlphanumeric => V::Bool(all_chars_are(&st.pop(), Kind::Alphanumeric)),
        Fun::IsArabic => V::Bool(all_chars_are(&st.pop(), Kind::Arabic)),
        Fun::IsLatin => V::Bool(all_chars_are(&st.pop(), Kind::Latin)),
        Fun::IsSpace => V::Bool(all_bytes(&st.pop(), |c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))),
        Fun::IsVowel => V::Bool(all_bytes(&st.pop(), |c| is_vowel(ascii_lower(c)))),
        Fun::IsConsonant => V::Bool(all_bytes(&st.pop(), |c| c.is_ascii_alphabetic() && !is_vowel(ascii_lower(c)))),
        Fun::IsPunctuation => V::Bool(all_bytes(&st.pop(), |c| {
            matches!(c, 0x21..=0x2F | 0x3A..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E)
        })),
        Fun::Ascii => {
            // the code point of the first character (Ring's ascii() over ASCII); an invalid UTF-8 start answers its
            // first byte
            let a = st.pop();
            let cp = match &a {
                V::Str(s) if !s.is_empty() => {
                    let n = utf8_seq_len(s[0]).unwrap_or(1);
                    if n <= s.len() { utf8_decode(&s[..n]).unwrap_or(u32::from(s[0])) } else { u32::from(s[0]) }
                }
                _ => 0,
            };
            V::Int(i64::from(cp))
        }
        Fun::Len => match st.pop() {
            // a text's length in bytes, a list's element count, else 0
            V::Str(s) => V::Int(to_i64(s.len())),
            V::List(n) => V::Int(to_i64(n)),
            _ => V::Int(0),
        },
        Fun::Lower | Fun::Upper | Fun::Reversed => match st.pop() {
            // ASCII case only; reversed() reverses bytes, as Zig. Not a text: unchanged.
            // (Zig writes these into its scratch buffer and answers the text unchanged once it is full.)
            V::Str(s) => {
                let mut v = s.into_owned();
                match f {
                    Fun::Lower => v.iter_mut().for_each(|c| *c = ascii_lower(*c)),
                    Fun::Upper => v.iter_mut().for_each(|c| *c = ascii_upper(*c)),
                    _ => v.reverse(),
                }
                V::Str(Cow::Owned(v))
            }
            other => other,
        },
        Fun::Abs => match st.pop() {
            // Zig negates without wraparound, so abs of i64::MIN stops the host; here it is a panic
            V::Int(i) if i < 0 => V::Int(i.checked_neg().unwrap_or_else(|| panic!("expr: abs({i}) overflows an i64"))),
            V::Int(i) => V::Int(i),
            V::Float(x) => V::Float(x.abs()),
            _ => V::Int(0),
        },
        Fun::Type => V::text(match st.pop() {
            V::Null => b"null".as_slice(),
            V::Bool(_) => b"bool",
            V::Int(_) | V::Float(_) => b"number",
            V::Str(_) => b"string",
            V::List(_) => b"list",
        }),
        Fun::Sqrt => V::Float(st.pop().as_float().sqrt()),
        Fun::Floor => V::Int(int_of_float(st.pop().as_float().floor(), "floor()")),
        Fun::Ceil => V::Int(int_of_float(st.pop().as_float().ceil(), "ceil()")),
        // f64::round rounds half away from zero, as Zig's @round
        Fun::Round => V::Int(int_of_float(st.pop().as_float().round(), "round()")),
        Fun::Trim => match st.pop() {
            // spaces and tabs off both ends
            V::Str(s) => {
                let blank = |c: &u8| *c == b' ' || *c == b'\t';
                let start = s.iter().position(|c| !blank(c)).unwrap_or(s.len());
                let end = s.iter().rposition(|c| !blank(c)).map_or(start, |i| i + 1);
                V::Str(slice_text(s, start, end))
            }
            other => other,
        },
        Fun::Number => match st.pop() {
            // a text read as Zig's std.fmt.parseInt (base 10), else as its parseFloat, else 0
            a @ (V::Int(_) | V::Float(_)) => a,
            V::Str(s) => match zig_parse_int(&s) {
                Some(i) => V::Int(i),
                None => zig_parse_float(&s).map_or(V::Int(0), V::Float),
            },
            V::Bool(b) => V::Int(i64::from(b)),
            _ => V::Int(0),
        },
        Fun::String => match st.pop() {
            // Zig formats with "{d}" into 20 bytes (an integer) or 32 bytes (a float) of its scratch, and answers ""
            // when they do not suffice (a float past 32 characters, 1e40 say) or the scratch is full
            a @ V::Str(_) => a,
            V::Int(i) => V::Str(Cow::Owned(i.to_string().into_bytes())),
            V::Float(x) => V::Str(Cow::Owned(float_text(x))),
            V::Bool(b) => V::text(if b { b"true".as_slice() } else { b"false" }),
            V::Null => V::text(b"null"),
            V::List(_) => V::text(b"list"),
        },
        Fun::Min => {
            let b = st.pop();
            let a = st.pop();
            if compare(&a, &b) <= 0 { a } else { b }
        }
        Fun::Max => {
            let b = st.pop();
            let a = st.pop();
            if compare(&a, &b) >= 0 { a } else { b }
        }
        Fun::Contains => {
            // an empty needle is contained in every text
            let sub = st.pop();
            let hay = st.pop();
            match (&hay, &sub) {
                (V::Str(h), V::Str(n)) => {
                    V::Bool(if n.is_empty() || n.len() > h.len() { n.is_empty() } else { h.windows(n.len()).any(|w| w == &n[..]) })
                }
                _ => V::Bool(false),
            }
        }
        Fun::StartsWith => {
            let pre = st.pop();
            let s = st.pop();
            V::Bool(matches!((&s, &pre), (V::Str(s), V::Str(p)) if s.starts_with(p)))
        }
        Fun::EndsWith => {
            let suf = st.pop();
            let s = st.pop();
            V::Bool(matches!((&s, &suf), (V::Str(s), V::Str(x)) if s.ends_with(x)))
        }
        Fun::Left | Fun::Right => {
            // the first (or last) n bytes, n clamped to 0..len; not a text: ""
            let n = st.pop();
            match st.pop() {
                V::Str(s) => {
                    let take = count_of(n.as_int()).min(s.len());
                    let len = s.len();
                    V::Str(if f == Fun::Left { slice_text(s, 0, take) } else { slice_text(s, len - take, len) })
                }
                _ => V::text(b""),
            }
        }
        Fun::Substr => {
            // substr(s, start, n): n bytes from the 1-based start, both clamped to the text; not a text: ""
            let len_val = st.pop();
            let start_val = st.pop();
            match st.pop() {
                V::Str(s) => {
                    let slen = s.len();
                    let raw_start = start_val.as_int();
                    let start_1 = if raw_start < 1 { 0 } else { count_of(raw_start - 1) };
                    let start = start_1.min(slen);
                    let take = count_of(len_val.as_int()).min(slen - start);
                    V::Str(slice_text(s, start, start + take))
                }
                _ => V::text(b""),
            }
        }
        Fun::If => {
            let else_val = st.pop();
            let then_val = st.pop();
            let cond = st.pop();
            if cond.is_truthy() { then_val } else { else_val }
        }
        Fun::Replace => {
            let new = st.pop();
            let old = st.pop();
            match (st.pop(), &old, &new) {
                (V::Str(s), V::Str(old), V::Str(new)) => {
                    if old.is_empty() || s.is_empty() {
                        V::Str(s)
                    } else {
                        V::Str(Cow::Owned(replace_all(&s, old, new)))
                    }
                }
                _ => V::Null,
            }
        }
        Fun::Repeat => {
            // the text n times (n clamped to 0 or more); not a text: null
            let n_val = st.pop();
            match st.pop() {
                V::Str(s) => {
                    let n = count_of(n_val.as_int());
                    // Zig multiplies without wraparound, so an overflowing length stops the host; here a panic
                    let total = s.len().checked_mul(n).unwrap_or_else(|| {
                        panic!("expr: repeat(): {} bytes {n} times overflows", s.len())
                    });
                    if total == 0 {
                        V::text(b"")
                    } else {
                        // (Zig answers the text once, unrepeated, when its scratch cannot hold the result)
                        let mut out = room_for(total, "repeat()");
                        for _ in 0..n {
                            out.extend_from_slice(&s);
                        }
                        V::Str(Cow::Owned(out))
                    }
                }
                _ => V::Null,
            }
        }
        Fun::IndexOf => {
            // the 1-based byte position of the first occurrence, 0 when absent or the needle is empty
            let sub = st.pop();
            let hay = st.pop();
            match (&hay, &sub) {
                (V::Str(h), V::Str(s)) if !s.is_empty() && s.len() <= h.len() => {
                    V::Int(h.windows(s.len()).position(|w| w == &s[..]).map_or(0, |j| to_i64(j) + 1))
                }
                _ => V::Int(0),
            }
        }
    };
    st.push(v);
}

/// A non-empty text whose every byte passes `ok` (Zig's isSpace, isVowel, isConsonant, isPunctuation).
fn all_bytes(a: &V<'_>, ok: impl Fn(u8) -> bool) -> bool {
    matches!(a, V::Str(s) if !s.is_empty() && s.iter().all(|&c| ok(c)))
}

/// Zig's replace: every occurrence of `old` (not empty, and `s` not empty), left to right without overlap, replaced
/// by `new`. Zig sizes the result first, then writes it into its scratch, and answers `s` unchanged when the scratch
/// cannot hold it; here it is answered whole. When `old` is longer than `s`, Zig compares `old` with bytes past the
/// end of `s` (outside the text); here only the text is read, so nothing matches and `s` comes back unchanged.
fn replace_all(s: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let matches_at = |pos: usize| s.get(pos..pos + old.len()).is_some_and(|w| w == old);
    let last = s.len().saturating_sub(old.len());
    // first pass: the result's length, as Zig counts it
    let mut result_len: usize = 0;
    let mut pos = 0;
    while pos <= last {
        if matches_at(pos) {
            result_len = result_len.checked_add(new.len()).expect("expr: replace(): the result's length overflows");
            pos += old.len();
        } else {
            result_len += 1;
            pos += 1;
        }
    }
    result_len += s.len().saturating_sub(pos);
    // second pass: the result
    let mut out = room_for(result_len, "replace()");
    pos = 0;
    while pos <= last {
        if matches_at(pos) {
            out.extend_from_slice(new);
            pos += old.len();
        } else {
            out.push(s[pos]);
            pos += 1;
        }
    }
    if pos < s.len() {
        out.extend_from_slice(&s[pos..]);
    }
    out
}

/// Zig's "{d}" for an f64: the shortest decimal that reads back as the same float, never in exponent form; "nan"
/// (with a "-" when the sign bit is set), "inf", "-inf". Rust's Display prints the same digits for every finite
/// float and an infinity; only NaN is spelled differently, so it is spelled here.
fn float_text(f: f64) -> Vec<u8> {
    if f.is_nan() {
        return if f.is_sign_negative() { b"-nan".to_vec() } else { b"nan".to_vec() };
    }
    f.to_string().into_bytes()
}

// ─── Characters (Zig's allCharsAreKind, char.zig and unicode.zig, over utf8proc) ───

#[derive(Clone, Copy)]
enum Kind {
    Letter,
    Digit,
    Alphanumeric,
    Arabic,
    Latin,
}

/// Zig's allCharsAreKind: a non-empty text whose every code point is of the kind; an invalid or cut UTF-8 sequence
/// answers false.
fn all_chars_are(a: &V<'_>, kind: Kind) -> bool {
    let V::Str(s) = a else { return false };
    if s.is_empty() {
        return false;
    }
    let mut i = 0;
    while i < s.len() {
        let Some(n) = utf8_seq_len(s[i]) else { return false };
        if i + n > s.len() {
            return false;
        }
        let Some(cp) = utf8_decode(&s[i..i + n]) else { return false };
        let ok = match kind {
            Kind::Letter => is_letter(cp),
            Kind::Digit => is_digit(cp),
            Kind::Alphanumeric => is_letter(cp) || is_digit(cp),
            Kind::Arabic => is_arabic(cp),
            Kind::Latin => is_latin(cp),
        };
        if !ok {
            return false;
        }
        i += n;
    }
    true
}

/// Zig's std.unicode.utf8ByteSequenceLength: the length a UTF-8 sequence starting with `b` has, None for a byte that
/// cannot start one.
fn utf8_seq_len(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7F => Some(1),
        0xC0..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF7 => Some(4),
        _ => None,
    }
}

/// Zig's std.unicode.utf8Decode over 1 to 4 bytes: one byte answers itself; a longer sequence needs continuation
/// bytes and is refused when overlong, a surrogate half, or past U+10FFFF.
fn utf8_decode(b: &[u8]) -> Option<u32> {
    let cont = |c: u8| (c & 0xC0) == 0x80;
    let low6 = |c: u8| u32::from(c & 0x3F);
    match *b {
        [b0] => Some(u32::from(b0)),
        [b0, b1] => {
            if !cont(b1) {
                return None;
            }
            let v = (u32::from(b0 & 0x1F) << 6) | low6(b1);
            (v >= 0x80).then_some(v)
        }
        [b0, b1, b2] => {
            if !cont(b1) || !cont(b2) {
                return None;
            }
            let v = (u32::from(b0 & 0x0F) << 12) | (low6(b1) << 6) | low6(b2);
            (v >= 0x800 && !(0xD800..=0xDFFF).contains(&v)).then_some(v)
        }
        [b0, b1, b2, b3] => {
            if !cont(b1) || !cont(b2) || !cont(b3) {
                return None;
            }
            let v = (u32::from(b0 & 0x07) << 18) | (low6(b1) << 12) | (low6(b2) << 6) | low6(b3);
            ((0x10000..=0x10FFFF).contains(&v)).then_some(v)
        }
        _ => None,
    }
}

/// utf8proc's general category of a code point (unicode.zig's stz_unicode_category).
fn category(cp: u32) -> c_int {
    let cp = i32::try_from(cp).expect("expr: a decoded code point is at most U+10FFFF");
    // SAFETY: utf8proc_category reads utf8proc's static tables and accepts any i32 (out of range answers Cn).
    unsafe { ffi::utf8proc_category(cp) }
}

/// unicode.zig's stz_unicode_is_letter: categories Lu, Ll, Lt, Lm, Lo.
fn is_letter(cp: u32) -> bool {
    (ffi::CAT_LU..=ffi::CAT_LO).contains(&category(cp))
}

/// unicode.zig's stz_unicode_is_digit: category Nd.
fn is_digit(cp: u32) -> bool {
    category(cp) == ffi::CAT_ND
}

/// unicode.zig's stz_unicode_is_arabic (as stz_unicode's is_arabic): U+0600-06FF, U+0750-077F, U+08A0-08FF,
/// U+FB50-FDFF, U+FE70-FEFF, U+1EE00-1EEFF.
fn is_arabic(cp: u32) -> bool {
    (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0x08A0..=0x08FF).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
        || (0x1EE00..=0x1EEFF).contains(&cp)
}

/// unicode.zig's stz_unicode_is_latin (as stz_unicode's is_latin): A-Z, a-z, U+00C0-00FF but the multiplication and
/// division signs, U+0100-024F, U+0250-02AF, U+1E00-1EFF, U+2C60-2C7F, U+A720-A7FF, U+AB30-AB6F, U+FB00-FB06.
fn is_latin(cp: u32) -> bool {
    (0x0041..=0x005A).contains(&cp)
        || (0x0061..=0x007A).contains(&cp)
        || ((0x00C0..=0x00FF).contains(&cp) && cp != 0x00D7 && cp != 0x00F7)
        || (0x0100..=0x024F).contains(&cp)
        || (0x0250..=0x02AF).contains(&cp)
        || (0x1E00..=0x1EFF).contains(&cp)
        || (0x2C60..=0x2C7F).contains(&cp)
        || (0xA720..=0xA7FF).contains(&cp)
        || (0xAB30..=0xAB6F).contains(&cp)
        || (0xFB00..=0xFB06).contains(&cp)
}

// ─── Numbers from text (Zig 0.15's std.fmt.parseInt and parseFloat, which expr.zig calls) ───

/// Zig's std.fmt.parseInt(i64, s, 10): an optional `+` or `-`, then decimal digits, with `_` allowed between them
/// (not first, not last); None on anything else or past i64.
fn zig_parse_int(s: &[u8]) -> Option<i64> {
    let (neg, body) = match s.first()? {
        b'+' => (false, &s[1..]),
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    if body.is_empty() || body[0] == b'_' || body[body.len() - 1] == b'_' {
        return None;
    }
    let mut acc: i64 = 0;
    for &c in body {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = i64::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if neg {
            // the first digit of a negative number
            acc = -d;
            continue;
        }
        acc = if neg { acc.checked_sub(d)? } else { acc.checked_add(d)? };
    }
    Some(acc)
}

/// Zig's std.fmt.parseFloat(f64, s): an optional `+` or `-`, then `inf`, `infinity` or `nan` (any case), or a
/// decimal number (digits with an optional `.` and fraction, at least one digit, an optional exponent `e` with an
/// optional sign and at least one digit), or a hexadecimal one (`0x`, hex digits, an optional `.` and fraction, an
/// optional binary exponent `p`), `_` allowed between two digits. A decimal number is rounded to the nearest float,
/// as Zig does (its algorithm is a port of the one Rust's parse uses); a hexadecimal one as Zig's convertHex.
///
/// One difference, kept on purpose: when a decimal text has `_` separators and more than 19 significant digits whose
/// rounding the fast algorithms leave open, Zig's slow path misreads it (measured on 0.15.2:
/// "9_007_199_254_740_993.000_000_000_000_000_000_01" gives 9007199254740992, the same digits without `_` give
/// 9007199254740994). Here both give the nearest float, 9007199254740994.
fn zig_parse_float(s: &[u8]) -> Option<f64> {
    let first = *s.first()?;
    let negative = first == b'-';
    let rest = if first == b'-' || first == b'+' { &s[1..] } else { s };
    if rest.is_empty() {
        return None;
    }
    parse_number(rest, negative).or_else(|| parse_inf_or_nan(rest, negative))
}

fn parse_number(s: &[u8], negative: bool) -> Option<f64> {
    if s.len() >= 2 && s[0] == b'0' && s[1].eq_ignore_ascii_case(&b'x') {
        let n = scan_number(&s[2..], 16)?;
        return Some(convert_hex(n, negative));
    }
    scan_number(s, 10)?;
    // the grammar is Zig's (checked above); the value is the nearest float, which Rust's parse also answers once
    // the `_` separators are gone
    let mut text = String::with_capacity(s.len() + 1);
    if negative {
        text.push('-');
    }
    text.extend(s.iter().filter(|&&c| c != b'_').map(|&c| char::from(c)));
    text.parse::<f64>().ok()
}

/// Zig's parseInfOrNan: the whole rest must be `inf`, `infinity` or `nan`, in any case. NaN takes no sign.
fn parse_inf_or_nan(s: &[u8], negative: bool) -> Option<f64> {
    let starts = |t: &[u8], p: &[u8]| t.len() >= p.len() && t[..p.len()].eq_ignore_ascii_case(p);
    if starts(s, b"inf") {
        let consumed = if starts(&s[3..], b"inity") { 8 } else { 3 };
        let inf = if negative { f64::NEG_INFINITY } else { f64::INFINITY };
        return (s.len() == consumed).then_some(inf);
    }
    if starts(s, b"nan") {
        return (s.len() == 3).then_some(f64::NAN);
    }
    None
}

/// Zig's FloatStream: a position in the text, and the `_` met so far (which do not count as digits).
struct Stream<'s> {
    s: &'s [u8],
    offset: usize,
    underscores: usize,
}

impl Stream<'_> {
    fn first(&self) -> Option<u8> {
        self.s.get(self.offset).copied()
    }

    fn true_offset(&self) -> usize {
        self.offset - self.underscores
    }

    fn reset(&mut self) {
        self.offset = 0;
        self.underscores = 0;
    }

    /// The next digit of `base` (10 or 16), skipping and counting `_`.
    fn scan_digit(&mut self, base: u64) -> Option<u8> {
        loop {
            let c = self.first()?;
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' if base == 16 => c - b'a' + 10,
                b'A'..=b'F' if base == 16 => c - b'A' + 10,
                b'_' => {
                    self.offset += 1;
                    self.underscores += 1;
                    continue;
                }
                _ => return None,
            };
            self.offset += 1;
            return Some(d);
        }
    }
}

fn is_digit_of(c: u8, base: u64) -> bool {
    c.is_ascii_digit() || (base == 16 && c.is_ascii_hexdigit())
}

/// Zig's tryParseDigits: every digit, into a mantissa that wraps.
fn parse_digits(st: &mut Stream<'_>, x: &mut u64, base: u64) {
    while let Some(d) = st.scan_digit(base) {
        *x = x.wrapping_mul(base).wrapping_add(u64::from(d));
    }
}

/// Zig's min_n_digit_int: 10^(n-1), a decimal bound even for base 16, as Zig has it.
fn min_n_digit_int(n: u32) -> u64 {
    10u64.pow(n - 1)
}

/// Zig's tryParseNDigits: digits while the mantissa is under `min_n_digit_int(n)`.
fn parse_n_digits(st: &mut Stream<'_>, x: &mut u64, base: u64, n: u32) {
    while *x < min_n_digit_int(n) {
        match st.scan_digit(base) {
            Some(d) => *x = x.wrapping_mul(base).wrapping_add(u64::from(d)),
            None => break,
        }
    }
}

/// Zig's parseScientific: an optional sign and at least one decimal digit; the value stops growing past 2^28.
fn parse_scientific(st: &mut Stream<'_>) -> Option<i64> {
    let mut exponent: i64 = 0;
    let mut negative = false;
    if let Some(c) = st.first() {
        negative = c == b'-';
        if c == b'-' || c == b'+' {
            st.offset += 1;
        }
    }
    if st.first().is_some_and(|c| c.is_ascii_digit()) {
        while let Some(d) = st.scan_digit(10) {
            if exponent < 0x1000_0000 {
                exponent = 10 * exponent + i64::from(d);
            }
        }
        return Some(if negative { -exponent } else { exponent });
    }
    None
}

/// Zig's validUnderscores: every `_` lies between two digits of the base.
fn valid_underscores(s: &[u8], base: u64) -> bool {
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'_' {
            if i == 0 || i + 1 == s.len() {
                return false;
            }
            if !is_digit_of(s[i - 1], base) || !is_digit_of(s[i + 1], base) {
                return false;
            }
            i += 1;
        }
        i += 1;
    }
    true
}

/// A number as Zig's parsePartialNumberBase reads it: mantissa, exponent (of the base's radix: 10, or 2 for base 16),
/// and whether digits past the mantissa's room were dropped.
struct Scanned {
    mantissa: u64,
    exponent: i64,
    many_digits: bool,
}

/// Zig's parsePartialNumberBase, with parseNumber's demand that the whole text is the number: None where Zig answers
/// null.
fn scan_number(s: &[u8], base: u64) -> Option<Scanned> {
    let max_digits: u32 = if base == 16 { 16 } else { 19 };
    let exp_char = if base == 16 { b'p' } else { b'e' };
    let mut st = Stream { s, offset: 0, underscores: 0 };

    let mut mantissa: u64 = 0;
    parse_digits(&mut st, &mut mantissa, base);
    let int_end = st.true_offset();
    let mut n_digits = to_i64(int_end);

    let mut exponent: i64 = 0;
    if st.first() == Some(b'.') {
        st.offset += 1;
        let marker = st.true_offset();
        parse_digits(&mut st, &mut mantissa, base);
        let n_after_dot = to_i64(st.true_offset() - marker);
        exponent = -n_after_dot;
        n_digits += n_after_dot;
    }
    if base == 16 {
        exponent *= 4;
    }
    if n_digits == 0 {
        return None;
    }

    let mut exp_number: i64 = 0;
    if st.first().is_some_and(|c| (c | 0x20) == exp_char) {
        st.offset += 1;
        exp_number = parse_scientific(&mut st)?;
        exponent += exp_number;
    }
    if st.offset != s.len() {
        return None;
    }
    if st.underscores > 0 && !valid_underscores(s, base) {
        return None;
    }
    if n_digits <= i64::from(max_digits) {
        return Some(Scanned { mantissa, exponent, many_digits: false });
    }

    // More digits than the mantissa holds: skip the leading zeros (they do not count), then take the first digits
    // only, and remember that some were dropped.
    n_digits -= i64::from(max_digits);
    let mut many_digits = false;
    st.reset();
    while let Some(c) = st.first().filter(|c| matches!(c, b'0' | b'.' | b'_')) {
        if c != b'_' {
            n_digits -= i64::from(c.saturating_sub(b'0' - 1));
        } else {
            st.underscores += 1;
        }
        st.offset += 1;
    }
    if n_digits > 0 {
        many_digits = true;
        mantissa = 0;
        st.reset();
        parse_n_digits(&mut st, &mut mantissa, base, max_digits);
        exponent = if mantissa >= min_n_digit_int(max_digits) {
            to_i64(int_end) - to_i64(st.true_offset())
        } else {
            st.offset += 1;
            let marker = st.true_offset();
            parse_n_digits(&mut st, &mut mantissa, base, max_digits);
            to_i64(marker) - to_i64(st.true_offset())
        };
        if base == 16 {
            exponent *= 4;
        }
        exponent += exp_number;
    }
    Some(Scanned { mantissa, exponent, many_digits })
}

/// Zig's convertHex for f64: mantissa * 2^exponent, rounded to nearest, ties to even, with the dropped digits as a
/// sticky bit.
fn convert_hex(n: Scanned, negative: bool) -> f64 {
    const MANTISSA_BITS: i64 = 52;
    const EXP_BITS: i64 = 11;
    const MAX_EXP: i64 = 1023;
    const MIN_EXP: i64 = -1022;
    const EXP_BIAS: i64 = MIN_EXP - 1;
    let Scanned { mut mantissa, mut exponent, many_digits } = n;
    if mantissa == 0 {
        return if negative { -0.0 } else { 0.0 };
    }
    exponent += MANTISSA_BITS;
    while mantissa != 0 && mantissa >> (MANTISSA_BITS + 2) == 0 {
        mantissa <<= 1;
        exponent -= 1;
    }
    if many_digits {
        mantissa |= 1;
    }
    while mantissa >> (1 + MANTISSA_BITS + 2) != 0 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exponent += 1;
    }
    while mantissa > 1 && exponent < MIN_EXP - 2 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exponent += 1;
    }
    let mut round = mantissa & 3;
    mantissa >>= 2;
    round |= mantissa & 1; // round to even: up when the mantissa is odd
    exponent += 2;
    if round == 3 {
        mantissa += 1;
        if mantissa == 1 << (1 + MANTISSA_BITS) {
            mantissa >>= 1;
            exponent += 1;
        }
    }
    if mantissa >> MANTISSA_BITS == 0 {
        exponent = EXP_BIAS;
    }
    if exponent > MAX_EXP {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let mut bits = mantissa & ((1 << MANTISSA_BITS) - 1);
    let biased = u64::try_from((exponent - EXP_BIAS) & ((1 << EXP_BITS) - 1)).expect("expr: masked to 11 bits");
    bits |= biased << MANTISSA_BITS;
    if negative {
        bits |= 1 << (MANTISSA_BITS + EXP_BITS);
    }
    f64::from_bits(bits)
}

// ─── Tests ───
//
// The test blocks of expr.zig, with the same values (Zig's compileAndEval copies a text result into a static buffer
// so it outlives the program; a Rust Val owns its text, so that buffer is not needed). Then tests of what this port
// decides beyond them.

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> Val {
        Val::Str(t.as_bytes().to_vec())
    }

    /// Zig's compileAndEval: null when the text does not compile.
    fn compile_and_eval(expr: &str, item: Val, index: i64, count: i64) -> Val {
        let Some(prog) = compile(expr.as_bytes()) else { return Val::Null };
        let mut ctx = EvalCtx { item, index, count, ..EvalCtx::new() };
        eval(&prog, &mut ctx)
    }

    /// Zig's compileAndEvalReduce.
    fn compile_and_eval_reduce(expr: &str, item: Val, accum: Val) -> Val {
        let Some(prog) = compile(expr.as_bytes()) else { return Val::Null };
        let mut ctx = EvalCtx { item, accum, ..EvalCtx::new() };
        eval(&prog, &mut ctx)
    }

    fn float_of(v: &Val) -> f64 {
        match v {
            Val::Float(f) => *f,
            other => panic!("not a float: {other:?}"),
        }
    }

    fn approx(expected: f64, v: &Val) {
        let got = float_of(v);
        assert!((expected - got).abs() <= 0.001, "{got} is not {expected}");
    }

    fn ev(expr: &str, item: Val) -> Val {
        compile_and_eval(expr, item, 1, 1)
    }

    #[test]
    fn integer_arithmetic() {
        assert_eq!(compile_and_eval("@item + 1", Val::Int(5), 1, 1), Val::Int(6));
        assert_eq!(compile_and_eval("@item * 3", Val::Int(4), 1, 1), Val::Int(12));
        assert_eq!(compile_and_eval("@item / 2", Val::Int(10), 1, 1), Val::Int(5));
        assert_eq!(compile_and_eval("@item % 3", Val::Int(7), 1, 1), Val::Int(1));
    }

    #[test]
    fn float_arithmetic() {
        approx(2.0, &compile_and_eval("@item + 0.5", Val::Float(1.5), 1, 1));
        approx(6.28, &compile_and_eval("@item * 2", Val::Float(3.14), 1, 1));
    }

    #[test]
    fn int_float_promotion() {
        approx(3.5, &compile_and_eval("@item + 0.5", Val::Int(3), 1, 1));
    }

    #[test]
    fn negation() {
        assert_eq!(compile_and_eval("-@item", Val::Int(5), 1, 1), Val::Int(-5));
    }

    #[test]
    fn comparison() {
        assert_eq!(compile_and_eval("@item > 3", Val::Int(5), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("@item > 3", Val::Int(2), 1, 1), Val::Bool(false));
        assert_eq!(compile_and_eval("@item = 42", Val::Int(42), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("@item != 42", Val::Int(99), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("@item <= 5", Val::Int(5), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("@item >= 10", Val::Int(8), 1, 1), Val::Bool(false));
    }

    #[test]
    fn string_comparison() {
        assert_eq!(compile_and_eval("{ @item = \"hello\" }", s("hello"), 1, 1), Val::Bool(true));
    }

    #[test]
    fn logical_operators() {
        assert_eq!(compile_and_eval("@item > 0 and @item < 10", Val::Int(5), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("@item > 0 and @item < 10", Val::Int(15), 1, 1), Val::Bool(false));
        assert_eq!(compile_and_eval("@item > 10 or @item < 0", Val::Int(15), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("not (@item > 5)", Val::Int(3), 1, 1), Val::Bool(true));
    }

    #[test]
    fn built_in_functions() {
        assert_eq!(compile_and_eval("isString(@item)", s("hi"), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("isNumber(@item)", Val::Int(42), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("isNumber(@item)", s("hi"), 1, 1), Val::Bool(false));
        assert_eq!(compile_and_eval("len(@item)", s("hello"), 1, 1), Val::Int(5));
        assert_eq!(compile_and_eval("abs(@item)", Val::Int(-7), 1, 1), Val::Int(7));
    }

    #[test]
    fn type_function() {
        assert_eq!(compile_and_eval("type(@item)", Val::Int(42), 1, 1), s("number"));
    }

    #[test]
    fn variables_i_and_numberofitems() {
        assert_eq!(compile_and_eval("@i", Val::Null, 7, 10), Val::Int(7));
        assert_eq!(compile_and_eval("@numberofitems", Val::Null, 1, 42), Val::Int(42));
    }

    #[test]
    fn accumulator_for_reduce() {
        assert_eq!(compile_and_eval_reduce("@accumulator + @item", Val::Int(3), Val::Int(10)), Val::Int(13));
    }

    #[test]
    fn value_alias_for_accumulator() {
        assert_eq!(compile_and_eval_reduce("@value + @item", Val::Int(3), Val::Int(10)), Val::Int(13));
    }

    #[test]
    fn complex_expression() {
        assert_eq!(compile_and_eval("(@item * 2) + 1 > 10 and @i <= 5", Val::Int(6), 3, 10), Val::Bool(true));
    }

    #[test]
    fn division_by_zero() {
        assert_eq!(compile_and_eval("@item / 0", Val::Int(5), 1, 1), Val::Null);
    }

    #[test]
    fn brace_stripping() {
        assert_eq!(compile_and_eval("  { @item + 1 }  ", Val::Int(5), 1, 1), Val::Int(6));
    }

    #[test]
    fn lower_upper() {
        assert_eq!(compile_and_eval("lower(@item)", s("HELLO"), 1, 1), s("hello"));
        assert_eq!(compile_and_eval("upper(@item)", s("hello"), 1, 1), s("HELLO"));
    }

    #[test]
    fn precedence() {
        assert_eq!(compile_and_eval("2 + 3 * 4", Val::Null, 1, 1), Val::Int(14));
    }

    #[test]
    fn nested_parentheses() {
        assert_eq!(compile_and_eval("(2 + 3) * (4 - 1)", Val::Null, 1, 1), Val::Int(15));
    }

    #[test]
    fn boolean_literals() {
        assert_eq!(compile_and_eval("true and not false", Val::Null, 1, 1), Val::Bool(true));
    }

    #[test]
    fn softanza_inequality() {
        assert_eq!(compile_and_eval("@item <> 5", Val::Int(3), 1, 1), Val::Bool(true));
    }

    #[test]
    fn sqrt() {
        approx(4.0, &compile_and_eval("sqrt(@item)", Val::Int(16), 1, 1));
    }

    #[test]
    fn string_concatenation() {
        assert_eq!(compile_and_eval("@item + \" world\"", s("hello"), 1, 1), s("hello world"));
    }

    #[test]
    fn is_bool_and_is_null() {
        assert_eq!(compile_and_eval("isBool(@item)", Val::Bool(true), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("isBool(@item)", Val::Int(1), 1, 1), Val::Bool(false));
        assert_eq!(compile_and_eval("isNull(@item)", Val::Null, 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("isNull(@item)", Val::Int(0), 1, 1), Val::Bool(false));
    }

    #[test]
    fn floor_ceil_round() {
        assert_eq!(compile_and_eval("floor(@item)", Val::Float(3.7), 1, 1), Val::Int(3));
        assert_eq!(compile_and_eval("ceil(@item)", Val::Float(3.2), 1, 1), Val::Int(4));
        assert_eq!(compile_and_eval("round(@item)", Val::Float(3.5), 1, 1), Val::Int(4));
        assert_eq!(compile_and_eval("round(@item)", Val::Float(3.4), 1, 1), Val::Int(3));
    }

    #[test]
    fn trim() {
        assert_eq!(compile_and_eval("trim(@item)", s("  hello  "), 1, 1), s("hello"));
    }

    #[test]
    fn reversed() {
        assert_eq!(compile_and_eval("reversed(@item)", s("abcd"), 1, 1), s("dcba"));
    }

    #[test]
    fn number_conversion() {
        assert_eq!(compile_and_eval("number(@item)", s("42"), 1, 1), Val::Int(42));
        approx(3.14, &compile_and_eval("number(@item)", s("3.14"), 1, 1));
        assert_eq!(compile_and_eval("number(@item)", Val::Bool(true), 1, 1), Val::Int(1));
    }

    #[test]
    fn string_conversion() {
        assert_eq!(compile_and_eval("string(@item)", Val::Int(42), 1, 1), s("42"));
        assert_eq!(compile_and_eval("string(@item)", Val::Bool(true), 1, 1), s("true"));
    }

    #[test]
    fn min_and_max() {
        assert_eq!(compile_and_eval("min(@item, 10)", Val::Int(5), 1, 1), Val::Int(5));
        assert_eq!(compile_and_eval("max(@item, 10)", Val::Int(5), 1, 1), Val::Int(10));
    }

    #[test]
    fn contains() {
        assert_eq!(compile_and_eval("contains(@item, \"ell\")", s("hello"), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("contains(@item, \"xyz\")", s("hello"), 1, 1), Val::Bool(false));
    }

    #[test]
    fn startswith_and_endswith() {
        assert_eq!(compile_and_eval("startswith(@item, \"hel\")", s("hello"), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("endswith(@item, \"llo\")", s("hello"), 1, 1), Val::Bool(true));
        assert_eq!(compile_and_eval("startswith(@item, \"xyz\")", s("hello"), 1, 1), Val::Bool(false));
    }

    #[test]
    fn left_and_right() {
        assert_eq!(compile_and_eval("left(@item, 3)", s("hello"), 1, 1), s("hel"));
        assert_eq!(compile_and_eval("right(@item, 3)", s("hello"), 1, 1), s("llo"));
    }

    #[test]
    fn substr_1_based() {
        assert_eq!(compile_and_eval("substr(@item, 2, 3)", s("hello"), 1, 1), s("ell"));
    }

    #[test]
    fn if_conditional() {
        assert_eq!(compile_and_eval("if(@item > 5, \"big\", \"small\")", Val::Int(10), 1, 1), s("big"));
        assert_eq!(compile_and_eval("if(@item > 5, \"big\", \"small\")", Val::Int(3), 1, 1), s("small"));
    }

    #[test]
    fn char_variable() {
        let prog = compile(b"@char = \"a\"").expect("compiles");
        let mut ctx = EvalCtx { char_val: s("a"), ..EvalCtx::new() };
        assert_eq!(eval(&prog, &mut ctx), Val::Bool(true));
    }

    #[test]
    fn complex_string_expression() {
        let e = "if(contains(@item, \"@\"), left(@item, 3), upper(@item))";
        assert_eq!(compile_and_eval(e, s("abc@def"), 1, 1), s("abc"));
        assert_eq!(compile_and_eval(e, s("hello"), 1, 1), s("HELLO"));
    }

    #[test]
    fn replace_function() {
        assert_eq!(compile_and_eval("replace(@item, \"world\", \"zig\")", s("hello world"), 1, 1), s("hello zig"));
    }

    #[test]
    fn replace_multiple_occurrences() {
        assert_eq!(compile_and_eval("replace(@item, \"a\", \"x\")", s("banana"), 1, 1), s("bxnxnx"));
    }

    #[test]
    fn replace_no_match() {
        assert_eq!(compile_and_eval("replace(@item, \"z\", \"x\")", s("hello"), 1, 1), s("hello"));
    }

    #[test]
    fn repeat_function() {
        assert_eq!(compile_and_eval("repeat(@item, 3)", s("ab"), 1, 1), s("ababab"));
    }

    #[test]
    fn repeat_zero_times() {
        assert_eq!(compile_and_eval("repeat(@item, 0)", s("x"), 1, 1), s(""));
    }

    #[test]
    fn indexof_found() {
        assert_eq!(compile_and_eval("indexof(@item, \"world\")", s("hello world"), 1, 1), Val::Int(7));
    }

    #[test]
    fn indexof_not_found() {
        assert_eq!(compile_and_eval("indexof(@item, \"xyz\")", s("hello"), 1, 1), Val::Int(0));
    }

    // ─── Beyond expr.zig's tests: what this port decides ───

    #[test]
    fn compile_refuses_what_zig_refuses() {
        for bad in ["", "  {}  ", "1 <", "1 < 2 < 3", "foo", "isString", "isString @item", "min(1)", "This 1", "This[1",
            "(1", "1)", "!1", "1 . 2", "is_string(@item)", "@item @item"]
        {
            assert!(compile(bad.as_bytes()).is_none(), "{bad:?} compiled");
        }
        for good in ["1", "'unclosed", "@ITEM", "@@item", "@isString(@item)", "NOT 1 == 1", "- - 3", "this[1]", "3."] {
            assert!(compile(good.as_bytes()).is_some(), "{good:?} did not compile");
        }
    }

    #[test]
    fn integers_wrap_and_divide_as_zig() {
        assert_eq!(ev("9223372036854775807 + 1", Val::Null), Val::Int(i64::MIN));
        assert_eq!(ev("-7 / 2", Val::Null), Val::Int(-3));
        assert_eq!(ev("-7 % 2", Val::Null), Val::Int(1));
        assert_eq!(ev("7 % -2", Val::Null), Val::Int(-1));
        assert_eq!(ev("7.5 % 2", Val::Null), Val::Null);
        assert_eq!(ev("1 / 0.0", Val::Null), Val::Null);
        assert_eq!(ev("99999999999999999999", Val::Null), Val::Int(0));
        assert_eq!(ev("isEven(-3)", Val::Null), Val::Bool(false));
        assert_eq!(ev("isOdd(@item)", Val::Float(-3.9)), Val::Bool(true));
    }

    #[test]
    fn mixed_kinds_compare_as_zig() {
        assert_eq!(ev("@item = 5", s("5")), Val::Bool(false));
        assert_eq!(ev("@item < 5", s("abc")), Val::Bool(false));
        assert_eq!(ev("@item <= 5", s("abc")), Val::Bool(true));
        assert_eq!(ev("1 = 1.0", Val::Null), Val::Bool(true));
        assert_eq!(ev("true = 1", Val::Null), Val::Bool(false));
        assert_eq!(ev("\"ab\" < \"abc\"", Val::Null), Val::Bool(true));
        assert_eq!(ev("9007199254740993 > 9007199254740992", Val::Null), Val::Bool(false));
    }

    #[test]
    fn this_indexes_the_list() {
        let items = [Val::Int(10), s("abc"), Val::List(3)];
        let get = |i: usize| items[i].clone();
        let run = |e: &str| {
            let prog = compile(e.as_bytes()).expect("compiles");
            let mut ctx = EvalCtx { list_len: items.len(), list_get: Some(&get), ..EvalCtx::new() };
            eval(&prog, &mut ctx)
        };
        assert_eq!(run("This[1] + 1"), Val::Int(11));
        assert_eq!(run("upper(This[2])"), s("ABC"));
        assert_eq!(run("len(This[3])"), Val::Int(3));
        assert_eq!(run("isList(This[1+2])"), Val::Bool(true));
        assert_eq!(run("This[0]"), Val::Null);
        assert_eq!(run("This[4]"), Val::Null);
        assert_eq!(run("This[2.9]"), s("abc"));
        assert_eq!(ev("This[1]", Val::Null), Val::Null);
    }

    #[test]
    fn numbers_from_text_as_zig_reads_them() {
        assert_eq!(ev("number(@item)", s("1_000")), Val::Int(1000));
        // parseInt checks only the first and last byte for `_`; parseFloat wants each `_` between two digits
        assert_eq!(ev("number(@item)", s("1__0")), Val::Int(10));
        assert_eq!(ev("number(@item)", s("+7")), Val::Int(7));
        assert_eq!(ev("number(@item)", s("-9223372036854775808")), Val::Int(i64::MIN));
        assert_eq!(ev("number(@item)", s("9223372036854775808")), Val::Float(9.223372036854775808e18));
        assert_eq!(ev("number(@item)", s("0x10")), Val::Float(16.0));
        assert_eq!(ev("number(@item)", s("0x1.8p1")), Val::Float(3.0));
        assert_eq!(ev("number(@item)", s("1e3")), Val::Float(1000.0));
        assert_eq!(ev("number(@item)", s(".5")), Val::Float(0.5));
        assert_eq!(ev("number(@item)", s("-inf")), Val::Float(f64::NEG_INFINITY));
        assert!(float_of(&ev("number(@item)", s("NaN"))).is_nan());
        // the nearest float, with or without `_` (Zig's slow path answers 9007199254740992 for the second)
        let nearest = Val::Float(9_007_199_254_740_994.0);
        assert_eq!(ev("number(@item)", s("9007199254740993.00000000000000000001")), nearest);
        assert_eq!(ev("number(@item)", s("9_007_199_254_740_993.000_000_000_000_000_000_01")), nearest);
        for refused in [" 5", "5 ", "_5", "5_", "1__0.5", "1e", "1e_5", "0x", ".", "abc", "1.5.5"] {
            assert_eq!(ev("number(@item)", s(refused)), Val::Int(0), "{refused:?}");
        }
    }

    #[test]
    fn text_results_are_whole() {
        // Zig's 8,192-byte scratch would answer these unchanged (or "")
        let long = "a".repeat(10_000);
        assert_eq!(ev("upper(@item)", s(&long)), s(&"A".repeat(10_000)));
        assert_eq!(ev("repeat(@item, 5000)", s("xy")), s(&"xy".repeat(5000)));
        assert_eq!(ev("string(number(\"1e40\"))", Val::Null), s(&format!("1{}", "0".repeat(40))));
        assert_eq!(ev("string(0.1)", Val::Null), s("0.1"));
        assert_eq!(ev("string(-0.0)", Val::Null), s("-0"));
        // the sign of the NaN a square root of -1 makes is the processor's ("-nan" on x86-64, as in Zig)
        let nan = ev("string(sqrt(-1))", Val::Null);
        assert!(nan == s("-nan") || nan == s("nan"), "{nan:?}");
        assert_eq!(ev("string(number(\"inf\"))", Val::Null), s("inf"));
        assert_eq!(ev("replace(@item, \"abc\", \"x\")", s("ab")), s("ab"));
    }

    #[test]
    fn a_full_stack_drops_as_zig() {
        // `1+(1+(...(1)...))` with k additions pushes k+1 values before the first add. Up to 64 the stack holds
        // them; past it Zig drops the pushes that do not fit, the last adds pop an empty stack, and the answer is
        // null -- which this evaluator answers too.
        let nested = |k: usize| format!("{}1{}", "1+(".repeat(k), ")".repeat(k));
        assert_eq!(ev(&nested(63), Val::Null), Val::Int(64));
        assert_eq!(ev(&nested(64), Val::Null), Val::Null);
        assert_eq!(ev(&nested(70), Val::Null), Val::Null);
    }

    #[test]
    fn character_classes_read_code_points() {
        assert_eq!(ev("isLetter(@item)", s("\u{e9}t\u{e9}")), Val::Bool(true));
        assert_eq!(ev("isLetter(@item)", s("\u{2665}")), Val::Bool(false));
        assert_eq!(ev("isDigit(@item)", s("\u{663}4")), Val::Bool(true));
        assert_eq!(ev("isArabic(@item)", s("\u{633}\u{644}\u{627}\u{645}")), Val::Bool(true));
        assert_eq!(ev("isLatin(@item)", s("caf\u{e9}")), Val::Bool(true));
        assert_eq!(ev("isLatin(@item)", s("\u{d7}")), Val::Bool(false));
        assert_eq!(ev("ascii(@item)", s("\u{2665}x")), Val::Int(0x2665));
        assert_eq!(ev("ascii(@item)", Val::Str(vec![0xE2, 0x99])), Val::Int(0xE2));
        assert_eq!(ev("isLetter(@item)", Val::Str(vec![0xC3])), Val::Bool(false));
    }

    #[test]
    fn a_nan_made_an_integer_is_the_smallest_integer_as_in_zig() {
        assert_eq!(ev("floor(sqrt(-1))", Val::Null), Val::Int(i64::MIN));
        assert_eq!(ev("isEven(sqrt(-1))", Val::Null), Val::Bool(true));
        assert_eq!(ev("left(\"abc\", sqrt(-1))", Val::Null), s(""));
        assert_eq!(Val::Float(f64::NAN).as_int(), i64::MIN);
    }

    #[test]
    #[should_panic(expected = "has no integer part")]
    fn an_infinity_made_an_integer_is_refused() {
        ev("floor(number(\"-inf\"))", Val::Null);
    }

    #[test]
    #[should_panic(expected = "has no integer part")]
    fn a_float_past_the_integers_made_an_integer_is_refused() {
        ev("left(\"abc\", 10000000000000000000.0)", Val::Null);
    }

    #[test]
    #[should_panic(expected = "cannot be allocated")]
    fn a_repeat_too_large_to_hold_is_refused() {
        // Zig answers "ab" here (its scratch cannot hold the result); the whole text cannot exist, so it is refused
        ev("repeat(@item, 9223372036854775807)", s("ab"));
    }

    #[test]
    #[should_panic(expected = "overflows")]
    fn a_repeat_length_past_usize_is_refused() {
        ev("repeat(@item, 9223372036854775807)", s("abc"));
    }

    #[test]
    #[should_panic(expected = "overflows an i64")]
    fn the_smallest_integer_modulo_minus_one_is_refused() {
        ev("@item % -1", Val::Int(i64::MIN));
    }

    #[test]
    #[should_panic(expected = "overflows an i64")]
    fn abs_of_the_smallest_integer_is_refused() {
        ev("abs(@item)", Val::Int(i64::MIN));
    }

    #[test]
    #[should_panic(expected = "nests deeper than")]
    fn nesting_past_the_bound_is_refused() {
        let e = format!("{}1{}", "(".repeat(MAX_DEPTH + 1), ")".repeat(MAX_DEPTH + 1));
        let _ = compile(e.as_bytes());
    }

    #[test]
    fn deep_nesting_fits_a_small_stack() {
        // MAX_DEPTH levels of each recursive form compile on a 1 MiB stack (8 MiB in a debug build)
        let stack = if cfg!(debug_assertions) { 8 << 20 } else { 1 << 20 };
        let forms = [
            format!("{}1{}", "(".repeat(MAX_DEPTH - 1), ")".repeat(MAX_DEPTH - 1)),
            format!("{}1{}", "abs(".repeat(MAX_DEPTH - 1), ")".repeat(MAX_DEPTH - 1)),
            format!("{}1", "not ".repeat(MAX_DEPTH - 1)),
            format!("{}1", "- ".repeat(MAX_DEPTH - 1)),
        ];
        let handle = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || forms.iter().all(|e| compile(e.as_bytes()).is_some()))
            .expect("thread");
        assert!(handle.join().expect("no stack overflow"));
    }
}
