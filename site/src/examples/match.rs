use solast::tree::{Body, StatementKind};
use solast::{Dialect, Engine, Script};

fn main() {
    let text = "SELECT title, year FROM book WHERE signed";
    let script = Script::new(text, Dialect::latest(Engine::Sqlite));
    let statements = script.statements();

    if let StatementKind::Query(query) = &statements[0].tree.kind
        && let Body::Select(select) = &query.body
    {
        assert_eq!(select.items.len(), 2);
        assert_eq!(select.items[0].span.of(text), "title");
        assert!(select.filter.is_some());
        assert!(select.group_by.is_empty());
    }
}
