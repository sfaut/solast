//! Commands of the engines, by their first words (`commands.rs`): `SHOW`,
//! `SET`, `BEGIN`, `EXPLAIN`, `COPY`, `VACUUM`...
//!
//! What matters to whoever uses the tree is read: the tables, the settings
//! with their values, the statement that an `EXPLAIN` or a `PREPARE` holds.
//! The options are gone past: the server checks them.

use super::Parser;
use super::commands::COMMANDS;
use super::features::Feature;
use super::precedence::POSTFIX;
use crate::dialect::Engine;
use crate::effect::Effect;
use crate::error::ErrorCode;
use crate::token::{Span, TokenKind};
use crate::tree::{
    Command, Expr, ExprKind, Extra, Ident, Name, Scope, Setting, Statement, StatementKind,
};

/// Words that open a statement that another one holds.
const STATEMENTS: &[&str] = &[
    "SELECT", "WITH", "VALUES", "INSERT", "REPLACE", "UPDATE", "DELETE", "MERGE", "CREATE",
    "ALTER", "DROP", "EXECUTE", "CALL", "DECLARE", "REFRESH", "PIVOT", "UNPIVOT", "SET",
    "TRUNCATE", "RENAME", "OPTIMIZE", "EXPLAIN", "SHOW", "BEGIN", "EXCHANGE", "GRANT", "REVOKE",
    "ATTACH", "DETACH",
];

/// Background work of ClickHouse that `SYSTEM STOP` suspends; `LISTEN` closes
/// the server.
const BACKGROUND: &[&str] = &[
    "MERGES",
    "TTL",
    "FETCHES",
    "MOVES",
    "REPLICATED",
    "REPLICATION",
    "DISTRIBUTED",
    "PULLING",
    "CLEANUP",
    "VIEW",
    "VIEWS",
    "VIRTUAL",
    "REDUCE",
];

