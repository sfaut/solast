use solast::{Dialect, Engine, ErrorCode, Script};

fn main() {
    let text = "SELECT title, FROM book";
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    let statement = &script.statements()[0];

    let error = &statement.errors[0];
    assert_eq!(error.code, ErrorCode::ExpectedExpression);
    assert_eq!(error.span.of(text), "FROM");

    // The rest of the text is read all the same.
    assert!(statement.tree.tables().read[0].is("book"));
}
