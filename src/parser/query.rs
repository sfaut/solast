//! Queries: `WITH`, `SELECT`, set operations, `ORDER BY`, `LIMIT` and what
//! each engine adds at the end.

use super::features::Feature;
use super::precedence::POSTFIX;
use super::{Parser, WordRole};
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::TokenKind;
use crate::tree::{
    Body, Cte, CteBody, Expr, ExprKind, Extra, Limit, LimitForm, Literal, NamedWindow, Query,
    Select, SelectItem, SetOperator, Table, TableKind, With,
};

/// Options between `SELECT` and its columns in MySQL and MariaDB.
const SELECT_OPTIONS: &[&str] = &[
    "HIGH_PRIORITY",
    "STRAIGHT_JOIN",
    "SQL_SMALL_RESULT",
    "SQL_BIG_RESULT",
    "SQL_BUFFER_RESULT",
    "SQL_NO_CACHE",
    "SQL_CACHE",
    "SQL_CALC_FOUND_ROWS",
    "DISTINCTROW",
];

/// Statements of DuckDB that give rows and take an `ORDER BY` and a `LIMIT`.
const PIVOTS: &[&str] = &["PIVOT", "UNPIVOT", "PIVOT_WIDER", "PIVOT_LONGER"];

/// Words that open a clause after the columns of a `SELECT`: a name without
/// `AS` is none of them, and an error resumes at the next one.
pub(super) const CLAUSES: &[&str] = &[
    "FROM",
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "WINDOW",
    "QUALIFY",
    "FETCH",
    "OFFSET",
    "FOR",
    "INTO",
    "PREWHERE",
    "SETTINGS",
    "FORMAT",
];

/// Words that open a clause of ClickHouse, and name a column where a value is
/// asked for.
pub(super) const CLICKHOUSE_NAMES: &[&str] =
    &["LIMIT", "OFFSET", "FETCH", "SAMPLE", "SETTINGS", "FORMAT"];

