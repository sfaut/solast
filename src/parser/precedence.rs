//! Priorities of the operators of each engine: the higher binds tighter.
//!
//! Sources, read on 2026-12-30:
//! [MySQL](https://dev.mysql.com/doc/refman/9.7/en/operator-precedence.html),
//! [MariaDB](https://mariadb.com/docs/server/reference/sql-structure/operators/operator-precedence),
//! [PostgreSQL](https://www.postgresql.org/docs/19/sql-syntax-lexical.html#SQL-PRECEDENCE),
//! [SQLite](https://www.sqlite.org/lang_expr.html#operators_and_parse_affecting_attributes),
//! [ClickHouse](https://clickhouse.com/docs/sql-reference/operators).

use crate::dialect::Engine;

/// Priorities of an engine.
#[derive(Debug, Clone, Copy)]
pub(super) struct Levels {
    /// `:=`.
    pub(super) assign: u8,
    /// `->` of a lambda.
    pub(super) arrow: u8,
    /// `a ? b : c` (ClickHouse).
    pub(super) ternary: u8,
    pub(super) or: u8,
    pub(super) xor: u8,
    pub(super) and: u8,
    pub(super) not: u8,
    /// `IS NULL`.
    pub(super) is: u8,
    /// `=`, `<>`.
    pub(super) equality: u8,
    /// `<`, `>=`.
    pub(super) order: u8,
    /// `LIKE`, `IN`.
    pub(super) predicate: u8,
    pub(super) between: u8,
    pub(super) bit_or: u8,
    pub(super) bit_and: u8,
    pub(super) shift: u8,
    /// Any other operator.
    pub(super) other: u8,
    pub(super) additive: u8,
    pub(super) multiplicative: u8,
    pub(super) power: u8,
    /// `||` that joins strings.
    pub(super) concat: u8,
    /// `->` on JSON.
    pub(super) json: u8,
    pub(super) at_time_zone: u8,
    /// Sign, `~`.
    pub(super) unary: u8,
    pub(super) collate: u8,
}

/// `::`, `[]` and `.b`, which bind the tightest everywhere.
pub(super) const POSTFIX: u8 = 40;

/// Above the tests (`IN`, `BETWEEN`), whose words mean something else in
/// `POSITION(a IN b)` and in the bounds of a frame.
pub(super) const POSITION: u8 = 10;

const MYSQL: Levels = Levels {
    assign: 1,
    arrow: 1,
    ternary: 1,
    or: 3,
    xor: 4,
    and: 5,
    not: 6,
    is: 8,
    equality: 8,
    order: 8,
    predicate: 9,
    between: 9,
    bit_or: 11,
    bit_and: 12,
    shift: 13,
    other: 13,
    additive: 15,
    multiplicative: 17,
    power: 19,
    concat: 20,
    json: 24,
    at_time_zone: 20,
    unary: 22,
    collate: 23,
};

const POSTGRESQL: Levels = Levels {
    is: 7,
    equality: 8,
    order: 8,
    bit_or: 11,
    bit_and: 11,
    shift: 11,
    other: 11,
    concat: 11,
    json: 11,
    at_time_zone: 20,
    collate: 21,
    ..MYSQL
};

/// Read from DuckDB 2.0.1 itself, whose parser is no longer that of PostgreSQL
/// (`json_serialize_sql`, 2026-12-30).
const DUCKDB: Levels = Levels {
    arrow: 10,
    other: 10,
    concat: 10,
    json: 10,
    ..POSTGRESQL
};

const SQLITE: Levels = Levels {
    is: 8,
    equality: 8,
    order: 9,
    predicate: 8,
    between: 8,
    bit_or: 11,
    bit_and: 11,
    shift: 11,
    other: 11,
    concat: 20,
    json: 20,
    collate: 21,
    ..MYSQL
};

const CLICKHOUSE: Levels = Levels {
    ternary: 2,
    is: 7,
    between: 8,
    equality: 9,
    order: 9,
    predicate: 9,
    concat: 11,
    other: 11,
    ..MYSQL
};

/// Priorities of an engine.
pub(super) fn levels(engine: Engine) -> &'static Levels {
    match engine {
        Engine::MySql | Engine::MariaDb => &MYSQL,
        Engine::PostgreSql => &POSTGRESQL,
        Engine::DuckDb => &DUCKDB,
        Engine::Sqlite => &SQLITE,
        Engine::ClickHouse => &CLICKHOUSE,
    }
}
