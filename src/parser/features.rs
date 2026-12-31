//! What only some versions of an engine have, apart from their words
//! (`keywords/*.yaml`): one line per fact, and nowhere else. A form without a
//! line here is accepted in every version, its bounds not verified.
//!
//! The bounds of MySQL and MariaDB come from their release notes and were
//! checked on their servers on 2026-10-19; those of SQLite were checked on
//! 3.26.0 to 3.51.0 on 2026-12-30; those of PostgreSQL come from its release
//! notes.

use super::Parser;
use crate::dialect::Engine;
use crate::error::VersionIssue;
use crate::token::Span;
use crate::version::Bounds;

/// A form of the grammar whose versions are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Feature {
    /// `INTERSECT`, `EXCEPT`.
    IntersectExcept,
    /// `LATERAL`.
    Lateral,
    /// `VALUES ROW(1)`.
    ValuesRow,
    /// `TABLE t`.
    TableStatement,
    /// `a MEMBER OF (b)`.
    MemberOf,
    /// `OFFSET 1 ROWS FETCH FIRST 2 ROWS ONLY`.
    Fetch,
    /// `FOR UPDATE SKIP LOCKED`.
    SkipLocked,
    /// `QUALIFY`.
    Qualify,
    /// `JSON_TABLE(...)`.
    JsonTable,
    /// `FETCH FIRST 2 ROWS WITH TIES`.
    WithTies,
    /// `a -> 'b'` on JSON.
    JsonArrow,
    /// `IS DISTINCT FROM`.
    DistinctFrom,
    /// `RIGHT JOIN`, `FULL JOIN`.
    RightFullJoin,
    /// `WITH a AS MATERIALIZED (...)`.
    Materialized,
    /// `MERGE`.
    Merge,
    /// `RETURNING`.
    Returning,
    /// `UPDATE ... FROM`.
    UpdateFrom,
    /// `WITH`.
    With,
    /// `OVER (...)`.
    Window,
    /// `INSERT ... VALUES (1) AS new`.
    RowAlias,
    /// `EXPLAIN ANALYZE`.
    ExplainAnalyze,
    /// `FROM t |> LIMIT 5`.
    Pipe,
    /// `TABLESAMPLE`.
    TableSample,
}

use Feature as F;

/// What each engine has only from a version on.
const FEATURES: &[(Engine, Feature, &str, Bounds)] = &[
    // https://www.postgresql.org/docs/release/15.0/
    (
        Engine::PostgreSql,
        F::Merge,
        "MERGE",
        Bounds::since(15, 0, 0),
    ),
    (
        Engine::Sqlite,
        F::Returning,
        "RETURNING",
        Bounds::since(3, 35, 0),
    ),
    (Engine::MySql, F::With, "WITH", Bounds::since(8, 0, 1)),
    // Measured on 2026-12-30: 8.3.0 refuses it, 8.4.0 reads it.
    (
        Engine::MySql,
        F::TableSample,
        "TABLESAMPLE",
        Bounds::since(8, 4, 0),
    ),
    // https://clickhouse.com/docs/whats-new/changelog (release 26.8)
    (Engine::ClickHouse, F::Pipe, "|>", Bounds::since(26, 8, 0)),
    (Engine::MySql, F::Window, "OVER", Bounds::since(8, 0, 2)),
    (
        Engine::MySql,
        F::ExplainAnalyze,
        "EXPLAIN ANALYZE",
        Bounds::since(8, 0, 18),
    ),
    (
        Engine::MySql,
        F::RowAlias,
        "VALUES ... AS",
        Bounds::since(8, 0, 19),
    ),
    (
        Engine::MySql,
        F::IntersectExcept,
        "INTERSECT / EXCEPT",
        Bounds::since(8, 0, 31),
    ),
    (
        Engine::MySql,
        F::Lateral,
        "LATERAL",
        Bounds::since(8, 0, 14),
    ),
    (
        Engine::MySql,
        F::ValuesRow,
        "VALUES ROW",
        Bounds::since(8, 0, 19),
    ),
    (
        Engine::MySql,
        F::TableStatement,
        "TABLE",
        Bounds::since(8, 0, 19),
    ),
    (
        Engine::MySql,
        F::MemberOf,
        "MEMBER OF",
        Bounds::since(8, 0, 17),
    ),
    (
        Engine::MySql,
        F::SkipLocked,
        "SKIP LOCKED",
        Bounds::since(8, 0, 1),
    ),
    (
        Engine::MySql,
        F::JsonTable,
        "JSON_TABLE",
        Bounds::since(8, 0, 4),
    ),
    (Engine::MariaDb, F::Fetch, "FETCH", Bounds::since(10, 6, 0)),
    (
        Engine::MariaDb,
        F::SkipLocked,
        "SKIP LOCKED",
        Bounds::since(10, 6, 0),
    ),
    (
        Engine::MariaDb,
        F::JsonTable,
        "JSON_TABLE",
        Bounds::since(10, 6, 0),
    ),
    // https://www.postgresql.org/docs/release/13.0/
    (
        Engine::PostgreSql,
        F::WithTies,
        "WITH TIES",
        Bounds::since(13, 0, 0),
    ),
    // https://www.postgresql.org/docs/release/17.0/
    (
        Engine::PostgreSql,
        F::JsonTable,
        "JSON_TABLE",
        Bounds::since(17, 0, 0),
    ),
    // https://www.sqlite.org/changes.html
    (
        Engine::Sqlite,
        F::UpdateFrom,
        "UPDATE ... FROM",
        Bounds::since(3, 33, 0),
    ),
    (
        Engine::Sqlite,
        F::Materialized,
        "MATERIALIZED",
        Bounds::since(3, 35, 0),
    ),
    (Engine::Sqlite, F::JsonArrow, "->", Bounds::since(3, 38, 0)),
    (
        Engine::Sqlite,
        F::DistinctFrom,
        "IS DISTINCT FROM",
        Bounds::since(3, 39, 0),
    ),
    (
        Engine::Sqlite,
        F::RightFullJoin,
        "RIGHT / FULL JOIN",
        Bounds::since(3, 39, 0),
    ),
];

impl Parser<'_> {
    /// Notes that the text uses a form at `span`: an issue when the version
    /// does not have it.
    pub(super) fn uses(&mut self, feature: Feature, span: Span) {
        let found = FEATURES
            .iter()
            .find(|(engine, known, ..)| *engine == self.engine && *known == feature);
        if let Some(&(_, _, name, bounds)) = found
            && !self.dialect.has(bounds)
        {
            self.issues.push(VersionIssue {
                span,
                feature: name,
                bounds,
            });
        }
    }
}
