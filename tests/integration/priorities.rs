//! What each operator takes, engine by engine.
//!
//! The expected parentheses are those of the servers: on 2026-12-30, 9,000
//! expressions per engine, drawn at random, gave the same value as they were
//! and between the parentheses of their tree, on MySQL 26.10.0, MariaDB
//! 13.0.2, PostgreSQL 19.0, SQLite 3.50.4 and ClickHouse 26.12.4.14. DuckDB
//! 2.0.1 told its own tree (`json_serialize_sql`).

use solast::tree::{ExprKind, Node};
use solast::{Dialect, Engine, Script};

/// An expression, with every node of its tree between parentheses.
fn grouped(engine: Engine, expr: &str) -> String {
    let text = format!("SELECT {expr}");
    let script = Script::new(&text, Dialect::latest(engine));
    let statements = script.statements();
    assert_eq!(statements[0].errors, [], "{engine:?}: {expr}");
    let mut marks = vec![(0, 0); text.len() + 1];
    Node::Statement(&statements[0].tree).walk(&mut |node| {
        if let Node::Expr(expr) = node
            && !matches!(expr.kind, ExprKind::Literal(_) | ExprKind::Column(_))
        {
            marks[expr.span.start].0 += 1;
            marks[expr.span.end].1 += 1;
        }
        true
    });
    let mut told = String::new();
    for (at, (opened, closed)) in marks.into_iter().enumerate() {
        told += &")".repeat(closed);
        told += &"(".repeat(opened);
        told += &text[at..(at + 1).min(text.len())];
    }
    told["SELECT ".len()..].to_string()
}

#[test]
fn groups_the_operators_as_the_servers_do() {
    use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};
    for (engine, expr, expected) in [
        (MySql, "~a + b", "((~a) + b)"),
        (MySql, "a ^ b * c", "((a ^ b) * c)"),
        (
            MySql,
            "a BETWEEN 1 AND b LIKE c",
            "(a BETWEEN 1 AND (b LIKE c))",
        ),
        (MariaDb, "a LIKE b LIKE c", "((a LIKE b) LIKE c)"),
        (MariaDb, "a LIKE b NOT LIKE c", "(a LIKE (b NOT LIKE c))"),
        (Postgresql, "~a + b", "(~(a + b))"),
        (Postgresql, "@ a * b || c", "((@ (a * b)) || c)"),
        (Postgresql, "a & b || c", "((a & b) || c)"),
        (Sqlite, "a IS NULL", "(a IS NULL)"),
        (Sqlite, "a IS NULL + b", "(a IS (NULL + b))"),
        (Sqlite, "a ISNULL + b", "((a ISNULL) + b)"),
        (Clickhouse, "-1::String", "((-1)::String)"),
        (Clickhouse, "-a::String", "(-(a::String))"),
        (Clickhouse, "a IN (1, 2)", "(a IN (1, 2))"),
        (Clickhouse, "a IN (1, 2) - b", "(a IN (((1, 2)) - b))"),
        (Duckdb, "~a + b", "(~(a + b))"),
        (Duckdb, "~a | b", "((~a) | b)"),
        (Duckdb, "a || b & c", "(a || (b & c))"),
        (Duckdb, "a ~ b || c", "(a ~ (b || c))"),
        (Duckdb, "a = b -> 'c'", "(a = (b -> 'c'))"),
        (Duckdb, "a -> 'b' = 'c'", "(a -> ('b' = 'c'))"),
        (Duckdb, "a -> 'b' -> 'c'", "((a -> 'b') -> 'c')"),
        (Duckdb, "a ->> 'b' = 'c'", "((a ->> 'b') = 'c')"),
    ] {
        assert_eq!(grouped(engine, expr), expected, "{engine:?}: {expr}");
    }
}
