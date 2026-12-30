//! What is wrong in a text: errors of syntax, and what the version asked for
//! does not have. Each one has its position and a code; the words are those
//! of whoever shows it.

use crate::token::Span;
use crate::version::Bounds;

/// Error of syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SyntaxError {
    /// What is wrong.
    pub code: ErrorCode,
    /// Where.
    pub span: Span,
    /// What the grammar expected there, as SQL writes it (`FROM`, `)`), for
    /// `ErrorCode::Expected`; empty otherwise.
    pub expected: &'static str,
}

impl SyntaxError {
    /// Error of a code that says it all.
    pub(crate) fn new(code: ErrorCode, span: Span) -> Self {
        Self {
            code,
            span,
            expected: "",
        }
    }
}

/// What is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "snake_case")
)]
pub enum ErrorCode {
    /// A string is not closed.
    UnclosedString,
    /// A name between quotes is not closed.
    UnclosedName,
    /// A comment is not closed.
    UnclosedComment,
    /// A character that no token starts with.
    UnknownCharacter,
    /// Something precise was expected (`SyntaxError::expected`).
    Expected,
    /// An expression was expected.
    ExpectedExpression,
    /// A name was expected.
    ExpectedName,
    /// A table, a function or a subquery was expected.
    ExpectedTable,
    /// A query was expected.
    ExpectedQuery,
    /// A type was expected.
    ExpectedType,
    /// A command of an `ALTER` was expected.
    ExpectedCommand,
    /// The statement was over, and goes on.
    ExpectedEnd,
    /// The statement starts with no command of the dialect.
    UnknownStatement,
    /// The expression is nested too deep.
    TooDeep,
}

/// Something that the version asked for does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionIssue {
    /// Where.
    pub span: Span,
    /// What, as SQL writes it (`VALUES ROW`).
    pub feature: &'static str,
    /// Versions that have it.
    pub bounds: Bounds,
}
