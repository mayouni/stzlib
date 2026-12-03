//! Polyglot code parsing over tree-sitter (runtime ABI 15, the Python and JavaScript grammars), ported from
//! `engine/src/tree_sitter.zig` at stzlib 9f08c4dec: a source is parsed to its concrete syntax tree, and the tree is
//! walked into the line protocol stzCodeGraph ingests, one record per line:
//!
//! ```text
//! CLASS|<name>|<bases, comma-separated>|<line>      METHOD|<class>|<name>|<line>      FUNC|<name>|<line>
//! IMPORT|<module>                                   CALL|<caller, empty at module level>|<callee>
//! ```
//!
//! Lines are counted from 1; names are the source's own bytes between the node's start and end byte.
//!
//! Differences from the Zig column, each in the batch report:
//! * the answer is whole; the Zig writes it into a 1 MiB buffer kept between calls and cuts what passes it;
//! * the walk keeps its own stack instead of recursing once per tree level, so a deeply nested source is answered
//!   where the recursive walk runs out of the host's stack; the records come out in the same order (every record is
//!   written when its node is entered, before its children).

use crate::ffi::{self, TSNode};
use std::ffi::CStr;
use std::ptr::null;

/// The two grammars linked into the library.
#[derive(Clone, Copy)]
enum Grammar {
    Python,
    JavaScript,
}

/// A node still to visit, with what the Zig walk passes down its recursion: the enclosing class (a method's owner),
/// the enclosing function (a call's caller), and whether the node is inside a function body.
#[derive(Clone, Copy)]
struct Frame<'s> {
    node: TSNode,
    class: Option<&'s [u8]>,
    func: Option<&'s [u8]>,
    in_fn: bool,
}

/// The answer being written.
struct Out(Vec<u8>);

impl Out {
    fn put(&mut self, s: &[u8]) {
        self.0.extend_from_slice(s);
    }

    fn num(&mut self, v: u32) {
        self.put(v.to_string().as_bytes());
    }
}

// ---- tree-sitter, each call behind one safe function ---------------------------------------------------------------
// Every node read here belongs to the one tree run_parse keeps alive until the walk has ended.

fn node_type(n: TSNode) -> &'static [u8] {
    // SAFETY: n is a node of a live tree; ts_node_type answers the NUL-terminated name of its symbol from the
    // grammar's static tables, compiled into this library and alive as long as it is -- or null for a symbol outside
    // the table, read here as no name.
    let p = unsafe { ffi::ts_node_type(n) };
    if p.is_null() {
        return b"";
    }
    // SAFETY: p is not null, and points at a static NUL-terminated name, as above.
    unsafe { CStr::from_ptr(p) }.to_bytes()
}

fn is_null(n: TSNode) -> bool {
    // SAFETY: reads the node value only.
    unsafe { ffi::ts_node_is_null(n) }
}

fn is_named(n: TSNode) -> bool {
    // SAFETY: n is a node of a live tree.
    unsafe { ffi::ts_node_is_named(n) }
}

fn child_count(n: TSNode) -> u32 {
    // SAFETY: n is a node of a live tree.
    unsafe { ffi::ts_node_child_count(n) }
}

fn child(n: TSNode, i: u32) -> TSNode {
    // SAFETY: n is a node of a live tree; an index past its children answers the null node.
    unsafe { ffi::ts_node_child(n, i) }
}

fn named_child_count(n: TSNode) -> u32 {
    // SAFETY: n is a node of a live tree.
    unsafe { ffi::ts_node_named_child_count(n) }
}

fn named_child(n: TSNode, i: u32) -> TSNode {
    // SAFETY: n is a node of a live tree; an index past its named children answers the null node.
    unsafe { ffi::ts_node_named_child(n, i) }
}

fn field(n: TSNode, name: &[u8]) -> TSNode {
    // the field names are short literals of this file
    let len = u32::try_from(name.len()).unwrap_or(0);
    // SAFETY: n is a node of a live tree; tree-sitter reads len bytes of name. A missing field answers the null node.
    unsafe { ffi::ts_node_child_by_field_name(n, name.as_ptr().cast(), len) }
}

