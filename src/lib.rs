//! `solast`: reads the SQL of MySQL, MariaDB, PostgreSQL, SQLite, DuckDB
//! and ClickHouse, version by version.
//!
//! A [`Script`] cuts a text into statements, and gives the tree of each one
//! with its errors. [`Edit`] changes a text without touching the rest, and
//! [`Script::write_for`] writes it for another engine. The `README.md` shows
//! each use.
//!
//! The package depends on no other crate.

mod dialect;
mod edit;
mod effect;
mod error;
mod forms;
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
pub use writing::Unsupported;

/// The examples of the `README.md`, run as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
