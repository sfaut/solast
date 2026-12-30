//! Queries.

use super::{Expr, Extra, Ident, Name, OrderItem, Statement, Window};
use crate::token::Span;

/// Query: `WITH ... SELECT ... ORDER BY ... LIMIT ...`.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// Position.
    pub span: Span,
    /// `WITH`.
    pub with: Option<With>,
    /// What gives its rows.
    pub body: Body,
    /// `ORDER BY`.
    pub order_by: Vec<OrderItem>,
    /// `LIMIT`, `OFFSET`, `FETCH`.
    pub limit: Option<Limit>,
    /// `FOR UPDATE`, `INTO OUTFILE`, `SETTINGS`, `FORMAT`...
    pub extras: Vec<Extra>,
}

/// `WITH [RECURSIVE] a AS (...), b AS (...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct With {
    /// Position.
    pub span: Span,
    /// `RECURSIVE`.
    pub recursive: bool,
    /// Its common table expressions.
    pub ctes: Vec<Cte>,
}

/// Common table expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Cte {
    /// Position.
    pub span: Span,
    /// Name.
    pub name: Ident,
    /// Names of its columns.
    pub columns: Vec<Ident>,
    /// What it stands for.
    pub body: CteBody,
    /// `MATERIALIZED`, `SEARCH`, `CYCLE`...
    pub extras: Vec<Extra>,
}

/// What a common table expression stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum CteBody {
    /// A query, or a write with `RETURNING`.
    Statement(Box<Statement>),
    /// A value (`WITH 1 AS x`, ClickHouse).
    Expr(Box<Expr>),
}

/// What gives the rows of a query.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// `SELECT ...`.
    Select(Box<Select>),
    /// `a UNION ALL b UNION ALL c`, in one node when the operator is the
    /// same.
    Set {
        /// Operator.
        operator: SetOperator,
        /// `ALL`: `Some(true)`, `DISTINCT`: `Some(false)`.
        all: Option<bool>,
        /// `BY NAME` (DuckDB).
        by_name: bool,
        /// Two operands at least.
        operands: Vec<Query>,
    },
    /// `VALUES (1, 2), (3, 4)`.
    Values {
        /// `VALUES ROW(1, 2)` (MySQL).
        row: bool,
        /// Rows.
        rows: Vec<Vec<Expr>>,
    },
    /// `TABLE t`.
    Table(Name),
    /// `(SELECT ...)`.
    Nested(Box<Query>),
    /// `DESCRIBE t`, `SHOW TABLES`, `PIVOT t ON a` where a query stands
    /// (DuckDB).
    Command(Box<Statement>),
    /// Nothing, where a query was expected: its error says so.
    Missing,
}

/// Operator between two queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetOperator {
    /// `UNION`.
    Union,
    /// `INTERSECT`.
    Intersect,
    /// `EXCEPT`, `MINUS`.
    Except,
}

/// `SELECT ... FROM ... WHERE ...`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Select {
    /// Position.
    pub span: Span,
    /// `DISTINCT`.
    pub distinct: bool,
    /// `DISTINCT ON (...)`.
    pub distinct_on: Vec<Expr>,
    /// Columns; empty for a query that starts with `FROM` alone.
    pub items: Vec<SelectItem>,
    /// `INTO`, before or after `FROM`.
    pub into: Option<Extra>,
    /// Tables, one per comma.
    pub from: Vec<Table>,
    /// `PREWHERE` (ClickHouse).
    pub prewhere: Option<Expr>,
    /// `WHERE`.
    pub filter: Option<Expr>,
    /// `GROUP BY`; `Extra`s of `extras` tell `WITH ROLLUP`, `ALL`.
    pub group_by: Vec<Expr>,
    /// `HAVING`.
    pub having: Option<Expr>,
    /// `WINDOW`.
    pub windows: Vec<NamedWindow>,
    /// `QUALIFY`.
    pub qualify: Option<Expr>,
    /// Options after `SELECT`, `LIMIT ... BY`, `USING SAMPLE`...
    pub extras: Vec<Extra>,
}

/// Column of a `SELECT`.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectItem {
    /// Position.
    pub span: Span,
    /// Its value.
    pub expr: Expr,
    /// Its name.
    pub alias: Option<Ident>,
}

