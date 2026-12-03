//! The pivot operations of the group, ported from `engine/src/pivot.zig` at stzlib 9f08c4dec, with the part of
//! `stats.zig` its standard deviation and variance ask (the compensated mean, the centered sum of squares and the
//! sample divisor) and the calibration gates of `calib.zig` those two read.
//!
//! A group's key is the text of its cells (toString), joined by the unit separator 0x1F, whole: pivot.zig writes it
//! into 4,096 bytes (1,024 for a cross-tab's column key), and a cell that does not fit is left out of the key, so two
//! groups whose keys differ only past that point were one group there.
//!
//! The aggregate function is a code from 0 to 8 -- sum, count, avg, min, max, product, stdev, variance, median -- and a
//! code above 8 is the median, as pivot.zig reads `@min(code, 8)`. A negative code stops the host in Zig (an @intCast
//! to u8), and a cross-tab's code outside 0 to 255 too (the bridge's @intFromFloat to u8): both are refused here.

use crate::pdq::pdq;
use crate::table::{Cell, Data, Table, count_to_f64, group_rows, idx};
use std::collections::HashMap;
use std::sync::OnceLock;

// ---- stats.zig: the summation, the centered sum of squares, the variance ----------------------------------------------

/// stats.zig's lane count: eight independent compensated accumulators.
const SUM_LANES: usize = 8;
/// stats.zig's most threads for one reduction.
const STATS_WORKERS: usize = 8;

/// stats.zig's `Compensated`: Neumaier summation.
#[derive(Default)]
struct Compensated {
    total: f64,
    c: f64,
}

impl Compensated {
    fn add(&mut self, x: f64) {
        let t = self.total + x;
        if self.total.abs() >= x.abs() {
            self.c += (self.total - t) + x;
        } else {
            self.c += (x - t) + self.total;
        }
        self.total = t;
    }

    fn value(&self) -> f64 {
        self.total + self.c
    }
}

/// stats.zig's `compensatedSumSerial`: eight lanes, each compensated, combined through a scalar accumulator with the
/// tail.
fn compensated_sum_serial(data: &[f64]) -> f64 {
    let mut total = [0.0f64; SUM_LANES];
    let mut c = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= data.len() {
        for k in 0..SUM_LANES {
            let x = data[i + k];
            let t = total[k] + x;
            c[k] += if total[k].abs() >= x.abs() { (total[k] - t) + x } else { (x - t) + total[k] };
            total[k] = t;
        }
        i += SUM_LANES;
    }
    let mut acc = Compensated::default();
    for k in 0..SUM_LANES {
        acc.add(total[k] + c[k]);
    }
    while i < data.len() {
        acc.add(data[i]);
        i += 1;
    }
    acc.value()
}

/// stats.zig's `centeredSumOfSquaresOf(f64, ..)`: eight lanes, reduced in order (Zig's @reduce keeps the order in its
/// strict float mode), then the tail.
fn centered_ss_serial(data: &[f64], mean: f64) -> f64 {
    let mut acc = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= data.len() {
        for k in 0..SUM_LANES {
            let d = data[i + k] - mean;
            acc[k] += d * d;
        }
        i += SUM_LANES;
    }
    let mut ss = acc[0];
    for a in &acc[1..] {
        ss += *a;
    }
    while i < data.len() {
        let d = data[i] - mean;
        ss += d * d;
        i += 1;
    }
    ss
}

/// stats.zig's `threadedReduce`: the data cut into one chunk per worker (at most eight, the processors this machine
/// counts), each reduced by the serial kernel, the partials summed compensated in order. Computed here one chunk after
/// the other, which gives the same bits as Zig's threads; None where Zig declines (fewer than two processors).
fn chunked_reduce(data: &[f64], mean: f64, sum: bool) -> Option<f64> {
    let cpus = std::thread::available_parallelism().ok()?.get();
    let nt = cpus.min(STATS_WORKERS);
    if nt < 2 {
        return None;
    }
    let chunk = data.len() / nt;
    let mut acc = Compensated::default();
    for t in 0..nt {
        let lo = t * chunk;
        let hi = if t == nt - 1 { data.len() } else { lo + chunk };
        let part = &data[lo..hi];
        acc.add(if sum { compensated_sum_serial(part) } else { centered_ss_serial(part, mean) });
    }
    Some(acc.value())
}

