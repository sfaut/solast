//! Actions on an object: `CREATE`, `ALTER`, `DROP`, `TRUNCATE`, `RENAME`,
//! `COMMENT ON`.
//!
//! The kind and the names of the objects are read, the columns of a table,
//! the queries and the bodies it holds. Its options, those of one kind on one
//! engine, are gone past: the server checks them.

use super::precedence::POSTFIX;
use super::{Parser, WordRole};
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::TokenKind;
use crate::tree::{
    Action, ColumnDefinition, Expr, Extra, Ident, Name, Object, ObjectKind, Statement,
    StatementKind,
};

use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};
use ObjectKind as K;

/// Every engine.
const ANY: &[Engine] = &[MySql, MariaDb, Postgresql, Sqlite, Duckdb, Clickhouse];

/// Words of each kind of object, with the engines that have it; the longest
/// first where they share words.
#[rustfmt::skip]
const OBJECTS: &[(&str, ObjectKind, &[Engine])] = &[
    ("TABLE", K::Table, ANY),
    ("VIEW", K::View, ANY),
    ("INDEX", K::Index, ANY),
    ("TRIGGER", K::Trigger, &[MySql, MariaDb, Postgresql, Sqlite, Duckdb]),
    ("CONSTRAINT TRIGGER", K::Trigger, &[Postgresql]),
    ("DATABASE", K::Database, &[MySql, MariaDb, Postgresql, Clickhouse, Duckdb]),
    ("SCHEMA", K::Schema, &[MySql, MariaDb, Postgresql, Duckdb]),
    ("FUNCTION", K::Function, &[MySql, MariaDb, Postgresql, Duckdb, Clickhouse]),
    ("PROCEDURE", K::Procedure, &[MySql, MariaDb, Postgresql]),
    ("SEQUENCE", K::Sequence, &[MariaDb, Postgresql, Duckdb]),
    ("USER MAPPING", K::UserMapping, &[Postgresql]),
    ("USER", K::User, &[MySql, MariaDb, Postgresql, Clickhouse]),
    ("ROLE", K::Role, &[MySql, MariaDb, Postgresql, Clickhouse]),
    ("SERVER", K::Server, &[MySql, MariaDb, Postgresql]),
    ("EVENT TRIGGER", K::EventTrigger, &[Postgresql]),
    ("EVENT", K::Event, &[MySql, MariaDb]),
    ("TABLESPACE", K::Tablespace, &[MySql, MariaDb, Postgresql]),
    ("UNDO TABLESPACE", K::Tablespace, &[MySql]),
    ("LOGFILE GROUP", K::LogfileGroup, &[MySql, MariaDb]),
    ("RESOURCE GROUP", K::ResourceGroup, &[MySql]),
    ("SPATIAL REFERENCE SYSTEM", K::SpatialReferenceSystem, &[MySql]),
    ("INSTANCE", K::Instance, &[MySql]),
    ("LIBRARY", K::Library, &[MySql]),
    ("JSON DUALITY VIEW", K::JsonDualityView, &[MySql]),
    ("JSON RELATIONAL DUALITY VIEW", K::JsonDualityView, &[MySql]),
    ("PACKAGE BODY", K::Package, &[MariaDb]),
    ("PACKAGE", K::Package, &[MariaDb]),
    ("MATERIALIZED VIEW", K::MaterializedView, &[MySql, Postgresql, Duckdb, Clickhouse]),
    ("LIVE VIEW", K::View, &[Clickhouse]),
    ("WINDOW VIEW", K::View, &[Clickhouse]),
    ("DICTIONARY", K::Dictionary, &[Clickhouse]),
    ("HYPOTHETICAL INDEX", K::Index, &[Clickhouse]),
    ("ALL HYPOTHETICAL INDEXES", K::Index, &[Clickhouse]),
    ("ROW POLICY", K::Policy, &[Clickhouse]),
    ("MASKING POLICY", K::MaskingPolicy, &[Clickhouse]),
    ("POLICY", K::Policy, &[Postgresql, Clickhouse]),
    ("QUOTA", K::Quota, &[Clickhouse]),
    ("SETTINGS PROFILE", K::Profile, &[Clickhouse]),
    ("PROFILE", K::Profile, &[Clickhouse]),
    ("TOKEN", K::Token, &[Clickhouse]),
    ("NAMED COLLECTION", K::NamedCollection, &[Clickhouse]),
    ("WORKLOAD", K::Workload, &[Clickhouse]),
    ("RESOURCE", K::Resource, &[Clickhouse]),
    ("HANDLER", K::Handler, &[Clickhouse]),
    ("VIRTUAL TABLE", K::VirtualTable, &[Sqlite]),
    ("MACRO TABLE", K::Macro, &[Duckdb]),
    ("MACRO", K::Macro, &[Duckdb]),
    ("SECRET", K::Secret, &[Duckdb]),
    ("TYPE", K::Type, &[Postgresql, Duckdb]),
    ("COLUMN", K::Column, &[Postgresql, Duckdb]),
    ("GROUP", K::Role, &[Postgresql]),
    ("EXTENSION", K::Extension, &[Postgresql]),
    ("FOREIGN TABLE", K::ForeignTable, &[Postgresql]),
    ("FOREIGN DATA WRAPPER", K::ForeignDataWrapper, &[Postgresql]),
    ("DOMAIN", K::Domain, &[Postgresql]),
    ("AGGREGATE", K::Aggregate, &[Postgresql]),
    ("ROUTINE", K::Routine, &[Postgresql]),
    ("RULE", K::Rule, &[Postgresql]),
    ("STATISTICS", K::Statistics, &[Postgresql]),
    ("PUBLICATION", K::Publication, &[Postgresql]),
    ("SUBSCRIPTION", K::Subscription, &[Postgresql]),
    ("PROPERTY GRAPH", K::PropertyGraph, &[Postgresql, Duckdb]),
    ("LANGUAGE", K::Language, &[Postgresql]),
    ("PROCEDURAL LANGUAGE", K::Language, &[Postgresql]),
    ("ACCESS METHOD", K::AccessMethod, &[Postgresql]),
    ("COLLATION", K::Collation, &[Postgresql]),
    ("CONVERSION", K::Conversion, &[Postgresql]),
    ("CONSTRAINT", K::Constraint, &[Postgresql]),
    ("CAST", K::Cast, &[Postgresql]),
    ("TRANSFORM", K::Transform, &[Postgresql]),
    ("OPERATOR CLASS", K::OperatorClass, &[Postgresql]),
    ("OPERATOR FAMILY", K::OperatorFamily, &[Postgresql]),
    ("OPERATOR", K::Operator, &[Postgresql]),
    ("LARGE OBJECT", K::LargeObject, &[Postgresql]),
    ("TEXT SEARCH CONFIGURATION", K::TextSearch, &[Postgresql]),
    ("TEXT SEARCH DICTIONARY", K::TextSearch, &[Postgresql]),
    ("TEXT SEARCH PARSER", K::TextSearch, &[Postgresql]),
    ("TEXT SEARCH TEMPLATE", K::TextSearch, &[Postgresql]),
    ("DEFAULT PRIVILEGES", K::DefaultPrivileges, &[Postgresql]),
    ("SYSTEM", K::System, &[Postgresql]),
];

