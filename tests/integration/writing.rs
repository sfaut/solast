//! Writing of a text for another dialect.

use solast::tree::{ExprKind, InList, Node};
use solast::{Dialect, Edit, Engine, Script, WriteOptions};

use crate::common::commands;

use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};

fn written(from: Engine, to: Engine, text: &str) -> Result<String, String> {
    Script::new(text, Dialect::latest(from))
        .write_for(Dialect::latest(to), WriteOptions::default())
        .map(|written| written.text)
        .map_err(|errors| errors[0].span.of(text).to_string())
}

#[test]
fn writes_the_same_forms_in_the_spelling_of_the_target() {
    for (from, to, text, expected) in [
        (
            MySql,
            Postgresql,
            "SELECT `a b`, \"it's\" FROM book # all\nLIMIT 5, 10",
            "SELECT \"a b\", 'it''s' FROM book -- all\nLIMIT 10 OFFSET 5",
        ),
        (
            MySql,
            Postgresql,
            "SELECT a || b && !c FROM t WHERE a <=> 'x\\n'",
            "SELECT a OR b AND NOT c FROM t WHERE a IS NOT DISTINCT FROM 'x\n'",
        ),
        (
            Postgresql,
            MySql,
            "SELECT \"Title\", a::char(10) FROM t LIMIT ALL",
            "SELECT `Title`, CAST(a AS char(10)) FROM t ",
        ),
        (
            Postgresql,
            Sqlite,
            "SELECT a::text::int, $$it's$$ FROM t OFFSET 5 ROWS FETCH FIRST 10 ROWS ONLY",
            "SELECT CAST(CAST(a AS text) AS int), 'it''s' FROM t LIMIT 10 OFFSET 5",
        ),
        (
            Sqlite,
            Postgresql,
            "SELECT [a], b == c, b != c, b IS c FROM [my t]",
            "SELECT \"a\", b = c, b <> c, b IS NOT DISTINCT FROM c FROM \"my t\"",
        ),
        // A word that the target alone reserves.
        (
            Sqlite,
            MySql,
            "SELECT rank FROM system AS lead",
            "SELECT `rank` FROM `system` AS `lead`",
        ),
        (
            MySql,
            Duckdb,
            "SELECT a DIV b, a MOD b",
            "SELECT a // b, a % b",
        ),
        (
            MySql,
            Postgresql,
            "SELECT CONVERT(a, DATE)",
            "SELECT CAST(a AS DATE)",
        ),
        (MySql, Postgresql, "SELECT a^b", "SELECT a#b"),
        (
            Duckdb,
            Clickhouse,
            "INSERT INTO t (a) SELECT 1 -- one",
            "INSERT INTO t (a) SELECT 1 -- one",
        ),
        (
            Duckdb,
            MySql,
            "SELECT a + INTERVAL 5 DAYS",
            "SELECT a + INTERVAL 5 DAY",
        ),
        (
            MySql,
            Postgresql,
            "SELECT {d '2026-01-01'}, 'a' 'b'",
            "SELECT DATE '2026-01-01', 'ab'",
        ),
        (
            Clickhouse,
            Duckdb,
            "SELECT f(x -> x + 1, a)",
            "SELECT f(lambda x: x + 1, a)",
        ),
        (
            Duckdb,
            Clickhouse,
            "SELECT f(a, lambda x: x + 1), é FROM t",
            "SELECT f(a, (x) -> x + 1), \"é\" FROM t",
        ),
        (
            MySql,
            Postgresql,
            "SELECT 1a FROM t",
            "SELECT \"1a\" FROM t",
        ),
        (MySql, Clickhouse, "SELECT 'a\\\\b'", "SELECT 'a\\\\b'"),
        (MySql, Sqlite, "SELECT 'a\\\\b'", "SELECT 'a\\b'"),
        (
            MySql,
            MariaDb,
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
        ),
        (
            MySql,
            Postgresql,
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
        ),
        (
            MySql,
            Duckdb,
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
        ),
        (
            MySql,
            Clickhouse,
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
            "SELECT SUBSTRING(a from 3 for 5) FROM t",
        ),
        (
            MySql,
            Sqlite,
            "SELECT substring(a from 3 for 5) FROM t",
            "SELECT substring(a, 3, 5) FROM t",
        ),
        (
            MySql,
            Postgresql,
            "SELECT SUBSTR(a FROM 3) FROM t",
            "SELECT SUBSTR(a, 3) FROM t",
        ),
        (
            MySql,
            Clickhouse,
            "SELECT MID(a /* b */ FROM(3)FOR 5) FROM t",
            "SELECT MID(a /* b */ , (3), 5) FROM t",
        ),
        (
            Postgresql,
            Duckdb,
            "SELECT SUBSTRING(a FOR 5) FROM t",
            "SELECT SUBSTRING(a FOR 5) FROM t",
        ),
        (
            MySql,
            Postgresql,
            "SELECT TRIM(BOTH 'x' FROM a), TRIM(LEADING FROM a) FROM t",
            "SELECT TRIM(BOTH 'x' FROM a), TRIM(LEADING FROM a) FROM t",
        ),
        (
            MySql,
            MariaDb,
            "SELECT TRIM(TRAILING 'x' FROM a) FROM t",
            "SELECT TRIM(TRAILING 'x' FROM a) FROM t",
        ),
        (
            MySql,
            Clickhouse,
            "SELECT TRIM('x' FROM a) FROM t",
            "SELECT TRIM(BOTH 'x' FROM a) FROM t",
        ),
        (
            MySql,
            Postgresql,
            "SELECT POSITION('b' IN a) FROM t",
            "SELECT POSITION('b' IN a) FROM t",
        ),
        (
            Postgresql,
            Clickhouse,
            "SELECT POSITION('b' IN a) FROM t",
            "SELECT POSITION('b' IN a) FROM t",
        ),
        (
            MySql,
            MariaDb,
            "SELECT CONVERT(a USING utf8mb4), CHAR(65, 66 USING utf8mb4) FROM t",
            "SELECT CONVERT(a USING utf8mb4), CHAR(65, 66 USING utf8mb4) FROM t",
        ),
    ] {
        assert_eq!(written(from, to, text).as_deref(), Ok(expected), "{text}");
    }
}

