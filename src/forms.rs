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
    BinaryOperator, Body, Delete, Expr, ExprKind, Function, InList, Insert, IsTest, JoinKind,
    LikeOperator, LimitForm, Literal, LogicalOperator, Name, Node, OrderItem, Query, SetOperator,
    Source, StatementKind, Table, TableKind, TypeArgument, UnaryOperator, Update, WindowReference,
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
    "ARRAY", "COLUMNS", "CONVERT", "DATE_ADD", "DATE_SUB", "LASTVAL", "NEXTVAL", "SETVAL", "VALUES",
];

/// Names of the function that cuts a string, `FROM` and `FOR` included.
const SUBSTRINGS: &[&str] = &["SUBSTRING", "SUBSTR", "MID"];

/// Functions that take `DISTINCT` in MySQL and MariaDB.
const DISTINCT: &[&str] = &["AVG", "COUNT", "GROUP_CONCAT", "MAX", "MIN", "SUM"];

/// Parts of a date that `EXTRACT` gives everywhere.
const PARTS: &[&str] = &[
    "YEAR", "QUARTER", "MONTH", "WEEK", "DAY", "HOUR", "MINUTE", "SECOND",
];

fn compares(operator: BinaryOperator) -> bool {
    use BinaryOperator as B;
    matches!(
        operator,
        B::Equal
            | B::NotEqual
            | B::Less
            | B::LessOrEqual
            | B::Greater
            | B::GreaterOrEqual
            | B::NullSafeEqual
            | B::NullSafeNotEqual
    )
}

fn postgresql_like(engine: Engine) -> bool {
    matches!(engine, Postgresql | Duckdb)
}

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
        Source::Default => {
            let alone = insert.columns.is_empty();
            alone
                && (matches!(engine, Postgresql | Duckdb)
                    || engine == Sqlite && insert.conflicts.is_empty())
        }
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
        && (delete.targets.len() < 2 || engine.is_mysql_family())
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
                // `t.* AS x`.
                && (engine == Duckdb
                    || select.items.iter().all(|item| {
                        item.alias.is_none() || !matches!(item.expr.kind, ExprKind::Wildcard { .. })
                    }))
                && select
                    .windows
                    .iter()
                    .all(|named| has_order(&named.window.order_by, engine))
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
            && (limit.form != LimitForm::All
                || limit.skip.is_none()
                || matches!(engine, Postgresql | Duckdb))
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
            (!lateral || matches!(engine, MySql | Postgresql | Duckdb))
                // They ask for a name.
                && (table.alias.is_some() || !engine.is_mysql_family())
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
        // `a JOIN b JOIN c ON x ON y`.
        TableKind::Join(join)
            if matches!(join.right.kind, TableKind::Join(_))
                && matches!(engine, Sqlite | Clickhouse) =>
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
    let query = matches!(table.kind, TableKind::Query { .. });
    kind && (!columns || !matches!(engine, Sqlite | MariaDb) && (query || engine != MySql))
}

