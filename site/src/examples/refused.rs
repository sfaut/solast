use solast::{Dialect, Engine, Script, WarningKind, WriteOptions};

fn main() {
    let script = Script::new(
        "SELECT title FROM book FINAL",
        Dialect::latest(Engine::ClickHouse),
    );
    let refused = script
        .write_for(Dialect::latest(Engine::MySql), WriteOptions::default())
        .unwrap_err();
    assert_eq!(refused[0].kind, WarningKind::Unsupported);
    assert_eq!(refused[0].message, "MySQL has no equal for `FINAL`");
}
