//! Tables of a `FROM`: names, functions, subqueries, joins.

use super::Parser;
use super::features::Feature;
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::TokenKind;
use crate::tree::{
    Alias, Body, Expr, Extra, Join, JoinConstraint, JoinKind, Query, Table, TableKind,
};

/// Words after a table that are no name for it, even when not reserved.
const NOT_AN_ALIAS: &[&str] = &[
    "ON",
    "USING",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "OUTER",
    "CROSS",
    "NATURAL",
    "STRAIGHT_JOIN",
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "MINUS",
    "WINDOW",
    "QUALIFY",
    "SET",
    "FOR",
    "LOCK",
    "INTO",
    "SELECT",
    "VALUES",
    "PARTITION",
    "FORCE",
    "IGNORE",
    "TABLESAMPLE",
    "WITH",
    "WHEN",
    "RETURNING",
    "DEFAULT",
    "AS",
    "PROCEDURE",
    "OVERRIDING",
];

/// The same, in ClickHouse, which reserves nothing.
const CLICKHOUSE_WORDS: &[&str] = &[
    "PREWHERE",
    "SAMPLE",
    "FINAL",
    "ARRAY",
    "GLOBAL",
    "ASOF",
    "ANY",
    "ALL",
    "SEMI",
    "ANTI",
    "SETTINGS",
    "FORMAT",
    "PASTE",
    "PARALLEL",
    "INTERPOLATE",
    "LOCAL",
];

/// The same, in DuckDB and SQLite.
const DUCKDB_WORDS: &[&str] = &[
    "ASOF",
    "SEMI",
    "ANTI",
    "POSITIONAL",
    "PIVOT",
    "UNPIVOT",
    "AT",
];

/// Words of a join before `JOIN`.
const JOIN_WORDS: &[&str] = &[
    "NATURAL",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "OUTER",
    "CROSS",
    "GLOBAL",
    "LOCAL",
    "ANY",
    "ALL",
    "ASOF",
    "SEMI",
    "ANTI",
    "PASTE",
    "POSITIONAL",
    "ARRAY",
];

