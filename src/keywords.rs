//! Keywords of each engine, with the versions that have them: one file per
//! engine, `keywords/<engine>.yaml`, edited directly and turned into tables
//! by `build.rs`. The format is described at the top of each file.

use crate::dialect::{Dialect, Engine};
use crate::version::Bounds;

/// Word of a dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyword {
    /// The word, in capitals.
    pub name: &'static str,
    /// What it is.
    pub category: Category,
    /// Is it reserved, so that only quotes make it a name? A type or a value
    /// can be too.
    pub reserved: bool,
    /// Versions that have it in this category.
    pub bounds: Bounds,
}

/// Category of a keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Reserved: no name without quotes.
    Reserved,
    /// Keyword that can also be a name.
    Keyword,
    /// Type of a column.
    Type,
    /// Word that is a value (`NULL`, `CURRENT_DATE`).
    Literal,
}

/// Tables written by `build.rs`.
mod tables {
    use super::{Category, Keyword};
    use crate::version::{Bounds, Version};

    include!(concat!(env!("OUT_DIR"), "/keywords.rs"));
}

/// Every keyword of an engine, whatever its versions, in alphabetical order.
pub fn keywords(engine: Engine) -> &'static [Keyword] {
    match engine {
        Engine::MySql => tables::MYSQL,
        Engine::MariaDb => tables::MARIADB,
        Engine::PostgreSql => tables::POSTGRESQL,
        Engine::Sqlite => tables::SQLITE,
        Engine::DuckDb => tables::DUCKDB,
        Engine::ClickHouse => tables::CLICKHOUSE,
    }
}

/// Entries of a word, in any case: one per category and per period.
pub fn entries(engine: Engine, word: &str) -> &'static [Keyword] {
    let words = keywords(engine);
    let compare = |keyword: &Keyword| {
        let bytes = keyword.name.bytes();
        bytes.cmp(word.bytes().map(|byte| byte.to_ascii_uppercase()))
    };
    let start = words.partition_point(|keyword| compare(keyword).is_lt());
    let length = words[start..].partition_point(|keyword| compare(keyword).is_eq());
    &words[start..start + length]
}

impl Dialect {
    /// Is the word reserved in this version, so that only quotes make it a
    /// name?
    pub fn is_reserved(self, word: &str) -> bool {
        entries(self.engine(), word)
            .iter()
            .any(|keyword| keyword.reserved && self.has(keyword.bounds))
    }
}
