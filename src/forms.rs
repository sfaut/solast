//! Which engine has which form of the tree. The parser is tolerant: it reads
//! a form wherever it means one thing only, whether the engine has it or not.
//! A writing asks for more: a form without a line here goes to no other
//! engine.
//!
//! Checked on 2026-12-30 on MySQL 26.10.0, MariaDB 13.0.2, PostgreSQL 19.0,
//! SQLite 3.51.0, DuckDB 2.0.1 and ClickHouse 26.12.4.14: each one reads
//! every text written for it from the reference files of the others.

use crate::dialect::Engine;
use crate::token::Span;
use crate::tree::{
    Body, Delete, Expr, ExprKind, Function, InList, Insert, IsTest, JoinKind, LikeOperator,
    LimitForm, Literal, LogicalOperator, Node, OrderItem, Query, SetOperator, Source,
    StatementKind, Table, TableKind, TypeArgument, Update, WindowReference,
};

use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};

/// Options and clauses, by the name of their `Extra`, with the engines that
/// read them the same way.
const EXTRAS: &[(&str, &[Engine])] = &[
    ("MATERIALIZED", &[Postgresql, Sqlite, Duckdb]),
    ("NOT MATERIALIZED", &[Postgresql, Sqlite, Duckdb]),
    ("WITH ROLLUP", &[MySql, MariaDb, Clickhouse]),
    ("FOR UPDATE", &[MySql, MariaDb, Postgresql]),
    ("FOR SHARE", &[MySql, Postgresql]),
    ("LOCK IN SHARE MODE", &[MySql, MariaDb]),
    ("ROWS", ANY),
    ("RANGE", ANY),
    ("GROUPS", &[Postgresql, Sqlite, Duckdb]),
    ("PARTITION", &[MySql, MariaDb]),
    ("INDEX", &[MySql, MariaDb]),
    ("SEPARATOR", &[MySql, MariaDb]),
    ("IGNORE", &[MySql, MariaDb]),
    ("OR IGNORE", &[Sqlite, Duckdb]),
    ("OR REPLACE", &[Sqlite, Duckdb]),
    ("ORDER BY", &[MySql, MariaDb]),
    ("LIMIT", &[MySql, MariaDb]),
    ("WITH ORDINALITY", &[Postgresql, Duckdb]),
];

/// Words of the joins that every engine reads the same way.
const JOIN_WORDS: &[&str] = &[
    "", "NATURAL", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "JOIN",
];

const ANY: &[Engine] = &[MySql, MariaDb, Postgresql, Sqlite, Duckdb, Clickhouse];

/// Types that the `CAST` of MySQL and MariaDB takes: other names than those
/// of the columns.
const MYSQL_CASTS: &[&str] = &[
    "BINARY",
    "CHAR",
    "CHARACTER",
    "DATE",
    "DATETIME",
    "DECIMAL",
    "DOUBLE",
    "DOUBLE PRECISION",
    "FLOAT",
    "JSON",
    "REAL",
    "SIGNED",
    "SIGNED INTEGER",
    "TIME",
    "UNSIGNED",
    "UNSIGNED INTEGER",
];

/// Functions that have a syntax of their own in one engine at least.
const OWN_SYNTAX: &[&str] = &[
    "COLUMNS", "CONVERT", "DATE_ADD", "DATE_SUB", "LASTVAL", "NEXTVAL", "SETVAL", "VALUES",
];

/// Position of the first form of `node`, without what it holds, that
/// `engine` does not have. `text` is the text of the tree: some options are
/// read from it.
pub(crate) fn missing(node: Node<'_>, engine: Engine, text: &str) -> Option<Span> {
    let mut found = None;
    node.extras(&mut |extra| {
        let known = EXTRAS
            .iter()
            .any(|(name, engines)| *name == extra.name && engines.contains(&engine));
        let words = extra.span.of(text).to_ascii_uppercase();
        let whole = match extra.name {
            // `FOR UPDATE OF t`, `FOR UPDATE WAIT 5`.
            "FOR UPDATE" | "FOR SHARE" => {
                let rest = words[extra.name.len()..].trim();
                matches!(rest, "" | "NOWAIT" | "SKIP LOCKED")
            }
            "ROWS" | "RANGE" | "GROUPS" => {
                !words.contains("EXCLUDE") || matches!(engine, Postgresql | Sqlite | Duckdb)
            }
            _ => true,
        };
        if !known || !whole {
            found.get_or_insert(extra.span);
        }
    });
    let whole = |has: bool| (!has).then_some(node.span());
    found.or_else(|| match node {
        Node::Statement(statement) => match &statement.kind {
            StatementKind::Insert(insert) => whole(has_insert(insert, engine, text)),
            StatementKind::Update(update) => whole(has_update(update, engine)),
            StatementKind::Delete(delete) => whole(has_delete(delete, engine)),
            StatementKind::Merge(_) => whole(matches!(engine, Postgresql | Duckdb)),
            _ => None,
        },
        Node::Query(query) => whole(has_query(query, engine, text)),
        Node::Table(table) => whole(has_table(table, engine)),
        Node::Expr(expr) => whole(has_expr(expr, engine, text)),
    })
}

