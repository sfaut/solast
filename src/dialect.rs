//! A dialect: an engine and a version, with the settings of the session that
//! change how a text reads.
//!
//! A version out of those supported is accepted: the text is read with the
//! rules of the nearest one, and `Dialect::warning` tells both.

use std::fmt;

use crate::lexical::{self, LexicalRules};
use crate::version::{Bounds, InvalidVersion, Version};

/// Engine whose SQL is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum Engine {
    /// MySQL.
    MySql,
    /// MariaDB.
    MariaDb,
    /// PostgreSQL.
    Postgresql,
    /// SQLite.
    Sqlite,
    /// DuckDB.
    Duckdb,
    /// ClickHouse.
    Clickhouse,
}

impl Engine {
    /// Every engine.
    pub const ALL: [Self; 6] = [
        Self::MySql,
        Self::MariaDb,
        Self::Postgresql,
        Self::Sqlite,
        Self::Duckdb,
        Self::Clickhouse,
    ];

    /// Oldest version supported.
    pub const fn oldest(self) -> Version {
        Version(match self {
            Self::MySql => [8, 0, 0, 0],
            Self::MariaDb => [10, 5, 0, 0],
            Self::Postgresql => [12, 0, 0, 0],
            Self::Sqlite => [3, 26, 0, 0],
            Self::Duckdb => [2, 0, 0, 0],
            Self::Clickhouse => [25, 3, 0, 0],
        })
    }

    /// Latest version known.
    pub const fn latest(self) -> Version {
        Version(match self {
            Self::MySql => [26, 10, 0, 0],
            Self::MariaDb => [13, 0, 2, 0],
            Self::Postgresql => [19, 0, 0, 0],
            Self::Sqlite => [3, 54, 1, 0],
            Self::Duckdb => [2, 0, 1, 0],
            Self::Clickhouse => [26, 12, 4, 14],
        })
    }

    /// Is it MySQL or MariaDB, two dialects with a common base?
    pub const fn is_mysql_family(self) -> bool {
        matches!(self, Self::MySql | Self::MariaDb)
    }

    /// Is it PostgreSQL or DuckDB, whose parser started from that of
    /// PostgreSQL?
    pub const fn is_postgresql_family(self) -> bool {
        matches!(self, Self::Postgresql | Self::Duckdb)
    }
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Postgresql => "PostgreSQL",
            Self::Sqlite => "SQLite",
            Self::Duckdb => "DuckDB",
            Self::Clickhouse => "ClickHouse",
        })
    }
}

impl std::str::FromStr for Engine {
    type Err = UnknownEngine;

    /// Reads the name of an engine, in any case.
    fn from_str(name: &str) -> Result<Self, UnknownEngine> {
        Self::ALL
            .into_iter()
            .find(|engine| engine.to_string().eq_ignore_ascii_case(name))
            .ok_or(UnknownEngine)
    }
}

/// Name that no engine bears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownEngine;

impl fmt::Display for UnknownEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no engine has this name")
    }
}

impl std::error::Error for UnknownEngine {}

/// Engine and version whose SQL is read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dialect {
    engine: Engine,
    requested: Version,
    version: Version,
    ansi_quotes: bool,
    backslash_escapes: bool,
    pipes_as_concat: bool,
}

/// A version out of those supported, and the one whose rules are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedVersion {
    /// Engine.
    pub engine: Engine,
    /// Version asked for.
    pub requested: Version,
    /// Version whose rules are applied, the nearest one supported.
    pub applied: Version,
}

impl fmt::Display for UnsupportedVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} is not supported: it is read as {}",
            self.engine, self.requested, self.applied
        )
    }
}

impl Dialect {
    /// Dialect of a version of an engine, in the default settings of its
    /// sessions.
    pub fn new(engine: Engine, version: Version) -> Self {
        let rules = lexical::rules(engine);
        Self {
            engine,
            requested: version,
            version: version.clamp(engine.oldest(), engine.latest()),
            ansi_quotes: !rules.double_quoted_strings,
            backslash_escapes: rules.backslash_escapes,
            pipes_as_concat: !engine.is_mysql_family(),
        }
    }

    /// Dialect of the latest version known of an engine.
    pub fn latest(engine: Engine) -> Self {
        Self::new(engine, engine.latest())
    }

