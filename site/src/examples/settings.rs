use solast::{Dialect, Engine, Script};

fn main() {
    // A session of MySQL under `sql_mode = 'ANSI_QUOTES,PIPES_AS_CONCAT'`.
    let dialect = Dialect::latest(Engine::MySql)
        .ansi_quotes(true)
        .pipes_as_concat(true);
    let text = r#"SELECT "title" || 'x' FROM "book""#;
    let script = Script::new(text, dialect);

    let statements = script.statements();
    assert!(statements[0].tree.tables().read[0].is("book"));
}