#[test]
fn refuses_a_form_that_the_target_does_not_have() {
    for (from, to, text, what) in [
        (Postgresql, MySql, "SELECT a || b FROM t", "a || b"),
        (Clickhouse, Postgresql, "SELECT a FROM t FINAL", "FINAL"),
        (
            Postgresql,
            MySql,
            "SELECT a IS DISTINCT FROM b",
            "IS DISTINCT FROM",
        ),
        (
            Duckdb,
            Postgresql,
            "SELECT TRY_CAST(a AS int)",
            "TRY_CAST(a AS int)",
        ),
        (MySql, Postgresql, "SHOW TABLES", "SHOW TABLES"),
        (Postgresql, MySql, "SELECT a ~ 'x'", "~"),
        (MySql, Postgresql, "SELECT /*!80000 1, */ 2", "/*!80000"),
        // Read there with other priorities.
        (Postgresql, Sqlite, "SELECT a = b < c", "a = b < c"),
        (MySql, Postgresql, "SELECT x'41'", "x'41'"),
        (
            Duckdb,
            Postgresql,
            "SELECT t.* AS x FROM t",
            "SELECT t.* AS x FROM t",
        ),
        (
            MySql,
            Sqlite,
            "SELECT ALL DISTINCT a FROM t",
            "ALL DISTINCT",
        ),
        (Sqlite, MySql, "SELECT * FROM (SELECT 1)", "(SELECT 1)"),
        (
            Postgresql,
            Sqlite,
            "SELECT * FROM a JOIN b JOIN c ON b.x = c.x ON a.x = b.x",
            "a JOIN b JOIN c ON b.x = c.x ON a.x = b.x",
        ),
        (
            Postgresql,
            Duckdb,
            "SELECT SUBSTRING(a FOR 5 FROM 3)",
            "SUBSTRING(a FOR 5 FROM 3)",
        ),
        (Postgresql, Clickhouse, "SELECT a & b", "a & b"),
        (
            MySql,
            Sqlite,
            "SELECT TRIM(BOTH 'x' FROM a)",
            "TRIM(BOTH 'x' FROM a)",
        ),
        (
            MySql,
            Clickhouse,
            "SELECT TRIM(LEADING FROM a)",
            "TRIM(LEADING FROM a)",
        ),
        (
            MySql,
            Sqlite,
            "SELECT POSITION('b' IN a)",
            "POSITION('b' IN a)",
        ),
        (
            Clickhouse,
            Postgresql,
            "SELECT POSITION(a, 'b')",
            "POSITION(a, 'b')",
        ),
        (
            Postgresql,
            MySql,
            "SELECT SUBSTRING(a FOR 5)",
            "SUBSTRING(a FOR 5)",
        ),
        (
            Postgresql,
            MySql,
            "SELECT SUBSTRING(a FROM 'x.')",
            "SUBSTRING(a FROM 'x.')",
        ),
        (
            MySql,
            Postgresql,
            "SELECT CONVERT(a USING utf8mb4)",
            "CONVERT(a USING utf8mb4)",
        ),
        (
            Postgresql,
            MySql,
            "SELECT OVERLAY(a PLACING 'x' FROM 2)",
            "OVERLAY(a PLACING 'x' FROM 2)",
        ),
        (
            Duckdb,
            MySql,
            "SELECT INTERVAL '1' DAY TO HOUR",
            "INTERVAL '1' DAY TO HOUR",
        ),
    ] {
        assert_eq!(written(from, to, text), Err(what.to_string()), "{text}");
    }
}

