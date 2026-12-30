use solast::{Dialect, Engine, Script};

fn main() {
    // As the client of MySQL reads it.
    let text = "DELIMITER //
        CREATE PROCEDURE clean() BEGIN DELETE FROM loan; DELETE FROM card; END //
        DELIMITER ;
        SELECT 1;";
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    assert_eq!(script.statements().len(), 2);

    // As the server receives it, without a `DELIMITER`.
    let text = "CREATE PROCEDURE clean() BEGIN DELETE FROM loan; DELETE FROM card; END";
    let script = Script::received(text, Dialect::latest(Engine::MySql));
    assert_eq!(script.statements().len(), 1);
}
