//! Lexical rules of each engine: how its comments, its strings, its names
//! and its separators are written. They are data, read by the lexer, and by
//! whoever reads the same text another way (the highlighting of an editor).

use crate::dialect::Engine;

/// Lexical rules of a dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct LexicalRules {
    /// Does `#` open a comment up to the end of the line (MySQL)?
    pub hash_comments: bool,
    /// Does `//` open a comment up to the end of the line (ClickHouse)?
    pub slash_comments: bool,
    /// Does `--` open a comment only when a space, a control character or
    /// the end of the text follows it (MySQL: `5--2` is a subtraction)?
    pub space_after_dashes: bool,
    /// Does a backslash escape the next character of a string (MySQL)?
    pub backslash_escapes: bool,
    /// Are double quotes those of a string (MySQL), rather than those of a
    /// name (SQLite)?
    pub double_quoted_strings: bool,
    /// Characters that quote a name, square brackets apart (`` ` `` for
    /// MySQL, `"` and `` ` `` for SQLite).
    pub identifier_quotes: &'static str,
    /// Do square brackets quote a name (`[a b]`, SQLite)? A `]` ends it: it
    /// does not double.
    pub bracket_identifiers: bool,
    /// Is the `DELIMITER` command of the `mysql` client recognised?
    pub delimiter_command: bool,
    /// Does the body of a `CREATE TRIGGER` hold statements ended by `;`, up
    /// to an `END` that follows a `;` (SQLite, as `sqlite3_complete` reads
    /// it)?
    pub trigger_bodies: bool,
    /// Does a `BEGIN ... END` block of a `CREATE [OR REPLACE] FUNCTION` or
    /// `PROCEDURE` hold statements ended by `;` (the body in standard SQL
    /// of PostgreSQL 14 and later, `BEGIN ATOMIC ... END`), as psql reads it?
    pub routine_bodies: bool,
    /// Do block comments nest, each opening inside a comment needing its own
    /// closing (DuckDB)?
    pub nested_comments: bool,
    /// Do `$$` and `$tag$` quote a string up to the same `$$` or `$tag$`
    /// (DuckDB), its content read as is? A tag starts with a letter or `_`,
    /// as in PostgreSQL; a `$` right after a character of a name opens
    /// nothing (`a$b`, `x$$` are names).
    pub dollar_quoted_strings: bool,
    /// Does an `E` or `e` right before a quote open a string whose backslash
    /// escapes the next character (`E'it\'s'`, DuckDB), the backslash being
    /// an ordinary character of the other strings?
    pub escape_strings: bool,
    /// Does a name written without quotes hold letters beyond ASCII (`été`)?
    pub unicode_names: bool,
}

/// Rules that every engine changes in its own way.
const BASE: LexicalRules = LexicalRules {
    hash_comments: false,
    slash_comments: false,
    space_after_dashes: false,
    backslash_escapes: false,
    double_quoted_strings: false,
    identifier_quotes: "\"`",
    bracket_identifiers: false,
    delimiter_command: false,
    trigger_bodies: false,
    routine_bodies: false,
    nested_comments: false,
    dollar_quoted_strings: false,
    escape_strings: false,
    unicode_names: true,
};

/// MySQL and MariaDB.
static MYSQL: LexicalRules = LexicalRules {
    hash_comments: true,
    space_after_dashes: true,
    backslash_escapes: true,
    double_quoted_strings: true,
    identifier_quotes: "`",
    delimiter_command: true,
    ..BASE
};

/// PostgreSQL.
static POSTGRESQL: LexicalRules = LexicalRules {
    identifier_quotes: "\"",
    routine_bodies: true,
    nested_comments: true,
    dollar_quoted_strings: true,
    escape_strings: true,
    ..BASE
};

/// SQLite.
static SQLITE: LexicalRules = LexicalRules {
    bracket_identifiers: true,
    trigger_bodies: true,
    ..BASE
};

/// DuckDB.
static DUCKDB: LexicalRules = LexicalRules {
    nested_comments: true,
    dollar_quoted_strings: true,
    escape_strings: true,
    ..BASE
};

/// ClickHouse.
static CLICKHOUSE: LexicalRules = LexicalRules {
    hash_comments: true,
    slash_comments: true,
    backslash_escapes: true,
    nested_comments: true,
    dollar_quoted_strings: true,
    unicode_names: false,
    ..BASE
};

/// Rules of an engine, in the default settings of its sessions.
pub(crate) fn rules(engine: Engine) -> &'static LexicalRules {
    match engine {
        Engine::MySql | Engine::MariaDb => &MYSQL,
        Engine::PostgreSql => &POSTGRESQL,
        Engine::Sqlite => &SQLITE,
        Engine::DuckDb => &DUCKDB,
        Engine::ClickHouse => &CLICKHOUSE,
    }
}
