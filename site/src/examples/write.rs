use solast::{Dialect, Engine, Script, WriteOptions};

fn main() {
    let script = Script::new(
        "SELECT `title` FROM book WHERE year = 1950 && !signed LIMIT 5, 10",
        Dialect::latest(Engine::MySql),
    );
    let written = script.write_for(
        Dialect::latest(Engine::Postgresql),
        WriteOptions::default(),
    );
    assert_eq!(
        written.unwrap().text,
        r#"SELECT "title" FROM book WHERE year = 1950 AND NOT signed LIMIT 10 OFFSET 5"#,
    );
}