impl Parser<'_> {
    /// Table with those joined to it.
    ///
    /// Joins go from left to right, but one whose condition comes after
    /// those of the next ones: `a JOIN b JOIN c ON x ON y` joins `a` to
    /// `b JOIN c`.
    pub(super) fn table(&mut self) -> Table {
        let table = self.one_table();
        self.joins(table)
    }

    /// The tables joined to `table`.
    pub(super) fn joins(&mut self, table: Table) -> Table {
        let mut table = table;
        // Joins that still wait for a condition, with what is on their left.
        let mut waiting: Vec<(Table, Operator)> = Vec::new();
        while let Some(count) = self.join_words() {
            if !self.grow() {
                break;
            }
            let operator = self.join_operator(count);
            let right = if operator.kind == JoinKind::Array {
                self.arrays()
            } else {
                self.one_table()
            };
            let conditional = !operator.natural
                && operator.kind != JoinKind::Array
                && (operator.kind != JoinKind::Cross || self.engine.is_mysql_family());
            if !conditional {
                table = joined(table, operator, right, None);
                continue;
            }
            waiting.push((std::mem::replace(&mut table, right), operator));
            let mut constraints = Vec::new();
            while constraints.len() < waiting.len()
                && let Some(constraint) = self.join_constraint()
            {
                constraints.push(constraint);
            }
            if constraints.is_empty() {
                continue;
            }
            let nested = waiting.split_off(waiting.len() - constraints.len());
            let mut nested = nested.into_iter();
            if let Some((left, operator)) = nested.next() {
                let left = without_conditions(std::mem::take(&mut waiting), left);
                let mut joins = vec![(left, operator)];
                joins.extend(nested);
                for ((left, operator), constraint) in joins.into_iter().rev().zip(constraints) {
                    table = joined(left, operator, table, Some(constraint));
                }
            }
        }
        without_conditions(waiting, table)
    }

    fn one_table(&mut self) -> Table {
        self.nested(Self::table_primary)
            .unwrap_or_else(|| self.missing_table())
    }

    fn missing_table(&self) -> Table {
        Table {
            span: self.after_last(),
            kind: TableKind::Missing,
            alias: None,
            extras: Vec::new(),
        }
    }

    /// How many words the join at the next token has, `None` without one.
    pub(super) fn join_words(&self) -> Option<usize> {
        if self.engine.is_mysql_family() && self.is_word(0, "STRAIGHT_JOIN") {
            return Some(1);
        }
        let mut count = 0;
        while self.is_any(count, JOIN_WORDS) {
            count += 1;
        }
        self.is_word(count, "JOIN").then_some(count + 1)
    }

    /// Operator of a join, of `count` words.
    fn join_operator(&mut self, count: usize) -> Operator {
        let at = self.here();
        let words = (0..count)
            .map(|n| self.text(n).to_ascii_uppercase())
            .collect::<Vec<_>>();
        self.pass(count);
        let has = |word: &str| words.iter().any(|found| found == word);
        let kind = if has("ARRAY") {
            JoinKind::Array
        } else if ["ASOF", "SEMI", "ANTI", "PASTE", "POSITIONAL"]
            .iter()
            .any(|word| has(word))
        {
            JoinKind::Other
        } else if has("LEFT") {
            JoinKind::Left
        } else if has("RIGHT") {
            JoinKind::Right
        } else if has("FULL") {
            JoinKind::Full
        } else if has("CROSS") {
            JoinKind::Cross
        } else {
            JoinKind::Inner
        };
        if matches!(kind, JoinKind::Right | JoinKind::Full) {
            self.uses(Feature::RightFullJoin, at);
        }
        Operator {
            kind,
            natural: has("NATURAL"),
            words: words.join(" "),
        }
    }

    /// `ON a = b`, `USING (a)`.
    fn join_constraint(&mut self) -> Option<JoinConstraint> {
        if self.accept("ON") {
            return Some(JoinConstraint::On(self.expression()));
        }
        if !self.is_word(0, "USING") || self.is_word(1, "SAMPLE") {
            return None;
        }
        self.pass(1);
        // ClickHouse takes them without parentheses.
        let names = if self.is_symbol(0, "(") {
            self.ident_list()
        } else {
            self.list(Self::expect_ident)
        };
        // PostgreSQL names the columns joined: `USING (a) AS j`.
        if self.engine == Engine::Postgresql && self.accept("AS") {
            self.expect_ident();
        }
        Some(JoinConstraint::Using(names))
    }

    /// Arrays of an `ARRAY JOIN`: `arr AS x, f(arr) AS y`.
    fn arrays(&mut self) -> Table {
        let start = self.at;
        let arrays = self.list(Self::named_expression);
        Table {
            span: self.span_from(start),
            kind: TableKind::Functions(arrays),
            alias: None,
            extras: Vec::new(),
        }
    }

    /// One table, with its name in the query and its options.
    pub(super) fn table_primary(&mut self) -> Table {
        let start = self.at;
        let mut extras = Vec::new();
        let lateral = self.here();
        let is_lateral =
            self.is_word(0, "LATERAL") && !self.is_word(1, "VIEW") && self.accept("LATERAL");
        if is_lateral {
            self.uses(Feature::Lateral, lateral);
        }
        // DuckDB: `b: book`.
        let mut alias = None;
        if self.engine == Engine::Duckdb
            && matches!(self.kind(0), Some(TokenKind::Word | TokenKind::QuotedName))
            && self.is_symbol(1, ":")
        {
            alias = Some(Alias {
                name: self.any_ident(),
                columns: Vec::new(),
            });
            self.pass(1);
        }
        let kind = self.table_kind(is_lateral, &mut extras);
        if matches!(kind, TableKind::Missing) {
            self.error(ErrorCode::ExpectedTable);
        } else {
            self.table_options(&mut extras, true);
            alias = alias.or_else(|| self.table_alias());
            self.table_options(&mut extras, false);
        }
        Table {
            span: self.span_from(start),
            kind,
            alias,
            extras,
        }
    }

    fn table_kind(&mut self, lateral: bool, extras: &mut Vec<Extra>) -> TableKind {
        if self.is_symbol(0, "(") {
            return self.table_parenthesis(lateral);
        }
        let start = self.at;
        if self.engine == Engine::Duckdb && matches!(self.kind(0), Some(TokenKind::String(_))) {
            let file = self.string_value(0);
            self.pass(1);
            return TableKind::File(file);
        }
        if self.are_words(0, "ROWS FROM") && self.is_symbol(2, "(") {
            self.pass(2);
            let functions = self.parenthesized(|parser| {
                let function = parser.expression();
                if parser.accept("AS") {
                    parser.column_definitions();
                }
                function
            });
            return TableKind::Functions(functions);
        }
        // DuckDB: a `VALUES` without parentheses.
        if self.engine == Engine::Duckdb && self.is_word(0, "VALUES") {
            return TableKind::Query {
                lateral,
                query: Box::new(self.query()),
            };
        }
        // A parameter that names a table: `{t:Identifier}` (ClickHouse).
        if self.engine == Engine::Clickhouse && self.is_symbol(0, "{") {
            return TableKind::Functions(vec![self.operand()]);
        }
        if self.engine == Engine::Postgresql && self.is_word(0, "ONLY") {
            self.pass(1);
            extras.push(self.extra(start, "ONLY", |_| Vec::new()));
            if self.accept_symbol("(") {
                let name = self.name();
                self.close(")");
                return name.map_or(TableKind::Missing, TableKind::Name);
            }
        }
        let start = self.at;
        let calls = self.is_symbol(1, "(");
        let first = if calls {
            if self.is_any(0, NOT_AN_ALIAS) && !self.is_any(0, &["VALUES", "LEFT", "RIGHT"]) {
                None
            } else {
                self.any_ident()
            }
        } else {
            // `FROM DUAL`, reserved, names a table all the same.
            // `FROM user` calls a function in PostgreSQL.
            self.ident().or_else(|| {
                let function = self.engine.is_postgresql_family() && self.is_bare_function();
                (function || self.engine.is_mysql_family() && self.is_word(0, "DUAL"))
                    .then(|| self.any_ident())
                    .flatten()
            })
        };
        let Some(first) = first else {
            return TableKind::Missing;
        };
        let name = self.name_after(start, first);
        if self.is_symbol(0, "(") {
            let kind = self.call(name);
            return TableKind::Functions(vec![Expr {
                span: self.span_from(start),
                kind,
            }]);
        }
        TableKind::Name(name)
    }

    /// `(SELECT ...)`, `(a JOIN b)`, `(a, b)`.
    fn table_parenthesis(&mut self, lateral: bool) -> TableKind {
        // `(DESCRIBE t)`, `(EXPLAIN SELECT 1)`: the rows of a command.
        if matches!(self.engine, Engine::Duckdb | Engine::Clickhouse)
            && self.is_any(1, &["DESCRIBE", "DESC", "SHOW", "SUMMARIZE", "EXPLAIN"])
            && !self.is_any(2, &["AS", "JOIN"])
            && matches!(self.kind(2), Some(TokenKind::Word | TokenKind::QuotedName))
        {
            self.pass(1);
            let start = self.at;
            let statement = self.statement();
            let query = Query {
                span: self.span_from(start),
                with: None,
                body: Body::Command(Box::new(statement)),
                order_by: Vec::new(),
                limit: None,
                extras: Vec::new(),
            };
            self.close(")");
            return TableKind::Query {
                lateral,
                query: Box::new(query),
            };
        }
        if self.parenthesis_opens_query(0) {
            // `((SELECT 1) AS a JOIN b)`: a query, or a table that starts
            // with one.
            let (at, errors, issues) = (self.at, self.errors.len(), self.issues.len());
            let ambiguous = self.is_symbol(1, "(");
            self.pass(1);
            let query = self.query();
            if !ambiguous || self.is_symbol(0, ")") {
                self.close(")");
                return TableKind::Query {
                    lateral,
                    query: Box::new(query),
                };
            }
            self.at = at;
            self.errors.truncate(errors);
            self.issues.truncate(issues);
        }
        let mut tables = self.parenthesized(Self::table);
        if tables.len() == 1 {
            TableKind::Nested(Box::new(tables.remove(0)))
        } else {
            TableKind::List(tables)
        }
    }

    /// `AS b`, `b`, `AS b (c, d)`, `AS (a int)`.
    pub(super) fn table_alias(&mut self) -> Option<Alias> {
        let name = if self.accept("AS") {
            if self.is_symbol(0, "(") {
                None
            } else {
                let name = self.alias_ident();
                if name.is_none() {
                    self.error(ErrorCode::ExpectedName);
                }
                name
            }
        } else {
            // SQLite: `FROM t 'y'`.
            if self.engine == Engine::Sqlite && matches!(self.kind(0), Some(TokenKind::String(_))) {
                return self.alias_ident().map(|name| Alias {
                    name: Some(name),
                    columns: Vec::new(),
                });
            }
            let known = self.is_any(0, NOT_AN_ALIAS)
                || self.engine.is_mysql_family() && self.is_word(0, "USE")
                || self.engine == Engine::Clickhouse && self.is_any(0, CLICKHOUSE_WORDS)
                || self.engine == Engine::Duckdb && self.is_any(0, DUCKDB_WORDS)
                || self.engine == Engine::Sqlite && self.is_word(0, "INDEXED");
            if known {
                return None;
            }
            Some(self.ident()?)
        };
        let columns = if self.is_symbol(0, "(") {
            self.column_definitions()
        } else {
            Vec::new()
        };
        Some(Alias { name, columns })
    }

    /// `(a, b)`, `(a int, b text)`: names, with a type or not.
    fn column_definitions(&mut self) -> Vec<crate::tree::Ident> {
        self.parenthesized(|parser| {
            let name = parser.expect_ident();
            if !parser.is_symbol(0, ",") && !parser.is_symbol(0, ")") {
                parser.data_type();
            }
            name
        })
    }

    /// Options of a table, before its alias or after it.
    fn table_options(&mut self, extras: &mut Vec<Extra>, before: bool) {
        loop {
            let Some(extra) = self.table_option(before) else {
                return;
            };
            extras.push(extra);
        }
    }

    fn table_option(&mut self, before: bool) -> Option<Extra> {
        let start = self.at;
        match self.engine {
            Engine::MySql | Engine::MariaDb => {
                if self.is_word(0, "PARTITION") && self.is_symbol(1, "(") {
                    self.pass(1);
                    return Some(self.extra(start, "PARTITION", Self::expression_list));
                }
                if self.engine == Engine::MariaDb && self.accept("FOR SYSTEM_TIME") {
                    return Some(self.extra(start, "FOR SYSTEM_TIME", Self::system_time));
                }
                let at = self.here();
                if self.engine == Engine::MySql && self.accept("TABLESAMPLE") {
                    self.uses(Feature::TableSample, at);
                    return Some(self.extra(start, "TABLESAMPLE", |parser| {
                        parser.accept_any(&["SYSTEM", "BERNOULLI"]);
                        parser.expression_list()
                    }));
                }
                if self.is_any(0, &["USE", "FORCE", "IGNORE"]) && self.is_any(1, &["INDEX", "KEY"])
                {
                    self.pass(2);
                    return Some(self.extra(start, "INDEX", |parser| {
                        parser.accept_any(&["FOR JOIN", "FOR ORDER BY", "FOR GROUP BY"]);
                        parser.parenthesized(|parser| {
                            if parser.accept("PRIMARY") {
                                super::missing(parser.after_last())
                            } else {
                                parser.expression()
                            }
                        })
                    }));
                }
            }
            Engine::Postgresql => {
                if before && self.accept_symbol("*") {
                    return Some(self.extra(start, "*", |_| Vec::new()));
                }
                if let Some(extra) = self.extra_words(&["WITH ORDINALITY"]) {
                    return Some(extra);
                }
                if self.accept("TABLESAMPLE") {
                    return Some(self.extra(start, "TABLESAMPLE", |parser| {
                        let mut exprs = vec![parser.expression()];
                        if parser.accept("REPEATABLE") {
                            exprs.extend(parser.expression_list());
                        }
                        exprs
                    }));
                }
            }
            Engine::Sqlite => {
                if self.accept("INDEXED BY") {
                    return Some(self.extra(start, "INDEXED BY", |parser| {
                        parser.expect_ident();
                        Vec::new()
                    }));
                }
                return self.extra_words(&["NOT INDEXED"]);
            }
            Engine::Duckdb => {
                if let Some(extra) = self.extra_words(&["WITH ORDINALITY"]) {
                    return Some(extra);
                }
                if self.accept("TABLESAMPLE") {
                    return Some(self.extra(start, "TABLESAMPLE", Self::sample));
                }
                if self.is_word(0, "AT") && self.is_symbol(1, "(") {
                    self.pass(1);
                    return Some(self.extra(start, "AT", |parser| {
                        parser.skip_parentheses();
                        Vec::new()
                    }));
                }
                if self.is_any(0, &["PIVOT", "UNPIVOT"]) {
                    let name = self.accept_any(&["PIVOT", "UNPIVOT"])?;
                    return Some(self.extra(start, name, |parser| {
                        parser.accept_any(&["INCLUDE NULLS", "EXCLUDE NULLS"]);
                        parser.skip_parentheses();
                        Vec::new()
                    }));
                }
            }
            Engine::Clickhouse => {
                if let Some(extra) = self.extra_words(&["FINAL"]) {
                    return Some(extra);
                }
                if self.accept("SAMPLE") {
                    return Some(self.extra(start, "SAMPLE", |parser| {
                        let mut exprs = vec![parser.expression()];
                        if parser.accept("OFFSET") {
                            exprs.push(parser.expression());
                        }
                        exprs
                    }));
                }
            }
        }
        None
    }

    /// Period after `FOR SYSTEM_TIME` (MariaDB).
    fn system_time(&mut self) -> Vec<Expr> {
        if self.accept("ALL") {
            return Vec::new();
        }
        let moment = |parser: &mut Self| {
            parser.accept("TRANSACTION");
            parser.expression_from(super::precedence::POSITION)
        };
        if self.accept("AS OF") {
            return vec![moment(self)];
        }
        let end = if self.accept("BETWEEN") {
            "AND"
        } else {
            self.expect("FROM");
            "TO"
        };
        let from = moment(self);
        self.expect(end);
        vec![from, moment(self)]
    }
}

/// Operator of a join.
struct Operator {
    kind: JoinKind,
    natural: bool,
    /// As it is written, in capitals.
    words: String,
}

/// `left` joined to `right`.
fn joined(
    left: Table,
    operator: Operator,
    right: Table,
    constraint: Option<JoinConstraint>,
) -> Table {
    let end = match &constraint {
        Some(JoinConstraint::On(condition)) => condition.span,
        Some(JoinConstraint::Using(names)) => names.last().map_or(right.span, |name| name.span),
        None => right.span,
    };
    Table {
        span: left.span.to(right.span).to(end),
        kind: TableKind::Join(Box::new(Join {
            left,
            right,
            kind: operator.kind,
            natural: operator.natural,
            words: operator.words,
            constraint,
        })),
        alias: None,
        extras: Vec::new(),
    }
}

/// Joins `waiting`, from left to right, then `last`.
fn without_conditions(waiting: Vec<(Table, Operator)>, last: Table) -> Table {
    let mut waiting = waiting.into_iter();
    let Some((mut table, mut operator)) = waiting.next() else {
        return last;
    };
    for (right, next) in waiting {
        table = joined(table, operator, right, None);
        operator = next;
    }
    joined(table, operator, last, None)
}