impl Parser<'_> {
    /// The command at the next token, `None` (nothing read) for one that the
    /// engine does not have.
    pub(super) fn command(&mut self) -> Option<StatementKind> {
        let &(name, _, effect, reader) = COMMANDS
            .iter()
            .find(|(words, engines, ..)| engines.contains(&self.engine) && self.accept(words))?;
        let mut command = Command {
            name,
            effect,
            names: Vec::new(),
            settings: Vec::new(),
            extras: Vec::new(),
            body: Vec::new(),
        };
        self.read_rest(reader, &mut command);
        Some(StatementKind::Command(Box::new(command)))
    }

    /// `CREATE ... PARALLEL WITH CREATE ...` (ClickHouse): the first
    /// statement is read.
    pub(super) fn parallel(&mut self, first: Statement) -> Statement {
        let mut body = vec![first];
        while self.accept("PARALLEL WITH") {
            body.push(self.statement());
        }
        if body.len() == 1 {
            return body.remove(0);
        }
        Statement {
            span: self.span_to_here(body[0].span),
            kind: StatementKind::Command(Box::new(Command {
                name: "PARALLEL WITH",
                effect: Effect::Read,
                names: Vec::new(),
                settings: Vec::new(),
                extras: Vec::new(),
                body,
            })),
        }
    }

    // Readers.

    /// Goes past the rest.
    pub(super) fn rest(&mut self, _: &mut Command) {
        self.skip_rest();
    }

    /// Options `(...)` and words, tables, then the rest.
    pub(super) fn maintained(&mut self, command: &mut Command) {
        self.skip_parentheses();
        while self
            .accept_any(&[
                "NO_WRITE_TO_BINLOG",
                "LOCAL",
                "TABLES",
                "TABLE",
                "VIEW",
                "FULL",
                "FREEZE",
                "VERBOSE",
                "ANALYZE",
                "SKIP_LOCKED",
                "CONCURRENTLY",
            ])
            .is_some()
        {}
        self.named(command);
    }

    /// `VACUUM t`, `VACUUM INTO 'file'` (SQLite).
    pub(super) fn vacuumed(&mut self, command: &mut Command) {
        if self.engine == Engine::Sqlite {
            if !self.is_word(0, "INTO") {
                self.ident();
            }
            let start = self.at;
            if self.accept("INTO") {
                command.effect = Effect::FileWrite;
                let file = self.extra(start, "INTO", |parser| vec![parser.expression()]);
                command.extras.push(file);
            }
            return;
        }
        self.maintained(command);
    }

    /// Tables, then the rest.
    pub(super) fn named(&mut self, command: &mut Command) {
        self.accept("IF EXISTS");
        self.accept("ONLY");
        while let Some(name) = self.name() {
            command.names.push(name);
            // `t (a, b)`, `t AS x READ`, `t INDEX (i)`.
            self.skip_until(|parser| {
                parser.is_symbol(0, ",") || parser.is_symbol(0, ";") || parser.is_word(0, "IN")
            });
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.skip_rest();
    }

    /// `1, SLEEP(2)`.
    pub(super) fn expressions(&mut self, command: &mut Command) {
        let start = self.at;
        let exprs = self.extra(start, "VALUES", |parser| parser.list(Self::expression));
        command.extras.push(exprs);
        self.skip_rest();
    }

    /// Rest of a read, with the clauses of ClickHouse on its output.
    pub(super) fn shown(&mut self, command: &mut Command) {
        self.skip_until(|parser| {
            parser.is_symbol(0, ";")
                || parser.engine == Engine::Clickhouse
                    && (parser.is_word(0, "FORMAT") || parser.are_words(0, "INTO OUTFILE"))
        });
        self.output(command);
    }

    fn output(&mut self, command: &mut Command) {
        if self.engine != Engine::Clickhouse {
            return;
        }
        for (words, name) in [("INTO OUTFILE", "INTO OUTFILE"), ("FORMAT", "FORMAT")] {
            let start = self.at;
            if self.accept(words) {
                let extra = self.extra(start, name, |parser| {
                    parser.skip_until(|parser| {
                        parser.is_word(0, "FORMAT") || parser.is_symbol(0, ";")
                    });
                    Vec::new()
                });
                command.extras.push(extra);
            }
        }
    }

    /// Statement, table or nothing after `EXPLAIN`, `DESCRIBE`, `SUMMARIZE`
    /// and the `ANALYZE` of MariaDB.
    pub(super) fn explained(&mut self, command: &mut Command) {
        let mut runs = command.name == "ANALYZE";
        // The options, up to a statement or a name.
        loop {
            let at = self.at;
            if self.is_symbol(0, "(") && !self.parenthesis_opens_query(0) {
                // `(ANALYZE, COSTS off)`, `(ANALYZE false)`.
                let mut n = 1;
                while !self.is_symbol(n, ")") && self.kind(n).is_some() {
                    runs |= self.is_word(n, "ANALYZE")
                        && !self.is_any(n + 1, &["FALSE", "OFF"])
                        && self.text(n + 1) != "0";
                    n += 1;
                }
                self.skip_parentheses();
            } else if self.is_word(0, "ANALYZE") && self.engine != Engine::Clickhouse {
                self.pass(1);
                runs = true;
            } else if self.is_any(0, EXPLAIN_OPTIONS)
                && !self.is_symbol(1, ".")
                && self.at + 1 < self.tokens.len()
            {
                self.pass(1);
                if self.accept_symbol("=") {
                    self.at = (self.at + 1).min(self.tokens.len());
                }
            } else if self.is_symbol(1, "=") {
                // `indexes = 1` of ClickHouse.
                self.at += 3;
                self.accept_symbol(",");
            }
            if self.at == at {
                break;
            }
        }
        self.at = self.at.min(self.tokens.len());
        if runs && command.name != "ANALYZE" {
            self.uses(Feature::ExplainAnalyze, self.here());
            command.name = "EXPLAIN ANALYZE";
        }
        if self.accept("FOR") {
            // `FOR CONNECTION 12`, `FOR SCHEMA s SELECT ...`.
            if self.accept_any(&["SCHEMA", "DATABASE"]).is_some() {
                self.expect_ident();
            } else {
                return self.skip_rest();
            }
        }
        if self.starts_query() || self.is_any(0, STATEMENTS) && !self.at_last() {
            let statement = self.statement();
            command.body.push(statement);
            return self.output(command);
        }
        let start = self.at;
        if let Some(name) = self.name() {
            if self.is_symbol(0, "(") {
                // `DESCRIBE TABLE file('a.csv')`.
                let kind = self.call(name);
                let call = Expr {
                    span: self.span_from(start),
                    kind,
                };
                command.extras.push(Extra {
                    span: call.span,
                    name: "FUNCTION",
                    exprs: vec![call],
                });
            } else {
                command.names.push(name);
            }
            // The column of `DESCRIBE t a`, the options of `EXPLAIN`.
            return self.shown(command);
        }
        if matches!(self.kind(0), Some(TokenKind::String(_))) {
            // `DESCRIBE 'a.csv'` (DuckDB).
            return self.skip_rest();
        }
        if command.name != "DESCRIBE" && command.name != "DESC" || !self.at_end() {
            self.error(ErrorCode::ExpectedQuery);
        }
    }

    /// Is the next token the last one?
    fn at_last(&self) -> bool {
        self.at + 1 >= self.tokens.len()
    }

    /// `PREPARE s AS SELECT 1`, `PREPARE s FROM 'SELECT 1'`.
    pub(super) fn prepared(&mut self, command: &mut Command) {
        self.expect_ident();
        self.skip_parentheses();
        let start = self.at;
        if self.engine.is_mysql_family() {
            self.expect("FROM");
            let text = self.extra(start, "FROM", |parser| vec![parser.expression()]);
            command.extras.push(text);
        } else {
            self.expect("AS");
            let statement = self.statement();
            command.body.push(statement);
        }
    }

    /// `DECLARE c CURSOR FOR SELECT 1`.
    pub(super) fn cursor(&mut self, command: &mut Command) {
        self.skip_until(|parser| parser.is_word(0, "FOR"));
        self.expect("FOR");
        let statement = self.statement();
        command.body.push(statement);
    }

    /// `EXECUTE AS u SELECT 1`, `EXECUTE AS u` (ClickHouse).
    pub(super) fn executed_as(&mut self, command: &mut Command) {
        self.account();
        if !self.at_end() {
            command.effect = Effect::Read;
            let statement = self.statement();
            command.body.push(statement);
        }
    }

    /// `p(1, 2)`, `p`.
    pub(super) fn called(&mut self, command: &mut Command) {
        let start = self.at;
        let Some(name) = self.name() else {
            return self.error(ErrorCode::ExpectedName);
        };
        let kind = if self.is_symbol(0, "(") {
            self.call(name)
        } else {
            ExprKind::Column(name)
        };
        let call = Expr {
            span: self.span_from(start),
            kind,
        };
        command.extras.push(Extra {
            span: call.span,
            name: "CALL",
            exprs: vec![call],
        });
    }

    /// Modes of a transaction, and what follows its first words.
    pub(super) fn transaction(&mut self, command: &mut Command) {
        while !self.at_end() && !self.is_symbol(0, ";") {
            let modes = &["READ WRITE", "READ ONLY", "TO SAVEPOINT", "TO"];
            match self.extra_words(modes) {
                Some(extra) => command.extras.push(extra),
                None => self.at += 1,
            }
        }
    }

    /// `HANDLER t OPEN`, `HANDLER t READ FIRST`.
    pub(super) fn handler(&mut self, command: &mut Command) {
        command.names.extend(self.name());
        if self.is_word(0, "READ") {
            command.effect = Effect::Read;
        } else if !self.is_any(0, &["OPEN", "CLOSE"]) {
            self.expected("OPEN");
        }
        self.skip_rest();
    }

    /// `LOAD DATA LOCAL INFILE 'f' REPLACE INTO TABLE t ...`.
    pub(super) fn loaded(&mut self, command: &mut Command) {
        self.accept_any(&["LOW_PRIORITY", "CONCURRENT"]);
        command.extras.extend(self.extra_words(&["LOCAL"]));
        let start = self.at;
        self.expect("INFILE");
        let file = self.extra(start, "INFILE", |parser| {
            vec![parser.expression_from(POSTFIX)]
        });
        command.extras.push(file);
        command
            .extras
            .extend(self.extra_words(&["REPLACE", "IGNORE"]));
        self.expect("INTO TABLE");
        command.names.extend(self.name());
        self.skip_rest();
    }

    /// `COPY t (a) FROM 'f'`, `COPY (SELECT 1) TO 'f'`.
    pub(super) fn copied(&mut self, command: &mut Command) {
        if self.parenthesis_opens_query(0) || self.is_symbol(0, "(") && self.is_any(1, STATEMENTS) {
            self.at += 1;
            let statement = self.statement();
            command.body.push(statement);
            self.close(")");
        } else if let Some(name) = self.name() {
            command.names.push(name);
            self.skip_parentheses();
        } else {
            self.error(ErrorCode::ExpectedTable);
        }
        let start = self.at;
        let direction = if self.accept("TO") {
            command.name = "COPY TO";
            command.effect = Effect::FileWrite;
            "TO"
        } else {
            self.expect("FROM");
            command.name = "COPY FROM";
            "FROM"
        };
        let target = self
            .extra_words(&["STDIN", "STDOUT", "PROGRAM"])
            .unwrap_or_else(|| {
                self.extra(start, direction, |parser| {
                    vec![parser.expression_from(POSTFIX)]
                })
            });
        command.extras.push(target);
        self.skip_rest();
    }

    /// `ATTACH 'file' AS a (READ_ONLY)`.
    pub(super) fn attached(&mut self, command: &mut Command) {
        self.accept("OR REPLACE");
        self.accept("DATABASE");
        self.accept("IF NOT EXISTS");
        let start = self.at;
        let file = self.extra(start, "FILE", |parser| vec![parser.expression()]);
        command.extras.push(file);
        if self.accept("AS") {
            // SQLite takes an expression for the name.
            if self.engine == Engine::Sqlite {
                self.expression();
            } else {
                self.expect_ident();
            }
        }
        if self.is_symbol(0, "(") {
            command.settings = self.parenthesized(|parser| {
                let start = parser.at;
                let name = parser.expect_ident();
                parser.accept_symbol("=");
                let mut setting = parser.setting(start, Scope::None, name);
                if !parser.is_symbol(0, ",") && !parser.is_symbol(0, ")") {
                    setting.values = vec![parser.expression()];
                }
                setting.span = parser.span_from(start);
                setting
            });
        }
        self.skip_rest();
    }

    /// `RESET REPLICA ALL` deletes what the replica knows of its source.
    pub(super) fn replica_reset(&mut self, command: &mut Command) {
        while !self.at_end() && !self.is_symbol(0, ";") {
            if self.accept("ALL") {
                command.effect = Effect::ReplicationReset;
            } else {
                self.at += 1;
            }
        }
    }

    /// `SYSTEM STOP MERGES`, `SYSTEM DROP MARK CACHE` (ClickHouse).
    pub(super) fn system(&mut self, command: &mut Command) {
        let suspends = self.is_any(0, &["START", "STOP"]) && self.is_any(1, BACKGROUND);
        // Every word up to `CACHE` names it; those of a replica never do.
        let drops_cache = self.is_word(0, "DROP")
            && !self.is_any(1, &["REPLICA", "DATABASE", "CATALOG", "AMBER"])
            && (1..)
                .take_while(|&n| self.kind(n) == Some(TokenKind::Word))
                .any(|n| self.is_any(n, &["CACHE", "CACHES"]));
        if suspends || drops_cache {
            command.effect = Effect::Maintenance;
        }
        self.skip_rest();
    }

    /// `PRAGMA main.cache_size = 1`, `PRAGMA table_info(t)`.
    pub(super) fn pragma(&mut self, command: &mut Command) {
        let start = self.at;
        let Some(name) = self.any_ident() else {
            return self.error(ErrorCode::ExpectedName);
        };
        let name = self.name_after(start, name);
        let mut setting = Setting {
            span: name.span,
            scope: Scope::None,
            name,
            values: Vec::new(),
        };
        // `PRAGMA journal_mode = DELETE`: any word is a value.
        let value = |parser: &mut Self| {
            if parser.kind(0) == Some(TokenKind::Word) && !parser.is_symbol(1, "(") {
                let start = parser.at;
                let first = parser.expect_ident();
                let name = parser.name_after(start, first);
                Expr {
                    span: name.span,
                    kind: ExprKind::Column(name),
                }
            } else {
                parser.expression()
            }
        };
        if self.accept_symbol("=") {
            setting.values = vec![value(self)];
        } else if self.is_symbol(0, "(") {
            command.name = "PRAGMA CALL";
            setting.values = self.parenthesized(value);
        }
        setting.span = self.span_from(start);
        command.settings.push(setting);
    }

    // SET and RESET.

    /// Setting without a value.
    fn setting(&self, start: usize, scope: Scope, name: Ident) -> Setting {
        Setting {
            span: self.span_from(start),
            scope,
            name: Name {
                span: name.span,
                parts: vec![name],
            },
            values: Vec::new(),
        }
    }

    pub(super) fn reset(&mut self, command: &mut Command) {
        if self.accept("ALL") {
            command.name = "RESET ALL";
            return;
        }
        let start = self.at;
        let scope = self.scope();
        command.effect = scope.effect();
        let name = self.expect_ident();
        let name = self.name_after(start, name);
        command.settings.push(Setting {
            span: self.span_from(start),
            scope,
            name,
            values: Vec::new(),
        });
    }

    fn scope(&mut self) -> Scope {
        let words = [
            ("GLOBAL", Scope::Global),
            ("PERSIST_ONLY", Scope::Persist),
            ("PERSIST", Scope::Persist),
            ("SESSION", Scope::Session),
            ("LOCAL", Scope::Local),
            ("VARIABLE", Scope::Variable),
        ];
        for (word, scope) in words {
            // `SET session = 1`: a setting of this name.
            if self.is_word(0, word) && !self.is_symbol(1, "=") && self.accept(word) {
                return scope;
            }
        }
        Scope::None
    }

    pub(super) fn set(&mut self, command: &mut Command) {
        for &(words, name, engines, effect) in SETTINGS {
            if engines.contains(&self.engine) && self.accept(words) {
                command.name = name;
                command.effect = effect;
                if name == "SET TRANSACTION" {
                    return self.transaction(command);
                }
                if name == "SET RESOURCE GROUP" {
                    self.expect_ident();
                    // The threads of others.
                    if self.is_word(0, "FOR") {
                        command.effect = Effect::ServerSettings;
                    }
                }
                return self.skip_rest();
            }
        }
        if self.engine == Engine::MariaDb && self.accept("STATEMENT") {
            command.name = "SET STATEMENT";
            command.effect = Effect::Read;
            command.settings = self.list(Self::assigned);
            self.expect("FOR");
            let statement = self.statement();
            command.body.push(statement);
            return;
        }
        command.settings = self.list(Self::assigned);
        for setting in &command.settings {
            if setting.scope.effect() == Effect::ServerSettings {
                command.effect = Effect::ServerSettings;
            }
        }
    }

    /// `a = 1`, `GLOBAL a = 1`, `@b := 2`, `SESSION c TO d, e`.
    fn assigned(&mut self) -> Setting {
        let start = self.at;
        let mut scope = self.scope();
        let name = if self.kind(0) == Some(TokenKind::Parameter) {
            let (variable, name) = system_variable(self.text(0), self.here());
            self.at += 1;
            if scope == Scope::None {
                scope = variable;
            }
            name
        } else {
            let first = self.expect_ident();
            let mut name = self.name_after(start, first);
            name.span = self.span_from(start);
            name
        };
        let mut values = Vec::new();
        if self.accept_symbol("=") || self.accept_symbol(":=") || self.accept("TO") {
            values.push(self.set_value());
            // PostgreSQL takes a list of values.
            while self.engine == Engine::Postgresql && self.accept_symbol(",") {
                values.push(self.set_value());
            }
        } else {
            self.expected("=");
        }
        Setting {
            span: self.span_from(start),
            scope,
            name,
            values,
        }
    }

    /// A value: an expression, or a bare word, reserved or not (`ON`).
    fn set_value(&mut self) -> Expr {
        let ends = |parser: &Self, n: usize| {
            parser.kind(n).is_none()
                || parser.is_symbol(n, ",")
                || parser.is_symbol(n, ";")
                || parser.is_word(n, "FOR")
        };
        if self.kind(0) == Some(TokenKind::Word) && ends(self, 1) {
            let name = self.expect_ident();
            return Expr {
                span: name.span,
                kind: ExprKind::Column(Name {
                    span: name.span,
                    parts: vec![name],
                }),
            };
        }
        self.expression()
    }
}

