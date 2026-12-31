//! `solast`: reads the SQL of MySQL, MariaDB, PostgreSQL, SQLite, DuckDB
//! and ClickHouse, version by version.
//!
//! A [`Script`] cuts a text into statements, and gives the tree of each one
//! with its errors. [`Edit`] changes a text without touching the rest, and
//! [`Script::write_for`] writes it for another engine. The `README.md` shows
//! each use.
//!
//! The package depends on no other crate.
//!
//! `docs/GUIDE.md` says which call answers which need, and what goes wrong
//! easily. The manual is at <https://sfaut.github.io/solast/>; a language
//! model reads it from <https://sfaut.github.io/solast/llms.txt>.

mod dialect;
mod edit;
mod effect;
mod error;
mod forms;
mod functions;
pub mod keywords;
mod lexer;
mod lexical;
mod outline;
mod parser;
mod script;
mod tables;
mod token;
pub mod tree;
mod version;
mod writing;

pub use dialect::{Dialect, Engine, UnknownEngine, UnsupportedVersion};
pub use edit::{Edit, Edited};
pub use effect::Effect;
pub use error::{ErrorCode, SyntaxError, VersionIssue};
pub use lexical::LexicalRules;
pub use parser::{WordRole, unquoted};
pub use script::{ParsedStatement, Piece, Script};
pub use tables::Tables;
pub use token::{Span, StringKind, Token, TokenKind};
pub use version::{Bounds, InvalidVersion, Version};
pub use writing::{Warning, WarningKind, WriteOptions, Written};

/// The examples of the `README.md`, run as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// The examples of `docs/GUIDE.md`, run as tests.
#[cfg(doctest)]
#[doc = include_str!("../docs/GUIDE.md")]
struct Guide;