fn trim<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let start = s.iter().position(|b| !set.contains(b)).unwrap_or(s.len());
    let end = s.iter().rposition(|b| !set.contains(b)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// calib.zig's store: `stz_calibration.txt` in the working directory, read once (its first 16 KiB): `key = value`
/// lines, `#` comments, at most 64 keys, a later line of a key replacing its value. No file: no entry.
fn calibration() -> &'static [(Vec<u8>, f64)] {
    static STORE: OnceLock<Vec<(Vec<u8>, f64)>> = OnceLock::new();
    STORE.get_or_init(|| {
        let mut entries: Vec<(Vec<u8>, f64)> = Vec::new();
        let Ok(bytes) = std::fs::read("stz_calibration.txt") else {
            return entries;
        };
        let text = &bytes[..bytes.len().min(16 * 1024)];
        for raw in text.split(|&b| b == b'\n') {
            let line = trim(raw, b" \t\r");
            if line.is_empty() || line[0] == b'#' {
                continue;
            }
            let Some(eq) = line.iter().position(|&b| b == b'=') else {
                continue;
            };
            let key = trim(&line[..eq], b" \t");
            let val = std::str::from_utf8(trim(&line[eq + 1..], b" \t")).ok().and_then(|s| s.parse::<f64>().ok());
            let Some(val) = val else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            if let Some(e) = entries.iter_mut().find(|e| e.0 == key) {
                e.1 = val;
            } else if entries.len() < 64 {
                entries.push((key.to_vec(), val));
            }
        }
        entries
    })
}

/// calib.zig's `Gate.valueUsize`: the file's value for the key, or the default.
fn gate(key: &[u8], default: f64) -> usize {
    let v = calibration().iter().find(|e| e.0 == key).map_or(default, |e| e.1);
    if v <= 0.0 {
        return 0;
    }
    // @floatFromInt(maxInt(usize) >> 1): the nearest double, 2^63
    if v >= (usize::MAX >> 1) as f64 {
        return usize::MAX;
    }
    // @intFromFloat; a NaN in the file reaches here and stops the host in Zig, and is refused here
    let n = stz_seam::exact_u64(v.trunc()).expect("a calibration gate that is a number");
    usize::try_from(n).expect("a gate below 2^63 fits a usize")
}

/// stats.zig's `compensatedSum`: chunked from `cpu.stats.sum_par_min_n` values (4 Mi by default).
fn compensated_sum(data: &[f64]) -> f64 {
    if data.len() >= gate(b"cpu.stats.sum_par_min_n", 4_194_304.0)
        && let Some(v) = chunked_reduce(data, 0.0, true)
    {
        return v;
    }
    compensated_sum_serial(data)
}

/// stats.zig's `centeredSumOfSquares`: chunked from `cpu.stats.css_par_min_n` values (1 Mi by default).
fn centered_ss(data: &[f64], mean: f64) -> f64 {
    if data.len() >= gate(b"cpu.stats.css_par_min_n", 1_048_576.0)
        && let Some(v) = chunked_reduce(data, mean, false)
    {
        return v;
    }
    centered_ss_serial(data, mean)
}

/// stats.zig's `varianceOf(data, .sample)`: the centered sum of squares about the compensated mean, over n - 1; 0
/// below two values.
fn variance_sample(data: &[f64]) -> f64 {
    if data.len() < 2 {
        return 0.0;
    }
    let divisor = count_to_f64(data.len() - 1);
    let mean = compensated_sum(data) / count_to_f64(data.len());
    centered_ss(data, mean) / divisor
}

// ---- pivot.zig -------------------------------------------------------------------------------------------------------