fn has_expr(expr: &Expr, engine: Engine, text: &str) -> bool {
    use ExprKind as K;
    let lists = matches!(engine, Duckdb | Clickhouse);
    let postgresql_like = postgresql_like(engine);
    let star = |expr: &Expr| matches!(expr.kind, K::Wildcard { .. });
    match &expr.kind {
        K::Column(name) => name.parts.len() < 4 || !matches!(engine, MySql | MariaDb | Sqlite),
        K::Wildcard {
            qualifier: Some(name),
            ..
        } => name.parts.len() < 2 || engine != Sqlite,
        K::Nested(inner) => !star(inner),
        K::Binary {
            operator,
            left,
            right,
            ..
        } => {
            use BinaryOperator as B;
            // Functions there: `bitAnd(a, b)`.
            let bits = matches!(
                operator,
                B::BitAnd | B::BitOr | B::ShiftLeft | B::ShiftRight
            );
            !star(left) && !star(right) && (!bits || engine != Clickhouse)
        }
        K::Unary { operator, .. } => *operator != UnaryOperator::BitNot || engine != Clickhouse,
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
        K::Between { symmetric, low, .. } => {
            let test = matches!(
                low.kind,
                K::Between { .. } | K::Like { .. } | K::In { .. } | K::Is { .. }
            ) || matches!(&low.kind, K::Binary { operator, .. } if compares(*operator));
            (!symmetric || engine == Postgresql) && (!test || engine == Sqlite)
        }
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
            // `LIKE ANY ('a', 'b')`.
            K::Row(_) => false,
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
            let charset = data_type.span.of(text).to_ascii_uppercase();
            let charset = charset.contains("CHARACTER SET") || charset.contains("CHARSET");
            // `TIMESTAMPTZ '...'`.
            let literal = !typed
                || engine != Clickhouse
                || matches!(data_type.name.as_str(), "DATE" | "TIMESTAMP");
            known
                && !nested
                && literal
                && (!charset || engine.is_mysql_family())
                && (data_type.arrays == 0 || postgresql_like)
                && !(typed && engine == Sqlite)
        }
        K::Function(function) => has_function(function, engine, text),
        K::Row(items) => {
            !matches!(engine, Sqlite | Clickhouse)
                && (!items.is_empty() || !engine.is_mysql_family())
        }
        K::Array(_) => lists,
        K::Element { operand, .. } => {
            !engine.is_mysql_family()
                && engine != Sqlite
                && (engine != Postgresql || !matches!(operand.kind, K::Function(_)))
        }
        K::Slice { bounds, .. } => postgresql_like && (bounds.len() < 3 || engine == Duckdb),
        // `t.1`: an element of a tuple.
        K::Field { operand, field } => {
            let position = field.value.starts_with(|c: char| c.is_ascii_digit());
            // `f(a).b`: PostgreSQL asks for `(f(a)).b`.
            let named =
                engine == Duckdb && field.value != "*" || !matches!(operand.kind, K::Function(_));
            postgresql_like && !position && named && !star(operand)
        }
        K::AtTimeZone { zone, .. } => engine == Postgresql || engine == Duckdb && zone.is_some(),
        K::ArrayQuery(_) => postgresql_like,
        K::Lambda { .. } => lists,
        K::Named { .. } => engine == Clickhouse,
        // `JSON_OBJECT('a' VALUE 1)` holds pairs without braces.
        K::Struct(_) => engine == Duckdb && !expr.span.of(text).starts_with(['\'', '"']),
        K::Comprehension { .. } => engine == Duckdb,
        K::Interval { unit, .. } => match engine {
            MySql | MariaDb => {
                !matches!(unit.as_str(), "" | "CENTURY" | "DECADE" | "MILLENNIUM")
                    && !matches!(unit.as_str(), "MILLISECOND" | "NANOSECOND")
                    && !unit.contains(' ')
            }
            Clickhouse => !unit.is_empty() && !unit.contains(' '),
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

/// Words before the arguments of a function: `["BOTH", "FROM"]` for
/// `TRIM(BOTH 'x' FROM a)`.
pub(crate) fn argument_words(function: &Function) -> Vec<&str> {
    function
        .arguments
        .iter()
        .flat_map(|arguments| &arguments.list)
        .map(|argument| argument.word.as_str())
        .collect()
}

/// Is it `SUBSTRING(a FROM 3 FOR 5)`, that commas can write too, in the same
/// order: `SUBSTRING(a, 3, 5)`?
pub(crate) fn is_substring_by_words(function: &Function) -> bool {
    SUBSTRINGS.iter().any(|name| function.name.is(name))
        && matches!(
            argument_words(function)[..],
            ["", "FROM"] | ["", "FROM", "FOR"]
        )
}

/// Does `engine` read `FROM` and `FOR` in the function `name`, one of
/// `SUBSTRINGS`?
pub(crate) fn has_substring_words(name: &Name, engine: Engine) -> bool {
    engine.is_mysql_family() || name.is("SUBSTRING") && engine != Sqlite
}

/// Does `engine` read the words between the arguments, or can they be
/// written another way there?
fn has_words(function: &Function, name: &str, engine: Engine) -> bool {
    let words = argument_words(function);
    if is_substring_by_words(function) {
        // `SUBSTRING(a FROM 'x.')`: a regular expression in PostgreSQL alone.
        let start = function.arguments.as_ref().map(|all| &all.list[1].value);
        let pattern = start
            .is_some_and(|start| matches!(start.kind, ExprKind::Literal(Literal::String { .. })));
        return !pattern || engine == Postgresql;
    }
    match (name, &words[..]) {
        ("TRIM", ["BOTH" | "LEADING" | "TRAILING" | "", "FROM"]) => engine != Sqlite,
        // `TRIM(LEADING FROM a)`.
        ("TRIM", ["BOTH FROM" | "LEADING FROM" | "TRAILING FROM"]) => {
            !matches!(engine, Sqlite | Clickhouse)
        }
        // `TRIM(BOTH a)`, `TRIM(BOTH a, 'x')`.
        ("TRIM", ["BOTH" | "LEADING" | "TRAILING"] | ["BOTH" | "LEADING" | "TRAILING", ""]) => {
            postgresql_like(engine)
        }
        // `TRIM(a, 'x')`.
        ("TRIM", ["", "", ..]) => !matches!(engine, MySql | MariaDb | Clickhouse),
        ("EXTRACT", ["", "FROM"]) | ("POSITION", ["", "IN"]) => engine != Sqlite,
        // `POSITION(a, 'x')`: ClickHouse alone, the arguments in the other
        // order.
        ("POSITION", ["", "", ..]) => engine == Clickhouse,
        ("SUBSTRING", ["", "FOR"]) => postgresql_like(engine),
        // DuckDB 1.4.4 reads it, 2.0.1 does not.
        ("SUBSTRING", ["", "FOR", "FROM"]) => engine == Postgresql,
        ("CHAR", [values @ .., "USING"]) => {
            engine.is_mysql_family() && values.iter().all(|word| word.is_empty())
        }
        ("CONVERT", ["", "USING"]) => engine.is_mysql_family(),
        _ => words.iter().all(|word| word.is_empty()),
    }
}

fn has_function(function: &Function, engine: Engine, text: &str) -> bool {
    let name = function.name.last().value.to_ascii_uppercase();
    let grouping = matches!(name.as_str(), "ROLLUP" | "CUBE" | "GROUPING SETS");
    // `CONVERT(a USING utf8mb4)`.
    let converts = name == "CONVERT" && argument_words(function) == ["", "USING"];
    // `NEXT VALUE FOR s`, `XMLELEMENT(NAME a)`.
    let own = OWN_SYNTAX.contains(&name.as_str()) && !converts
        || name.contains(' ') && !grouping
        || name.starts_with("XML");
    // `FILTER (a > 1)` of DuckDB.
    let filter = function.filter.as_ref().is_none_or(|filter| {
        follows(text, filter.span.start, "WHERE") && !engine.is_mysql_family()
    });
    let arguments = function.arguments.as_ref();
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
    let list = arguments.map_or(&[][..], |arguments| &arguments.list[..]);
    // The parts of a date that every engine names.
    let part = name != "EXTRACT"
        || list.first().is_none_or(|unit| {
            let unit = unit.value.span.of(text).to_ascii_uppercase();
            postgresql_like(engine) && unit != "TIME" || PARTS.contains(&unit.as_str())
        });
    let distinct = !engine.is_mysql_family()
        || !arguments.is_some_and(|arguments| arguments.distinct)
        || DISTINCT.contains(&name.as_str());
    // `LAG(a, 1, 0)`: MariaDB has no value by default.
    let default = engine != MariaDb || list.len() < 3 || !matches!(name.as_str(), "LAG" | "LEAD");
    // `COUNT(t.*)`.
    let stars = !matches!(engine, MySql | MariaDb | Sqlite)
        || list.iter().all(|argument| {
            !matches!(
                argument.value.kind,
                ExprKind::Wildcard {
                    qualifier: Some(_),
                    ..
                }
            )
        });
    let qualified = match engine {
        Sqlite => 1,
        MySql | MariaDb => 2,
        _ => usize::MAX,
    };
    !own && has_words(function, &name, engine)
        && part
        && stars
        && distinct
        && default
        && function.name.parts.len() <= qualified
        && filter
        && window
        && !sorted
        && (!grouping || matches!(engine, Postgresql | Duckdb))
        && (!named || matches!(engine, Postgresql | Duckdb))
        && (function.parameters.is_empty() || engine == Clickhouse)
        && (function.within_group.is_empty() || matches!(engine, Postgresql | Duckdb))
}
