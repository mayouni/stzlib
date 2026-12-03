//! The table group, ported from `engine/src/table.zig` at stzlib 9f08c4dec, function for function, with its C ABI (the
//! functions ring_bridge_table.zig calls): a columnar table whose columns hold cells by row, and which crosses as a
//! handle. The table is kept behind a lock, so a handle lends it for reading and for changing.
//!
//! What the C ABI does with the null handle, a negative index or an index past the end is kept: the neutral answer
//! (0, -1, an empty text, no table) and no change. A stale handle, or a handle to another kind of object, is refused at
//! the seam (stz_seam), where the Zig bridge reads it as no table or casts it unchecked.
//!
//! Where table.zig stops the host -- the float of a cell whose integer part no i64 holds, read as an int -- the call is
//! refused. Where it cuts a text at a fixed buffer -- a group key written into 1,024 bytes, so every longer text keys
//! as the empty text -- the whole text is used.

use crate::casefold;
use crate::pdq::pdq;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
pub use stz_valuecore::Node;
use stz_valuecore::{Plain, float_text, int_to_float};

/// One cell, as table.zig keeps a StzValue in a column. The table's setters write only these four kinds (null, int,
/// float, text), and every other cell is a copy of one of them, so no cell is ever a bool or a list.
#[derive(Clone)]
pub enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
}

fn order<T: PartialOrd>(x: T, y: T) -> i32 {
    if x < y {
        return -1;
    }
    if x > y {
        return 1;
    }
    0
}

/// A count or an index as a double, Zig's `@floatFromInt` of a usize (`as` rounds to the nearest, as it does).
pub fn count_to_f64(n: usize) -> f64 {
    n as f64
}

/// A count as table.zig answers it, `@intCast` of a usize to an i64.
pub fn to_i64(n: usize) -> i64 {
    i64::try_from(n).expect("a count of this table fits an i64")
}

/// An index of the C ABI: a negative one names nothing.
pub fn idx(n: i64) -> Option<usize> {
    usize::try_from(n).ok()
}