    /// Dialect of the version a server tells (`8.0.36`,
    /// `10.11.11-MariaDB`).
    ///
    /// # Errors
    ///
    /// Returns `InvalidVersion` for a text that starts with no number.
    pub fn parse(engine: Engine, version: &str) -> Result<Self, InvalidVersion> {
        Ok(Self::new(engine, version.parse()?))
    }

    /// Dialect whose double quotes delimit names, no longer strings (mode
    /// `ANSI_QUOTES` of MySQL and MariaDB). No effect on the other engines,
    /// where they always do.
    #[must_use]
    pub fn ansi_quotes(mut self, on: bool) -> Self {
        self.ansi_quotes = on || !self.engine.is_mysql_family();
        self
    }

    /// Dialect whose backslash escapes in the strings: not under the mode
    /// `NO_BACKSLASH_ESCAPES` of MySQL and MariaDB, but under
    /// `standard_conforming_strings = off` of PostgreSQL.
    #[must_use]
    pub fn backslash_escapes(mut self, on: bool) -> Self {
        self.backslash_escapes = on;
        self
    }

    /// Dialect whose `||` joins strings (mode `PIPES_AS_CONCAT` of MySQL and
    /// MariaDB), where it is an `OR` otherwise. No effect on the other
    /// engines, where it always joins.
    #[must_use]
    pub fn pipes_as_concat(mut self, on: bool) -> Self {
        self.pipes_as_concat = on || !self.engine.is_mysql_family();
        self
    }

    /// Engine.
    pub fn engine(self) -> Engine {
        self.engine
    }

    /// Version whose rules are applied.
    pub fn version(self) -> Version {
        self.version
    }

    /// Version asked for, that of the server.
    pub(crate) fn requested(self) -> Version {
        self.requested
    }

    /// Does `||` join strings?
    pub fn joins_with_pipes(self) -> bool {
        self.pipes_as_concat
    }

    /// The warning of a version out of those supported. A later build of the
    /// latest version known (its first two numbers alike) raises none.
    pub fn warning(self) -> Option<UnsupportedVersion> {
        let line = |version: Version| (version.0[0], version.0[1]);
        (self.requested != self.version && line(self.requested) != line(self.version)).then_some(
            UnsupportedVersion {
                engine: self.engine,
                requested: self.requested,
                applied: self.version,
            },
        )
    }

    /// Has the version what these bounds tell?
    pub(crate) fn has(self, bounds: Bounds) -> bool {
        bounds.contain(self.version)
    }

    /// Lexical rules of the texts, in the settings of the session.
    pub fn lexical_rules(self) -> LexicalRules {
        let mut rules = *lexical::rules(self.engine);
        if self.ansi_quotes && rules.double_quoted_strings {
            rules.double_quoted_strings = false;
            rules.identifier_quotes = "\"`";
        }
        rules.backslash_escapes = self.backslash_escapes;
        rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_version_out_of_those_supported_as_the_nearest_one() {
        let old = Dialect::parse(Engine::MySql, "5.7.44").unwrap();
        assert_eq!(old.version(), Engine::MySql.oldest());
        assert_eq!(
            old.warning().unwrap().to_string(),
            "MySQL 5.7.44 is not supported: it is read as 8.0"
        );
        let new = Dialect::parse(Engine::Duckdb, "3.1.0").unwrap();
        assert_eq!(new.version(), Engine::Duckdb.latest());
        assert!(new.warning().is_some());
        for text in ["8.0.0", "8.4.3", "26.10.0"] {
            let dialect = Dialect::parse(Engine::MySql, text).unwrap();
            assert_eq!(dialect.warning(), None, "{text}");
        }
        // A later build of the latest version is no unknown version.
        let build = Dialect::parse(Engine::Clickhouse, "26.12.5.1").unwrap();
        assert_eq!(build.warning(), None);
        assert!(Dialect::parse(Engine::MySql, "abc").is_err());
    }

    #[test]
    fn keeps_the_settings_that_an_engine_has() {
        let mysql = Dialect::latest(Engine::MySql);
        assert!(mysql.lexical_rules().double_quoted_strings);
        let ansi = mysql.ansi_quotes(true).lexical_rules();
        assert!(!ansi.double_quoted_strings);
        assert_eq!(ansi.identifier_quotes, "\"`");
        let sqlite = Dialect::latest(Engine::Sqlite).ansi_quotes(false);
        assert!(!sqlite.lexical_rules().double_quoted_strings);
    }
}
