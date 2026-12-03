//! The part of tree-sitter's C interface polyglot.rs uses, declared by hand from the vendored
//! `runtime/include/tree_sitter/api.h` (runtime ABI 15), and the two grammars' language functions (`parser.c` of
//! python/ and javascript/). No binding generator.

use std::ffi::{c_char, c_void};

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

unsafe extern "C" {
    pub fn ts_parser_new() -> *mut TSParser;
    pub fn ts_parser_delete(parser: *mut TSParser);
    pub fn ts_parser_set_language(parser: *mut TSParser, language: *const TSLanguage) -> bool;
    pub fn ts_parser_parse_string(
        parser: *mut TSParser,
        old_tree: *const TSTree,
        string: *const c_char,
        length: u32,
    ) -> *mut TSTree;
    pub fn ts_tree_delete(tree: *mut TSTree);
    pub fn ts_tree_root_node(tree: *const TSTree) -> TSNode;
    pub fn ts_node_type(node: TSNode) -> *const c_char;
    pub fn ts_node_start_byte(node: TSNode) -> u32;
    pub fn ts_node_start_point(node: TSNode) -> TSPoint;
    pub fn ts_node_end_byte(node: TSNode) -> u32;
    pub fn ts_node_is_null(node: TSNode) -> bool;
    pub fn ts_node_is_named(node: TSNode) -> bool;
    pub fn ts_node_child(node: TSNode, child_index: u32) -> TSNode;
    pub fn ts_node_child_count(node: TSNode) -> u32;
    pub fn ts_node_named_child(node: TSNode, child_index: u32) -> TSNode;
    pub fn ts_node_named_child_count(node: TSNode) -> u32;
    pub fn ts_node_child_by_field_name(node: TSNode, name: *const c_char, name_length: u32) -> TSNode;
    pub fn tree_sitter_python() -> *const TSLanguage;
    pub fn tree_sitter_javascript() -> *const TSLanguage;
}