impl Cell {
    /// value.zig's ValueType code: null 0, int 2, float 3, string 4.
    pub fn tag(&self) -> i32 {
        match self {
            Cell::Null => 0,
            Cell::Int(_) => 2,
            Cell::Float(_) => 3,
            Cell::Str(_) => 4,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Cell::Int(n) => Some(int_to_float(*n)),
            Cell::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// table.zig's `cellToFloat`: an int as the nearest double, a float as it is, anything else 0.
    pub fn to_float(&self) -> f64 {
        match self {
            Cell::Int(n) => int_to_float(*n),
            Cell::Float(f) => *f,
            _ => 0.0,
        }
    }

    /// value.zig's `compare`: an int and a float by their numbers, other kinds by their type codes, two ints or two
    /// floats by value, two texts byte by byte and then the shorter first.
    pub fn compare(&self, other: &Cell) -> i32 {
        let (ta, tb) = (self.tag(), other.tag());
        if ta != tb {
            if let (Some(x), Some(y)) = (self.number(), other.number()) {
                return order(x, y);
            }
            return ta - tb;
        }
        match (self, other) {
            (Cell::Int(x), Cell::Int(y)) => order(x, y),
            (Cell::Float(x), Cell::Float(y)) => order(x, y),
            (Cell::Str(x), Cell::Str(y)) => order(x.as_slice(), y.as_slice()),
            _ => 0,
        }
    }

    /// value.zig's `eql` of a cell and a value a handle names: the same kind and the same content.
    fn eql_value(&self, v: &Plain) -> bool {
        match (self, v) {
            (Cell::Null, Plain::Null) => true,
            (Cell::Int(a), Plain::Int(b)) => a == b,
            (Cell::Float(a), Plain::Float(b)) => a == b,
            (Cell::Str(a), Plain::Str(b)) => a == b,
            _ => false,
        }
    }

    /// value.zig's `eqlCS` of a cell and a text: only a text cell equals a text; with case ignored, through the
    /// engine's one fold.
    fn eql_text(&self, needle: &[u8], case_sensitive: bool) -> bool {
        match self {
            Cell::Str(s) if case_sensitive => s.as_slice() == needle,
            Cell::Str(s) => casefold::eql(s, needle),
            _ => false,
        }
    }

    /// value.zig's `toString`, whole: NULL, the number, the text as it is.
    pub fn text(&self) -> Vec<u8> {
        match self {
            Cell::Null => b"NULL".to_vec(),
            Cell::Int(n) => n.to_string().into_bytes(),
            Cell::Float(f) => float_text(*f).into_bytes(),
            Cell::Str(s) => s.clone(),
        }
    }
}

/// One column: its name, its cells by row, and whether it is known to be sorted.
pub struct Column {
    pub name: Vec<u8>,
    pub cells: Vec<Cell>,
    sorted_asc: bool,
    sorted_desc: bool,
}

impl Column {
    fn new(name: &[u8]) -> Column {
        Column { name: name.to_vec(), cells: Vec::new(), sorted_asc: true, sorted_desc: true }
    }

    fn invalidate_sort(&mut self) {
        self.sorted_asc = false;
        self.sorted_desc = false;
    }
}

/// table.zig's StzTable: the columns, and the count of rows every column holds.
#[derive(Default)]
pub struct Data {
    pub columns: Vec<Column>,
    pub num_rows: usize,
}

/// A table, as a handle names it.
pub struct Table(Mutex<Data>);

impl Table {
    /// The table, locked. A poisoned lock is taken back: no operation panics half-way through a change.
    pub fn lock(&self) -> MutexGuard<'_, Data> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl From<Data> for Table {
    fn from(d: Data) -> Table {
        Table(Mutex::new(d))
    }
}

/// The rows of each group, in the order each key is first met.
pub fn group_rows(keys: impl Iterator<Item = Vec<u8>>) -> Vec<Vec<usize>> {
    let mut at: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (ri, k) in keys.enumerate() {
        match at.get(&k) {
            Some(&g) => groups[g].push(ri),
            None => {
                at.insert(k, groups.len());
                groups.push(vec![ri]);
            }
        }
    }
    groups
}

/// table.zig's `computeAggregate`: sum 0, avg 1, min 2, max 3, count 4, product 5, over the rows of a group.
fn compute_aggregate(cells: &[Cell], rows: &[usize], func: u8) -> f64 {
    if rows.is_empty() {
        return 0.0;
    }
    match func {
        0 | 1 => {
            let mut s = 0.0;
            for &i in rows {
                s += cells[i].to_float();
            }
            if func == 0 { s } else { s / count_to_f64(rows.len()) }
        }
        2 | 3 => {
            let mut m = cells[rows[0]].to_float();
            for &i in &rows[1..] {
                let v = cells[i].to_float();
                if (func == 2 && v < m) || (func == 3 && v > m) {
                    m = v;
                }
            }
            m
        }
        4 => count_to_f64(rows.len()),
        _ => {
            let mut p = 1.0;
            for &i in rows {
                p *= cells[i].to_float();
            }
            p
        }
    }
}

impl Data {
    pub fn add_column(&mut self, name: &[u8]) -> usize {
        let mut col = Column::new(name);
        // padded with nulls to the row count; the new column keeps its sorted marks, as in Zig
        col.cells.resize(self.num_rows, Cell::Null);
        self.columns.push(col);
        self.columns.len() - 1
    }

    fn remove_column(&mut self, ci: usize) {
        if ci < self.columns.len() {
            self.columns.remove(ci);
        }
    }

    /// The first column whose name equals `name` with case ignored, or -1.
    fn find_column(&self, name: &[u8]) -> i64 {
        for (i, c) in self.columns.iter().enumerate() {
            if casefold::eql(&c.name, name) {
                return to_i64(i);
            }
        }
        -1
    }

    pub fn column_name(&self, ci: usize) -> Option<&[u8]> {
        self.columns.get(ci).map(|c| c.name.as_slice())
    }

    fn rename_column(&mut self, ci: usize, name: &[u8]) {
        if let Some(c) = self.columns.get_mut(ci) {
            c.name = name.to_vec();
        }
    }

    pub fn add_row(&mut self) -> usize {
        for c in &mut self.columns {
            c.cells.push(Cell::Null);
            c.invalidate_sort();
        }
        self.num_rows += 1;
        self.num_rows - 1
    }

    fn remove_row(&mut self, ri: usize) {
        if ri >= self.num_rows {
            return;
        }
        for c in &mut self.columns {
            c.cells.remove(ri);
        }
        self.num_rows -= 1;
    }

    pub fn cell(&self, ci: usize, ri: usize) -> Option<&Cell> {
        if ri >= self.num_rows {
            return None;
        }
        self.columns.get(ci).and_then(|c| c.cells.get(ri))
    }

    /// table.zig's setCell and setCellInt, setCellFloat, setCellString: nothing outside the table.
    pub fn set_cell(&mut self, ci: usize, ri: usize, v: Cell) {
        if ri >= self.num_rows {
            return;
        }
        if let Some(c) = self.columns.get_mut(ci) {
            c.cells[ri] = v;
            c.invalidate_sort();
        }
    }

    /// table.zig's sortOnColumn: an index permutation sorted by Zig's pdq on the column's cells, applied to every
    /// column.
    fn sort_on_column(&mut self, ci: usize, ascending: bool) {
        if ci >= self.columns.len() || self.num_rows <= 1 {
            return;
        }
        let col = &self.columns[ci];
        if (ascending && col.sorted_asc) || (!ascending && col.sorted_desc) {
            return;
        }
        let mut indices: Vec<usize> = (0..self.num_rows).collect();
        let keys = &col.cells;
        pdq(&mut indices, |&a, &b| {
            let c = keys[a].compare(&keys[b]);
            if ascending { c < 0 } else { c > 0 }
        });
        for c in &mut self.columns {
            let mut old: Vec<Option<Cell>> = std::mem::take(&mut c.cells).into_iter().map(Some).collect();
            c.cells = indices.iter().map(|&p| old[p].take().expect("a permutation names each row once")).collect();
            c.invalidate_sort();
        }
        self.columns[ci].sorted_asc = ascending;
        self.columns[ci].sorted_desc = !ascending;
    }

    fn swap_rows(&mut self, ra: usize, rb: usize) {
        if ra >= self.num_rows || rb >= self.num_rows || ra == rb {
            return;
        }
        for c in &mut self.columns {
            c.cells.swap(ra, rb);
            c.invalidate_sort();
        }
    }

    fn reverse_rows(&mut self) {
        if self.num_rows <= 1 {
            return;
        }
        let n = self.num_rows;
        for i in 0..n / 2 {
            self.swap_rows(i, n - 1 - i);
        }
    }

    fn sum_column(&self, ci: usize) -> f64 {
        let Some(c) = self.columns.get(ci) else {
            return 0.0;
        };
        let mut sum = 0.0;
        for cell in &c.cells {
            sum += cell.to_float();
        }
        sum
    }

    fn sum_column_range(&self, ci: usize, from: usize, to: usize) -> f64 {
        let Some(c) = self.columns.get(ci) else {
            return 0.0;
        };
        let end = to.min(c.cells.len());
        if from >= end {
            return 0.0;
        }
        let mut sum = 0.0;
        for cell in &c.cells[from..end] {
            sum += cell.to_float();
        }
        sum
    }

    /// The cells of a column the min, max, avg and product of table.zig read: none for a column past the end or a
    /// table with no row.
    fn numbers_of(&self, ci: usize) -> Option<&[Cell]> {
        if self.num_rows == 0 {
            return None;
        }
        self.columns.get(ci).map(|c| c.cells.as_slice())
    }

    fn min_max_column(&self, ci: usize, want_min: bool) -> f64 {
        let Some(cells) = self.numbers_of(ci) else {
            return 0.0;
        };
        let mut result = cells[0].to_float();
        for cell in &cells[1..] {
            let v = cell.to_float();
            if (want_min && v < result) || (!want_min && v > result) {
                result = v;
            }
        }
        result
    }

    fn count_non_null(&self, ci: usize) -> usize {
        self.columns.get(ci).map_or(0, |c| c.cells.iter().filter(|x| !matches!(x, Cell::Null)).count())
    }

    fn count_in_column(&self, ci: usize, v: &Plain) -> usize {
        self.columns.get(ci).map_or(0, |c| c.cells.iter().filter(|x| x.eql_value(v)).count())
    }

    fn fill(&mut self, v: &Cell) {
        for c in &mut self.columns {
            for cell in &mut c.cells {
                *cell = v.clone();
            }
            c.invalidate_sort();
        }
    }

    /// A new table with the same columns and the rows `keep` names, built as table.zig builds it (a column, then a
    /// row at a time, each cell set).
    fn copy_rows(&self, keep: impl Iterator<Item = usize>) -> Data {
        let mut result = Data::default();
        for c in &self.columns {
            result.add_column(&c.name);
        }
        for ri in keep {
            let new_ri = result.add_row();
            for (ci, c) in self.columns.iter().enumerate() {
                result.set_cell(ci, new_ri, c.cells[ri].clone());
            }
        }
        result
    }

    /// table.zig's groupByAggregate: a group per text of the group column's cells (toString), in the order each is
    /// first met; the group column's first cell and the aggregate, a float, in a column named "result".
    fn group_by_aggregate(&self, group_col: usize, value_col: usize, func: u8) -> Option<Data> {
        if group_col >= self.columns.len() || value_col >= self.columns.len() {
            return None;
        }
        let src = &self.columns[group_col];
        let mut result = Data::default();
        result.add_column(&src.name);
        result.add_column(b"result");
        let groups = group_rows(src.cells[..self.num_rows].iter().map(Cell::text));
        let vals = &self.columns[value_col].cells;
        for rows in &groups {
            let ri = result.add_row();
            result.set_cell(0, ri, src.cells[rows[0]].clone());
            result.set_cell(1, ri, Cell::Float(compute_aggregate(vals, rows, func)));
        }
        Some(result)
    }
}

// ---- table.zig's C ABI, as ring_bridge_table.zig calls it --------------------------------------------------------------

pub fn new() -> Table {
    Table::from(Data::default())
}

/// Frees the table; a stale handle released nothing (None).
pub fn free(t: Option<Table>) {
    drop(t);
}

pub fn num_cols(t: Option<&Table>) -> i64 {
    t.map_or(0, |t| to_i64(t.lock().columns.len()))
}

pub fn num_rows(t: Option<&Table>) -> i64 {
    t.map_or(0, |t| to_i64(t.lock().num_rows))
}

pub fn add_col(t: Option<&Table>, name: &[u8]) -> i64 {
    t.map_or(-1, |t| to_i64(t.lock().add_column(name)))
}

pub fn remove_col(t: Option<&Table>, col: i64) {
    if let (Some(t), Some(ci)) = (t, idx(col)) {
        t.lock().remove_column(ci);
    }
}

pub fn find_col(t: Option<&Table>, name: &[u8]) -> i64 {
    t.map_or(-1, |t| t.lock().find_column(name))
}

pub fn col_name(t: Option<&Table>, col: i64) -> Vec<u8> {
    match (t, idx(col)) {
        (Some(t), Some(ci)) => t.lock().column_name(ci).map(<[u8]>::to_vec).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub fn rename_col(t: Option<&Table>, col: i64, name: &[u8]) {
    if let (Some(t), Some(ci)) = (t, idx(col)) {
        t.lock().rename_column(ci, name);
    }
}

pub fn add_row(t: Option<&Table>) -> i64 {
    t.map_or(-1, |t| to_i64(t.lock().add_row()))
}

pub fn remove_row(t: Option<&Table>, row: i64) {
    if let (Some(t), Some(ri)) = (t, idx(row)) {
        t.lock().remove_row(ri);
    }
}

fn set(t: Option<&Table>, col: i64, row: i64, v: Cell) {
    if let (Some(t), Some(ci), Some(ri)) = (t, idx(col), idx(row)) {
        t.lock().set_cell(ci, ri, v);
    }
}

pub fn set_cell_int(t: Option<&Table>, col: i64, row: i64, val: i64) {
    set(t, col, row, Cell::Int(val));
}

pub fn set_cell_float(t: Option<&Table>, col: i64, row: i64, val: f64) {
    set(t, col, row, Cell::Float(val));
}

pub fn set_cell_string(t: Option<&Table>, col: i64, row: i64, s: &[u8]) {
    set(t, col, row, Cell::Str(s.to_vec()));
}

/// A copy of the cell, or None outside the table, for the null handle and for a negative index.
fn get(t: Option<&Table>, col: i64, row: i64) -> Option<Cell> {
    let (t, ci, ri) = (t?, idx(col)?, idx(row)?);
    t.lock().cell(ci, ri).cloned()
}

/// An int as it is; a float's integer part (Zig's @intFromFloat, which stops the host when no i64 holds it -- refused
/// here); anything else 0.
pub fn get_cell_int(t: Option<&Table>, col: i64, row: i64) -> Result<i64, String> {
    match get(t, col, row) {
        Some(Cell::Int(n)) => Ok(n),
        Some(Cell::Float(f)) => stz_seam::exact_i64(f.trunc()).ok_or_else(|| {
            format!("the cell holds the float {}, whose integer part no 64-bit integer holds", float_text(f))
        }),
        _ => Ok(0),
    }
}

pub fn get_cell_float(t: Option<&Table>, col: i64, row: i64) -> f64 {
    get(t, col, row).map_or(0.0, |c| c.to_float())
}

/// A text cell's bytes, whole; nothing for any other cell.
pub fn get_cell_string(t: Option<&Table>, col: i64, row: i64) -> Vec<u8> {
    match get(t, col, row) {
        Some(Cell::Str(s)) => s,
        _ => Vec::new(),
    }
}

pub fn get_cell_type(t: Option<&Table>, col: i64, row: i64) -> i32 {
    get(t, col, row).map_or(-1, |c| c.tag())
}

pub fn sort_on(t: Option<&Table>, col: i64, ascending: i32) {
    if let (Some(t), Some(ci)) = (t, idx(col)) {
        t.lock().sort_on_column(ci, ascending != 0);
    }
}

pub fn swap_rows(t: Option<&Table>, a: i64, b: i64) {
    if let (Some(t), Some(ra), Some(rb)) = (t, idx(a), idx(b)) {
        t.lock().swap_rows(ra, rb);
    }
}

pub fn reverse_rows(t: Option<&Table>) {
    if let Some(t) = t {
        t.lock().reverse_rows();
    }
}

pub fn sum_col(t: Option<&Table>, col: i64) -> f64 {
    match (t, idx(col)) {
        (Some(t), Some(ci)) => t.lock().sum_column(ci),
        _ => 0.0,
    }
}

/// The sum of the rows from `from` to before `to`, counted from 0; `to` past the end stops at the end.
pub fn sum_col_range(t: Option<&Table>, col: i64, from: i64, to: i64) -> f64 {
    match (t, idx(col), idx(from), idx(to)) {
        (Some(t), Some(ci), Some(f), Some(e)) => t.lock().sum_column_range(ci, f, e),
        _ => 0.0,
    }
}

pub fn avg_col(t: Option<&Table>, col: i64) -> f64 {
    let (Some(t), Some(ci)) = (t, idx(col)) else {
        return 0.0;
    };
    let d = t.lock();
    if ci >= d.columns.len() || d.num_rows == 0 {
        return 0.0;
    }
    d.sum_column(ci) / count_to_f64(d.num_rows)
}

pub fn min_col(t: Option<&Table>, col: i64) -> f64 {
    match (t, idx(col)) {
        (Some(t), Some(ci)) => t.lock().min_max_column(ci, true),
        _ => 0.0,
    }
}

pub fn max_col(t: Option<&Table>, col: i64) -> f64 {
    match (t, idx(col)) {
        (Some(t), Some(ci)) => t.lock().min_max_column(ci, false),
        _ => 0.0,
    }
}

/// The product of a column's cells; 0 for a table with no row, as table.zig answers it.
pub fn product_col(t: Option<&Table>, col: i64) -> f64 {
    let (Some(t), Some(ci)) = (t, idx(col)) else {
        return 0.0;
    };
    let d = t.lock();
    let Some(cells) = d.numbers_of(ci) else {
        return 0.0;
    };
    let mut prod = 1.0;
    for cell in cells {
        prod *= cell.to_float();
    }
    prod
}

pub fn count_non_null(t: Option<&Table>, col: i64) -> i64 {
    match (t, idx(col)) {
        (Some(t), Some(ci)) => to_i64(t.lock().count_non_null(ci)),
        _ => 0,
    }
}

/// How many cells of the column equal the value; the value is copied before the table is locked, so no two locks are
/// held at once.
pub fn count_in_col(t: Option<&Table>, col: i64, v: Option<&Node>) -> i64 {
    match (t, v, idx(col)) {
        (Some(t), Some(v), Some(ci)) => {
            let p = v.snap();
            to_i64(t.lock().count_in_column(ci, &p))
        }
        _ => 0,
    }
}

pub fn contains_in_col(t: Option<&Table>, col: i64, v: Option<&Node>) -> i32 {
    i32::from(count_in_col(t, col, v) > 0)
}

pub fn fill_int(t: Option<&Table>, val: i64) {
    if let Some(t) = t {
        t.lock().fill(&Cell::Int(val));
    }
}

pub fn fill_float(t: Option<&Table>, val: f64) {
    if let Some(t) = t {
        t.lock().fill(&Cell::Float(val));
    }
}

pub fn clone(t: Option<&Table>) -> Option<Table> {
    let t = t?;
    let d = t.lock();
    Some(Table::from(d.copy_rows(0..d.num_rows)))
}

/// A table of the groups and their aggregate; none for the null handle, a negative or past-the-end column, or a
/// function outside 0 to 5.
pub fn group_by(t: Option<&Table>, group_col: i64, value_col: i64, agg: i32) -> Option<Table> {
    let (t, gc, vc) = (t?, idx(group_col)?, idx(value_col)?);
    let func = u8::try_from(agg).ok().filter(|f| *f <= 5)?;
    t.lock().group_by_aggregate(gc, vc, func).map(Table::from)
}

/// A table of the rows whose cell in the column equals the value.
pub fn filter_rows(t: Option<&Table>, col: i64, v: Option<&Node>) -> Option<Table> {
    let (t, v, ci) = (t?, v?, idx(col)?);
    let p = v.snap();
    let d = t.lock();
    if ci >= d.columns.len() {
        return None;
    }
    let keep: Vec<usize> = (0..d.num_rows).filter(|&ri| d.columns[ci].cells[ri].eql_value(&p)).collect();
    Some(Table::from(d.copy_rows(keep.into_iter())))
}

/// Every (column, row), counted from 0, whose cell equals the text, column by column: all of them, where the Zig
/// bridge keeps the first 16,384.
pub fn find_cells(t: &Table, needle: &[u8], case_sensitive: bool) -> Vec<(usize, usize)> {
    let d = t.lock();
    let mut out = Vec::new();
    for (ci, c) in d.columns.iter().enumerate() {
        for (ri, cell) in c.cells[..d.num_rows].iter().enumerate() {
            if cell.eql_text(needle, case_sensitive) {
                out.push((ci, ri));
            }
        }
    }
    out
}

/// Every row, counted from 0, whose cell in the column equals the text: all of them, where the Zig bridge keeps the
/// first 65,536. Nothing for a negative or past-the-end column.
pub fn find_in_col(t: &Table, col: i64, needle: &[u8], case_sensitive: bool) -> Vec<usize> {
    let d = t.lock();
    let Some(c) = idx(col).and_then(|ci| d.columns.get(ci)) else {
        return Vec::new();
    };
    (0..d.num_rows).filter(|&ri| c.cells[ri].eql_text(needle, case_sensitive)).collect()
}

/// Every column's name and cells, for the bulk read.
pub fn content(t: &Table) -> Vec<(Vec<u8>, Vec<Cell>)> {
    let d = t.lock();
    d.columns.iter().map(|c| (c.name.clone(), c.cells[..d.num_rows].to_vec())).collect()
}

/// The bulk fill, as ring_bridge_table.zig's ring_Fill leaves the table: the named columns added, `nrows` rows added,
/// then each cell set (a cell outside the table is skipped, as setCell skips it).
pub fn fill_from(t: &Table, names: &[Vec<u8>], nrows: usize, cells: Vec<(usize, usize, Cell)>) {
    let mut d = t.lock();
    for n in names {
        d.add_column(n);
    }
    for _ in 0..nrows {
        d.add_row();
    }
    for (ci, ri, v) in cells {
        d.set_cell(ci, ri, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(t: &Table, c: i64, r: i64) -> i64 {
        get_cell_int(Some(t), c, r).expect("an int")
    }

    // table.zig's test blocks, the same values
    #[test]
    fn create_sort_aggregate() {
        let t = new();
        assert_eq!(0, add_col(Some(&t), b"name"));
        assert_eq!(1, add_col(Some(&t), b"score"));
        for (i, (n, s)) in [(&b"Charlie"[..], 85), (b"Alice", 92), (b"Bob", 78)].iter().enumerate() {
            add_row(Some(&t));
            let r = i64::try_from(i).expect("small");
            set_cell_string(Some(&t), 0, r, n);
            set_cell_int(Some(&t), 1, r, *s);
        }
        sort_on(Some(&t), 0, 1);
        assert_eq!([92, 78, 85], [int(&t, 1, 0), int(&t, 1, 1), int(&t, 1, 2)]);
        sort_on(Some(&t), 1, 0);
        assert_eq!([92, 85, 78], [int(&t, 1, 0), int(&t, 1, 1), int(&t, 1, 2)]);
        assert_eq!(255.0, sum_col(Some(&t), 1));
        assert_eq!(78.0, min_col(Some(&t), 1));
        assert_eq!(1, find_col(Some(&t), b"SCORE"));
        let g = group_by(Some(&t), 0, 1, 4).expect("a table");
        assert_eq!(3, num_rows(Some(&g)));
    }
}
