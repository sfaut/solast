use solast::{Dialect, Engine, InvalidVersion, Script};

fn main() -> Result<(), InvalidVersion> {
    // The text of `SELECT VERSION()` can be given as it is.
    let dialect = Dialect::parse(Engine::MariaDb, "10.4.34-MariaDB")?;
    assert!(dialect.warning().is_some());

    let script = Script::new("SELECT 1", dialect);
    assert_eq!(script.statements()[0].errors, []);
    Ok(())
}
