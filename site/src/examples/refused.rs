use solast::{Dialect, Engine, Script};

fn main() {
    let script = Script::new(
        "SELECT title FROM book FINAL",
        Dialect::latest(Engine::Clickhouse),
    );
    let refused = script
        .write_for(Dialect::latest(Engine::MySql))
        .unwrap_err();
    assert_eq!(refused[0].what, "FINAL");
}
