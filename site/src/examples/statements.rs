use solast::tree::StatementKind;
use solast::{Dialect, Engine, Script};

fn main() {
    let text = "SELECT title FROM book; -- two shelves
        DELETE FROM loan WHERE id = 7;";
    let script = Script::new(text, Dialect::latest(Engine::MySql));

    let statements = script.statements();
    assert_eq!(statements.len(), 2);
    assert!(matches!(statements[0].tree.kind, StatementKind::Query(_)));
    assert!(matches!(statements[1].tree.kind, StatementKind::Delete(_)));

    // The text of a statement, as it was written.
    let deleted = statements[1].tree.span.of(text);
    assert_eq!(deleted, "DELETE FROM loan WHERE id = 7");
}
