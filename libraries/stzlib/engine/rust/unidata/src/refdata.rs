//! The engine's reference tables, ported from `engine/src/ref_data.zig` and `ring_bridge_refdata.zig` at stzlib
//! 9f08c4dec: six databases beside unicode.db (engine/tools/gen_refdata.zig writes them), each opened at its first
//! use, and the same SQL.
//!
//! A count answers 0 when its statement does not compile; a lookup answers an empty text when nothing is found.
//!
//! Differences from the Zig, each in the group's report:
//! * every text is answered whole; the Zig copies it through a fixed buffer (255 bytes for a name, 4,095 for a
//!   pattern, 63 for a box-drawing character, 15 for an inverted or base character, 1,023 for a command), and cuts
//!   it there -- no value of the shipped data is that long;
//! * a field of a country or a language is named by its column. The Zig writes the text it is given into the SQL
//!   statement, so `alpha2||alpha3` answers "FRFRA" for France and `id+1` answers 75; here a field that is not a plain
//!   name (a letter or _, then letters, digits and _) answers as an unknown field does, an empty text or 0 -- the
//!   answer stzCountry.ring documents for "a field outside that list" -- and a plain name is quoted as a column;
//! * a database not found is refused (db.rs); the Zig answers 0 or an empty text.

use crate::db::{Db, Slot};

static CHARDATA: Slot = Slot::new("chardata.db");
static REGEX: Slot = Slot::new("regex.db");
static WORDS: Slot = Slot::new("words.db");
static BOXDRAW: Slot = Slot::new("boxdraw.db");
static SYSCMD: Slot = Slot::new("syscmd.db");
static I18N: Slot = Slot::new("i18n.db");

fn count_of(slot: &Slot, sql: &str) -> Result<i32, String> {
    slot.with(|db| {
        let Some(st) = db.prepare(sql) else { return Ok(0) };
        Ok(if st.row() { st.column_int(0) } else { 0 })
    })
}

/// queryTextByInt and the like: the first column of the first row, empty when there is none or it is NULL.
fn text_by_int(db: &Db, sql: &str, key: i32) -> Vec<u8> {
    let Some(st) = db.prepare(sql) else { return Vec::new() };
    st.bind_int(1, key);
    if st.row() { st.column_text(0).unwrap_or_default() } else { Vec::new() }
}

/// queryTextByText and queryTextByTextCustom.
fn text_by_text(db: &Db, sql: &str, key: &[u8]) -> Result<Vec<u8>, String> {
    let Some(st) = db.prepare(sql) else { return Ok(Vec::new()) };
    st.bind_text(1, key)?;
    Ok(if st.row() { st.column_text(0).unwrap_or_default() } else { Vec::new() })
}

/// A column named as SQL names one: a letter or _, then letters, digits and _.
fn column(col: &[u8]) -> Option<&str> {
    let (first, rest) = col.split_first()?;
    if !(first.is_ascii_alphabetic() || *first == b'_') {
        return None;
    }
    if !rest.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return None;
    }
    std::str::from_utf8(col).ok()
}

/// One text field of one row of `table`, the row found by `key_col` (without regard to ASCII case).
fn field(slot: &Slot, table: &str, key_col: &str, key: &[u8], col: &[u8]) -> Result<Vec<u8>, String> {
    slot.with(|db| {
        let Some(c) = column(col) else { return Ok(Vec::new()) };
        text_by_text(db, &format!("SELECT \"{c}\" FROM {table} WHERE {key_col}=?1 COLLATE NOCASE"), key)
    })
}

// ---- chardata.db ------------------------------------------------------------------------------------------------------

pub fn script_count() -> Result<i32, String> {
    count_of(&CHARDATA, "SELECT COUNT(*) FROM scripts")
}

pub fn script_name(code: i32) -> Result<Vec<u8>, String> {
    CHARDATA.with(|db| Ok(text_by_int(db, "SELECT name FROM scripts WHERE code=?1", code)))
}

pub fn direction_count() -> Result<i32, String> {
    count_of(&CHARDATA, "SELECT COUNT(*) FROM directions")
}

pub fn direction_name(nbr: i32) -> Result<Vec<u8>, String> {
    CHARDATA.with(|db| Ok(text_by_int(db, "SELECT stz_name FROM directions WHERE nbr=?1", nbr)))
}

pub fn category_count() -> Result<i32, String> {
    count_of(&CHARDATA, "SELECT COUNT(*) FROM categories")
}

pub fn category_name(nbr: i32) -> Result<Vec<u8>, String> {
    CHARDATA.with(|db| Ok(text_by_int(db, "SELECT name FROM categories WHERE nbr=?1", nbr)))
}

