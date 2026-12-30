use solast::tree::{Body, StatementKind};
use solast::{Dialect, Edit, Engine, Script};

fn main() {
    let text = "SELECT title FROM book WHERE year > 1950 OR signed";
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    let statements = script.statements();
    let mut edit = Edit::new(&script);

    if let StatementKind::Query(query) = &statements[0].tree.kind
        && let Body::Select(select) = &query.body
        && let Some(filter) = &select.filter
    {
        edit.insert(filter.span.start, "(");
        edit.insert(filter.span.end, ") AND library_id = 7");
    }
    assert_eq!(
        edit.finish().text,
        "SELECT title FROM book WHERE (year > 1950 OR signed) AND library_id = 7",
    );
}
