//! Statements other than queries: what each one does, and to which tables.

use solast::tree::{Name, Statement, StatementKind};
use solast::{Dialect, Engine, ErrorCode, Script};

use Engine::{ClickHouse, DuckDb, MariaDb, MySql, PostgreSql, Sqlite};

fn read(engine: Engine, text: &str) -> Vec<Statement> {
    let script = Script::received(text, Dialect::latest(engine));
    let statements = script.statements();
    for statement in &statements {
        assert_eq!(statement.errors, [], "{engine}: {text}");
    }
    statements
        .into_iter()
        .map(|statement| statement.tree)
        .collect()
}

fn joined(names: &[&Name]) -> String {
    let names: Vec<String> = names.iter().map(|name| name.values().join(".")).collect();
    names.join(" ")
}

#[test]
fn tells_the_tables_written_from_the_tables_read() {
    for (engine, text, written, read_tables) in [
        (MySql, "INSERT INTO a SELECT * FROM b", "a", "b"),
        (MySql, "REPLACE INTO a SET x = (SELECT 1 FROM b)", "a", "b"),
        (DuckDb, "WITH c AS (FROM b) INSERT INTO a FROM c", "a", "b"),
        (
            PostgreSql,
            "WITH a AS (SELECT 1) INSERT INTO a TABLE a",
            "a",
            "",
        ),
        (PostgreSql, "UPDATE a SET x = b.x FROM b", "a", "b"),
        // Only the tables whose columns are assigned.
        (MySql, "UPDATE a JOIN b AS c ON 1 SET c.x = a.x", "b", "a b"),
        (MySql, "UPDATE s.a, b SET s.a.x = 1", "s.a", "s.a b"),
        (MySql, "UPDATE a, b SET x = 1", "a b", "a b"),
        (
            PostgreSql,
            "DELETE FROM a USING b WHERE a.x = b.x",
            "a",
            "b",
        ),
        (MySql, "DELETE c FROM a AS c JOIN b ON 1", "a", "a b"),
        (MySql, "DELETE FROM c USING a AS c JOIN b ON 1", "a", "a b"),
        (
            PostgreSql,
            "MERGE INTO a USING b ON a.x = b.x WHEN MATCHED THEN DELETE",
            "a",
            "b",
        ),
        (MySql, "CREATE TABLE a AS SELECT * FROM b", "a", "b"),
        (MySql, "CREATE INDEX i ON a (x)", "a", ""),
        (MySql, "DROP TABLE a, s.b", "a s.b", ""),
        (MySql, "RENAME TABLE a TO b, c TO d", "a c b d", ""),
        (ClickHouse, "EXCHANGE TABLES a AND b", "a b", ""),
        (PostgreSql, "TRUNCATE a, b CASCADE", "a b", ""),
        (PostgreSql, "COPY a (x) FROM STDIN", "a", ""),
        (PostgreSql, "COPY (SELECT * FROM b) TO STDOUT", "", "b"),
        (MySql, "LOAD DATA INFILE 'f' INTO TABLE a", "a", ""),
        (Sqlite, "ANALYZE main.a", "main.a", ""),
        (MySql, "DESCRIBE a", "", "a"),
        (PostgreSql, "EXPLAIN (COSTS off) SELECT * FROM b", "", "b"),
        (
            PostgreSql,
            "WITH c AS (DELETE FROM a RETURNING *) SELECT * FROM c, b",
            "a",
            "b",
        ),
    ] {
        let statements = read(engine, text);
        let tables = statements[0].tables();
        assert_eq!(joined(&tables.written), written, "written: {text}");
        assert_eq!(joined(&tables.read), read_tables, "read: {text}");
    }
}

/// What a statement does, in a few words.
fn action(statement: &Statement) -> String {
    match &statement.kind {
        StatementKind::Query(_) => "Query".to_string(),
        StatementKind::Insert(_) => "Insert".to_string(),
        StatementKind::Update(_) => "Update".to_string(),
        StatementKind::Delete(_) => "Delete".to_string(),
        StatementKind::Merge(_) => "Merge".to_string(),
        StatementKind::Object(object) => format!("{:?} {:?}", object.action, object.object),
        StatementKind::Command(command) => format!("{} {:?}", command.name, command.effect),
        StatementKind::Unknown(_) => "Unknown".to_string(),
    }
}