/// Does this word stand right before the byte `at`?
fn follows(text: &str, at: usize, word: &str) -> bool {
    let before = text[..at].trim_end();
    before.len() >= word.len()
        && before.is_char_boundary(before.len() - word.len())
        && before[before.len() - word.len()..].eq_ignore_ascii_case(word)
}

fn has_insert(insert: &Insert, engine: Engine, text: &str) -> bool {
    let source = match &insert.source {
        Source::Assignments(_) => engine.is_mysql_family(),
        Source::Default => matches!(engine, Postgresql | Sqlite | Duckdb),
        Source::External(_) => false,
        // `INSERT INTO t FROM u`: a query that starts with its table.
        Source::Query(_) => true,
    };
    let conflicts = insert.conflicts.iter().all(|conflict| {
        if conflict.duplicate_key {
            engine.is_mysql_family()
        } else {
            let constraint = conflict.span.of(text).to_ascii_uppercase();
            let constraint = constraint.contains("ON CONSTRAINT");
            matches!(engine, Postgresql | Sqlite | Duckdb)
                && (!constraint || engine == Postgresql)
                && (insert.conflicts.len() == 1 || engine == Sqlite)
        }
    });
    // `SELECT * FROM u ON CONFLICT`: SQLite reads a join.
    let joined = engine == Sqlite
        && !insert.conflicts.is_empty()
        && matches!(&insert.source, Source::Query(query)
            if matches!(&query.body, Body::Select(select) if select.filter.is_none()));
    let replace = !insert.replace || !matches!(engine, Postgresql | Clickhouse | Duckdb);
    let alias = insert.table.alias.is_none() || matches!(engine, Postgresql | Sqlite);
    source
        && conflicts
        && !joined
        && replace
        && alias
        && (insert.row_alias.is_none() || engine == MySql)
        && (insert.returning.is_empty() || !matches!(engine, MySql | Clickhouse))
        && (insert.with.is_none() || !engine.is_mysql_family())
}

fn has_update(update: &Update, engine: Engine) -> bool {
    let one = matches!(&update.tables[..], [table] if matches!(table.kind, TableKind::Name(_)));
    let rows = update
        .assignments
        .iter()
        .any(|assignment| !matches!(assignment.target.kind, ExprKind::Column(_)));
    // `SET t.a = 1`: only MySQL and MariaDB qualify the column.
    let qualified = update.assignments.iter().any(
        |assignment| matches!(&assignment.target.kind, ExprKind::Column(name) if name.parts.len() > 1),
    );
    let from = matches!(engine, Postgresql | Sqlite | Duckdb);
    let ignores = update.extras.iter().any(|extra| extra.name == "OR IGNORE");
    !update.replace
        && (!ignores || engine == Sqlite)
        && (one && !qualified || engine.is_mysql_family())
        && (update.from.is_empty() && !rows || from)
        && (update.returning.is_empty() || from)
        && engine != Clickhouse
}

fn has_delete(delete: &Delete, engine: Engine) -> bool {
    // ClickHouse deletes from a table alone, with a condition.
    let bare = delete.with.is_none()
        && delete.filter.is_some()
        && delete.targets.iter().all(|table| table.alias.is_none());
    (engine != Clickhouse || bare)
        && (delete.using.is_empty() || matches!(engine, Postgresql | Duckdb))
        && (delete.returning.is_empty() || !matches!(engine, MySql | Clickhouse))
}