/// `WINDOW w AS (...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedWindow {
    /// Name.
    pub name: Ident,
    /// Definition.
    pub window: Window,
}

/// What a `FROM` reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Position.
    pub span: Span,
    /// What it is.
    pub kind: TableKind,
    /// Its name in the query.
    pub alias: Option<Alias>,
    /// `PARTITION (...)`, `USE INDEX`, `TABLESAMPLE`, `FINAL`...
    pub extras: Vec<Extra>,
}

/// Name of a table in a query, with those of its columns.
#[derive(Debug, Clone, PartialEq)]
pub struct Alias {
    /// Name; `None` in `AS (a int)`.
    pub name: Option<Ident>,
    /// Names of its columns.
    pub columns: Vec<Ident>,
}

/// Kind of what a `FROM` reads.
#[derive(Debug, Clone, PartialEq)]
pub enum TableKind {
    /// A table or a view, by its name.
    Name(Name),
    /// `f(a)`, a function that gives rows; `ROWS FROM (f(a), g(b))` gives
    /// several.
    Functions(Vec<Expr>),
    /// `'file.csv'`: a file by its name (DuckDB).
    File(String),
    /// `(SELECT ...)`.
    Query {
        /// `LATERAL`.
        lateral: bool,
        /// The query.
        query: Box<Query>,
    },
    /// `a JOIN b ON ...`.
    Join(Box<Join>),
    /// `(a JOIN b)`.
    Nested(Box<Table>),
    /// `(a, b)`: several tables between parentheses.
    List(Vec<Table>),
    /// Nothing, where a table was expected: its error says so.
    Missing,
}

/// Join of two tables.
#[derive(Debug, Clone, PartialEq)]
pub struct Join {
    /// Left side.
    pub left: Table,
    /// Right side.
    pub right: Table,
    /// Kind.
    pub kind: JoinKind,
    /// `NATURAL`.
    pub natural: bool,
    /// Words of the join, in capitals (`LEFT OUTER JOIN`, `GLOBAL ANY JOIN`).
    pub words: String,
    /// `ON`, `USING`.
    pub constraint: Option<JoinConstraint>,
}

/// Which rows a join keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinKind {
    /// `JOIN`, `INNER JOIN`, `STRAIGHT_JOIN`.
    Inner,
    /// `LEFT JOIN`.
    Left,
    /// `RIGHT JOIN`.
    Right,
    /// `FULL JOIN`.
    Full,
    /// `CROSS JOIN`.
    Cross,
    /// `ARRAY JOIN` (ClickHouse), whose right side is a list of arrays.
    Array,
    /// Another one: `ASOF`, `SEMI`, `ANTI`, `POSITIONAL`, `PASTE`.
    Other,
}

/// Condition of a join.
#[derive(Debug, Clone, PartialEq)]
pub enum JoinConstraint {
    /// `ON a = b`.
    On(Expr),
    /// `USING (a, b)`.
    Using(Vec<Ident>),
}

/// Limit of a query.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    /// Position of the whole.
    pub span: Span,
    /// How it is written.
    pub form: LimitForm,
    /// Rows skipped.
    pub skip: Option<Expr>,
    /// Rows kept; `None` for `LIMIT ALL` and for an `OFFSET` alone.
    pub take: Option<Expr>,
    /// `WITH TIES`: the rows equal to the last one too.
    pub with_ties: bool,
    /// `LIMIT 10 PERCENT`, `LIMIT 10%`, `FETCH FIRST 10 PERCENT ROWS`.
    pub percent: bool,
    /// `ROWS EXAMINED 1000` (MariaDB).
    pub extras: Vec<Extra>,
}

/// How a limit is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitForm {
    /// `LIMIT 10`, `LIMIT 10 OFFSET 5`, `OFFSET 5 LIMIT 10`.
    Limit,
    /// `LIMIT 5, 10`.
    Comma,
    /// `OFFSET 5 ROWS FETCH FIRST 10 ROWS ONLY`.
    Fetch,
    /// `LIMIT ALL`, `LIMIT NULL`: every row, on purpose.
    All,
    /// `OFFSET 5` alone.
    Offset,
}