#[test]
fn tells_what_a_statement_does() {
    for (engine, text, expected) in [
        (MySql, "CREATE OR REPLACE VIEW v AS SELECT 1", "Create View"),
        (ClickHouse, "ATTACH TABLE t", "Create Table"),
        (ClickHouse, "DETACH TABLE t", "Drop Table"),
        (Sqlite, "ATTACH 'f' AS a", "ATTACH Attach"),
        (PostgreSql, "COMMENT ON TABLE t IS 'x'", "Alter Table"),
        (MySql, "SET a = 1", "SET Session"),
        (MySql, "SET GLOBAL a = 1", "SET ServerSettings"),
        (MySql, "SET b = 1, @@global.a = 1", "SET ServerSettings"),
        (MySql, "SET PERSIST a = 1", "SET ServerSettings"),
        (MySql, "SET PASSWORD = 'x'", "SET PASSWORD Privileges"),
        (MySql, "SET autocommit = ON", "SET Session"),
        (PostgreSql, "SET search_path TO a, b", "SET Session"),
        (PostgreSql, "SET a.b = on", "SET Session"),
        (MySql, "ANALYZE TABLE t", "ANALYZE TABLE Maintenance"),
        (MariaDb, "ANALYZE SELECT 1", "ANALYZE Read"),
        (MySql, "XA START 'x'", "XA DistributedTransaction"),
        (PostgreSql, "COPY t FROM 'f'", "COPY FROM Load"),
        (DuckDb, "COPY t TO 'f'", "COPY TO FileWrite"),
        (Sqlite, "VACUUM INTO 'f'", "VACUUM FileWrite"),
        (ClickHouse, "SYSTEM STOP MERGES", "SYSTEM Maintenance"),
        (ClickHouse, "SYSTEM DROP MARK CACHE", "SYSTEM Maintenance"),
        (
            ClickHouse,
            "SYSTEM DROP REPLICA 'r'",
            "SYSTEM ServerControl",
        ),
        (ClickHouse, "SYSTEM SHUTDOWN", "SYSTEM ServerControl"),
        (
            MariaDb,
            "BEGIN NOT ATOMIC SELECT 1; END",
            "BEGIN NOT ATOMIC Read",
        ),
        (MariaDb, "BEGIN", "BEGIN Transaction"),
    ] {
        assert_eq!(action(&read(engine, text)[0]), expected, "{text}");
    }
}

#[test]
fn gives_the_statements_that_run() {
    for (engine, text, expected) in [
        (MySql, "EXPLAIN DELETE FROM t", "EXPLAIN Read"),
        (
            PostgreSql,
            "EXPLAIN (ANALYZE) DELETE FROM t",
            "EXPLAIN ANALYZE Read, Delete",
        ),
        (
            PostgreSql,
            "EXPLAIN (ANALYZE false) DELETE FROM t",
            "EXPLAIN Read",
        ),
        (
            PostgreSql,
            "WITH a AS (DELETE FROM t RETURNING *) SELECT * FROM a",
            "Query, Delete",
        ),
        (
            MySql,
            "CREATE TRIGGER g AFTER INSERT ON t FOR EACH ROW DELETE FROM u",
            "Create Trigger",
        ),
        (
            MariaDb,
            "IF 1 THEN DELETE FROM t; ELSE BEGIN UPDATE t SET a = 1; END; END IF",
            "IF Read, Delete, BEGIN Read, Update",
        ),
        (
            MariaDb,
            "SET STATEMENT a = 1 FOR DELETE FROM t",
            "SET STATEMENT Read, Delete",
        ),
    ] {
        let statements = read(engine, text);
        let executed: Vec<String> = statements[0].executed().into_iter().map(action).collect();
        assert_eq!(executed.join(", "), expected, "{text}");
    }
}

#[test]
fn keeps_the_separators_of_a_routine_received_by_the_server() {
    let text = "CREATE PROCEDURE p () BEGIN SELECT 1; SELECT 2; END; SELECT 3";
    for engine in [MySql, MariaDb] {
        assert_eq!(read(engine, text).len(), 2);
        // The `mysql` client cuts at each `;` without a `DELIMITER`.
        assert_eq!(Script::new(text, Dialect::latest(engine)).pieces().len(), 4);
    }
    assert_eq!(read(MySql, "SET @a = 1; DELETE FROM t").len(), 2);
}

#[test]
fn tells_a_statement_that_no_engine_has() {
    for (engine, text, code) in [
        (MySql, "SELEC 1", ErrorCode::UnknownStatement),
        (Sqlite, "SHOW TABLES", ErrorCode::UnknownStatement),
        (PostgreSql, "OPTIMIZE t", ErrorCode::UnknownStatement),
        (MySql, "CREATE TABLE", ErrorCode::ExpectedName),
        (MySql, "INSERT INTO", ErrorCode::ExpectedTable),
    ] {
        let statements = Script::new(text, Dialect::latest(engine)).statements();
        assert_eq!(statements[0].errors[0].code, code, "{text}");
        assert!(!statements[0].tree.is_read(), "{text}");
    }
}
