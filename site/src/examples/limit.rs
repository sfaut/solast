use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

fn main() {
    let text = "select title from book -- the whole shelf";
    let script = Script::new(text, Dialect::latest(Engine::Postgresql));
    let statements = script.statements();

    if let StatementKind::Query(query) = &statements[0].tree.kind {
        let edited = Edit::new(&script).set_limit(query, 100).finish();
        assert_eq!(
            edited.text,
            "select title from book LIMIT 100 -- the whole shelf"
        );
    }
}
