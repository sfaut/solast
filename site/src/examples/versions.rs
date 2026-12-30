use solast::{Dialect, Engine, InvalidVersion, Script};

fn main() -> Result<(), InvalidVersion> {
    let dialect = Dialect::parse(Engine::MySql, "8.0.18")?;
    let script = Script::new("VALUES ROW(1), ROW(2)", dialect);
    let statement = &script.statements()[0];

    assert_eq!(statement.errors, []);
    assert_eq!(statement.version_issues[0].feature, "VALUES ROW");
    Ok(())
}