fn has_query(query: &Query, engine: Engine, text: &str) -> bool {
    let body = match &query.body {
        Body::Select(select) => {
            let from_first = matches!(engine, Duckdb | Clickhouse);
            (!select.items.is_empty() || from_first)
                && (select.distinct_on.is_empty()
                    || matches!(engine, Postgresql | Duckdb | Clickhouse))
                && (select.prewhere.is_none() || engine == Clickhouse)
                && (select.qualify.is_none() || from_first)
                // `GROUP BY DISTINCT ROLLUP (a)`, `GROUP BY ALL a`.
                && select.group_by.first().is_none_or(|first| {
                    follows(text, first.span.start, "BY") || follows(text, first.span.start, "(")
                })
                // A table created here, a variable set there.
                && select.into.is_none()
        }
        Body::Set {
            operator,
            all,
            by_name,
            ..
        } => {
            let all = match all {
                None => true,
                Some(false) => engine != Sqlite,
                Some(true) => {
                    *operator == SetOperator::Union || !matches!(engine, Sqlite | Clickhouse)
                }
            };
            all && (!by_name || engine == Duckdb)
        }
        Body::Values { row, .. } => {
            let bare = query.order_by.is_empty() && query.limit.is_none();
            // MySQL asks for `ROW`, that no other one takes; a list of rows
            // stands alone in none but these.
            *row == (engine == MySql) && engine != Clickhouse && (engine != Sqlite || bare)
        }
        Body::Table(name) => {
            // `TABLE ONLY t`, `TABLE t *`.
            let alone = follows(text, name.span.start, "TABLE")
                && !text[name.span.end..].trim_start().starts_with('*');
            alone && matches!(engine, MySql | Postgresql | Duckdb)
        }
        Body::Nested(_) => engine != Sqlite,
        Body::Command(_) => false,
        Body::Missing => true,
    };
    let with = query.with.iter().flat_map(|with| &with.ctes).all(|cte| {
        engine == Postgresql
            || !matches!(&cte.body, crate::tree::CteBody::Statement(statement)
                if !matches!(statement.kind, StatementKind::Query(_)))
    });
    let limit = query.limit.as_ref().is_none_or(|limit| {
        (!limit.with_ties
            || limit.form == LimitForm::Fetch && matches!(engine, MariaDb | Postgresql))
            && (!limit.percent || engine == Duckdb)
            // `FETCH FIRST ROW ONLY`.
            && (limit.form != LimitForm::Fetch
                || limit.take.is_some()
                || matches!(engine, MariaDb | Postgresql))
            && (limit.form != LimitForm::Offset
                || matches!(engine, Postgresql | Duckdb | Clickhouse))
    });
    body && with && limit && has_order(&query.order_by, engine)
}

fn has_order(items: &[OrderItem], engine: Engine) -> bool {
    !engine.is_mysql_family() || items.iter().all(|item| item.nulls_first.is_none())
}

fn has_table(table: &Table, engine: Engine) -> bool {
    let kind = match &table.kind {
        TableKind::Name(name) => name.parts.len() < 3 || matches!(engine, Postgresql | Duckdb),
        TableKind::Functions(functions) => functions.len() == 1 && !engine.is_mysql_family(),
        TableKind::File(_) => engine == Duckdb,
        TableKind::Query { lateral, .. } => {
            !lateral || matches!(engine, MySql | Postgresql | Duckdb)
        }
        // `ANY LEFT JOIN`, `STRAIGHT_JOIN`.
        TableKind::Join(join)
            if join
                .words
                .split(' ')
                .any(|word| !JOIN_WORDS.contains(&word)) =>
        {
            false
        }
        TableKind::Join(join) => match join.kind {
            JoinKind::Full => !engine.is_mysql_family(),
            JoinKind::Array => engine == Clickhouse,
            JoinKind::Other => false,
            _ => true,
        },
        TableKind::List(_) => engine.is_mysql_family(),
        TableKind::Nested(_) | TableKind::Missing => true,
    };
    let columns = table.alias.iter().any(|alias| !alias.columns.is_empty());
    kind && (!columns || !matches!(engine, Sqlite | MariaDb))
}