pub fn invertible_char_count() -> Result<i32, String> {
    count_of(&CHARDATA, "SELECT COUNT(*) FROM invertible_chars")
}

pub fn inverted_of(ch: &[u8]) -> Result<Vec<u8>, String> {
    CHARDATA.with(|db| text_by_text(db, "SELECT inverted FROM invertible_chars WHERE original=?1", ch))
}

pub fn latin_diacritic_count() -> Result<i32, String> {
    count_of(&CHARDATA, "SELECT COUNT(*) FROM diacritics_latin")
}

pub fn latin_diacritic_base(ch: &[u8]) -> Result<Vec<u8>, String> {
    CHARDATA.with(|db| text_by_text(db, "SELECT base_char FROM diacritics_latin WHERE diacritized=?1", ch))
}

// ---- regex.db, words.db, boxdraw.db, syscmd.db ------------------------------------------------------------------------

pub fn regex_count() -> Result<i32, String> {
    count_of(&REGEX, "SELECT COUNT(*) FROM regex_patterns")
}

pub fn regex_pattern(name: &[u8]) -> Result<Vec<u8>, String> {
    REGEX.with(|db| text_by_text(db, "SELECT pattern FROM regex_patterns WHERE name=?1", name))
}

pub fn word_count() -> Result<i32, String> {
    count_of(&WORDS, "SELECT COUNT(*) FROM words")
}

/// The word of row `idx` (from 1) in language 0 English, 1 French, 2 Arabic; empty for another language.
pub fn word_at(idx: i32, lang: i32) -> Result<Vec<u8>, String> {
    WORDS.with(|db| {
        let col = match lang {
            0 => "english",
            1 => "french",
            2 => "arabic",
            _ => return Ok(Vec::new()),
        };
        Ok(text_by_int(db, &format!("SELECT {col} FROM words WHERE rowid=?1"), idx))
    })
}

pub fn box_draw_char_count() -> Result<i32, String> {
    count_of(&BOXDRAW, "SELECT COUNT(*) FROM box_draw_chars")
}

pub fn box_draw_char(name: &[u8]) -> Result<Vec<u8>, String> {
    BOXDRAW.with(|db| text_by_text(db, "SELECT char_value FROM box_draw_chars WHERE name=?1", name))
}

pub fn system_command_count() -> Result<i32, String> {
    count_of(&SYSCMD, "SELECT COUNT(*) FROM system_commands")
}

/// The command named `name` for platform 0 (Windows) or any other number (Unix).
pub fn system_command(name: &[u8], platform: i32) -> Result<Vec<u8>, String> {
    SYSCMD.with(|db| {
        let col = if platform == 0 { "windows_cmd" } else { "unix_cmd" };
        text_by_text(db, &format!("SELECT {col} FROM system_commands WHERE name=?1"), name)
    })
}

// ---- i18n.db ----------------------------------------------------------------------------------------------------------

pub fn country_count() -> Result<i32, String> {
    count_of(&I18N, "SELECT COUNT(*) FROM countries")
}

pub fn language_count() -> Result<i32, String> {
    count_of(&I18N, "SELECT COUNT(*) FROM languages")
}

pub fn country_name(id: i32) -> Result<Vec<u8>, String> {
    I18N.with(|db| Ok(text_by_int(db, "SELECT name FROM countries WHERE id=?1", id)))
}

pub fn country_field(name: &[u8], col: &[u8]) -> Result<Vec<u8>, String> {
    field(&I18N, "countries", "name", name, col)
}

pub fn country_field_by_alpha2(code: &[u8], col: &[u8]) -> Result<Vec<u8>, String> {
    field(&I18N, "countries", "alpha2", code, col)
}

/// One field of the country as an integer, as sqlite converts it (a text that does not begin with a number is 0);
/// 0 when the country or the field is unknown.
pub fn country_int_field(name: &[u8], col: &[u8]) -> Result<i32, String> {
    I18N.with(|db| {
        let Some(c) = column(col) else { return Ok(0) };
        let Some(st) = db.prepare(&format!("SELECT \"{c}\" FROM countries WHERE name=?1 COLLATE NOCASE")) else {
            return Ok(0);
        };
        st.bind_text(1, name)?;
        Ok(if st.row() { st.column_int(0) } else { 0 })
    })
}

pub fn language_field(name: &[u8], col: &[u8]) -> Result<Vec<u8>, String> {
    field(&I18N, "languages", "name", name, col)
}

pub fn language_field_by_abbr(abbr: &[u8], col: &[u8]) -> Result<Vec<u8>, String> {
    field(&I18N, "languages", "short_abbr", abbr, col)
}