/// pivot.zig's `computeAgg`.
fn compute_agg(values: &[f64], func: u8) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    match func {
        0 | 2 => {
            let mut s = 0.0;
            for v in values {
                s += *v;
            }
            if func == 0 { s } else { s / count_to_f64(values.len()) }
        }
        1 => count_to_f64(values.len()),
        3 | 4 => {
            let mut m = values[0];
            for &v in &values[1..] {
                if (func == 3 && v < m) || (func == 4 && v > m) {
                    m = v;
                }
            }
            m
        }
        5 => {
            let mut p = 1.0;
            for v in values {
                p *= *v;
            }
            p
        }
        6 => variance_sample(values).sqrt(),
        7 => variance_sample(values),
        _ => {
            let mut sorted = values.to_vec();
            pdq(&mut sorted, |a, b| a < b);
            let mid = values.len() / 2;
            if values.len() % 2 == 0 { (sorted[mid - 1] + sorted[mid]) / 2.0 } else { sorted[mid] }
        }
    }
}

/// pivot.zig's `serializeKey`, whole: the cells' texts joined by 0x1F.
fn serialize_key<'c>(cells: impl Iterator<Item = &'c Cell>) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, c) in cells.enumerate() {
        if i > 0 {
            out.push(0x1F);
        }
        out.extend_from_slice(&c.text());
    }
    out
}

/// pivot.zig's `multiGroupBy`: one row per distinct key of the group columns, in the order each is first met, with
/// the first row's cells and the aggregate, a float, in a column named "result".
fn multi_group_by(src: &Data, group_cols: &[usize], value_col: usize, func: u8) -> Option<Data> {
    let ncols = src.columns.len();
    if group_cols.is_empty() || value_col >= ncols || group_cols.iter().any(|&g| g >= ncols) {
        return None;
    }
    let mut result = Data::default();
    for &g in group_cols {
        result.add_column(src.column_name(g).unwrap_or(b"?"));
    }
    result.add_column(b"result");
    let key = |ri: usize| serialize_key(group_cols.iter().map(|&g| &src.columns[g].cells[ri]));
    let groups = group_rows((0..src.num_rows).map(key));
    let vals = &src.columns[value_col].cells;
    for rows in &groups {
        let ri = result.add_row();
        for (ki, &g) in group_cols.iter().enumerate() {
            result.set_cell(ki, ri, src.columns[g].cells[rows[0]].clone());
        }
        let values: Vec<f64> = rows.iter().map(|&r| vals[r].to_float()).collect();
        result.set_cell(group_cols.len(), ri, Cell::Float(compute_agg(&values, func)));
    }
    Some(result)
}

/// pivot.zig's `CrossTabOptions`: the totals' name (empty keeps "TOTAL"), the text of an empty cell (empty keeps the
/// number 0), and the column values to put first.
struct Presentation<'a> {
    total_label: &'a [u8],
    null_value: &'a [u8],
    col_order: Vec<&'a [u8]>,
}

