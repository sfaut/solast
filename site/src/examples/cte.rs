use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

fn main() {
    let text = "SELECT title FROM book";
    let script = Script::new(text, Dialect::latest(Engine::Postgresql));
    let statements = script.statements();

    if let StatementKind::Query(query) = &statements[0].tree.kind {
        let edited = Edit::new(&script)
            .add_cte(query, "book", "SELECT 'Emma' AS title")
            .finish();
        assert_eq!(
            edited.text,
            r#"WITH "book" AS (SELECT 'Emma' AS title) SELECT title FROM book"#,
        );
    }
}