impl Parser<'_> {
    /// Does a query start at the next token?
    pub(super) fn starts_query(&self) -> bool {
        self.starts_query_at(0)
    }

    pub(super) fn starts_query_at(&self, n: usize) -> bool {
        if self.is_symbol(n, "(") {
            return self.parenthesis_opens_query(n);
        }
        let from_first = matches!(self.engine, Engine::DuckDb | Engine::ClickHouse);
        // `VALUES(a)` of `ON DUPLICATE KEY UPDATE` is a function, but no
        // expression starts where a query is asked for.
        self.is_any(n, &["SELECT", "WITH", "VALUES"])
            || from_first && self.is_word(n, "FROM")
            || self.engine == Engine::DuckDb && self.is_any(n, PIVOTS)
            || self.engine != Engine::ClickHouse
                && self.engine != Engine::Sqlite
                && self.is_word(n, "TABLE")
                && matches!(
                    self.kind(n + 1),
                    Some(TokenKind::Word | TokenKind::QuotedName)
                )
    }

    /// Is the `n`th token a parenthesis that opens a query? `((SELECT 1))`
    /// does; `((SELECT 1), 2)`, `((SELECT 1) + 1)` and
    /// `((SELECT 1) AS a JOIN b)` start with one, and are none.
    pub(super) fn parenthesis_opens_query(&self, n: usize) -> bool {
        let opened = (n..).take_while(|&n| self.is_symbol(n, "(")).count();
        if opened == 0 || !self.starts_query_at(n + opened) {
            return false;
        }
        // Each inner parenthesis holds the whole query of the outer one, or
        // the start of one: `(SELECT 1) UNION SELECT 2`.
        let mut depth = opened;
        let mut n = n + opened;
        let mut left = opened;
        while left > 1 && self.kind(n).is_some() {
            if self.is_symbol(n, "(") {
                depth += 1;
            } else if self.is_symbol(n, ")") {
                depth -= 1;
                if depth < left {
                    left = depth;
                    if !self.ends_operand(n + 1) {
                        return false;
                    }
                }
            }
            n += 1;
        }
        true
    }

    /// May the `n`th token follow a query in parentheses, inside a query?
    fn ends_operand(&self, n: usize) -> bool {
        self.kind(n).is_none()
            || self.is_any(n, CLAUSES)
            || self.is_word(n, "MINUS")
            || self.is_symbol(n, ")")
            || self.is_symbol(n, ";")
            || self.is_symbol(n, "|>")
    }

    /// `(SELECT ...)`, without its parentheses.
    pub(super) fn parenthesized_query(&mut self) -> Query {
        self.expect_symbol("(");
        let query = self.query();
        self.close(")");
        query
    }

    /// Query at the next token.
    pub(super) fn query(&mut self) -> Query {
        let start = self.at;
        self.nested(Self::query_inside).unwrap_or(Query {
            span: self.span_from(start),
            with: None,
            body: Body::Missing,
            order_by: Vec::new(),
            limit: None,
            extras: Vec::new(),
        })
    }

    fn query_inside(&mut self) -> Query {
        let start = self.at;
        let with = self.with();
        self.query_with(start, with)
    }

    /// Query whose `WITH`, at the token `start`, is read.
    pub(super) fn query_with(&mut self, start: usize, with: Option<With>) -> Query {
        let body = self.at;
        let mut query = self.set_operation(0);
        // The end of a query belongs to the whole of a set operation; that
        // of ClickHouse to its last `SELECT`, already read.
        self.query_end(&mut query);
        query.span = self.span_from(body);
        query = self.steps(query);
        if with.is_some() {
            query.with = with;
        }
        query.span = self.span_from(start);
        if !self.errors.is_empty() {
            self.resume(&mut query);
        }
        query
    }

    /// `query |> WHERE a > 1 |> LIMIT 5` (ClickHouse): each step reads the
    /// rows of the query before it, as `SELECT ... FROM (query)` does.
    fn steps(&mut self, mut query: Query) -> Query {
        while self.engine == Engine::ClickHouse && self.is_symbol(0, "|>") {
            if !self.grow() {
                break;
            }
            let at = self.at;
            self.uses(Feature::Pipe, self.here());
            self.pass(1);
            let mark = self.extra(at, "|>", |_| Vec::new());
            let first = query.span;
            query = self.step(query);
            query.span = first.to(self.span_from(at));
            query.extras.push(mark);
        }
        query
    }

    fn step(&mut self, before: Query) -> Query {
        if let Some((operator, words)) = self.set_operator() {
            self.pass(words);
            let all = self
                .accept_any(&["ALL", "DISTINCT"])
                .map(|word| word == "ALL");
            let mut operands = vec![before];
            operands.extend(self.list(Self::set_operand));
            return bare(Body::Set {
                operator,
                all,
                by_name: false,
                operands,
            });
        }
        let mut table = Table {
            span: before.span,
            kind: TableKind::Query {
                lateral: false,
                query: Box::new(before),
            },
            alias: None,
            extras: Vec::new(),
        };
        let mut select = Select::default();
        let mut sorted = false;
        if self.accept("SELECT") {
            self.select_options(&mut select);
            select.items = self.select_items();
        } else if self.accept("EXTEND") {
            select.items = self.select_items();
        } else if self.accept("AGGREGATE") {
            if !self.is_word(0, "GROUP") {
                select.items = self.select_items();
            }
            if self.accept("GROUP BY") {
                self.group_by(&mut select);
            }
        } else if self.accept("WHERE") {
            select.filter = Some(self.expression());
        } else if self.is_word(0, "SET") || self.is_word(0, "DROP") {
            let start = self.at;
            let extra = if self.accept("SET") {
                self.extra(start, "SET", |parser| {
                    let assignments = parser.list(Self::assignment);
                    assignments
                        .into_iter()
                        .flat_map(|assignment| [assignment.target, assignment.value])
                        .collect()
                })
            } else {
                self.pass(1);
                self.extra(start, "DROP", |parser| {
                    parser.list(|parser| parser.expression_from(POSTFIX))
                })
            };
            select.extras.push(extra);
        } else if self.accept("DISTINCT") {
            select.distinct = true;
        } else if self.accept("AS") {
            table.alias = Some(crate::tree::Alias {
                name: Some(self.expect_ident()),
                columns: Vec::new(),
            });
        } else if self.is_word(0, "ORDER") || self.is_any(0, &["LIMIT", "OFFSET"]) {
            sorted = true;
        } else if self.join_words().is_some() {
            table = self.joins(table);
        } else {
            self.expected("SELECT");
        }
        select.from = vec![table];
        let mut query = bare(Body::Select(Box::new(select)));
        if sorted {
            self.query_end(&mut query);
        }
        while let Some(extra) = self.end_clause() {
            query.extras.push(extra);
        }
        query
    }

    /// After an error, goes on at the next clause, so that the tree has the
    /// tables written after it.
    fn resume(&mut self, query: &mut Query) {
        // A `)` closes the parenthesis of a subquery; elsewhere, it is in
        // excess.
        while !self.at_end() && (self.depth <= 2 || !self.is_symbol(0, ")")) {
            let at = self.at;
            self.skip_until(|parser| parser.is_any(0, CLAUSES));
            if let Body::Select(select) = &mut query.body {
                self.select_clauses(select);
            }
            self.query_end(query);
            if self.at == at {
                self.at += 1;
            }
        }
    }

    /// `WITH a AS (...)`.
    pub(super) fn with(&mut self) -> Option<With> {
        let start = self.at;
        let span = self.here();
        if !self.accept("WITH") {
            return None;
        }
        self.uses(Feature::With, span);
        let recursive = self.accept("RECURSIVE");
        let ctes = self.list(Self::cte);
        Some(With {
            span: self.span_from(start),
            recursive,
            ctes,
        })
    }

    fn cte(&mut self) -> Cte {
        let start = self.at;
        // ClickHouse: `WITH 1 AS x`, a value then its name.
        if self.engine == Engine::ClickHouse && !self.names_cte() {
            let expr = self.expression();
            self.expect("AS");
            let name = self.expect_ident();
            return Cte {
                span: self.span_from(start),
                name,
                columns: Vec::new(),
                body: CteBody::Expr(Box::new(expr)),
                extras: Vec::new(),
            };
        }
        let name = self.expect_ident();
        let columns = if self.is_symbol(0, "(") {
            self.ident_list()
        } else {
            Vec::new()
        };
        let mut extras = Vec::new();
        let key = self.at;
        if self.engine == Engine::DuckDb && self.accept("USING KEY") {
            extras.push(self.extra(key, "USING KEY", Self::expression_list));
        }
        self.expect("AS");
        let materialized = self.extra_words(&["MATERIALIZED", "NOT MATERIALIZED"]);
        if let Some(extra) = materialized {
            self.uses(Feature::Materialized, extra.span);
            extras.push(extra);
        }
        self.expect_symbol("(");
        let statement = self.statement();
        self.close(")");
        for (words, name) in [
            ("SEARCH DEPTH FIRST BY", "SEARCH"),
            ("SEARCH BREADTH FIRST BY", "SEARCH"),
            ("CYCLE", "CYCLE"),
        ] {
            let start = self.at;
            if self.accept(words) {
                extras.push(self.extra(start, name, |parser| {
                    let exprs = parser.list(|parser| parser.expression_from(POSTFIX));
                    // `SET o`, `RESTRICT`, `SET c TO 1 DEFAULT 0 USING p`.
                    if parser.accept("SET") {
                        parser.expect_ident();
                        if parser.accept("TO") {
                            parser.expression();
                            parser.expect("DEFAULT");
                            parser.expression();
                        }
                        if parser.accept("USING") {
                            parser.expect_ident();
                        }
                    }
                    parser.accept("RESTRICT");
                    exprs
                }));
            }
        }
        Cte {
            span: self.span_from(start),
            name,
            columns,
            body: CteBody::Statement(Box::new(statement)),
            extras,
        }
    }

    /// Does a common table expression start here: `a AS (SELECT`, `a (b) AS`?
    fn names_cte(&self) -> bool {
        let is_name = matches!(self.kind(0), Some(TokenKind::Word | TokenKind::QuotedName));
        if !is_name {
            return false;
        }
        if self.is_word(1, "AS") {
            return self.is_symbol(2, "(");
        }
        // `a (b, c) AS (`.
        let mut n = 1;
        if !self.is_symbol(n, "(") {
            return false;
        }
        while !self.is_symbol(n, ")") && self.kind(n).is_some() {
            n += 1;
        }
        self.is_word(n + 1, "AS") && self.is_symbol(n + 2, "(")
    }

    // Set operations.

    /// Queries joined by operators that bind at least as tight as `level`.
    fn set_operation(&mut self, level: u8) -> Query {
        let start = self.at;
        let mut left = self.set_operand();
        while let Some((operator, tokens)) = self.set_operator() {
            // `INTERSECT` binds tighter, but in SQLite.
            let binds =
                u8::from(operator == SetOperator::Intersect && self.engine != Engine::Sqlite);
            if binds < level {
                break;
            }
            let at = self.here();
            self.pass(tokens);
            if operator != SetOperator::Union {
                self.uses(Feature::IntersectExcept, at);
            }
            let all = if self.accept("ALL") {
                Some(true)
            } else {
                self.accept("DISTINCT").then_some(false)
            };
            let by_name = self.accept("BY NAME");
            let right = self.set_operation(binds + 1);
            left = self.join_sets(left, right, (operator, all, by_name));
            left.span = self.span_from(start);
        }
        left
    }

    /// Joins two operands; the same operator goes on in the same node.
    fn join_sets(
        &mut self,
        left: Query,
        right: Query,
        (operator, all, by_name): (SetOperator, Option<bool>, bool),
    ) -> Query {
        let operands = match left.body {
            Body::Set {
                operator: same,
                all: same_all,
                by_name: same_by_name,
                mut operands,
            } if (same, same_all, same_by_name) == (operator, all, by_name) => {
                operands.push(right);
                operands
            }
            _ => {
                self.grow();
                vec![left, right]
            }
        };
        bare(Body::Set {
            operator,
            all,
            by_name,
            operands,
        })
    }

    fn set_operator(&self) -> Option<(SetOperator, usize)> {
        if self.is_word(0, "UNION") {
            Some((SetOperator::Union, 1))
        } else if self.is_word(0, "INTERSECT") {
            Some((SetOperator::Intersect, 1))
        } else if self.is_word(0, "EXCEPT")
            || self.is_word(0, "MINUS") && self.engine == Engine::MariaDb
        {
            Some((SetOperator::Except, 1))
        } else {
            None
        }
    }

    /// `SELECT ...`, `VALUES ...`, `TABLE t`, `(...)`.
    fn set_operand(&mut self) -> Query {
        let start = self.at;
        let body = if self.is_symbol(0, "(") {
            Body::Nested(Box::new(self.parenthesized_query()))
        } else if self.is_word(0, "SELECT") || self.is_word(0, "FROM") {
            Body::Select(Box::new(self.select()))
        } else if self.accept("VALUES") {
            self.values()
        } else if self.is_word(0, "TABLE") {
            let span = self.here();
            self.pass(1);
            self.uses(Feature::TableStatement, span);
            self.accept("ONLY");
            match self.name() {
                Some(name) => {
                    self.accept_symbol("*");
                    Body::Table(name)
                }
                None => {
                    self.error(ErrorCode::ExpectedName);
                    Body::Missing
                }
            }
        } else if self.is_word(0, "WITH") {
            Body::Nested(Box::new(self.query()))
        } else if self.engine == Engine::DuckDb && self.is_any(0, PIVOTS) {
            Body::Select(Box::new(self.pivot()))
        } else {
            self.error(ErrorCode::ExpectedQuery);
            Body::Missing
        };
        let mut query = bare(body);
        if self.engine == Engine::ClickHouse {
            self.query_end(&mut query);
        }
        query.span = self.span_from(start);
        query
    }

    /// Rows of a `VALUES`.
    pub(super) fn values(&mut self) -> Body {
        let mut row = false;
        let rows = self.list(|parser| {
            let span = parser.here();
            if parser.accept("ROW") {
                row = true;
                parser.uses(Feature::ValuesRow, span);
            }
            parser.expression_list()
        });
        Body::Values { row, rows }
    }

    // SELECT.

    fn select(&mut self) -> Select {
        let start = self.at;
        let mut select = Select::default();
        if self.accept("SELECT") {
            self.select_options(&mut select);
            // PostgreSQL takes a `SELECT` without columns.
            let empty = self.engine == Engine::PostgreSql
                && (self.at_end() || self.is_symbol(0, ")") || self.is_any(0, CLAUSES));
            if !empty {
                select.items = self.select_items();
            }
        }
        self.select_clauses(&mut select);
        select.span = self.span_from(start);
        select
    }

    /// `PIVOT t ON a USING sum(b) GROUP BY c`, `UNPIVOT t ON a, b INTO NAME n
    /// VALUE v` (DuckDB): a `FROM t` whose columns the server works out.
    fn pivot(&mut self) -> Select {
        let start = self.at;
        let name = if self.accept_any(&["PIVOT_WIDER", "PIVOT"]).is_some() {
            "PIVOT"
        } else {
            self.pass(1);
            "UNPIVOT"
        };
        let mut select = Select {
            from: vec![self.table()],
            ..Select::default()
        };
        let clauses = self.at;
        let extra = self.extra(clauses, name, |parser| {
            parser.skip_until(|parser| {
                parser.is_any(0, &["ORDER", "LIMIT", "UNION", "EXCEPT", "INTERSECT"])
                    || parser.is_symbol(0, ";")
            });
            Vec::new()
        });
        select.extras.push(extra);
        select.span = self.span_from(start);
        select
    }

    fn select_options(&mut self, select: &mut Select) {
        let start = self.at;
        let mut choices = 0;
        loop {
            // `ALL DISTINCT`: MySQL takes both.
            if choices == 2 {
                select
                    .extras
                    .push(self.extra(start, "ALL DISTINCT", |_| Vec::new()));
            }
            if self.accept("DISTINCT") {
                choices += 1;
                select.distinct = true;
                if self.accept("ON") {
                    select.distinct_on = self.expression_list();
                }
            } else if self.engine.is_mysql_family()
                && let Some(extra) = self.extra_words(SELECT_OPTIONS)
            {
                select.distinct |= extra.name == "DISTINCTROW";
                select.extras.push(extra);
            } else if self.engine == Engine::ClickHouse
                && self.is_word(0, "TOP")
                && (self.kind(1) == Some(TokenKind::Number) || self.is_symbol(1, "("))
            {
                let start = self.at;
                self.pass(1);
                let extra = self.extra(start, "TOP", |parser| vec![parser.operand()]);
                select.extras.push(extra);
                self.accept("WITH TIES");
            } else if !self.is_symbol(1, ".") && !self.is_symbol(1, "(") && self.accept("ALL") {
                // The default.
                choices += 1;
            } else {
                return;
            }
        }
    }

    pub(super) fn select_items(&mut self) -> Vec<SelectItem> {
        let mut items = vec![self.select_item()];
        while self.accept_symbol(",") {
            // A comma may end the list.
            if matches!(self.engine, Engine::DuckDb | Engine::ClickHouse)
                && (self.at_end()
                    || self.is_symbol(0, ")")
                    || self.is_any(0, CLAUSES) && !self.names_value())
            {
                break;
            }
            items.push(self.select_item());
        }
        items
    }

    fn select_item(&mut self) -> SelectItem {
        let start = self.at;
        // DuckDB: `total: a + b`.
        if self.engine == Engine::DuckDb
            && matches!(self.kind(0), Some(TokenKind::Word | TokenKind::QuotedName))
            && self.is_symbol(1, ":")
        {
            let alias = self.any_ident();
            self.pass(1);
            let expr = self.expression();
            return SelectItem {
                span: self.span_from(start),
                expr,
                alias,
            };
        }
        let expr = self.expression();
        let alias = if self.accept("AS") {
            self.alias_ident().or_else(|| {
                self.error(ErrorCode::ExpectedName);
                None
            })
        } else if self.is_any(0, CLAUSES) && !self.names_column_after_value() {
            None
        } else if matches!(self.kind(0), Some(TokenKind::String(_))) {
            self.takes_string_alias()
                .then(|| self.alias_ident())
                .flatten()
        } else {
            self.ident()
        };
        SelectItem {
            span: self.span_from(start),
            expr,
            alias,
        }
    }

    /// Is the next word, one of `CLAUSES`, the name of the column:
    /// `SELECT a format FROM t`? No clause follows it so.
    fn names_column_after_value(&self) -> bool {
        self.is_any(
            0,
            &[
                "FORMAT", "SETTINGS", "PREWHERE", "QUALIFY", "OFFSET", "WINDOW",
            ],
        ) && !self.dialect.is_reserved(self.text(0))
            && self.engine != Engine::ClickHouse
            && (self.at + 1 >= self.tokens.len()
                || self.is_symbol(1, ",")
                || self.is_symbol(1, ")")
                || self.is_word(1, "FROM"))
    }

    /// `INTO`, `FROM`, `WHERE`, `GROUP BY`... in the order of the text.
    fn select_clauses(&mut self, select: &mut Select) {
        if self.is_word(0, "INTO") && !self.is_word(1, "OUTFILE")
            || self.is_word(0, "INTO") && self.engine.is_mysql_family()
        {
            select.into = self.clause_into();
        }
        if self.accept("FROM") {
            select.from = self.table_list();
            // DuckDB, ClickHouse: `FROM t SELECT a`.
            if select.items.is_empty()
                && matches!(self.engine, Engine::DuckDb | Engine::ClickHouse)
                && self.accept("SELECT")
            {
                self.select_options(select);
                select.items = self.select_items();
            }
        }
        if self.engine == Engine::ClickHouse && self.accept("PREWHERE") {
            select.prewhere = Some(self.expression());
        }
        if self.accept("WHERE") {
            select.filter = Some(self.expression());
        }
        if self.accept("GROUP BY") {
            self.group_by(select);
        }
        if self.accept("HAVING") {
            select.having = Some(self.expression());
        }
        if self.is_word(0, "WINDOW") && self.is_word(2, "AS") {
            self.pass(1);
            select.windows = self.list(|parser| {
                let name = parser.expect_ident();
                parser.expect("AS");
                NamedWindow {
                    name,
                    window: parser.window(),
                }
            });
        }
        let span = self.here();
        if self.accept("QUALIFY") {
            self.uses(Feature::Qualify, span);
            select.qualify = Some(self.expression());
        }
        let start = self.at;
        if self.engine == Engine::DuckDb && self.accept("USING SAMPLE") {
            let extra = self.extra(start, "USING SAMPLE", Self::sample);
            select.extras.push(extra);
        }
    }

    fn group_by(&mut self, select: &mut Select) {
        let start = self.at;
        if self.is_word(0, "ALL") && !self.is_symbol(1, "(") {
            self.pass(1);
            let extra = self.extra(start, "GROUP BY ALL", |_| Vec::new());
            select.extras.push(extra);
        } else {
            let _ = self.accept("DISTINCT") || self.accept("ALL");
            select.group_by = self.list(|parser| {
                let start = parser.at;
                // `GROUPING SETS ((a), ())`, as a call of this name.
                if parser.are_words(0, "GROUPING SETS") {
                    parser.pass(1);
                    let kind = parser.any_ident().map(|mut name| {
                        parser.roles[parser.at - 1] = WordRole::Keyword;
                        name.value = "GROUPING SETS".to_string();
                        let name = crate::tree::Name {
                            span: name.span,
                            parts: vec![name],
                        };
                        parser.call(name)
                    });
                    return Expr {
                        span: parser.span_from(start),
                        kind: kind.unwrap_or(ExprKind::Missing),
                    };
                }
                let mut expr = parser.named_expression();
                // MySQL 5 sorted there; MariaDB still does.
                if parser.engine == Engine::MariaDb {
                    let _ = parser.accept("ASC") || parser.accept("DESC");
                    expr.span = parser.span_from(start);
                }
                expr
            });
        }
        while let Some(extra) = self.extra_words(&["WITH ROLLUP", "WITH CUBE", "WITH TOTALS"]) {
            select.extras.push(extra);
        }
    }

    /// `INTO t`, `INTO TEMPORARY t`, `INTO @a, @b`, `INTO OUTFILE 'f' ...`.
    fn clause_into(&mut self) -> Option<Extra> {
        let start = self.at;
        if !self.accept("INTO") {
            return None;
        }
        if let Some(words) = self.accept_any(&["OUTFILE", "DUMPFILE"]) {
            let name = if words == "OUTFILE" {
                "INTO OUTFILE"
            } else {
                "INTO DUMPFILE"
            };
            return Some(self.extra(start, name, |parser| {
                let file = vec![parser.expression_from(POSTFIX)];
                parser.skip_until(|parser| parser.is_any(0, CLAUSES));
                file
            }));
        }
        let temporary = self
            .accept_any(&["TEMPORARY", "TEMP", "LOCAL TEMPORARY", "LOCAL TEMP"])
            .is_some();
        self.accept("UNLOGGED");
        self.accept("TABLE");
        let name = if temporary { "INTO TEMPORARY" } else { "INTO" };
        Some(self.extra(start, name, |parser| {
            parser.list(|parser| parser.expression_from(POSTFIX))
        }))
    }

    // End of a query.

    /// `ORDER BY`, `LIMIT`, `FOR UPDATE`...
    fn query_end(&mut self, query: &mut Query) {
        let start = self.at;
        if self.accept("ORDER BY") {
            // `ORDER BY ALL` of DuckDB and ClickHouse reads as a column.
            if self.is_word(0, "ALL") && matches!(self.engine, Engine::DuckDb | Engine::ClickHouse)
            {
                self.pass(1);
                let _ = self.accept("DESC") || self.accept("ASC");
                self.accept_any(&["NULLS FIRST", "NULLS LAST"]);
                let extra = self.extra(start, "ORDER BY ALL", |_| Vec::new());
                query.extras.push(extra);
            } else {
                query.order_by = self.order_items();
            }
            let start = self.at;
            if self.engine == Engine::ClickHouse && self.accept("INTERPOLATE") {
                let extra = self.extra(start, "INTERPOLATE", |parser| {
                    if parser.is_symbol(0, "(") {
                        parser.parenthesized(|parser| {
                            let expr = parser.expression();
                            if parser.accept("AS") {
                                return parser.expression();
                            }
                            expr
                        })
                    } else {
                        Vec::new()
                    }
                });
                query.extras.push(extra);
            }
        }
        loop {
            let start = self.at;
            if let Some(limit) = self.limit(&mut query.extras) {
                query.limit = Some(match query.limit.take() {
                    Some(first) => merged(first, limit),
                    None => limit,
                });
            } else if let Some(extra) = self.end_clause() {
                query.extras.push(extra);
            }
            if self.at == start {
                return;
            }
        }
    }

    /// One clause after the limit.
    fn end_clause(&mut self) -> Option<Extra> {
        let start = self.at;
        let mysql = self.engine.is_mysql_family();
        if (mysql || self.engine == Engine::PostgreSql) && self.is_word(0, "FOR") {
            let name = self.accept_any(&[
                "FOR UPDATE",
                "FOR SHARE",
                "FOR NO KEY UPDATE",
                "FOR KEY SHARE",
            ])?;
            return Some(self.extra(start, name, |parser| {
                let tables = if parser.accept("OF") {
                    parser.list(|parser| parser.expression_from(POSTFIX))
                } else {
                    Vec::new()
                };
                let wait = parser.here();
                if parser.accept("WAIT") {
                    parser.expression_from(POSTFIX);
                } else if parser.accept("SKIP LOCKED") {
                    parser.uses(Feature::SkipLocked, wait);
                } else {
                    parser.accept("NOWAIT");
                }
                tables
            }));
        }
        if mysql {
            if self.accept("LOCK IN SHARE MODE") {
                return Some(self.extra(start, "LOCK IN SHARE MODE", |parser| {
                    if parser.accept("WAIT") {
                        parser.expression_from(POSTFIX);
                    }
                    parser.accept_any(&["NOWAIT", "SKIP LOCKED"]);
                    Vec::new()
                }));
            }
            if self.engine == Engine::MariaDb && self.accept("PROCEDURE") {
                return Some(self.extra(start, "PROCEDURE", |parser| vec![parser.expression()]));
            }
            return self.clause_into();
        }
        if self.engine != Engine::ClickHouse {
            return None;
        }
        if self.accept("SETTINGS") {
            return Some(self.extra(start, "SETTINGS", |parser| parser.list(Self::expression)));
        }
        if self.accept("FORMAT") {
            return Some(self.extra(start, "FORMAT", |parser| {
                parser.expect_ident();
                Vec::new()
            }));
        }
        if self.accept("INTO OUTFILE") {
            return Some(self.extra(start, "INTO OUTFILE", |parser| {
                let file = vec![parser.expression_from(POSTFIX)];
                while parser
                    .accept_any(&["AND STDOUT", "APPEND", "TRUNCATE"])
                    .is_some()
                {}
                if parser.accept("COMPRESSION") {
                    parser.expression_from(POSTFIX);
                }
                if parser.accept("LEVEL") {
                    parser.expression_from(POSTFIX);
                }
                file
            }));
        }
        None
    }

    /// Is the next word, which opens a clause elsewhere, a column or a
    /// function of ClickHouse: `SELECT a, offset FROM t`?
    fn names_value(&self) -> bool {
        self.engine == Engine::ClickHouse
            && self.is_any(0, CLICKHOUSE_NAMES)
            && (self.at + 1 >= self.tokens.len()
                || self.is_any(1, CLAUSES)
                || self.is_word(1, "AS")
                || self.is_word(0, "FORMAT") && self.is_symbol(1, "(")
                || self.kind(1) == Some(TokenKind::Symbol)
                    && !["(", "[", "{", "-"]
                        .iter()
                        .any(|symbol| self.is_symbol(1, symbol)))
    }

    /// `LIMIT`, `OFFSET`, `FETCH`; a `LIMIT n BY a` goes to `extras`.
    pub(super) fn limit(&mut self, extras: &mut Vec<Extra>) -> Option<Limit> {
        let start = self.at;
        let mut limit = Limit {
            span: self.here(),
            form: LimitForm::Limit,
            skip: None,
            take: None,
            with_ties: false,
            percent: false,
            extras: Vec::new(),
        };
        if self.accept("LIMIT") {
            if self.accept("ALL") {
                limit.form = LimitForm::All;
            } else {
                // `LIMIT 10%`, but not `LIMIT 10 % 3`.
                let percent = self.is_symbol(1, "%")
                    && !matches!(self.kind(2), Some(TokenKind::Number))
                    && !self.is_symbol(2, "(");
                let first = if percent {
                    self.expression_from(POSTFIX)
                } else {
                    self.expression()
                };
                if self.accept_symbol("%") || self.accept("PERCENT") {
                    limit.percent = true;
                }
                if self.engine != Engine::PostgreSql && self.accept_symbol(",") {
                    limit.form = LimitForm::Comma;
                    limit.skip = Some(first);
                    limit.take = Some(self.expression());
                } else if matches!(first.kind, ExprKind::Literal(Literal::Null)) {
                    limit.form = LimitForm::All;
                } else {
                    limit.take = Some(first);
                }
            }
            limit.with_ties = self.accept("WITH TIES");
            let examined = self.at;
            if self.accept("ROWS EXAMINED") {
                let extra = self.extra(examined, "ROWS EXAMINED", |parser| {
                    vec![parser.expression()]
                });
                limit.extras.push(extra);
            }
        } else if !self.is_word(0, "FETCH") {
            // `OFFSET 5`, alone or before a `FETCH`.
            if !self.is_word(0, "OFFSET") {
                return None;
            }
            limit.form = LimitForm::Offset;
        } else {
            limit.form = LimitForm::Fetch;
        }
        if limit.skip.is_none() && self.accept("OFFSET") {
            limit.skip = Some(self.expression());
            let _ = self.accept("ROWS") || self.accept("ROW");
        }
        if self.engine == Engine::ClickHouse && self.accept("BY") {
            let mut exprs: Vec<Expr> = limit.take.into_iter().chain(limit.skip).collect();
            // `LIMIT 2 BY ALL`.
            if !self.accept("ALL") {
                exprs.extend(self.list(Self::expression));
            }
            extras.push(Extra {
                span: self.span_from(start),
                name: "LIMIT BY",
                exprs,
            });
            return None;
        }
        let fetch = self.here();
        if self.accept("FETCH") {
            self.uses(Feature::Fetch, fetch);
            limit.form = LimitForm::Fetch;
            if self.accept_any(&["FIRST", "NEXT"]).is_none() {
                self.expected("FIRST");
            }
            limit.take = if self.is_any(0, &["ROW", "ROWS"]) {
                None
            } else {
                Some(self.expression_from(POSTFIX))
            };
            limit.percent = self.accept("PERCENT");
            if self.accept_any(&["ROWS", "ROW"]).is_none() {
                self.expected("ROWS");
            }
            let ties = self.here();
            limit.with_ties = self.accept("WITH TIES");
            if limit.with_ties {
                self.uses(Feature::WithTies, ties);
            } else {
                self.expect("ONLY");
            }
        }
        limit.span = self.span_from(start);
        Some(limit)
    }

    /// `10%`, `10 ROWS (bernoulli)`, `reservoir(10 ROWS)`: a sample.
    pub(super) fn sample(&mut self) -> Vec<Expr> {
        let mut exprs = Vec::new();
        if self.kind(0) == Some(TokenKind::Word) {
            self.pass(1);
        }
        let nested = self.accept_symbol("(");
        exprs.push(self.expression_from(POSTFIX));
        self.accept_symbol("%");
        self.accept_any(&["PERCENT", "ROWS"]);
        if nested {
            self.close(")");
        }
        // `(bernoulli, 377)`.
        self.skip_parentheses();
        if self.accept("REPEATABLE") {
            exprs.extend(self.expression_list());
        }
        exprs
    }

    /// Tables separated by commas.
    pub(super) fn table_list(&mut self) -> Vec<Table> {
        let mut tables = vec![self.table()];
        while self.accept_symbol(",") {
            if self.engine == Engine::DuckDb && (self.at_end() || self.is_any(0, CLAUSES)) {
                break;
            }
            tables.push(self.table());
        }
        tables
    }
}

/// `LIMIT 1 OFFSET 2` written in two parts (`OFFSET 2 LIMIT 1`).
fn merged(first: Limit, second: Limit) -> Limit {
    Limit {
        span: first.span.to(second.span),
        form: if first.form == LimitForm::Offset {
            second.form
        } else {
            first.form
        },
        skip: first.skip.or(second.skip),
        take: first.take.or(second.take),
        with_ties: first.with_ties || second.with_ties,
        percent: first.percent || second.percent,
        extras: first.extras.into_iter().chain(second.extras).collect(),
    }
}

/// Query made of a body alone.
fn bare(body: Body) -> Query {
    Query {
        span: crate::token::Span::default(),
        with: None,
        body,
        order_by: Vec::new(),
        limit: None,
        extras: Vec::new(),
    }
}