/// pivot.zig's `crossTabWith`.
fn cross_tab_with(
    src: &Data,
    row_cols: &[usize],
    col_col: usize,
    value_col: usize,
    func: u8,
    row_total: bool,
    col_total: bool,
    opts: &Presentation,
) -> Option<Data> {
    let ncols = src.columns.len();
    if row_cols.is_empty() || col_col >= ncols || value_col >= ncols || row_cols.iter().any(|&r| r >= ncols) {
        return None;
    }
    // steps 1 and 2: the distinct column values and row keys, in the order each is first met (and the first source
    // row of each row key, whose cells label its row)
    let col_cells = &src.columns[col_col].cells;
    let mut col_keys: Vec<Vec<u8>> = Vec::new();
    let mut col_at: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut row_count: usize = 0;
    let mut row_first: Vec<usize> = Vec::new();
    let mut row_at: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut cell_of: Vec<(usize, usize)> = Vec::with_capacity(src.num_rows);
    for ri in 0..src.num_rows {
        let ck = col_cells[ri].text();
        let c = match col_at.get(&ck) {
            Some(&c) => c,
            None => {
                col_at.insert(ck.clone(), col_keys.len());
                col_keys.push(ck);
                col_keys.len() - 1
            }
        };
        let rk = serialize_key(row_cols.iter().map(|&rc| &src.columns[rc].cells[ri]));
        let r = match row_at.get(&rk) {
            Some(&r) => r,
            None => {
                row_at.insert(rk, row_count);
                row_first.push(ri);
                row_count += 1;
                row_count - 1
            }
        };
        cell_of.push((r, c));
    }
    // step 3: the values of each (row key, column value), in row order
    let val_cells = &src.columns[value_col].cells;
    let mut accum: HashMap<(usize, usize), Vec<f64>> = HashMap::new();
    for (ri, rc) in cell_of.iter().enumerate() {
        accum.entry(*rc).or_default().push(val_cells[ri].to_float());
    }
    // the caller's column order: listed values first, in the order given, the others behind in their own order
    let mut order_map: Vec<usize> = (0..col_keys.len()).collect();
    if !opts.col_order.is_empty() {
        let mut taken = vec![false; col_keys.len()];
        let mut at = 0;
        for want in &opts.col_order {
            if let Some(ci) = (0..col_keys.len()).find(|&ci| !taken[ci] && col_keys[ci].as_slice() == *want) {
                order_map[at] = ci;
                taken[ci] = true;
                at += 1;
            }
        }
        for ci in 0..col_keys.len() {
            if !taken[ci] {
                order_map[at] = ci;
                at += 1;
            }
        }
    }
    let total_name: &[u8] = if opts.total_label.is_empty() { b"TOTAL" } else { opts.total_label };
    let num_data = col_keys.len();
    let first_data = row_cols.len();
    // step 4: the result
    let mut result = Data::default();
    for &rc in row_cols {
        result.add_column(src.column_name(rc).unwrap_or(b"?"));
    }
    for &ci in &order_map {
        result.add_column(&col_keys[ci]);
    }
    if row_total {
        result.add_column(total_name);
    }
    let agg_at = |r: usize, c: usize| accum.get(&(r, c)).map(|v| compute_agg(v, func));
    for (r, &first) in row_first.iter().enumerate() {
        let dest = result.add_row();
        for (ki, &rc) in row_cols.iter().enumerate() {
            result.set_cell(ki, dest, src.columns[rc].cells[first].clone());
        }
        let mut total = 0.0;
        for (slot, &ci) in order_map.iter().enumerate() {
            if let Some(agg) = agg_at(r, ci) {
                result.set_cell(first_data + slot, dest, Cell::Float(agg));
                total += agg;
            } else if !opts.null_value.is_empty() {
                // an empty cell is not a zero when the caller says what it is instead
                result.set_cell(first_data + slot, dest, Cell::Str(opts.null_value.to_vec()));
            } else {
                result.set_cell(first_data + slot, dest, Cell::Float(0.0));
            }
        }
        if row_total {
            result.set_cell(first_data + num_data, dest, Cell::Float(total));
        }
    }
    if col_total {
        let total_ri = result.add_row();
        result.set_cell(0, total_ri, Cell::Str(total_name.to_vec()));
        for (slot, &ci) in order_map.iter().enumerate() {
            let mut sum = 0.0;
            for r in 0..row_count {
                if let Some(agg) = agg_at(r, ci) {
                    sum += agg;
                }
            }
            result.set_cell(first_data + slot, total_ri, Cell::Float(sum));
        }
        if row_total {
            // the grand total walks the column values in their first-met order, as pivot.zig walks them
            let mut grand = 0.0;
            for ci in 0..num_data {
                for r in 0..row_count {
                    if let Some(agg) = agg_at(r, ci) {
                        grand += agg;
                    }
                }
            }
            result.set_cell(first_data + num_data, total_ri, Cell::Float(grand));
        }
    }
    Some(result)
}

/// The columns of the C ABI: none when one is negative.
fn columns_of(cols: &[i64]) -> Option<Vec<usize>> {
    cols.iter().map(|&c| idx(c)).collect()
}

/// pivot.zig's `stz_pivot_multi_group_by`: the null handle, a negative column, no table; a negative function is refused
/// (an @intCast to u8 that stops the host in Zig).
fn group_by(t: Option<&Table>, cols: &[i64], value_col: i64, agg: i32) -> Result<Option<Table>, String> {
    let (Some(t), Some(vc), Some(gc)) = (t, idx(value_col), columns_of(cols)) else {
        return Ok(None);
    };
    let code = u8::try_from(agg.min(8)).map_err(|_| format!("the aggregate function {agg} is negative"))?;
    Ok(multi_group_by(&t.lock(), &gc, vc, code).map(Table::from))
}