#[test]
fn refuses_a_form_of_a_later_version() {
    let text = "VALUES ROW(1)";
    let script = Script::new(text, Dialect::latest(MySql));
    let write = |version| {
        script.write_for(
            Dialect::parse(MySql, version).unwrap(),
            WriteOptions::default(),
        )
    };
    assert_eq!(write("8.0.19").unwrap().text, text);
    assert_eq!(write("8.0.18").unwrap_err()[0].span.of(text), "ROW");
}

#[test]
fn leaves_a_text_as_it_is_in_its_own_dialect() {
    for (engine, text) in commands() {
        let dialect = Dialect::latest(engine);
        let script = Script::received(text, dialect);
        if engine.is_mysql_family()
            && script.pieces().len() != Script::new(text, dialect).pieces().len()
        {
            continue;
        }
        let options = WriteOptions {
            canonical: false,
            verbose: false,
            ..WriteOptions::default()
        };
        let written = script.write_for(dialect, options);
        assert_eq!(written.map(|written| written.text), Ok(text.to_string()));
    }
}

#[test]
fn writes_no_text_that_the_target_cannot_read() {
    for (engine, text) in commands() {
        let script = Script::new(text, Dialect::latest(engine));
        for target in Engine::ALL {
            let target = Dialect::latest(target);
            if let Ok(written) = script.write_for(target, WriteOptions::default()) {
                for statement in Script::new(&written.text, target).statements() {
                    assert_eq!(statement.errors, [], "{}", written.text);
                }
            }
        }
    }
}

#[test]
fn replaces_a_subquery_built_from_the_text() {
    let text = "SELECT * FROM book WHERE author_id IN (SELECT id FROM author) -- all";
    let script = Script::new(text, Dialect::latest(MariaDb));
    let statements = script.statements();
    let mut edit = Edit::new(&script);
    Node::Statement(&statements[0].tree).walk(&mut |node| {
        if let Node::Expr(expr) = node
            && let ExprKind::In {
                operand,
                list: InList::Query(query),
                ..
            } = &expr.kind
        {
            let sub = query.span.of(text);
            let same = format!("{sub} WHERE author.id = {}", operand.span.of(text));
            edit.replace(expr.span, format!("EXISTS ({same})"));
        }
        true
    });
    assert_eq!(
        edit.finish().text,
        "SELECT * FROM book WHERE EXISTS (SELECT id FROM author WHERE author.id = author_id) -- all"
    );
}
