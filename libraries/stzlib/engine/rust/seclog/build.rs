// stz_seclog: SQLite 3.53.4 (the amalgamation) from the engine's vendor folder for the durable log, built by
// stz_cbuild with the definitions build.zig's addSqlite gives it, as unidata/build.rs builds it; then the seam
// generated from seam.decl.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "sqlite3",
        dir: "../../vendor/sqlite",
        files: &["sqlite3.c"],
        defines: &["SQLITE_THREADSAFE=1", "SQLITE_OMIT_LOAD_EXTENSION", "SQLITE_DQS=0"],
    });
    stz_bridgegen::generate("seam.decl");
}