/// Words that `EXPLAIN` and `DESCRIBE` take before a statement or a table.
const EXPLAIN_OPTIONS: &[&str] = &[
    "EXTENDED",
    "PARTITIONS",
    "FORMAT",
    "VERBOSE",
    "TABLE",
    "AST",
    "SYNTAX",
    "QUERY",
    "TREE",
    "PLAN",
    "PIPELINE",
    "ESTIMATE",
    "INTO",
];

/// Forms of `SET` that are no assignment: their words, their name, their
/// engines and their effect.
#[rustfmt::skip]
const SETTINGS: &[(&str, &str, &[Engine], Effect)] = &[
    ("GLOBAL TRANSACTION", "SET GLOBAL TRANSACTION", MYSQL, Effect::ServerSettings),
    ("SESSION TRANSACTION", "SET TRANSACTION", MYSQL, Effect::Transaction),
    ("LOCAL TRANSACTION", "SET TRANSACTION", MYSQL, Effect::Transaction),
    ("TRANSACTION", "SET TRANSACTION", SERVERS, Effect::Transaction),
    ("SESSION CHARACTERISTICS AS TRANSACTION", "SET TRANSACTION", POSTGRESQL, Effect::Transaction),
    ("LOCAL TRANSACTION", "SET TRANSACTION", POSTGRESQL, Effect::Transaction),
    ("NAMES", "SET NAMES", &[Engine::MySql, Engine::MariaDb, Engine::Postgresql], Effect::Session),
    ("CHARACTER SET", "SET CHARACTER SET", MYSQL, Effect::Session),
    ("CHARSET", "SET CHARACTER SET", MYSQL, Effect::Session),
    ("PASSWORD", "SET PASSWORD", MYSQL, Effect::Privileges),
    ("DEFAULT ROLE", "SET DEFAULT ROLE", SERVERS, Effect::Privileges),
    ("RESOURCE GROUP", "SET RESOURCE GROUP", MYSQL, Effect::Session),
    ("SESSION ROLE", "SET ROLE", POSTGRESQL, Effect::Session),
    ("LOCAL ROLE", "SET ROLE", POSTGRESQL, Effect::Session),
    ("ROLE", "SET ROLE", SERVERS, Effect::Session),
    ("SESSION AUTHORIZATION", "SET SESSION AUTHORIZATION", POSTGRESQL, Effect::Session),
    ("LOCAL SESSION AUTHORIZATION", "SET SESSION AUTHORIZATION", POSTGRESQL, Effect::Session),
    ("CONSTRAINTS", "SET CONSTRAINTS", POSTGRESQL, Effect::Session),
    ("SCHEMA", "SET SCHEMA", POSTGRESQL, Effect::Session),
    ("XML OPTION", "SET XML OPTION", POSTGRESQL, Effect::Session),
    ("TIME ZONE", "SET TIME ZONE", ZONES, Effect::Session),
    ("LOCAL TIME ZONE", "SET TIME ZONE", ZONES, Effect::Session),
    ("SESSION TIME ZONE", "SET TIME ZONE", ZONES, Effect::Session),
];