/// Words between the action and the kind, which change nothing in the tree.
#[rustfmt::skip]
const MODIFIERS: &[&str] = &[
    "ONLINE", "OFFLINE", "IGNORE", "UNIQUE", "FULLTEXT", "VECTOR", "SPATIAL", "UNLOGGED",
    "RECURSIVE", "CONSTRAINT", "DEFAULT", "TRUSTED", "AGGREGATE", "PERSISTENT",
];

/// Words that say an object is of the session.
const TEMPORARY: &[&str] = &[
    "TEMPORARY",
    "TEMP",
    "LOCAL TEMPORARY",
    "LOCAL TEMP",
    "GLOBAL TEMPORARY",
    "GLOBAL TEMP",
];

/// First words of the commands of an `ALTER`.
#[rustfmt::skip]
const ALTER_COMMANDS: &[&str] = &[
    "ADD", "DROP", "ALTER", "MODIFY", "CHANGE", "RENAME", "SET", "RESET", "UPDATE", "DELETE",
    "OWNER", "ATTACH", "DETACH", "ENABLE", "DISABLE", "CONVERT", "MATERIALIZE", "CLEAR",
    "COMMENT", "APPLY", "FREEZE", "UNFREEZE", "FETCH", "REPLACE", "MOVE", "TRUNCATE",
];

/// Options of a table that MySQL takes before a value in an `ALTER TABLE`:
/// <https://dev.mysql.com/doc/refman/9.7/en/alter-table.html>. It refuses any
/// other word there.
#[rustfmt::skip]
const TABLE_OPTIONS: &[&str] = &[
    "ALGORITHM", "AUTOEXTEND_SIZE", "AUTO_INCREMENT", "AVG_ROW_LENGTH", "CHARSET", "CHECKSUM",
    "COLLATE", "COMMENT", "COMPRESSION", "CONNECTION", "DELAY_KEY_WRITE", "ENCRYPTION", "ENGINE",
    "ENGINE_ATTRIBUTE", "INSERT_METHOD", "KEY_BLOCK_SIZE", "LOCK", "MAX_ROWS", "MIN_ROWS",
    "PACK_KEYS", "PASSWORD", "ROW_FORMAT", "SECONDARY_ENGINE", "SECONDARY_ENGINE_ATTRIBUTE",
    "STATS_AUTO_RECALC", "STATS_PERSISTENT", "STATS_SAMPLE_PAGES", "TABLE_CHECKSUM", "TABLESPACE",
    "UNION",
];

/// Words before the constraint of a table; two words where the first one may
/// name a column.
#[rustfmt::skip]
const CONSTRAINTS: &[(&str, &[Engine])] = &[
    ("CONSTRAINT", ANY),
    ("PRIMARY KEY", ANY),
    ("FOREIGN KEY", ANY),
    ("UNIQUE", ANY),
    ("CHECK", ANY),
    ("LIKE", &[MySql, MariaDb, Postgresql]),
    ("EXCLUDE", &[Postgresql]),
    ("INDEX", &[MySql, MariaDb, Clickhouse]),
    ("KEY", &[MySql, MariaDb]),
    ("FULLTEXT", &[MySql, MariaDb]),
    ("SPATIAL", &[MySql, MariaDb]),
    ("VECTOR", &[MariaDb]),
    ("PERIOD FOR", &[MySql, MariaDb]),
    ("PROJECTION", &[Clickhouse]),
];