fn has_expr(expr: &Expr, engine: Engine, text: &str) -> bool {
    use ExprKind as K;
    let lists = matches!(engine, Duckdb | Clickhouse);
    let postgresql_like = matches!(engine, Postgresql | Duckdb);
    match &expr.kind {
        K::Literal(Literal::Default) => engine != Sqlite,
        // `1_000` and `0x1F`: numbers here, names there.
        K::Literal(Literal::Number(number)) => {
            let plain = number
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'));
            plain || engine == Duckdb
        }
        // `?`, `$1`, `@a`, `:a`: each engine has its own.
        K::Parameter => false,
        K::Logical { operator, .. } => {
            *operator != LogicalOperator::Xor || engine.is_mysql_family()
        }
        K::Is { test, .. } => match test {
            IsTest::Null => true,
            IsTest::True | IsTest::False => engine != Clickhouse,
            IsTest::Unknown => !matches!(engine, Sqlite | Clickhouse),
            IsTest::Other => false,
        },
        K::Between { symmetric, .. } => !symmetric || engine == Postgresql,
        K::In { global, list, .. } => {
            (!global || engine == Clickhouse) && !matches!(list, InList::Expr(_))
        }
        // `* LIKE 'a%'`: a choice of columns.
        K::Like { operand, .. } if matches!(operand.kind, K::Wildcard { .. }) => engine == Duckdb,
        K::Like { operator, .. } => match operator {
            LikeOperator::Like => true,
            LikeOperator::ILike => matches!(engine, Postgresql | Duckdb | Clickhouse),
            LikeOperator::SimilarTo => postgresql_like,
            LikeOperator::Glob => matches!(engine, Sqlite | Duckdb),
            LikeOperator::Regexp | LikeOperator::SoundsLike => engine.is_mysql_family(),
            LikeOperator::MemberOf => engine == MySql,
            LikeOperator::Match => engine == Sqlite,
        },
        K::Quantified { operand, .. } => match operand.kind {
            K::Subquery(_) => engine != Sqlite,
            _ => postgresql_like,
        },
        K::Cast { data_type, .. } | K::Typed { data_type, .. } => {
            let typed = matches!(expr.kind, K::Typed { .. });
            // `Nullable(UInt8)`, `int[]`.
            let nested = data_type
                .arguments
                .iter()
                .any(|argument| matches!(argument, TypeArgument::Type(..)));
            let known = typed
                || !engine.is_mysql_family()
                || MYSQL_CASTS.contains(&data_type.name.as_str());
            known
                && !nested
                && (data_type.arrays == 0 || postgresql_like)
                && !(typed && engine == Sqlite)
        }
        K::Function(function) => has_function(function, engine, text),
        K::Row(_) => !matches!(engine, Sqlite | Clickhouse),
        K::Array(_) => lists,
        K::Element { .. } => !engine.is_mysql_family() && engine != Sqlite,
        K::Slice { .. } => postgresql_like,
        // `t.1`: an element of a tuple.
        K::Field { field, .. } => {
            let position = field.value.starts_with(|c: char| c.is_ascii_digit());
            postgresql_like && !position
        }
        K::AtTimeZone { zone, .. } => engine == Postgresql || engine == Duckdb && zone.is_some(),
        K::ArrayQuery(_) => postgresql_like,
        K::Lambda { .. } => lists,
        K::Named { .. } => engine == Clickhouse,
        // `JSON_OBJECT('a' VALUE 1)` holds pairs without braces.
        K::Struct(_) => engine == Duckdb && !expr.span.of(text).starts_with(['\'', '"']),
        K::Comprehension { .. } => engine == Duckdb,
        K::Interval { unit, .. } => match engine {
            MySql | MariaDb | Clickhouse => !unit.is_empty(),
            // `INTERVAL '1 day'` alone.
            Postgresql => unit.is_empty(),
            Duckdb => true,
            Sqlite => false,
        },
        // The names of the collations are those of each engine.
        K::Collate { .. } => false,
        _ => true,
    }
}

fn has_function(function: &Function, engine: Engine, text: &str) -> bool {
    let name = function.name.last().value.to_ascii_uppercase();
    let grouping = matches!(name.as_str(), "ROLLUP" | "CUBE" | "GROUPING SETS");
    // `NEXT VALUE FOR s`, `XMLELEMENT(NAME a)`.
    let own = OWN_SYNTAX.contains(&name.as_str())
        || name.contains(' ') && !grouping
        || name.starts_with("XML");
    // `FILTER (a > 1)` of DuckDB.
    let filter = function.filter.as_ref().is_none_or(|filter| {
        follows(text, filter.span.start, "WHERE") && !engine.is_mysql_family()
    });
    let arguments = function.arguments.as_ref();
    let words =
        arguments
            .iter()
            .flat_map(|arguments| &arguments.list)
            .all(|argument| match argument.word.as_str() {
                "" => true,
                // `EXTRACT(YEAR FROM a)`, `TRIM(BOTH 'x' FROM a)`.
                "FROM" => engine != Sqlite,
                _ => false,
            });
    let named = arguments
        .iter()
        .flat_map(|arguments| &arguments.list)
        .any(|argument| argument.name.is_some());
    let sorted = arguments.is_some_and(|arguments| {
        let sorts = match engine {
            Clickhouse => false,
            MySql | MariaDb => name == "GROUP_CONCAT",
            _ => true,
        };
        !arguments.order_by.is_empty() && !sorts || !has_order(&arguments.order_by, engine)
    });
    let window = match &function.over {
        Some(WindowReference::Inline(window)) => {
            has_order(&window.order_by, engine)
                // SQLite and MariaDB sort out no doubles in a window.
                && !(arguments.is_some_and(|arguments| arguments.distinct)
                    && matches!(engine, MySql | MariaDb | Postgresql | Sqlite))
        }
        _ => true,
    };
    !own && words
        && filter
        && window
        && !sorted
        && (!grouping || matches!(engine, Postgresql | Duckdb))
        && (!named || matches!(engine, Postgresql | Duckdb))
        && (function.parameters.is_empty() || engine == Clickhouse)
        && (function.within_group.is_empty() || matches!(engine, Postgresql | Duckdb))
}