/// The source bytes a node spans; empty for the null node (a missing field) and for a span outside the source.
fn text<'s>(n: TSNode, src: &'s [u8]) -> &'s [u8] {
    if is_null(n) {
        return b"";
    }
    // SAFETY: n is a node of a live tree.
    let (a, b) = unsafe { (ffi::ts_node_start_byte(n), ffi::ts_node_end_byte(n)) };
    let (Ok(a), Ok(b)) = (usize::try_from(a), usize::try_from(b)) else { return b"" };
    if a > src.len() || b > src.len() || a > b {
        return b"";
    }
    &src[a..b]
}

/// The line a node starts on, counted from 1.
fn line(n: TSNode) -> u32 {
    // SAFETY: n is a node of a live tree.
    let p = unsafe { ffi::ts_node_start_point(n) };
    p.row + 1
}

/// Pushes the children of `n` so the first is visited next: the order the Zig recursion visits them in.
fn push_children<'s>(stack: &mut Vec<Frame<'s>>, n: TSNode, class: Option<&'s [u8]>, func: Option<&'s [u8]>, in_fn: bool) {
    for i in (0..child_count(n)).rev() {
        stack.push(Frame { node: child(n, i), class, func, in_fn });
    }
}

// ---- the Python walk -----------------------------------------------------------------------------------------------

fn walk_python(root: TSNode, src: &[u8], out: &mut Out) {
    let mut stack = vec![Frame { node: root, class: None, func: None, in_fn: false }];
    while let Some(f) = stack.pop() {
        let n = f.node;
        let t = node_type(n);

        if t == b"class_definition" {
            let nm = text(field(n, b"name"), src);
            out.put(b"CLASS|");
            out.put(nm);
            out.put(b"|");
            emit_bases(n, src, out);
            out.put(b"|");
            out.num(line(n));
            out.put(b"\n");
            // the class body, with this class as the owner, not inside a function
            push_children(&mut stack, n, Some(nm), f.func, false);
            continue;
        }

        if t == b"function_definition" {
            let nm = text(field(n, b"name"), src);
            if let (Some(cls), false) = (f.class, f.in_fn) {
                out.put(b"METHOD|");
                out.put(cls);
                out.put(b"|");
                out.put(nm);
                out.put(b"|");
                out.num(line(n));
                out.put(b"\n");
            } else if !f.in_fn {
                out.put(b"FUNC|");
                out.put(nm);
                out.put(b"|");
                out.num(line(n));
                out.put(b"\n");
            }
            // the body is inside a function: no class owner, and the caller is this function
            push_children(&mut stack, n, None, Some(nm), true);
            continue;
        }

        if t == b"import_statement" {
            emit_import_names(n, src, out);
            continue;
        }
        if t == b"import_from_statement" {
            let m = field(n, b"module_name");
            if !is_null(m) {
                out.put(b"IMPORT|");
                out.put(text(m, src));
                out.put(b"\n");
            }
            continue;
        }

        if t == b"call" {
            emit_call(n, src, f.func, out);
            // and on into the arguments (nested calls)
        }

        push_children(&mut stack, n, f.class, f.func, f.in_fn);
    }
}

fn emit_bases(class_node: TSNode, src: &[u8], out: &mut Out) {
    let sup = field(class_node, b"superclasses");
    if is_null(sup) {
        return;
    }
    let mut first = true;
    for i in 0..named_child_count(sup) {
        let b = named_child(sup, i);
        if node_type(b) == b"keyword_argument" {
            continue; // metaclass=..., skipped
        }
        if !first {
            out.put(b",");
        }
        out.put(text(b, src));
        first = false;
    }
}

fn emit_import_names(imp: TSNode, src: &[u8], out: &mut Out) {
    for i in 0..named_child_count(imp) {
        let c = named_child(imp, i);
        let ct = node_type(c);
        if ct == b"dotted_name" || ct == b"identifier" {
            out.put(b"IMPORT|");
            out.put(text(c, src));
            out.put(b"\n");
        } else if ct == b"aliased_import" {
            let nm = field(c, b"name");
            if !is_null(nm) {
                out.put(b"IMPORT|");
                out.put(text(nm, src));
                out.put(b"\n");
            }
        }
    }
}

