use solast::{Dialect, Engine, Script};

fn main() {
    let text = "WITH late AS (SELECT * FROM loan WHERE due < CURRENT_DATE)
        INSERT INTO archive.reminder
        SELECT reader.email FROM late JOIN reader ON reader.id = late.reader_id";
    let script = Script::new(text, Dialect::latest(Engine::PostgreSql));
    let statements = script.statements();
    let tables = statements[0].tree.tables();

    let read: Vec<&str> = tables.read.iter().map(|name| name.span.of(text)).collect();
    let written: Vec<&str> = tables
        .written
        .iter()
        .map(|name| name.span.of(text))
        .collect();
    assert_eq!(read, ["loan", "reader"]);
    assert_eq!(written, ["archive.reminder"]);
}
