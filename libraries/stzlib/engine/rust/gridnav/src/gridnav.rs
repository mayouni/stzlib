//! The gridnav group: one process-wide grid of rows x cols, a position on it, steps in four directions, the neighbours
//! inside the grid, and the Manhattan distance.
//!
//! Ported from `engine/src/gridnav.zig` at stzlib 9f08c4dec, function for function, with the same i32 arithmetic in
//! the same order, so an overflow happens on the same inputs: there ReleaseSafe stops the host, here the panic is a
//! refusal at the seam (a step above row -2^31 or below row 2^31 - 1, a distance past 2^31 - 1). The Zig file-level
//! `var`s are one `Grid` behind a static `Mutex`.
//!
//! `stz_grid_neighbors` writes the neighbours' rows and columns into two arrays and answers their count; the Zig
//! bridge registers only the count (`stzenginegridneighborcount`; its `ring_Neighbors` is in no Reg table), so the
//! count is what is carried.

use std::sync::{Mutex, MutexGuard};

struct Grid {
    rows: i32,
    cols: i32,
    row: i32,
    col: i32,
}

static GRID: Mutex<Grid> = Mutex::new(Grid { rows: 0, cols: 0, row: 0, col: 0 });

fn lock() -> MutexGuard<'static, Grid> {
    // an overflow panics before any field changes, so a poisoned lock is taken back
    GRID.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn inside(g: &Grid, row: i32, col: i32) -> bool {
    row >= 0 && row < g.rows && col >= 0 && col < g.cols
}

pub fn create(rows: i32, cols: i32) -> i32 {
    if rows <= 0 || cols <= 0 {
        return -1;
    }
    let mut g = lock();
    g.rows = rows;
    g.cols = cols;
    g.row = 0;
    g.col = 0;
    0
}

/// Any position is kept, inside the grid or not.
pub fn set_pos(row: i32, col: i32) {
    let mut g = lock();
    g.row = row;
    g.col = col;
}

pub fn get_row() -> i32 {
    lock().row
}

pub fn get_col() -> i32 {
    lock().col
}

/// One step: 0 up, 1 right, 2 down, 3 left. Answers 0, or -1 for another direction or a step off the grid.
pub fn move_dir(dir: i32) -> i32 {
    let mut g = lock();
    let mut nr = g.row;
    let mut nc = g.col;
    match dir {
        0 => nr -= 1,
        1 => nc += 1,
        2 => nr += 1,
        3 => nc -= 1,
        _ => return -1,
    }
    if !inside(&g, nr, nc) {
        return -1;
    }
    g.row = nr;
    g.col = nc;
    0
}

/// How many of the cells above, below, left and right of the position are inside the grid.
pub fn neighbor_count() -> i32 {
    const DELTAS: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];
    let g = lock();
    let mut count: i32 = 0;
    for d in DELTAS {
        let nr = g.row + d[0];
        let nc = g.col + d[1];
        if inside(&g, nr, nc) {
            count += 1;
        }
    }
    count
}

pub fn is_valid(row: i32, col: i32) -> i32 {
    i32::from(inside(&lock(), row, col))
}

/// The Manhattan distance; it needs no grid.
pub fn distance(r1: i32, c1: i32, r2: i32, c2: i32) -> i32 {
    let dr = if r2 > r1 { r2 - r1 } else { r1 - r2 };
    let dc = if c2 > c1 { c2 - c1 } else { c1 - c2 };
    dr + dc
}

pub fn reset() {
    let mut g = lock();
    g.rows = 0;
    g.cols = 0;
    g.row = 0;
    g.col = 0;
}
