use solast::{Dialect, Engine, Script, WarningKind, WriteOptions};

fn main() {
    let script = Script::new(
        "SELECT SUBSTR(title, 3), TRIM('xy' FROM title) FROM book",
        Dialect::latest(Engine::MySql),
    );
    let target = Dialect::latest(Engine::PostgreSql);
    let options = WriteOptions {
        verbose: false,
        ..WriteOptions::default()
    };
    let written = script.write_for(target, options).unwrap();
    assert_eq!(
        written.text,
        "SELECT SUBSTRING(title, 3), TRIM('xy' FROM title) FROM book",
    );
    assert_eq!(written.warnings[0].kind, WarningKind::TrimCharacters);
}