fn emit_call(call_node: TSNode, src: &[u8], cur_fn: Option<&[u8]>, out: &mut Out) {
    let f = field(call_node, b"function");
    if is_null(f) {
        return;
    }
    let ft = node_type(f);
    let callee = if ft == b"identifier" {
        text(f, src)
    } else if ft == b"attribute" {
        // the trailing name of a.b.c
        let a = field(f, b"attribute");
        if is_null(a) {
            return;
        }
        text(a, src)
    } else {
        return;
    };
    if callee.is_empty() {
        return;
    }
    out.put(b"CALL|");
    if let Some(cf) = cur_fn {
        out.put(cf);
    }
    out.put(b"|");
    out.put(callee);
    out.put(b"\n");
}

// ---- the JavaScript walk (the same records, JavaScript's node types) -----------------------------------------------

fn walk_js(root: TSNode, src: &[u8], out: &mut Out) {
    let mut stack = vec![Frame { node: root, class: None, func: None, in_fn: false }];
    while let Some(f) = stack.pop() {
        let n = f.node;
        let t = node_type(n);

        // the class EXPRESSION ("class") only when named: the bare `class` keyword token is typed "class" too, and is
        // anonymous
        if t == b"class_declaration" || (t == b"class" && is_named(n)) {
            let nm = text(field(n, b"name"), src);
            out.put(b"CLASS|");
            out.put(nm);
            out.put(b"|");
            emit_js_bases(n, src, out);
            out.put(b"|");
            out.num(line(n));
            out.put(b"\n");
            push_children(&mut stack, n, Some(nm), f.func, false);
            continue;
        }

        if t == b"method_definition" {
            let nm = text(field(n, b"name"), src);
            if let Some(cls) = f.class {
                if !nm.is_empty() {
                    out.put(b"METHOD|");
                    out.put(cls);
                    out.put(b"|");
                    out.put(nm);
                    out.put(b"|");
                    out.num(line(n));
                    out.put(b"\n");
                }
            }
            push_children(&mut stack, n, None, Some(nm), true);
            continue;
        }

        if t == b"function_declaration" || t == b"function_expression" || t == b"generator_function_declaration" {
            let nm = text(field(n, b"name"), src);
            if !f.in_fn && !nm.is_empty() {
                out.put(b"FUNC|");
                out.put(nm);
                out.put(b"|");
                out.num(line(n));
                out.put(b"\n");
            }
            push_children(&mut stack, n, None, Some(nm), true);
            continue;
        }

        if t == b"variable_declarator" {
            // const f = () => {...}  /  const f = function () {...}
            let val = field(n, b"value");
            if !is_null(val) {
                let vt = node_type(val);
                if vt == b"arrow_function" || vt == b"function_expression" {
                    let nm = text(field(n, b"name"), src);
                    if !f.in_fn && !nm.is_empty() {
                        out.put(b"FUNC|");
                        out.put(nm);
                        out.put(b"|");
                        out.num(line(n));
                        out.put(b"\n");
                    }
                    push_children(&mut stack, n, None, Some(nm), true);
                    continue;
                }
            }
        }

        if t == b"import_statement" {
            let s = field(n, b"source");
            if !is_null(s) {
                let mut txt = text(s, src);
                if txt.len() >= 2 && matches!(txt[0], b'"' | b'\'' | b'`') {
                    txt = &txt[1..txt.len() - 1];
                }
                out.put(b"IMPORT|");
                out.put(txt);
                out.put(b"\n");
            }
            continue;
        }

        if t == b"call_expression" {
            emit_js_call(n, src, f.func, out);
            // and on into the arguments (nested calls)
        }

        push_children(&mut stack, n, f.class, f.func, f.in_fn);
    }
}

