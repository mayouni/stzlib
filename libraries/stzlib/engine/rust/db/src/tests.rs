//! The db guard's expectations, checked against the Rust functions directly (no seam, no Haro), one test so the
//! process-wide table is used by one thread.

use crate::db::{self, Cell, Param};

fn text(c: &Cell) -> String {
    match c {
        Cell::Text(t) => String::from_utf8_lossy(t).into_owned(),
        Cell::Number(x) => format!("n{x}"),
    }
}

fn rows(r: &[Vec<Cell>]) -> String {
    r.iter().map(|row| row.iter().map(text).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")
}

fn t(s: &str) -> Param {
    Param::Text(s.as_bytes().to_vec())
}

#[test]
fn the_guard_scenes_answer_as_expected() {
    let h = db::open(b":memory:");
    assert!(h > 0);
    assert_eq!(db::exec(h, b"CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, score REAL)"), 0);
    assert_eq!(db::exec(h, b"INSERT INTO t (name, score) VALUES ('a', 1), ('b', 2.5), (NULL, NULL)"), 3);
    assert_eq!(db::query(h, b"SELECT name, score FROM t ORDER BY id"), 3);
    assert_eq!(db::result(), b"a\t1.0\nb\t2.5\n\t");
    assert_eq!(db::exec(h, b"DELETE FROM nope"), -1);
    assert_eq!(db::error(), b"no such table: nope");
    assert_eq!(db::query(h, b"SELEC 1"), -1);
    assert_eq!(db::error(), b"near \"SELEC\": syntax error");
    assert_eq!(db::query(h, b"SELECT 'a' || char(0) || 'b'"), 1);
    assert_eq!(db::result(), b"a\0b");
    db::exec(h, b"CREATE TABLE n (v INTEGER); INSERT INTO n VALUES (1), (-9223372036854775807 - 1)");
    assert_eq!(db::query(h, b"SELECT abs(v) FROM n ORDER BY rowid"), -1);
    assert_eq!(db::result(), b"");
    assert_eq!(db::error(), b"integer overflow");

    db::exec(h, b"CREATE TABLE t2 (id INTEGER PRIMARY KEY, name TEXT, n INTEGER)");
    assert_eq!(db::exec_p(h, b"INSERT INTO t2 (name, n) VALUES (?, ?)", || Some(vec![t("alice"), Param::Number(1.0)])), Ok(1));
    let r = db::query_p(h, b"SELECT count(*) FROM t2 WHERE name = ?", || Some(vec![t("x' OR '1'='1")]), false).unwrap();
    assert_eq!(rows(&r), "0");
    let r = db::query_p(
        h,
        b"SELECT typeof(?), typeof(?), typeof(?), typeof(?)",
        || Some(vec![Param::Number(42.0), Param::Number(2.5), t("42"), Param::Number(3.0)]),
        false,
    )
    .unwrap();
    assert_eq!(rows(&r), "integer,real,text,integer");
    let r = db::query_p(h, b"SELECT 42, 2.5, 'x', NULL", || Some(vec![]), true).unwrap();
    assert_eq!(rows(&r), "n42,n2.5,x,");
    let e = db::exec_p(h, b"INSERT INTO t2 (name) VALUES (?); DROP TABLE t2", || Some(vec![t("m")])).unwrap_err();
    assert!(e.contains("more than one statement"));
    assert!(db::exec_p(h, b" ; ", || Some(vec![])).unwrap_err().contains("empty statement"));
    assert!(db::exec_p(h, b"SELECT ?, ?", || Some(vec![t("a")])).unwrap_err().contains("1 parameter(s) given, the statement has 2"));
    assert!(db::exec_p(h, b"SELECT 1", || None).unwrap_err().contains("must be a list"));
    assert!(db::exec_p(h, b"SELECT ?", || Some(vec![Param::Other])).unwrap_err().contains("parameter 1 must be"));
    assert_eq!(db::exec_p(h, b"INSERT INTO t2 (name, n) VALUES (?, ?);  ", || Some(vec![t("z"), Param::Number(11.0)])), Ok(1));
    let e = db::query_p(h, b"SELECT abs(v) FROM n ORDER BY rowid", || Some(vec![]), false).unwrap_err();
    assert_eq!(e, "sql error: integer overflow");
    assert_eq!(db::begin(h), Ok(1));
    assert!(db::begin(h).unwrap_err().starts_with("cannot begin transaction: "));
    assert_eq!(db::rollback(h), Ok(1));
    assert!(db::commit(h).unwrap_err().starts_with("cannot commit: "));
    assert_eq!(db::close(h), 1);
    assert_eq!(db::close(h), 0);
    assert_eq!(db::exec(h, b"SELECT 1"), -1);
}