impl Parser<'_> {
    /// The action on an object at the next token, `None` (nothing read) for
    /// another statement.
    pub(super) fn object(&mut self) -> Option<StatementKind> {
        let start = self.at;
        let clickhouse = self.engine == Clickhouse;
        let object = if self.accept("CREATE") {
            self.create(start)
        } else if self.accept("ALTER") {
            self.alter(start)
        } else if self.accept("DROP") {
            self.dropped(start, Action::Drop)
        } else if self.accept("TRUNCATE") {
            self.truncate()
        } else if self.accept("RENAME") {
            self.rename()
        } else if self.accept("COMMENT ON") {
            self.comment()
        } else if self.engine == Postgresql && self.accept("SECURITY LABEL") {
            // `FOR provider`; a label changes its object as a comment does.
            self.skip_until(|parser| parser.is_word(0, "ON"));
            self.expect("ON");
            self.comment()
        } else if clickhouse && (self.accept("ATTACH") || self.accept("UNDROP")) {
            self.create(start)
        } else if clickhouse && self.accept("REPLACE") {
            self.create(start).map(|object| Object {
                replace: true,
                ..object
            })
        } else if clickhouse && self.accept("DETACH") {
            self.dropped(start, Action::Drop)
        } else if clickhouse && self.accept("EXCHANGE") {
            self.exchange()
        } else {
            None
        };
        if object.is_none() {
            self.at = start;
        }
        object.map(|object| StatementKind::Object(Box::new(object)))
    }

    /// Words of the kind of an object.
    fn object_kind(&mut self) -> Option<ObjectKind> {
        let (_, kind, _) = OBJECTS
            .iter()
            .find(|(words, _, engines)| engines.contains(&self.engine) && self.accept(words))?;
        Some(*kind)
    }

    /// An object with its kind alone.
    fn bare_object(action: Action, object: ObjectKind) -> Object {
        Object {
            action,
            object,
            replace: false,
            temporary: false,
            conditional: false,
            names: Vec::new(),
            new_names: Vec::new(),
            table: None,
            columns: Vec::new(),
            extras: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Modifiers and kind after the action.
    fn header(&mut self, action: Action) -> Option<Object> {
        let mut object = Self::bare_object(action, ObjectKind::Table);
        loop {
            if let Some(kind) = self.object_kind() {
                object.object = kind;
                return Some(object);
            }
            if self.accept("OR REPLACE") {
                object.replace = true;
            } else if self.accept_any(TEMPORARY).is_some() {
                object.temporary = true;
            } else if self.accept_any(MODIFIERS).is_some() {
                // They change nothing in the tree.
            } else if self.engine != Sqlite && self.accept("ALGORITHM") {
                self.expect_symbol("=");
                self.expect_ident();
            } else if self.engine != Sqlite && self.accept("DEFINER") {
                self.accept_symbol("=");
                self.account();
            } else if self.engine != Sqlite && self.accept("SQL SECURITY") {
                self.expect_ident();
            } else {
                return None;
            }
        }
    }

    /// `IF EXISTS`, `IF NOT EXISTS`.
    fn conditional(&mut self) -> bool {
        self.accept_any(&["IF NOT EXISTS", "IF EXISTS", "IF EMPTY"])
            .is_some()
    }

    /// Name of an object: `book`, `library.book`, `'u'@'%'`, a parameter of
    /// ClickHouse.
    fn object_name(&mut self, kind: ObjectKind) -> Option<Name> {
        if matches!(kind, K::User | K::Role) {
            return self.account();
        }
        if matches!(self.kind(0), Some(TokenKind::String(_))) && self.engine != Postgresql {
            let span = self.here();
            let value = self.string_value(0);
            self.at += 1;
            return Some(Name {
                span,
                parts: vec![Ident {
                    span,
                    value,
                    quoted: true,
                }],
            });
        }
        // `t`, `db.t`, and the reserved words that no doubt surrounds.
        self.name()
    }

    /// Account: `u`, `'u'@'%'`, `CURRENT_USER`.
    pub(super) fn account(&mut self) -> Option<Name> {
        let start = self.at;
        let mut name = if let Some(TokenKind::String(_)) = self.kind(0) {
            let span = self.here();
            let value = self.string_value(0);
            self.at += 1;
            Ident {
                span,
                value,
                quoted: true,
            }
        } else {
            let role = if self.is_any(0, &["CURRENT_USER", "CURRENT_ROLE"]) {
                WordRole::Keyword
            } else {
                WordRole::Name
            };
            let name = self.any_ident()?;
            self.roles[self.at - 1] = role;
            name
        };
        if self.is_symbol(0, "(") && self.is_symbol(1, ")") {
            self.at += 2;
        }
        // `@'%'`, `@localhost`, in one token or in two.
        let host = self.text(0);
        if host.starts_with('@') {
            let host = host.trim_start_matches('@').to_string();
            self.at += 1;
            let host = if host.is_empty() {
                let host = self.string_or_name();
                host.unwrap_or_default()
            } else {
                host.trim_matches(['\'', '"', '`']).to_string()
            };
            name.value = format!("{}@{host}", name.value);
        }
        name.span = self.span_from(start);
        Some(Name {
            span: name.span,
            parts: vec![name],
        })
    }

    pub(super) fn string_or_name(&mut self) -> Option<String> {
        if let Some(TokenKind::String(_)) = self.kind(0) {
            let value = self.string_value(0);
            self.at += 1;
            return Some(value);
        }
        self.any_ident().map(|ident| ident.value)
    }

    /// Names separated by commas, each with the types of its arguments
    /// (`f(int), g()`).
    fn object_names(&mut self, object: &mut Object) {
        loop {
            match self.object_name(object.object) {
                Some(name) => object.names.push(name),
                None => {
                    if !has_odd_name(object.object) {
                        self.error(ErrorCode::ExpectedName);
                    }
                    return;
                }
            }
            if has_arguments(object.object) {
                self.skip_parentheses();
            }
            if !self.accept_symbol(",") {
                return;
            }
        }
    }

    // CREATE.

    fn create(&mut self, start: usize) -> Option<Object> {
        let mut object = self.header(Action::Create)?;
        object.conditional = self.conditional();
        // `CREATE USER OR REPLACE u` of ClickHouse.
        object.replace |= self.engine == Clickhouse && self.accept("OR REPLACE");
        if self.engine == Clickhouse && !object.conditional {
            object.conditional = self.conditional();
        }
        self.created_name(&mut object);
        self.stored_secret(&mut object, start, "IN");
        self.on_cluster();
        match object.object {
            K::Table | K::ForeignTable | K::Dictionary => self.create_table(&mut object),
            K::View | K::MaterializedView | K::JsonDualityView => self.create_view(&mut object),
            K::Index => self.create_index(&mut object),
            K::Trigger => self.create_trigger(&mut object),
            K::Event => {
                self.skip_until(|parser| parser.is_word(0, "DO"));
                if self.accept("DO") {
                    object.body.push(self.routine_body());
                } else {
                    self.expected("DO");
                }
            }
            K::Function | K::Procedure | K::Macro => self.create_routine(&mut object),
            K::Policy => {
                if self.accept("ON") {
                    object.table = self.name();
                }
                self.options();
            }
            K::Rule => self.create_rule(&mut object),
            K::Package => self.create_package(&mut object),
            K::Schema if self.engine == Postgresql => {
                self.options();
                while self.is_any(0, &["CREATE", "GRANT"]) {
                    let element = self.statement();
                    object.body.push(element);
                }
            }
            K::User | K::Role | K::Quota | K::Profile => {
                // `CREATE USER u, v`: some engines take several.
                while self.is_symbol(0, ",") {
                    self.pass(1);
                    object.names.extend(self.object_name(object.object));
                    self.skip_until(|parser| parser.is_symbol(0, ","));
                }
                self.skip_rest();
            }
            _ => self.options(),
        }
        self.must_have_name(&object, start);
        Some(object)
    }

    /// Notes a missing name, where none is needed otherwise.
    fn must_have_name(&mut self, object: &Object, start: usize) {
        if object.names.is_empty() && !has_odd_name(object.object) {
            let end = self.at;
            self.at = (start + 1).min(self.tokens.len());
            while self.at < end && self.kind(0) == Some(TokenKind::Word) {
                self.at += 1;
            }
            self.error(ErrorCode::ExpectedName);
            self.at = end;
        }
    }

    fn created_name(&mut self, object: &mut Object) {
        let unnamed = match object.object {
            // `CREATE INDEX ON t (a)`.
            K::Index | K::Statistics => self.is_word(0, "ON"),
            K::Schema => self.is_word(0, "AUTHORIZATION"),
            K::UserMapping => self.is_word(0, "FOR"),
            K::Secret => self.is_symbol(0, "("),
            K::Cast | K::Operator | K::Transform | K::SpatialReferenceSystem => true,
            _ => false,
        };
        if !unnamed {
            object.names.extend(self.object_name(object.object));
        }
    }

    /// `PERSISTENT SECRET s`, `SECRET s IN local_file` (DuckDB): is the
    /// secret one of the session? `before` precedes its storage.
    fn stored_secret(&mut self, object: &mut Object, start: usize, before: &str) {
        if object.object != K::Secret {
            return;
        }
        let kept = self.tokens[start..self.at]
            .iter()
            .any(|token| token.span.of(self.text).eq_ignore_ascii_case("PERSISTENT"));
        let elsewhere = self.accept(before) && !self.is_word(0, "MEMORY");
        object.temporary = !kept && !elsewhere;
    }

    /// `ON CLUSTER c` (ClickHouse).
    fn on_cluster(&mut self) {
        if self.engine == Clickhouse && self.accept("ON CLUSTER") {
            self.string_or_name();
        }
    }

    /// Goes past the options of an object, up to the end or, in PostgreSQL,
    /// to the next element of a `CREATE SCHEMA`.
    fn options(&mut self) {
        self.skip_until(|parser| {
            parser.is_symbol(0, ";")
                || parser.engine == Postgresql && parser.is_any(0, &["CREATE", "GRANT"])
                || parser.are_words(0, "PARALLEL WITH")
        });
    }

    /// Goes past the options of a table or a view, up to the query it holds.
    fn options_and_query(&mut self, object: &mut Object) {
        self.skip_until(|parser| {
            parser.is_any(0, &["AS", "SELECT"])
                || parser.is_symbol(0, ";")
                || parser.is_word(0, "WITH") && parser.is_word(2, "AS")
                || parser.is_symbol(0, "(") && parser.parenthesis_opens_query(0)
                || parser.are_words(0, "PARALLEL WITH")
                || parser.engine == Postgresql && parser.is_any(0, &["CREATE", "GRANT"])
        });
        // `CREATE TABLE t AS u ENGINE = Memory` of ClickHouse.
        if self.engine == Clickhouse && self.is_word(0, "AS") && !self.starts_query_at(1) {
            self.pass(1);
            self.name();
            self.skip_parentheses();
            return self.options_and_query(object);
        }
        self.accept("AS");
        if self.starts_query() {
            let start = self.at;
            let query = self.query();
            object.body.push(Statement {
                span: self.span_from(start),
                kind: StatementKind::Query(Box::new(query)),
            });
        } else if self.engine == Postgresql && self.is_word(0, "EXECUTE") {
            let statement = self.statement();
            object.body.push(statement);
        }
        // `WITH NO DATA`, `WITH CHECK OPTION`, `COMMENT 'x'`.
        self.options();
    }

    fn create_table(&mut self, object: &mut Object) {
        // `CREATE TABLE p PARTITION OF t`, `CREATE TABLE t OF type`.
        if self.accept("PARTITION OF") || self.engine == Postgresql && self.accept("OF") {
            self.name();
        }
        // `CREATE TABLE t FROM 'path' (...)`, `UUID 'x'` (ClickHouse).
        if self.engine == Clickhouse {
            self.skip_until(|parser| {
                parser.is_symbol(0, "(")
                    || !parser.is_any(0, &["FROM", "UUID"])
                        && !matches!(parser.kind(0), Some(TokenKind::String(_)))
            });
        }
        if self.is_symbol(0, "(") && !self.parenthesis_opens_query(0) {
            self.columns(object);
        }
        self.options_and_query(object);
    }

    /// `(a INT NOT NULL, PRIMARY KEY (a))`.
    fn columns(&mut self, object: &mut Object) {
        self.expect_symbol("(");
        while !self.is_symbol(0, ")") && !self.at_end() {
            let at = self.at;
            if let Some(name) = self.accept_constraint() {
                let extra = self.extra(at, name, |parser| {
                    parser.skip_until(|parser| parser.is_symbol(0, ","));
                    Vec::new()
                });
                object.extras.push(extra);
            } else {
                let column = self.column_definition();
                object.columns.push(column);
            }
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.close(")");
    }

    fn accept_constraint(&mut self) -> Option<&'static str> {
        // `key INT`: a word followed by a type names a column, where the
        // engine does not reserve it.
        let reserved = self.dialect.is_reserved(self.text(0));
        CONSTRAINTS
            .iter()
            .filter(|(_, engines)| engines.contains(&self.engine))
            .find(|(words, _)| {
                self.are_words(0, words)
                    && (reserved
                        || words.contains(' ')
                        || self.is_symbol(1, "(")
                        || self.engine == Clickhouse && self.kind(2) != Some(TokenKind::Symbol))
            })
            .map(|&(words, _)| words)
    }

    fn column_definition(&mut self) -> ColumnDefinition {
        let start = self.at;
        let name = self.expect_ident();
        let option = |parser: &Self| {
            parser.at_end()
                || parser.is_symbol(0, ",")
                || parser.is_symbol(0, ")")
                || parser.is_any(0, COLUMN_OPTIONS)
        };
        let data_type = if option(self) {
            None
        } else {
            let errors = self.errors.len();
            let data_type = self.data_type();
            // SQLite takes any words for a type.
            if self.engine == Sqlite {
                self.errors.truncate(errors);
                self.skip_until(option);
            }
            Some(data_type)
        };
        let mut extras = Vec::new();
        while !self.at_end() && !self.is_symbol(0, ",") && !self.is_symbol(0, ")") {
            let at = self.at;
            // `ON DELETE SET DEFAULT` holds no value.
            if self.accept("SET DEFAULT") {
                continue;
            }
            if let Some(name) =
                self.accept_any(&["DEFAULT", "CHECK", "AS", "ALIAS", "MATERIALIZED"])
            {
                // `AS IDENTITY` and `DEFAULT AS IDENTITY` hold no value.
                if self.is_any(0, &["IDENTITY", "AS"]) {
                    continue;
                }
                let extra = self.extra(at, name, |parser| {
                    vec![parser.expression_from(super::precedence::POSITION)]
                });
                extras.push(extra);
            } else {
                self.at += 1;
                // Every bracket goes with its content.
                self.skip_parentheses();
            }
        }
        ColumnDefinition {
            span: self.span_from(start),
            name,
            data_type,
            extras,
        }
    }

    fn create_view(&mut self, object: &mut Object) {
        self.options_and_query(object);
        if object.body.is_empty() && self.engine != Clickhouse {
            self.expected("AS");
        }
    }

    /// `[USING btree] ON t (a, b)`.
    fn create_index(&mut self, object: &mut Object) {
        self.skip_until(|parser| parser.is_word(0, "ON"));
        if !self.expect("ON") {
            return;
        }
        self.accept("ONLY");
        object.table = self.name();
        if object.table.is_none() {
            self.error(ErrorCode::ExpectedTable);
        }
        self.on_cluster();
        if self.accept("USING") {
            self.expect_ident();
        }
        let start = self.at;
        if self.is_symbol(0, "(") {
            let columns = self.extra(start, "COLUMNS", |parser| {
                parser.parenthesized(Self::index_column)
            });
            object.extras.push(columns);
        } else if self.engine != Clickhouse {
            self.expected("(");
        }
        self.skip_until(|parser| {
            parser.is_any(0, &["WHERE", "CREATE", "GRANT"])
                || parser.is_symbol(0, ";")
                || parser.are_words(0, "PARALLEL WITH")
        });
        let start = self.at;
        if self.accept("WHERE") {
            let filter = self.extra(start, "WHERE", |parser| vec![parser.expression()]);
            object.extras.push(filter);
        }
        self.options();
    }

    /// `BEFORE INSERT ON t FOR EACH ROW ...`.
    fn create_trigger(&mut self, object: &mut Object) {
        self.skip_until(|parser| parser.is_word(0, "ON"));
        if !self.expect("ON") {
            return;
        }
        object.table = self.name();
        match self.engine {
            MySql | MariaDb => {
                self.expect("FOR EACH ROW");
                if self.accept_any(&["FOLLOWS", "PRECEDES"]).is_some() {
                    self.expect_ident();
                }
                object.body.push(self.routine_body());
            }
            Sqlite => {
                self.accept("FOR EACH ROW");
                let start = self.at;
                if self.accept("WHEN") {
                    let when = self.extra(start, "WHEN", |parser| vec![parser.expression()]);
                    object.extras.push(when);
                }
                self.expect("BEGIN");
                self.routine_statements(object);
                self.expect("END");
            }
            _ => self.options(),
        }
    }

    /// Parameters, then the body.
    fn create_routine(&mut self, object: &mut Object) {
        self.skip_parentheses();
        let start = self.at;
        match self.engine {
            MySql | MariaDb => {
                if self.accept("RETURNS") {
                    self.data_type();
                }
                let library = self.at;
                if self.accept("SONAME") {
                    let file = self.extra(library, "SONAME", |parser| vec![parser.expression()]);
                    object.extras.push(file);
                    return;
                }
                // `LANGUAGE JAVASCRIPT AS $$...$$`: a body that is no SQL.
                if self.characteristics() {
                    object.body.push(self.routine_body());
                } else {
                    self.skip_rest();
                }
            }
            Duckdb | Clickhouse => {
                self.expect("AS");
                if self.accept("TABLE") {
                    let statement = self.statement();
                    object.body.push(statement);
                } else {
                    let value = self.extra(start, "AS", |parser| vec![parser.expression()]);
                    object.extras.push(value);
                }
                // `CREATE MACRO f(a) AS a, (a, b) AS a + b`: overloads.
                self.skip_rest();
            }
            _ => {
                self.skip_until(|parser| {
                    parser.are_words(0, "BEGIN ATOMIC") || parser.is_symbol(0, ";")
                });
                if self.accept("BEGIN ATOMIC") {
                    self.routine_statements(object);
                    self.expect("END");
                    self.skip_rest();
                }
            }
        }
    }

    /// Statements of a body up to its `END`, each one ended by a `;`.
    fn routine_statements(&mut self, object: &mut Object) {
        while !self.is_word(0, "END") && !self.at_end() {
            let at = self.at;
            if self.engine == Postgresql && self.accept("RETURN") {
                let value = self.extra(at, "RETURN", |parser| vec![parser.expression()]);
                object.extras.push(value);
            } else {
                let statement = self.statement();
                object.body.push(statement);
            }
            if !self.expect_symbol(";") {
                self.skip_rest();
                self.accept_symbol(";");
            }
            if self.at == at {
                break;
            }
        }
    }

    /// Routines and variables of a package of MariaDB, up to its `END`; the
    /// package itself has no body for its routines.
    fn create_package(&mut self, object: &mut Object) {
        self.characteristics();
        // `AS` and `RETURN` are those of the mode ORACLE.
        self.accept_any(&["AS", "IS"]);
        while !self.is_word(0, "END") && !self.at_end() {
            let at = self.at;
            if self.accept_any(&["PROCEDURE", "FUNCTION"]).is_some() {
                self.expect_ident();
                self.skip_parentheses();
                if self.accept_any(&["RETURNS", "RETURN"]).is_some() {
                    self.data_type();
                }
                if self.characteristics() && !self.is_symbol(0, ";") {
                    object.body.push(self.routine_body());
                }
            } else {
                object.body.push(self.routine_body());
            }
            self.expect_symbol(";");
            if self.at == at {
                break;
            }
        }
        self.expect("END");
    }

    /// Goes past the characteristics of a routine of MySQL and MariaDB;
    /// `false` when its body is no SQL.
    fn characteristics(&mut self) -> bool {
        loop {
            if self.accept_any(&["AS", "USING"]).is_some() {
                return false;
            }
            if self.accept("COMMENT") || self.accept("LANGUAGE") || self.accept("SQL SECURITY") {
                self.at = (self.at + 1).min(self.tokens.len());
            } else if self
                .accept_any(&[
                    "NOT DETERMINISTIC",
                    "DETERMINISTIC",
                    "CONTAINS SQL",
                    "NO SQL",
                    "READS SQL DATA",
                    "MODIFIES SQL DATA",
                    "AGGREGATE NONE",
                    "AGGREGATE GROUP",
                ])
                .is_none()
            {
                return true;
            }
        }
    }

    /// `AS ON UPDATE TO t WHERE a DO ALSO ...` (PostgreSQL).
    fn create_rule(&mut self, object: &mut Object) {
        self.expect("AS ON");
        self.accept_any(&["SELECT", "INSERT", "UPDATE", "DELETE"]);
        self.expect("TO");
        object.table = self.name();
        if self.accept("WHERE") {
            self.expression();
        }
        self.expect("DO");
        self.accept_any(&["ALSO", "INSTEAD"]);
        if self.accept("NOTHING") {
            return;
        }
        if self.is_symbol(0, "(") {
            self.at += 1;
            while !self.is_symbol(0, ")") && !self.at_end() {
                let statement = self.statement();
                object.body.push(statement);
                if !self.accept_symbol(";") {
                    break;
                }
            }
            self.close(")");
        } else {
            let statement = self.statement();
            object.body.push(statement);
        }
    }

    // ALTER.

    fn alter(&mut self, start: usize) -> Option<Object> {
        // `ALTER SESSION`, `ALTER INSTANCE`: a command.
        let mut object = self.header(Action::Alter)?;
        if object.object == K::Instance {
            return None;
        }
        object.conditional = self.conditional();
        self.accept("ONLY");
        // `ALTER TABLE ALL IN TABLESPACE a`, `ALTER DATABASE CHARACTER SET x`.
        let all = self.are_words(0, "ALL IN TABLESPACE");
        let unnamed = object.object == K::Database
            && self.engine.is_mysql_family()
            && self.is_any(
                0,
                &[
                    "CHARACTER",
                    "CHARSET",
                    "COLLATE",
                    "DEFAULT",
                    "ENCRYPTION",
                    "READ",
                ],
            );
        let odd = matches!(
            object.object,
            K::UserMapping | K::DefaultPrivileges | K::System | K::LargeObject | K::Operator
        );
        if !(all || unnamed || odd) {
            object.names.extend(self.object_name(object.object));
            if has_arguments(object.object) {
                self.skip_parentheses();
            }
            self.must_have_name(&object, start);
        }
        self.accept_symbol("*");
        self.on_cluster();
        if self.accept("ON") {
            // The table of a trigger, a policy, a rule.
            object.table = self.name();
        }
        match object.object {
            K::Table | K::ForeignTable => self.alter_commands(&mut object),
            K::View | K::MaterializedView if self.engine != Postgresql => {
                if self.engine == Clickhouse {
                    self.alter_commands(&mut object);
                } else {
                    self.options_and_query(&mut object);
                }
            }
            K::Event => {
                self.skip_until(|parser| parser.is_word(0, "DO"));
                if self.accept("DO") {
                    object.body.push(self.routine_body());
                }
            }
            // `ALTER DEFAULT PRIVILEGES ... GRANT ...`.
            K::DefaultPrivileges => self.skip_rest(),
            _ => {
                self.renamed(&mut object);
                self.options();
            }
        }
        Some(object)
    }

    /// `RENAME TO u`.
    fn renamed(&mut self, object: &mut Object) {
        if self.are_words(0, "RENAME TO") {
            self.pass(2);
            object.new_names.extend(self.object_name(object.object));
        }
    }

    /// `ADD COLUMN a INT, DROP COLUMN b`.
    fn alter_commands(&mut self, object: &mut Object) {
        loop {
            // ClickHouse takes each command between parentheses.
            let nested = self.engine == Clickhouse && self.accept_symbol("(");
            let start = self.at;
            let name = ALTER_COMMANDS
                .iter()
                .find(|word| self.is_word(0, word))
                .copied();
            let extra = match name {
                Some("UPDATE") if self.engine == Clickhouse => {
                    self.pass(1);
                    self.extra(start, "UPDATE", Self::mutation)
                }
                Some("DELETE") if self.engine == Clickhouse => {
                    self.pass(1);
                    self.extra(start, "DELETE", |parser| parser.mutation_filter(Vec::new()))
                }
                Some("ADD") => {
                    self.pass(1);
                    self.accept("COLUMN");
                    self.conditional();
                    self.added(object, start)
                }
                _ => {
                    self.known_table_option();
                    self.renamed(object);
                    self.extra(start, name.unwrap_or_default(), |parser| {
                        parser.skip_command();
                        Vec::new()
                    })
                }
            };
            if self.at == start {
                self.error(ErrorCode::ExpectedCommand);
            }
            object.extras.push(extra);
            if nested {
                self.close(")");
            }
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.options();
    }

    /// Notes an error on an option of a table that MySQL does not know:
    /// `COMMMENT = 'x'`. Those of MariaDB are open to its engines.
    fn known_table_option(&mut self) {
        let valued = self.is_symbol(1, "=") || matches!(self.kind(1), Some(TokenKind::String(_)));
        if self.engine == MySql && valued && !self.is_any(0, TABLE_OPTIONS) {
            self.error(ErrorCode::ExpectedCommand);
        }
    }

    /// What an `ADD` adds: a column, or anything else.
    fn added(&mut self, object: &mut Object, start: usize) -> Extra {
        let constraint = self.is_symbol(0, "(")
            || self.is_any(
                0,
                &["PARTITION", "SYSTEM", "INDEX", "PROJECTION", "STATISTICS"],
            )
            || self.accept_constraint().is_some();
        if !constraint && self.kind(0).is_some() {
            let column = self.column_definition();
            object.columns.push(column);
        }
        self.extra(start, "ADD", |parser| {
            parser.skip_command();
            Vec::new()
        })
    }

    /// Goes to the comma that ends a command of an `ALTER`.
    fn skip_command(&mut self) {
        self.skip_until(|parser| {
            parser.is_symbol(0, ",")
                || parser.is_symbol(0, ";")
                || parser.are_words(0, "PARALLEL WITH")
        });
    }

    /// `UPDATE a = 1, b = 2 WHERE c = 3` of an `ALTER TABLE` of ClickHouse.
    fn mutation(&mut self) -> Vec<Expr> {
        let assignments = self.list(Self::assignment);
        let exprs = assignments
            .into_iter()
            .flat_map(|assignment| [assignment.target, assignment.value])
            .collect();
        self.mutation_filter(exprs)
    }

    fn mutation_filter(&mut self, mut exprs: Vec<Expr>) -> Vec<Expr> {
        if self.accept("IN PARTITION") {
            exprs.push(self.expression());
        }
        if self.expect("WHERE") {
            exprs.push(self.expression());
        }
        exprs
    }

    // The other actions.

    fn dropped(&mut self, start: usize, action: Action) -> Option<Object> {
        let mut object = self.header(action)?;
        // `DROP INDEX CONCURRENTLY i`.
        self.accept("CONCURRENTLY");
        object.conditional = self.conditional();
        match object.object {
            K::Index => {
                self.dropped_index(&mut object);
            }
            K::Cast | K::Operator | K::Transform | K::UserMapping => {}
            _ => self.object_names(&mut object),
        }
        self.must_have_name(&object, start);
        self.stored_secret(&mut object, start, "FROM");
        self.on_cluster();
        if self.accept("ON") {
            object.table = self.name();
        }
        // Nothing follows the name of these in MySQL and MariaDB.
        let bare = matches!(
            object.object,
            K::Database | K::Event | K::Function | K::Procedure | K::Trigger
        );
        if !(bare && self.engine.is_mysql_family()) {
            self.options();
        }
        Some(object)
    }

    /// `i ON t`, `i, j`, `t.i` (DuckDB, SQLite: the schema of the index).
    fn dropped_index(&mut self, object: &mut Object) {
        while let Some(name) = self.any_name() {
            object.names.push(name);
            if !self.accept_symbol(",") {
                break;
            }
        }
    }

    /// A name whose first part may be reserved: `` DROP INDEX `PRIMARY` ``.
    fn any_name(&mut self) -> Option<Name> {
        let start = self.at;
        let first = self.any_ident()?;
        Some(self.name_after(start, first))
    }

    fn truncate(&mut self) -> Option<Object> {
        if self.engine == Sqlite {
            return None;
        }
        let clickhouse = self.engine == Clickhouse;
        let mut object = Self::bare_object(Action::Truncate, K::Table);
        let tables = clickhouse
            .then(|| self.extra_words(&["ALL TABLES FROM", "TABLES FROM"]))
            .flatten();
        if tables.is_some() || clickhouse && self.accept("DATABASE") {
            object.object = K::Database;
            object.extras.extend(tables);
        } else {
            object.temporary = self.accept("TEMPORARY");
            self.accept("TABLE");
        }
        object.conditional = self.conditional();
        loop {
            self.accept("ONLY");
            let Some(name) = self.name() else {
                self.error(ErrorCode::ExpectedTable);
                break;
            };
            object.names.push(name);
            self.accept_symbol("*");
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.on_cluster();
        self.options();
        Some(object)
    }

    /// `RENAME TABLE a TO b, c TO d`.
    fn rename(&mut self) -> Option<Object> {
        let kind = if self.accept("TABLES") {
            K::Table
        } else {
            self.object_kind()?
        };
        let mut object = Self::bare_object(Action::Rename, kind);
        loop {
            object.conditional |= self.conditional();
            let Some(name) = self.object_name(kind) else {
                self.error(ErrorCode::ExpectedName);
                break;
            };
            object.names.push(name);
            // `WAIT 5`, `NOWAIT` (MariaDB).
            self.skip_until(|parser| parser.is_word(0, "TO") || parser.is_symbol(0, ","));
            self.expect("TO");
            object.new_names.extend(self.object_name(kind));
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.options();
        Some(object)
    }

    /// `EXCHANGE TABLES a AND b` (ClickHouse).
    fn exchange(&mut self) -> Option<Object> {
        let kind = match self.accept_any(&["TABLES", "DICTIONARIES"])? {
            "TABLES" => K::Table,
            _ => K::Dictionary,
        };
        let mut object = Self::bare_object(Action::Rename, kind);
        object.names.extend(self.name());
        self.expect("AND");
        object.new_names.extend(self.name());
        self.options();
        Some(object)
    }

    /// `COMMENT ON TABLE t IS 'x'`.
    fn comment(&mut self) -> Option<Object> {
        if !self.engine.is_postgresql_family() {
            return None;
        }
        let kind = self.object_kind()?;
        let mut object = Self::bare_object(Action::Alter, kind);
        object.names.extend(self.object_name(kind));
        self.skip_until(|parser| parser.is_any(0, &["ON", "IS"]));
        if self.accept("ON") {
            self.accept("DOMAIN");
            object.table = self.name();
        }
        let start = self.at;
        self.skip_until(|parser| parser.is_word(0, "IS"));
        self.expect("IS");
        let comment = self.extra(start, "COMMENT", |parser| {
            vec![parser.expression_from(POSTFIX)]
        });
        object.extras.push(comment);
        Some(object)
    }
}

/// Words that end the type of a column.
#[rustfmt::skip]
const COLUMN_OPTIONS: &[&str] = &[
    "NOT", "NULL", "DEFAULT", "CHECK", "AS", "GENERATED", "PRIMARY", "UNIQUE", "REFERENCES",
    "COLLATE", "CONSTRAINT", "COMMENT", "ALIAS", "MATERIALIZED", "EPHEMERAL", "CODEC", "TTL",
    "AUTO_INCREMENT", "INVISIBLE", "WITH", "FIRST", "AFTER",
];

/// Has the kind a name that is no plain one, or none: a cast, an operator?
fn has_odd_name(kind: ObjectKind) -> bool {
    matches!(
        kind,
        K::Cast
            | K::Database
            | K::DefaultPrivileges
            | K::Index
            | K::LargeObject
            | K::Operator
            | K::Role
            | K::Schema
            | K::Secret
            | K::SpatialReferenceSystem
            | K::Statistics
            | K::System
            | K::Transform
            | K::User
            | K::UserMapping
    )
}

/// Do types follow the name of the object: `DROP FUNCTION f(int)`?
fn has_arguments(kind: ObjectKind) -> bool {
    matches!(
        kind,
        K::Function | K::Procedure | K::Routine | K::Aggregate | K::Macro
    )
}