fn emit_js_bases(class_node: TSNode, src: &[u8], out: &mut Out) {
    let mut first = true;
    for i in 0..child_count(class_node) {
        let c = child(class_node, i);
        if node_type(c) != b"class_heritage" {
            continue;
        }
        for j in 0..named_child_count(c) {
            let b = named_child(c, j);
            if !first {
                out.put(b",");
            }
            out.put(text(b, src));
            first = false;
        }
    }
}

fn emit_js_call(call_node: TSNode, src: &[u8], cur_fn: Option<&[u8]>, out: &mut Out) {
    let f = field(call_node, b"function");
    if is_null(f) {
        return;
    }
    let ft = node_type(f);
    let callee = if ft == b"identifier" {
        text(f, src)
    } else if ft == b"member_expression" {
        let p = field(f, b"property");
        if is_null(p) {
            return;
        }
        text(p, src)
    } else {
        return;
    };
    if callee.is_empty() {
        return;
    }
    out.put(b"CALL|");
    if let Some(cf) = cur_fn {
        out.put(cf);
    }
    out.put(b"|");
    out.put(callee);
    out.put(b"\n");
}

// ---- the parse driver ----------------------------------------------------------------------------------------------

/// A parser, deleted when dropped.
struct Parser(*mut ffi::TSParser);

impl Drop for Parser {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the parser was made by ts_parser_new and is deleted once, here.
            unsafe { ffi::ts_parser_delete(self.0) };
        }
    }
}

/// A tree, deleted when dropped.
struct Tree(*mut ffi::TSTree);

impl Drop for Tree {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the tree was made by ts_parser_parse_string and is deleted once, here.
            unsafe { ffi::ts_tree_delete(self.0) };
        }
    }
}

/// One parse: an empty answer when tree-sitter makes no parser, takes no language or makes no tree, as in the Zig.
fn run_parse(g: Grammar, src: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Out(Vec::new());
    // SAFETY: ts_parser_new allocates a parser, or answers null.
    let parser = Parser(unsafe { ffi::ts_parser_new() });
    if parser.0.is_null() {
        return Ok(out.0);
    }
    // SAFETY: each language function answers its grammar's static TSLanguage, compiled into this library.
    let lang = unsafe {
        match g {
            Grammar::Python => ffi::tree_sitter_python(),
            Grammar::JavaScript => ffi::tree_sitter_javascript(),
        }
    };
    // SAFETY: the parser is live; lang is checked not null, and tree-sitter answers false for a language it cannot use.
    if lang.is_null() || !unsafe { ffi::ts_parser_set_language(parser.0, lang) } {
        return Ok(out.0);
    }
    let len = u32::try_from(src.len())
        .map_err(|_| format!("the source is {} bytes, and tree-sitter reads at most 4,294,967,295", src.len()))?;
    // SAFETY: the parser is live and has a language; tree-sitter reads len bytes of src during the call and keeps no
    // pointer into it.
    let tree = Tree(unsafe { ffi::ts_parser_parse_string(parser.0, null(), src.as_ptr().cast(), len) });
    if tree.0.is_null() {
        return Ok(out.0);
    }
    // SAFETY: the tree is live; it is dropped (deleted) after the walk, before the parser.
    let root = unsafe { ffi::ts_tree_root_node(tree.0) };
    match g {
        Grammar::Python => walk_python(root, src, &mut out),
        Grammar::JavaScript => walk_js(root, src, &mut out),
    }
    Ok(out.0)
}

/// The language-dispatched entry: "python" or "py", "javascript" or "js", matched exactly; any other language answers
/// one ERROR record, without a line end.
pub fn parse(lang: &[u8], src: &[u8]) -> Result<Vec<u8>, String> {
    if lang == b"python" || lang == b"py" {
        run_parse(Grammar::Python, src)
    } else if lang == b"javascript" || lang == b"js" {
        run_parse(Grammar::JavaScript, src)
    } else {
        let mut out = b"ERROR|unsupported language: ".to_vec();
        out.extend_from_slice(lang);
        Ok(out)
    }
}

/// The Python parse, kept for compatibility.
pub fn parse_python(src: &[u8]) -> Result<Vec<u8>, String> {
    run_parse(Grammar::Python, src)
}
