//! The HiGHS C API functions highs.rs calls, declared by hand from vendor/highs/highs/interfaces/highs_c_api.h (HiGHS
//! 1.16.0), with the constants read from the same header. HighsInt is 32 bits: HIGHSINT64 is not defined in the
//! generated src/highs_build/HConfig.h (vendor/highs/highs/util/HighsInt.h). Every call is in highs.rs, each with its
//! SAFETY comment.

use std::ffi::{c_char, c_void};

pub type HighsInt = i32;

/// kHighsMatrixFormatRowwise
pub const FORMAT_ROWWISE: HighsInt = 2;
/// kHighsObjSenseMinimize
pub const SENSE_MIN: HighsInt = 1;
/// kHighsObjSenseMaximize
pub const SENSE_MAX: HighsInt = -1;

unsafe extern "C" {
    pub fn Highs_create() -> *mut c_void;
    pub fn Highs_destroy(highs: *mut c_void);
    pub fn Highs_version() -> *const c_char;
    pub fn Highs_passMip(
        highs: *mut c_void,
        num_col: HighsInt,
        num_row: HighsInt,
        num_nz: HighsInt,
        a_format: HighsInt,
        sense: HighsInt,
        offset: f64,
        col_cost: *const f64,
        col_lower: *const f64,
        col_upper: *const f64,
        row_lower: *const f64,
        row_upper: *const f64,
        a_start: *const HighsInt,
        a_index: *const HighsInt,
        a_value: *const f64,
        integrality: *const HighsInt,
    ) -> HighsInt;
    pub fn Highs_run(highs: *mut c_void) -> HighsInt;
    pub fn Highs_getModelStatus(highs: *const c_void) -> HighsInt;
    pub fn Highs_getSolution(
        highs: *const c_void,
        col_value: *mut f64,
        col_dual: *mut f64,
        row_value: *mut f64,
        row_dual: *mut f64,
    ) -> HighsInt;
    pub fn Highs_getObjectiveValue(highs: *const c_void) -> f64;
    pub fn Highs_setBoolOptionValue(highs: *mut c_void, option: *const c_char, value: HighsInt) -> HighsInt;
    pub fn Highs_setIntOptionValue(highs: *mut c_void, option: *const c_char, value: HighsInt) -> HighsInt;
    pub fn Highs_setDoubleOptionValue(highs: *mut c_void, option: *const c_char, value: f64) -> HighsInt;
    pub fn Highs_getIntInfoValue(highs: *const c_void, info: *const c_char, value: *mut HighsInt) -> HighsInt;
    pub fn Highs_getInt64InfoValue(highs: *const c_void, info: *const c_char, value: *mut i64) -> HighsInt;
    pub fn Highs_getInfinity(highs: *const c_void) -> f64;
}
