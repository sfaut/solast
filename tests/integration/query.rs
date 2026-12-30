//! Queries: a text in, its tree out.

use solast::tree::{Body, StatementKind};
use solast::{Dialect, Engine, ErrorCode, Script};

use crate::common::{Random, commands, dialects};
use crate::shape::shape;

#[test]
fn reads_the_commands_of_the_reference_files() {
    let mut failures = Vec::new();
    for (engine, text) in commands() {
        for statement in Script::received(text, Dialect::latest(engine)).statements() {
            if let Some(error) = statement.errors.first() {
                failures.push(format!(
                    "{engine}: {text}\n    {:?} {:?} at {:?}",
                    error.code,
                    error.expected,
                    &text[error.span.start..]
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn tells_a_clause_of_clickhouse_from_a_name() {
    for (text, names, limited) in [
        (
            "SELECT limit FROM t WHERE limit > 2 AND limit < 5",
            1,
            false,
        ),
        ("SELECT a, offset FROM t ORDER BY offset LIMIT 5", 2, true),
        ("SELECT a.format, format('{}', 1) FROM t LIMIT 5", 2, true),
        ("SELECT a, FROM t LIMIT 5", 1, true),
        ("SELECT a FROM t FETCH FIRST 5 ROWS ONLY", 1, true),
        ("SELECT a, b LIMIT 5", 2, true),
    ] {
        let statements = Script::new(text, Dialect::latest(Engine::Clickhouse)).statements();
        assert_eq!(statements[0].errors, [], "{text}");
        let StatementKind::Query(query) = &statements[0].tree.kind else {
            panic!("a query: {text}");
        };
        let Body::Select(select) = &query.body else {
            panic!("a SELECT: {text}");
        };
        assert_eq!(select.items.len(), names, "{text}");
        assert_eq!(query.limit.is_some(), limited, "{text}");
    }
}

#[test]
fn never_fails_on_texts_drawn_at_random() {
    let mut random = Random::new(3);
    for _ in 0..10_000 {
        let text = random.text();
        for dialect in dialects() {
            for statement in Script::new(&text, dialect).statements() {
                assert!(statement.tree.span.end <= text.len(), "{text:?}");
            }
        }
    }
}

/// First column of the only statement of `text`.
fn shape_of(engine: Engine, text: &str) -> String {
    shape_in(Dialect::latest(engine), text)
}

fn shape_in(dialect: Dialect, expression: &str) -> String {
    let text = format!("SELECT {expression}");
    let statements = Script::new(&text, dialect).statements();
    assert_eq!(statements[0].errors, [], "{dialect:?}: {text}");
    let StatementKind::Query(query) = &statements[0].tree.kind else {
        panic!("a query: {text}");
    };
    let Body::Select(select) = &query.body else {
        panic!("a SELECT: {text}");
    };
    shape(&select.items[0].expr, &text)
}

#[test]
fn reads_the_operators_by_their_priorities() {
    use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};
    for (engine, text, expected) in [
        (MySql, "1 + 2 * 3 - 4", "((1 + (2 * 3)) - 4)"),
        (
            MySql,
            "a OR b AND NOT c = d",
            "(a OR (b AND (NOT (c = d))))",
        ),
        (MySql, "a || b && c", "(a OR (b AND c))"),
        (MySql, "a XOR b OR c", "((a XOR b) OR c)"),
        (MySql, "a = b IN (1, 2)", "(a = (b IN (1, 2)))"),
        (MySql, "a = b IS NULL", "((a = b) IS NULL)"),
        (MySql, "a | b & c << d + e", "(a | (b & (c << (d + e))))"),
        (MySql, "- a ^ b", "((- a) ^ b)"),
        (MySql, "! a + b", "((NOT a) + b)"),
        (
            MySql,
            "a BETWEEN 1 AND 2 AND b",
            "((a BETWEEN 1 AND 2) AND b)",
        ),
        (MySql, "a DIV b MOD c", "((a DIV b) MOD c)"),
        (
            MySql,
            "a LIKE 'x' COLLATE utf8mb4_bin",
            "(a LIKE ('x' COLLATE utf8mb4_bin))",
        ),
        (MariaDb, "a NOT REGEXP b OR c", "((a NOT REGEXP b) OR c)"),
        (Postgresql, "a || b = c", "((a || b) = c)"),
        (Postgresql, "a || b + c", "(a || (b + c))"),
        (Postgresql, "-2 ^ 2", "((- 2) ^ 2)"),
        (Postgresql, "2 ^ 3 ^ 2", "((2 ^ 3) ^ 2)"),
        (Postgresql, "-a::int", "(- CAST(a AS int))"),
        (Postgresql, "a = b IS NULL", "((a = b) IS NULL)"),
        (Postgresql, "a -> 'b' = 'c'", "((a -> 'b') = 'c')"),
        (Postgresql, "NOT a IS NULL", "(NOT (a IS NULL))"),
        (Postgresql, "a < b IN (true)", "(a < (b IN (true)))"),
        (Postgresql, "a & b | c", "((a & b) | c)"),
        (Sqlite, "a || b * c", "((a || b) * c)"),
        (Sqlite, "a = b < c", "(a = (b < c))"),
        (Sqlite, "a = b IS c", "((a = b) IS c)"),
        (Sqlite, "a | b & c", "((a | b) & c)"),
        (Sqlite, "a NOT NULL AND b", "((a IS NOT NULL) AND b)"),
        (Duckdb, "a -> 'b' = 'c'", "(a -> ('b' = 'c'))"),
        (Duckdb, "2 ** 3 * 2", "((2 ** 3) * 2)"),
        (Clickhouse, "a ? b : c OR d", "a ? b : c OR d"),
        (Clickhouse, "a || b + c", "(a || (b + c))"),
        (Clickhouse, "NOT a = b", "(NOT (a = b))"),
        (Clickhouse, "x -> x + 1", "((x) -> (x + 1))"),
        (Clickhouse, "-a[1]", "(- (a)[1])"),
    ] {
        assert_eq!(shape_of(engine, text), expected, "{engine}: {text}");
    }
    let concat = Dialect::latest(MySql).pipes_as_concat(true);
    assert_eq!(shape_in(concat, "a || b = c"), "((a || b) = c)");
}

/// Names of the tables, joined by a space.
fn tables(engine: Engine, text: &str) -> (String, String) {
    let script = Script::new(text, Dialect::latest(engine));
    let statements = script.statements();
    let names = |names: Vec<&solast::tree::Name>| -> String {
        let names: Vec<String> = names.iter().map(|name| name.values().join(".")).collect();
        names.join(" ")
    };
    let tables = statements[0].tree.tables();
    (names(tables.read), names(tables.written))
}

#[test]
fn finds_the_tables_read_at_any_depth() {
    for (engine, text, read) in [
        (
            Engine::MySql,
            "SELECT * FROM store.book AS b, author",
            "store.book author",
        ),
        (
            Engine::MySql,
            "SELECT (SELECT 1 FROM a) FROM b WHERE c IN (SELECT 1 FROM d)",
            "a b d",
        ),
        (
            Engine::MySql,
            "SELECT * FROM a JOIN (b JOIN c ON b.x = c.x) USING (y)",
            "a b c",
        ),
        (
            Engine::MySql,
            "WITH a AS (SELECT * FROM a) SELECT * FROM a",
            "a",
        ),
        (
            Engine::MySql,
            "WITH RECURSIVE a AS (SELECT 1 UNION ALL SELECT * FROM a) SELECT * FROM a",
            "",
        ),
        (
            Engine::MySql,
            "WITH a AS (SELECT * FROM b), b AS (SELECT * FROM a) SELECT * FROM b, x.a",
            "b x.a",
        ),
        (
            Engine::MySql,
            "SELECT * FROM (WITH a AS (SELECT 1) SELECT * FROM a) AS t JOIN a ON 1",
            "a",
        ),
        (Engine::Duckdb, "FROM book SELECT title", "book"),
        (Engine::Postgresql, "TABLE book", "book"),
        (
            Engine::Sqlite,
            "SELECT * FROM a UNION SELECT * FROM b ORDER BY (SELECT 1 FROM c)",
            "a b c",
        ),
        (
            Engine::Clickhouse,
            "SELECT * FROM a ANY LEFT JOIN b USING id ARRAY JOIN c",
            "a b",
        ),
        (
            Engine::Clickhouse,
            "WITH a AS (SELECT 1) FROM b |> JOIN c USING (x) |> JOIN a USING (x)",
            "b c",
        ),
        // An incomplete text still tells its tables.
        (Engine::MySql, "SELECT a, FROM book WHERE", "book"),
        (
            Engine::MySql,
            "SELECT b. FROM book b JOIN author ON",
            "book author",
        ),
        (Engine::MySql, "SELECT ) FROM book", "book"),
    ] {
        assert_eq!(
            tables(engine, text),
            (read.to_string(), String::new()),
            "{text}"
        );
    }
}

#[test]
fn tells_where_a_text_is_wrong() {
    for (engine, text, at, code) in [
        (
            Engine::MySql,
            "SELECT a, FROM t",
            10,
            ErrorCode::ExpectedExpression,
        ),
        (Engine::MySql, "SELECT a FROM", 13, ErrorCode::ExpectedTable),
        (
            Engine::MySql,
            "SELECT a FROM t WHERE",
            21,
            ErrorCode::ExpectedExpression,
        ),
        (
            Engine::MySql,
            "SELECT (1 + 2 FROM t",
            14,
            ErrorCode::Expected,
        ),
        (
            Engine::MySql,
            "SELECT a FROM t GROUP a",
            16,
            ErrorCode::ExpectedEnd,
        ),
        (
            Engine::Postgresql,
            "SELECT a FROM t LIMIT 5, 10",
            23,
            ErrorCode::ExpectedEnd,
        ),
        (
            Engine::MySql,
            "SELEC a FROM t",
            0,
            ErrorCode::UnknownStatement,
        ),
        (Engine::MySql, "SELECT 'a", 7, ErrorCode::UnclosedString),
    ] {
        let statements = Script::new(text, Dialect::latest(engine)).statements();
        let error = statements[0].errors.first().expect(text);
        assert_eq!((error.span.start, error.code), (at, code), "{text}");
    }
}

/// The servers refuse these texts too, asked on 2026-12-30: MySQL 26.10.0 all
/// of them, MariaDB 13.0.2 all but the option, open to its engines.
#[test]
fn refuses_what_the_servers_refuse() {
    for text in [
        "SELECT EXTRACT(MONTH_YEAR FROM d)",
        "SELECT INTERVAL 1 MONTH_YEAR",
        "SELECT a FROM t WHERE MATCH (a)",
        "DROP EVENT e f",
        "ALTER TABLE t COMMMENT = 'x'",
    ] {
        for engine in [Engine::MySql, Engine::MariaDb] {
            let statements = Script::new(text, Dialect::latest(engine)).statements();
            let open = engine == Engine::MariaDb && text.starts_with("ALTER");
            assert_eq!(statements[0].errors.is_empty(), open, "{engine}: {text}");
        }
    }
}

#[test]
fn stops_at_a_tree_too_deep_for_the_stack() {
    // The stack of a thread of a server.
    let deep = std::thread::Builder::new().stack_size(2 * 1024 * 1024);
    let check = || {
        for text in [
            format!("SELECT {}1{}", "(".repeat(5_000), ")".repeat(5_000)),
            format!("SELECT {}1", "- ".repeat(5_000)),
            format!("SELECT 1{}", " + 1".repeat(50_000)),
            format!("SELECT * FROM a{}", " JOIN a".repeat(50_000)),
            format!("{}SELECT 1{}", "(".repeat(5_000), ")".repeat(5_000)),
            "SELECT * FROM (".repeat(5_000),
            "CASE WHEN ".repeat(5_000),
            format!("SELECT 1{}", " |> SELECT 1".repeat(5_000)),
        ] {
            for engine in Engine::ALL {
                let script = Script::new(&text, Dialect::latest(engine));
                for statement in script.statements() {
                    assert!(!statement.errors.is_empty(), "{}", &text[..30]);
                    statement.tree.tables();
                }
            }
        }
        // Long is not deep.
        for text in [
            format!("SELECT 1{}", " OR 1".repeat(50_000)),
            format!("SELECT 1{}", " UNION ALL SELECT 1".repeat(20_000)),
        ] {
            let script = Script::new(&text, Dialect::latest(Engine::MySql));
            assert_eq!(script.statements()[0].errors, []);
        }
    };
    deep.spawn(check).unwrap().join().unwrap();
}

#[test]
fn reads_what_is_nested_only_once() {
    // Read twice at each level, 60 levels would never end.
    for (opening, closing) in [
        ("INTERVAL (", ")"),
        ("INTERVAL '1 day' + ", ""),
        ("CONVERT(", " USING utf8mb4)"),
        ("CAST(", ", 'String')"),
        ("(", " + 1)"),
        ("((SELECT ", ") + 1)"),
        ("(SELECT * FROM (", " JOIN b))"),
        ("lambda x: (", ")"),
    ] {
        let text = format!("SELECT {}1{}", opening.repeat(60), closing.repeat(60));
        for engine in Engine::ALL {
            assert_eq!(
                Script::new(&text, Dialect::latest(engine))
                    .statements()
                    .len(),
                1
            );
        }
    }
}

#[test]
fn tells_what_a_version_does_not_have() {
    for (engine, version, text, issues) in [
        (Engine::MySql, "8.0.30", "SELECT 1 INTERSECT SELECT 1", 1),
        (Engine::MySql, "8.0.31", "SELECT 1 INTERSECT SELECT 1", 0),
        (Engine::MySql, "8.0.18", "VALUES ROW(1), ROW(2)", 2),
        (Engine::MySql, "8.0.0", "WITH a AS (SELECT 1) TABLE a", 2),
        (Engine::MySql, "8.0.0", "SELECT sum(a) OVER () FROM t", 1),
        (Engine::MySql, "8.0.17", "EXPLAIN ANALYZE SELECT 1", 1),
        (Engine::Sqlite, "3.34.0", "DELETE FROM a RETURNING *", 1),
        (Engine::Sqlite, "3.32.0", "UPDATE a SET b = 1 FROM c", 1),
        (Engine::Sqlite, "3.33.0", "UPDATE a SET b = 1 FROM c", 0),
        (
            Engine::MariaDb,
            "10.5.29",
            "SELECT a FROM t OFFSET 1 ROWS FETCH FIRST 2 ROWS ONLY",
            1,
        ),
        (
            Engine::Sqlite,
            "3.38.5",
            "SELECT * FROM a FULL JOIN b USING (c)",
            1,
        ),
        (
            Engine::Sqlite,
            "3.39.0",
            "SELECT * FROM a FULL JOIN b USING (c)",
            0,
        ),
    ] {
        let dialect = Dialect::parse(engine, version).unwrap();
        let statement = &Script::new(text, dialect).statements()[0];
        assert_eq!(statement.errors, [], "{engine} {version}: {text}");
        assert_eq!(
            statement.version_issues.len(),
            issues,
            "{engine} {version}: {text}"
        );
    }
    // `INTERSECT` was no reserved word, and could name a table.
    let old = Dialect::parse(Engine::MySql, "8.0.30").unwrap();
    assert!(!old.is_reserved("INTERSECT"));
}
