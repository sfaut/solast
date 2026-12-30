//! Types: `DECIMAL(10, 2)`, `timestamp with time zone`, `Nullable(UInt8)`,
//! `STRUCT(a int)[]`.

use super::{Parser, WordRole};
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::TokenKind;
use crate::tree::{DataType, TypeArgument};

/// Names of types in several words, the longest first.
const SEVERAL_WORDS: &[&str] = &[
    "NATIONAL CHARACTER VARYING",
    "NATIONAL CHAR VARYING",
    "NATIONAL CHARACTER",
    "NATIONAL VARCHAR",
    "NATIONAL CHAR",
    "CHARACTER LARGE OBJECT",
    "BINARY LARGE OBJECT",
    "CHARACTER VARYING",
    "CHAR VARYING",
    "CHAR BYTE",
    "NCHAR VARYING",
    "BINARY VARYING",
    "BIT VARYING",
    "DOUBLE PRECISION",
    "LONG VARCHAR",
    "LONG VARBINARY",
    "SIGNED INTEGER",
    "SIGNED INT",
    "UNSIGNED INTEGER",
    "UNSIGNED INT",
    "NATIVE CHARACTER",
    "UNSIGNED BIG INT",
];

/// Words that follow a type and belong to it.
const SUFFIXES: &[&str] = &[
    "WITH TIME ZONE",
    "WITHOUT TIME ZONE",
    "WITH LOCAL TIME ZONE",
    "VARYING",
    "UNSIGNED",
    "SIGNED",
    "ZEROFILL",
];

impl Parser<'_> {
    /// Type at the next token.
    pub(super) fn data_type(&mut self) -> DataType {
        let start = self.at;
        self.accept("SETOF");
        let mut name = match self.accept_any(SEVERAL_WORDS) {
            Some(words) => words.to_string(),
            None => match (self.kind(0), self.any_ident()) {
                (Some(kind), Some(first)) => {
                    let name = self.name_after(start, first);
                    self.roles[self.at - 1] = WordRole::Type;
                    if kind == TokenKind::QuotedName {
                        name.values().join(".")
                    } else {
                        name.values().join(".").to_uppercase()
                    }
                }
                _ => {
                    self.error(ErrorCode::ExpectedType);
                    String::new()
                }
            },
        };
        let arguments = if self.is_symbol(0, "(") {
            self.parenthesized(Self::type_argument)
        } else {
            Vec::new()
        };
        while let Some(suffix) = self.accept_any(SUFFIXES) {
            name.push(' ');
            name.push_str(suffix);
        }
        if name == "INTERVAL" {
            self.interval_fields();
        }
        if self.accept("CHARACTER SET") || self.engine.is_mysql_family() && self.accept("CHARSET") {
            self.any_ident();
        }
        // `t.a%TYPE` of PostgreSQL.
        if self.is_symbol(0, "%") && self.is_word(1, "TYPE") {
            self.at += 2;
        }
        let mut arrays = 0;
        while self.is_symbol(0, "[") || self.is_word(0, "ARRAY") && !self.engine.is_mysql_family() {
            self.accept("ARRAY");
            if self.accept_symbol("[") {
                if self.kind(0) == Some(TokenKind::Number) {
                    self.at += 1;
                }
                self.close("]");
            }
            arrays += 1;
        }
        DataType {
            span: self.span_from(start),
            name,
            arguments,
            arrays,
        }
    }

    /// `YEAR TO MONTH`, `SECOND(3)` after `INTERVAL`.
    fn interval_fields(&mut self) {
        const FIELDS: &[&str] = &["YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND"];
        if self.accept_any(FIELDS).is_some() {
            if self.accept("TO") {
                self.accept_any(FIELDS);
            }
            self.skip_parentheses();
        }
    }

    /// Argument of a type: a value, a type, or a field with its type.
    fn type_argument(&mut self) -> TypeArgument {
        let is_name = matches!(self.kind(0), Some(TokenKind::Word | TokenKind::QuotedName));
        if !is_name {
            return TypeArgument::Value(self.expression());
        }
        // `max_dynamic_paths = 8` of the type JSON, `SKIP a.b`.
        if self.engine == Engine::Clickhouse && (self.is_symbol(1, "=") || self.is_word(0, "SKIP"))
        {
            let start = self.here();
            self.skip_until(|parser| parser.is_symbol(0, ","));
            return TypeArgument::Value(super::missing(self.span_to_here(start)));
        }
        let field = matches!(self.kind(1), Some(TokenKind::Word | TokenKind::QuotedName))
            && !SEVERAL_WORDS.iter().any(|words| self.are_words(0, words))
            && !SUFFIXES.iter().any(|words| self.are_words(1, words));
        let field = if field || self.is_symbol(1, ":") {
            let field = self.any_ident();
            self.accept_symbol(":");
            field
        } else {
            None
        };
        TypeArgument::Type(field, self.data_type())
    }
}
