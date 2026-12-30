//! Shows the tree of a text: `cargo run --example tree -- mysql "SELECT 1"`.

use solast::{Dialect, Engine, Script};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let engine: Engine = arguments
        .next()
        .and_then(|name| name.parse().ok())
        .unwrap_or(Engine::MySql);
    let text = arguments.next().unwrap_or_default();
    for statement in Script::new(&text, Dialect::latest(engine)).statements() {
        println!("{:#?}", statement.tree);
        println!("tables: {:?}", statement.tree.tables());
        println!("errors: {:?}", statement.errors);
        println!("versions: {:?}", statement.version_issues);
    }
}