pub fn group_by1(t: Option<&Table>, c1: i64, value_col: i64, agg: i32) -> Result<Option<Table>, String> {
    group_by(t, &[c1], value_col, agg)
}

pub fn group_by2(t: Option<&Table>, c1: i64, c2: i64, value_col: i64, agg: i32) -> Result<Option<Table>, String> {
    group_by(t, &[c1, c2], value_col, agg)
}

pub fn group_by3(
    t: Option<&Table>,
    c1: i64,
    c2: i64,
    c3: i64,
    value_col: i64,
    agg: i32,
) -> Result<Option<Table>, String> {
    group_by(t, &[c1, c2, c3], value_col, agg)
}

/// pivot.zig's `stz_pivot_cross_tab_with`: the function a code from 0 to 255 (the bridge's @intFromFloat to u8 stops
/// the host on any other, refused here before anything else); the null handle or a negative column, no table; the
/// column order newline-joined, its empty pieces skipped.
#[allow(clippy::too_many_arguments)]
fn cross_tab(
    t: Option<&Table>,
    rows: &[i64],
    col_col: i64,
    value_col: i64,
    agg: i64,
    row_total: i32,
    col_total: i32,
    label: &[u8],
    null_value: &[u8],
    col_order: &[u8],
) -> Result<Option<Table>, String> {
    let code = u8::try_from(agg).map_err(|_| format!("the aggregate function {agg} is outside 0 to 255"))?;
    let (Some(t), Some(cc), Some(vc), Some(rc)) = (t, idx(col_col), idx(value_col), columns_of(rows)) else {
        return Ok(None);
    };
    let opts = Presentation {
        total_label: label,
        null_value,
        col_order: col_order.split(|&b| b == b'\n').filter(|p| !p.is_empty()).collect(),
    };
    let d = t.lock();
    Ok(cross_tab_with(&d, &rc, cc, vc, code.min(8), row_total != 0, col_total != 0, &opts).map(Table::from))
}

#[allow(clippy::too_many_arguments)]
pub fn cross_tab1(
    t: Option<&Table>,
    r1: i64,
    col_col: i64,
    value_col: i64,
    agg: i64,
    row_total: i32,
    col_total: i32,
    label: &[u8],
    null_value: &[u8],
    col_order: &[u8],
) -> Result<Option<Table>, String> {
    cross_tab(t, &[r1], col_col, value_col, agg, row_total, col_total, label, null_value, col_order)
}

#[allow(clippy::too_many_arguments)]
pub fn cross_tab2(
    t: Option<&Table>,
    r1: i64,
    r2: i64,
    col_col: i64,
    value_col: i64,
    agg: i64,
    row_total: i32,
    col_total: i32,
    label: &[u8],
    null_value: &[u8],
    col_order: &[u8],
) -> Result<Option<Table>, String> {
    cross_tab(t, &[r1, r2], col_col, value_col, agg, row_total, col_total, label, null_value, col_order)
}

#[cfg(test)]
mod tests {
    use super::*;

    // pivot.zig's "pivot aggregation functions" and "median even count" test blocks
    #[test]
    fn aggregates() {
        let v = [10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(150.0, compute_agg(&v, 0));
        assert_eq!(5.0, compute_agg(&v, 1));
        assert_eq!(30.0, compute_agg(&v, 2));
        assert_eq!(10.0, compute_agg(&v, 3));
        assert_eq!(50.0, compute_agg(&v, 4));
        assert_eq!(12_000_000.0, compute_agg(&v, 5));
        assert_eq!(250.0f64.sqrt(), compute_agg(&v, 6));
        assert_eq!(250.0, compute_agg(&v, 7));
        assert_eq!(30.0, compute_agg(&v, 8));
        assert_eq!(25.0, compute_agg(&[10.0, 20.0, 30.0, 40.0], 8));
        assert_eq!(0.0, compute_agg(&[42.0], 6));
        // the lanes and the chunks give the sum of a thousand ones next to 1e16 whole
        let mut big = vec![1.0; 1001];
        big[0] = 1e16;
        assert_eq!(1e16 + 1000.0, compensated_sum_serial(&big));
    }
}