const MYSQL: &[Engine] = &[Engine::MySql, Engine::MariaDb];
const POSTGRESQL: &[Engine] = &[Engine::Postgresql];
const ZONES: &[Engine] = &[Engine::Postgresql, Engine::Duckdb];
const SERVERS: &[Engine] = &[
    Engine::MySql,
    Engine::MariaDb,
    Engine::Postgresql,
    Engine::Clickhouse,
];

/// Scope and name of `@a`, `@@a`, `@@global.a`.
fn system_variable(text: &str, span: Span) -> (Scope, Name) {
    let (scope, value) = match text.strip_prefix("@@") {
        None => (Scope::Variable, text.trim_start_matches('@')),
        Some(name) => {
            let split = name.split_once('.');
            let scoped = split.and_then(|(scope, name)| {
                let scope = match scope.to_ascii_lowercase().as_str() {
                    "global" => Scope::Global,
                    "persist" | "persist_only" => Scope::Persist,
                    "session" => Scope::Session,
                    "local" => Scope::Local,
                    _ => return None,
                };
                Some((scope, name))
            });
            scoped.unwrap_or((Scope::None, name))
        }
    };
    let name = Ident {
        span,
        value: value.trim_matches(['`', '\'', '"']).to_string(),
        quoted: false,
    };
    (
        scope,
        Name {
            span,
            parts: vec![name],
        },
    )
}

impl Scope {
    /// What a setting of this scope changes.
    fn effect(self) -> Effect {
        match self {
            Self::Global | Self::Persist => Effect::ServerSettings,
            Self::None | Self::Session | Self::Local | Self::Variable => Effect::Session,
        }
    }
}
