use solast::{Dialect, Engine, Script};

fn main() {
    let script = Script::new(
        "SELECT title FROM book WHERE year > 1950",
        Dialect::latest(Engine::PostgreSql),
    );
    for statement in script.statements() {
        assert_eq!(statement.errors, []);
        println!("{:#?}", statement.tree);
    }
}
