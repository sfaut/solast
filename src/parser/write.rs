//! Writes of data: `INSERT`, `REPLACE`, `UPDATE`, `DELETE`, `MERGE`.

use super::Parser;
use super::features::Feature;
use super::precedence::POSTFIX;
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::TokenKind;
use crate::tree::{
    Alias, Assignment, Body, Conflict, Delete, Expr, ExprKind, Extra, Insert, Merge, MergeAction,
    MergeClause, SelectItem, Source, StatementKind, Table, TableKind, Update, With,
};

/// Words between `INSERT`, `UPDATE`, `DELETE` and the table in MySQL and
/// MariaDB.
const PRIORITIES: &[&str] = &[
    "LOW_PRIORITY",
    "HIGH_PRIORITY",
    "DELAYED",
    "QUICK",
    "IGNORE",
];

/// What SQLite and DuckDB do with a row in conflict.
const OR_ACTIONS: &[&str] = &[
    "OR REPLACE",
    "OR IGNORE",
    "OR ABORT",
    "OR FAIL",
    "OR ROLLBACK",
];

impl Parser<'_> {
    /// The write at the next token, `None` for another statement.
    pub(super) fn write(&mut self, with: Option<With>) -> Option<StatementKind> {
        if self.is_word(0, "INSERT") || self.is_word(0, "REPLACE") && !self.replaces_an_object() {
            return Some(StatementKind::Insert(Box::new(self.insert(with))));
        }
        if self.accept("UPDATE") {
            // `UPDATE EXTENSIONS` of DuckDB is a command.
            if self.engine == Engine::Duckdb
                && self.is_word(0, "EXTENSIONS")
                && !self.is_word(1, "SET")
            {
                self.at -= 1;
                return None;
            }
            return Some(StatementKind::Update(Box::new(self.update(with))));
        }
        if self.accept("DELETE") {
            return Some(StatementKind::Delete(Box::new(self.delete(with))));
        }
        if self.is_word(0, "MERGE") && self.engine.is_postgresql_family() {
            let span = self.here();
            self.pass(1);
            self.uses(Feature::Merge, span);
            return Some(StatementKind::Merge(Box::new(self.merge(with))));
        }
        None
    }

    /// `REPLACE TABLE t` of ClickHouse; elsewhere, `REPLACE` inserts.
    fn replaces_an_object(&self) -> bool {
        !matches!(
            self.engine,
            Engine::MySql | Engine::MariaDb | Engine::Sqlite
        )
    }

    fn insert(&mut self, with: Option<With>) -> Insert {
        let mut replace = self.is_word(0, "REPLACE");
        self.pass(1);
        let mut extras = Vec::new();
        while let Some(extra) = self.write_option() {
            replace |= extra.name == "OR REPLACE";
            extras.push(extra);
        }
        if !self.accept("INTO") && !self.engine.is_mysql_family() {
            self.expected("INTO");
        }
        let table = self.insert_table();
        let mut columns = Vec::new();
        if self.is_symbol(0, "(") && !self.parenthesis_opens_query(0) {
            columns = self.parenthesized(Self::insert_column);
        }
        for words in [
            "BY NAME",
            "BY POSITION",
            "OVERRIDING SYSTEM VALUE",
            "OVERRIDING USER VALUE",
        ] {
            extras.extend(self.extra_words(&[words]));
        }
        let start = self.at;
        if self.engine == Engine::Clickhouse && self.accept("SETTINGS") {
            let settings = self.extra(start, "SETTINGS", |parser| parser.list(Self::expression));
            extras.push(settings);
        }
        let source = self.insert_source();
        let mut insert = Insert {
            with,
            replace,
            table,
            columns,
            source,
            row_alias: None,
            conflicts: Vec::new(),
            returning: Vec::new(),
            extras,
        };
        if self.engine.is_mysql_family() && self.is_word(0, "AS") {
            let span = self.here();
            self.uses(Feature::RowAlias, span);
            insert.row_alias = self.table_alias();
        }
        while self.is_word(0, "ON") {
            let Some(conflict) = self.conflict() else {
                break;
            };
            insert.conflicts.push(conflict);
        }
        insert.returning = self.returning();
        insert
    }

    /// An option before the table.
    fn write_option(&mut self) -> Option<Extra> {
        match self.engine {
            Engine::MySql | Engine::MariaDb => self.extra_words(PRIORITIES),
            Engine::Sqlite | Engine::Duckdb => self.extra_words(OR_ACTIONS),
            Engine::Postgresql | Engine::Clickhouse => None,
        }
    }

    /// Table that an `INSERT` fills.
    fn insert_table(&mut self) -> Table {
        let start = self.at;
        let mut extras = Vec::new();
        if self.engine == Engine::Clickhouse {
            // `INSERT INTO TABLE FUNCTION f(...)`, unless the table is named
            // so.
            let named = self.is_symbol(1, "(") && self.is_word(0, "FUNCTION")
                || self.is_any(
                    1,
                    &["VALUES", "SELECT", "WITH", "FORMAT", "SETTINGS", "FROM"],
                );
            if !named {
                self.accept("TABLE");
                if self.accept("FUNCTION") {
                    let start = self.at;
                    let kind = match self.name() {
                        Some(name) if self.is_symbol(0, "(") => self.call(name),
                        _ => {
                            self.error(ErrorCode::ExpectedName);
                            ExprKind::Missing
                        }
                    };
                    let call = Expr {
                        span: self.span_from(start),
                        kind,
                    };
                    self.write_place(&mut extras);
                    return Table {
                        span: self.span_from(start),
                        kind: TableKind::Functions(vec![call]),
                        alias: None,
                        extras,
                    };
                }
            }
        }
        let kind = self.name().map_or(TableKind::Missing, TableKind::Name);
        if matches!(kind, TableKind::Missing) {
            self.error(ErrorCode::ExpectedTable);
        }
        self.write_place(&mut extras);
        let partition = self.at;
        if self.engine.is_mysql_family() && self.accept("PARTITION") {
            let extra = self.extra(partition, "PARTITION", Self::expression_list);
            extras.push(extra);
        }
        let mut alias = None;
        // `INSERT INTO t AS a`; in MySQL, `AS new` names the row, later.
        if !self.engine.is_mysql_family() && self.is_word(0, "AS") {
            self.pass(1);
            alias = Some(Alias {
                name: Some(self.expect_ident()),
                columns: Vec::new(),
            });
        }
        Table {
            span: self.span_from(start),
            kind,
            alias,
            extras,
        }
    }

    /// `ON CLUSTER c`, `PARTITION BY a`, `IN PARTITION 1` (ClickHouse).
    fn write_place(&mut self, extras: &mut Vec<Extra>) {
        if self.engine != Engine::Clickhouse {
            return;
        }
        for name in ["ON CLUSTER", "PARTITION BY", "IN PARTITION"] {
            let start = self.at;
            if self.accept(name) {
                let extra = self.extra(start, name, |parser| {
                    if name == "ON CLUSTER" {
                        // `ON CLUSTER c (a, b)`: no call.
                        parser.string_or_name();
                        return Vec::new();
                    }
                    vec![parser.expression_from(POSTFIX)]
                });
                extras.push(extra);
            }
        }
    }

    /// Column of an `INSERT`: `a`, `a.b`, `a[1]`, `* EXCEPT (b)`.
    fn insert_column(&mut self) -> Expr {
        if self.is_symbol(0, "*") {
            return self.expression();
        }
        let start = self.at;
        match self.any_ident() {
            Some(first) if !self.is_symbol(0, "[") => {
                let name = self.name_after(start, first);
                Expr {
                    span: self.span_from(start),
                    kind: ExprKind::Column(name),
                }
            }
            Some(_) => {
                self.at = start;
                self.expression_from(POSTFIX)
            }
            None => {
                self.error(ErrorCode::ExpectedName);
                super::missing(self.here())
            }
        }
    }

    fn insert_source(&mut self) -> Source {
        let start = self.at;
        if self.accept("DEFAULT VALUES") {
            return Source::Default;
        }
        if self.engine.is_mysql_family() && self.accept("SET") {
            return Source::Assignments(self.list(Self::assignment));
        }
        if self.engine.is_mysql_family() && self.accept("VALUE") {
            self.at -= 1;
            let start = self.at;
            self.pass(1);
            let body = self.values();
            return Source::Query(Box::new(crate::tree::Query {
                span: self.span_from(start),
                with: None,
                body,
                order_by: Vec::new(),
                limit: None,
                extras: Vec::new(),
            }));
        }
        if self.engine == Engine::Clickhouse {
            if self.accept("FROM INFILE") {
                return Source::External(self.extra(start, "FROM INFILE", |parser| {
                    let file = vec![parser.expression_from(POSTFIX)];
                    parser.skip_rest();
                    file
                }));
            }
            // The rows themselves, in the format named: no SQL.
            if self.accept("FORMAT") {
                return Source::External(self.extra(start, "FORMAT", |parser| {
                    parser.expect_ident();
                    parser.at = parser.tokens.len();
                    Vec::new()
                }));
            }
        }
        if self.is_word(0, "VALUES") {
            let query = self.values_query();
            return Source::Query(Box::new(query));
        }
        Source::Query(Box::new(self.query()))
    }

    /// `VALUES (1), (2)`, whose `ON` that follows is that of the `INSERT`.
    fn values_query(&mut self) -> crate::tree::Query {
        let start = self.at;
        let mut query = self.query();
        // ClickHouse takes the rows without commas.
        if self.engine == Engine::Clickhouse
            && let Body::Values { rows, .. } = &mut query.body
        {
            while self.is_symbol(0, "(") {
                rows.push(self.expression_list());
                self.accept_symbol(",");
            }
            query.span = self.span_from(start);
        }
        query
    }

    /// `ON DUPLICATE KEY UPDATE a = 1`, `ON CONFLICT (a) DO NOTHING`.
    fn conflict(&mut self) -> Option<Conflict> {
        let start = self.at;
        let mut conflict = Conflict {
            span: self.here(),
            duplicate_key: false,
            target: Vec::new(),
            assignments: Vec::new(),
            filter: None,
        };
        if self.engine.is_mysql_family() && self.accept("ON DUPLICATE KEY UPDATE") {
            conflict.duplicate_key = true;
            conflict.assignments = self.list(Self::assignment);
        } else if !self.engine.is_mysql_family() && self.accept("ON CONFLICT") {
            if self.accept("ON CONSTRAINT") {
                conflict.target = vec![self.expression_from(POSTFIX)];
            } else if self.is_symbol(0, "(") {
                conflict.target = self.parenthesized(Self::index_column);
                if self.accept("WHERE") {
                    conflict.target.push(self.expression());
                }
            }
            if self.accept("DO UPDATE SET") {
                conflict.assignments = self.list(Self::assignment);
                if self.accept("WHERE") {
                    conflict.filter = Some(self.expression());
                }
            } else {
                self.expect("DO NOTHING");
            }
        } else {
            return None;
        }
        conflict.span = self.span_from(start);
        Some(conflict)
    }

    /// Column of an index, with its collation, its class of operators and its
    /// order.
    pub(super) fn index_column(&mut self) -> Expr {
        let expr = self.expression();
        // `text_pattern_ops`, a class of operators of PostgreSQL.
        if self.engine == Engine::Postgresql && self.ident().is_some() {
            while self.is_symbol(0, ".") {
                self.at += 2;
            }
            self.skip_parentheses();
        }
        let _ = self.accept("ASC") || self.accept("DESC");
        self.accept_any(&["NULLS FIRST", "NULLS LAST"]);
        expr
    }

    /// `a = 1`, `(a, b) = (1, 2)`.
    pub(super) fn assignment(&mut self) -> Assignment {
        // Above `=`, which is a comparison elsewhere.
        let target = if self.is_symbol(0, "(") {
            let start = self.at;
            let columns = self.parenthesized(Self::insert_column);
            Expr {
                span: self.span_from(start),
                kind: ExprKind::Row(columns),
            }
        } else if self.engine == Engine::Clickhouse && self.is_symbol(1, "=") {
            // Before a `=`, any word names a column: `delete = 2`.
            let start = self.at;
            match self.any_ident() {
                Some(name) => Expr {
                    span: name.span,
                    kind: ExprKind::Column(self.name_after(start, name)),
                },
                None => self.expression_from(POSTFIX),
            }
        } else {
            self.expression_from(POSTFIX)
        };
        if !(self.accept_symbol("=") || self.accept_symbol(":=")) {
            self.expected("=");
            return Assignment {
                target,
                value: super::missing(self.after_last()),
            };
        }
        Assignment {
            target,
            value: self.expression(),
        }
    }

    fn returning(&mut self) -> Vec<SelectItem> {
        let span = self.here();
        if self.engine == Engine::MySql
            || self.engine == Engine::Clickhouse
            || !self.accept("RETURNING")
        {
            return Vec::new();
        }
        self.uses(Feature::Returning, span);
        // `RETURNING WITH (OLD AS o, NEW AS n) ...` of PostgreSQL 18.
        if self.engine == Engine::Postgresql && self.accept("WITH") {
            self.skip_parentheses();
        }
        self.select_items()
    }

    fn update(&mut self, with: Option<With>) -> Update {
        let mut extras = Vec::new();
        let mut replace = false;
        while let Some(extra) = self.write_option() {
            replace |= extra.name == "OR REPLACE";
            extras.push(extra);
        }
        let mut tables = self.table_list();
        if let [table] = tables.as_mut_slice() {
            self.write_place(&mut table.extras);
            self.portion(&mut extras);
            // The alias follows the portion.
            if table.alias.is_none() && !self.is_word(0, "SET") {
                table.alias = self.table_alias();
                table.span = self.span_to_here(table.span);
            }
        }
        self.expect("SET");
        let mut assignments = self.list(Self::assignment);
        assignments.retain(|a| !matches!(a.target.kind, ExprKind::Missing));
        let span = self.here();
        let from = if self.accept("FROM") {
            self.uses(Feature::UpdateFrom, span);
            self.table_list()
        } else {
            Vec::new()
        };
        let filter = self.write_filter(&mut extras);
        let mut returning = self.returning();
        self.write_end(&mut extras);
        if returning.is_empty() {
            returning = self.returning();
        }
        Update {
            with,
            replace,
            tables,
            assignments,
            from,
            filter,
            returning,
            extras,
        }
    }

    /// `FOR PORTION OF p FROM a TO b` (MariaDB, PostgreSQL 19).
    fn portion(&mut self, extras: &mut Vec<Extra>) {
        let start = self.at;
        if !self.accept("FOR PORTION OF") {
            return;
        }
        let extra = self.extra(start, "FOR PORTION OF", |parser| {
            parser.expect_ident();
            if parser.is_symbol(0, "(") {
                return parser.expression_list();
            }
            parser.expect("FROM");
            let from = parser.expression();
            parser.expect("TO");
            vec![from, parser.expression()]
        });
        extras.push(extra);
    }

    /// `WHERE a = 1`, `WHERE CURRENT OF c`.
    fn write_filter(&mut self, extras: &mut Vec<Extra>) -> Option<Expr> {
        let start = self.at;
        if self.engine == Engine::Postgresql && self.accept("WHERE CURRENT OF") {
            let extra = self.extra(start, "WHERE CURRENT OF", |parser| {
                parser.expect_ident();
                Vec::new()
            });
            extras.push(extra);
            return None;
        }
        self.accept("WHERE").then(|| self.expression())
    }

    /// `ORDER BY`, `LIMIT` and `SETTINGS` after a write.
    fn write_end(&mut self, extras: &mut Vec<Extra>) {
        let start = self.at;
        if self.accept("ORDER BY") {
            let extra = self.extra(start, "ORDER BY", |parser| {
                let items = parser.order_items();
                items.into_iter().map(|item| item.expr).collect()
            });
            extras.push(extra);
        }
        let start = self.at;
        if self.is_word(0, "LIMIT") {
            let extra = self.extra(start, "LIMIT", |parser| {
                let limit = parser.limit(&mut Vec::new());
                limit
                    .into_iter()
                    .flat_map(|limit| limit.skip.into_iter().chain(limit.take))
                    .collect()
            });
            extras.push(extra);
        }
        let start = self.at;
        if self.engine == Engine::Clickhouse && self.accept("SETTINGS") {
            let extra = self.extra(start, "SETTINGS", |parser| parser.list(Self::expression));
            extras.push(extra);
        }
    }

    fn delete(&mut self, with: Option<With>) -> Delete {
        let mut extras = Vec::new();
        while let Some(extra) = self.write_option() {
            extras.push(extra);
        }
        if self.engine == Engine::MariaDb
            && let Some(extra) = self.extra_words(&["HISTORY"])
        {
            extras.push(extra);
        }
        let mut using = Vec::new();
        let targets;
        if self.engine.is_mysql_family() && !self.is_word(0, "FROM") {
            // `DELETE a, b FROM a JOIN b`.
            targets = self.list(Self::delete_target);
            self.expect("FROM");
            using = self.table_list();
        } else {
            self.expect("FROM");
            targets = self.list(Self::delete_target);
            if self.accept("USING") {
                using = self.table_list();
            }
        }
        self.portion(&mut extras);
        let start = self.at;
        if self.engine == Engine::MariaDb && self.accept("BEFORE SYSTEM_TIME") {
            let extra = self.extra(start, "BEFORE SYSTEM_TIME", |parser| {
                parser.accept("TRANSACTION");
                vec![parser.expression()]
            });
            extras.push(extra);
        }
        let filter = self.write_filter(&mut extras);
        let mut returning = self.returning();
        self.write_end(&mut extras);
        if returning.is_empty() {
            returning = self.returning();
        }
        Delete {
            with,
            targets,
            using,
            filter,
            returning,
            extras,
        }
    }

    /// Table whose rows go: `t`, `t.*`, `t AS a`.
    fn delete_target(&mut self) -> Table {
        let mut table = self.table_primary();
        if self.engine.is_mysql_family() && self.is_symbol(0, ".") && self.is_symbol(1, "*") {
            self.at += 2;
        }
        self.write_place(&mut table.extras);
        table.span = self.span_to_here(table.span);
        table
    }

    fn merge(&mut self, with: Option<With>) -> Merge {
        self.expect("INTO");
        let target = self.table_primary();
        self.expect("USING");
        let source = self.table_primary();
        let condition = if self.accept("ON") {
            self.expression()
        } else if self.engine == Engine::Duckdb && self.is_word(0, "USING") {
            let start = self.at;
            self.pass(1);
            let columns = self.expression_list();
            Expr {
                span: self.span_from(start),
                kind: ExprKind::Row(columns),
            }
        } else {
            self.expected("ON");
            super::missing(self.after_last())
        };
        let mut clauses = Vec::new();
        while self.is_word(0, "WHEN") {
            clauses.push(self.merge_clause());
        }
        if clauses.is_empty() {
            self.expected("WHEN");
        }
        Merge {
            with,
            target,
            source,
            condition,
            clauses,
            returning: self.returning(),
        }
    }

    fn merge_clause(&mut self) -> MergeClause {
        let start = self.at;
        self.pass(1);
        let not_matched = self.accept("NOT");
        self.expect("MATCHED");
        let by_source = self.accept("BY SOURCE");
        self.accept("BY TARGET");
        let condition = self.accept("AND").then(|| self.expression());
        self.expect("THEN");
        let action = if self.accept("UPDATE") {
            if self.accept("SET") && !self.accept_symbol("*") {
                MergeAction::Update(self.list(Self::assignment))
            } else {
                // `UPDATE`, `UPDATE SET *`, `UPDATE BY NAME` of DuckDB.
                self.accept_any(&["BY NAME", "BY POSITION"]);
                MergeAction::Update(Vec::new())
            }
        } else if self.accept("DELETE") {
            MergeAction::Delete
        } else if self.accept("INSERT") {
            self.merge_insert()
        } else if self.accept("DO NOTHING") {
            MergeAction::Nothing
        } else if self.engine == Engine::Duckdb && self.accept("ERROR") {
            if matches!(self.kind(0), Some(TokenKind::String(_))) {
                self.at += 1;
            }
            MergeAction::Error
        } else {
            self.expected("UPDATE");
            MergeAction::Nothing
        };
        MergeClause {
            span: self.span_from(start),
            not_matched,
            by_source,
            condition,
            action,
        }
    }

    fn merge_insert(&mut self) -> MergeAction {
        self.accept_any(&["BY NAME", "BY POSITION"]);
        self.accept_symbol("*");
        let columns = if self.is_symbol(0, "(") {
            self.parenthesized(Self::insert_column)
        } else {
            Vec::new()
        };
        self.accept_any(&["OVERRIDING SYSTEM VALUE", "OVERRIDING USER VALUE"]);
        let values = if self.accept("VALUES") {
            self.expression_list()
        } else {
            self.accept("DEFAULT VALUES");
            Vec::new()
        };
        MergeAction::Insert { columns, values }
    }
}
