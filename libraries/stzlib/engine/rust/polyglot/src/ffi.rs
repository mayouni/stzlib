//! The part of tree-sitter's C interface polyglot.rs uses, declared by hand from the vendored
//! `runtime/include/tree_sitter/api.h` (runtime ABI 15), and the two grammars' language functions (`parser.c` of
//! python/ and javascript/). No binding generator.

use std::ffi::{c_char, c_int, c_void};

#[repr(C)]
pub struct TSParser {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct TSTree {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct TSLanguage {
    _opaque: [u8; 0],
}

/// api.h line 74 (the column is not read here)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TSPoint {
    pub row: u32,
    pub _column: u32,
}

/// api.h line 123: passed and answered by value, its fields read by tree-sitter only
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TSNode {
    pub _context: [u32; 4],
    pub _id: *const c_void,
    pub _tree: *const TSTree,
}

/// api.h line 85: a text read by the piece
#[repr(C)]
pub struct TSInput {
    pub payload: *mut c_void,
    pub read: unsafe extern "C" fn(*mut c_void, u32, TSPoint, *mut u32) -> *const c_char,
    /// TSInputEncoding: 0 is UTF-8
    pub encoding: c_int,
    /// used by a custom encoding only
    pub decode: *const c_void,
}

/// api.h line 93
#[repr(C)]
pub struct TSParseState {
    pub payload: *mut c_void,
    pub current_byte_offset: u32,
    pub has_error: bool,
}

/// api.h line 99: the callback answers true to stop the parse
#[repr(C)]
pub struct TSParseOptions {
    pub payload: *mut c_void,
    pub progress_callback: unsafe extern "C" fn(*mut TSParseState) -> bool,
}

/// api.h line 129: a place in a tree, which goes from one child to the next without counting from the first
#[repr(C)]
pub struct TSTreeCursor {
    pub _tree: *const c_void,
    pub _id: *const c_void,
    pub _context: [u32; 3],
}

unsafe extern "C" {
    pub fn ts_tree_cursor_new(node: TSNode) -> TSTreeCursor;
    pub fn ts_tree_cursor_delete(cursor: *mut TSTreeCursor);
    pub fn ts_tree_cursor_current_node(cursor: *const TSTreeCursor) -> TSNode;
    pub fn ts_tree_cursor_goto_first_child(cursor: *mut TSTreeCursor) -> bool;
    pub fn ts_tree_cursor_goto_next_sibling(cursor: *mut TSTreeCursor) -> bool;
    pub fn ts_parser_new() -> *mut TSParser;
    pub fn ts_parser_delete(parser: *mut TSParser);
    pub fn ts_parser_set_language(parser: *mut TSParser, language: *const TSLanguage) -> bool;
    pub fn ts_parser_parse_with_options(
        parser: *mut TSParser,
        old_tree: *const TSTree,
        input: TSInput,
        options: TSParseOptions,
    ) -> *mut TSTree;
    pub fn ts_tree_delete(tree: *mut TSTree);
    pub fn ts_tree_root_node(tree: *const TSTree) -> TSNode;
    pub fn ts_node_type(node: TSNode) -> *const c_char;
    pub fn ts_node_start_byte(node: TSNode) -> u32;
    pub fn ts_node_start_point(node: TSNode) -> TSPoint;
    pub fn ts_node_end_byte(node: TSNode) -> u32;
    pub fn ts_node_is_null(node: TSNode) -> bool;
    pub fn ts_node_is_named(node: TSNode) -> bool;
    #[cfg(test)]
    pub fn ts_node_child(node: TSNode, child_index: u32) -> TSNode;
    #[cfg(test)]
    pub fn ts_node_child_count(node: TSNode) -> u32;
    pub fn ts_node_child_by_field_name(node: TSNode, name: *const c_char, name_length: u32) -> TSNode;
    pub fn tree_sitter_python() -> *const TSLanguage;
    pub fn tree_sitter_javascript() -> *const TSLanguage;
}
