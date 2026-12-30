//! The tree of a statement: one for the six dialects.
//!
//! What has the same meaning has the same node, whatever its form: `a::int`
//! and `CAST(a AS int)` are both a `Cast`, which keeps the form written. The
//! tree says what is written, never what a server computes from it: no type,
//! no value, no conversion. Every node has its position; the text between
//! them (spaces, comments, case) stays in the source, from which an edit
//! copies all it does not change.
//!
//! What a text has that the tree does not detail (a rare option) is kept as
//! an `Extra`: its position, and the expressions it holds.

mod expression;
mod node;
mod query;
mod statement;

pub use expression::{
    Argument, Arguments, BinaryOperator, CastForm, DataType, Expr, ExprKind, Function, InList,
    IsTest, LikeOperator, Literal, LogicalOperator, OrderItem, Quantifier, TypeArgument,
    UnaryOperator, When, Window, WindowReference,
};
pub use node::Node;
pub use query::{
    Alias, Body, Cte, CteBody, Join, JoinConstraint, JoinKind, Limit, LimitForm, NamedWindow,
    Query, Select, SelectItem, SetOperator, Table, TableKind, With,
};
pub use statement::{
    Action, Assignment, ColumnDefinition, Command, Conflict, Delete, Insert, Merge, MergeAction,
    MergeClause, Object, ObjectKind, Scope, Setting, Source, Statement, StatementKind, Unknown,
    Update,
};

use crate::token::Span;

/// Name of one thing: `book`, `` `my book` ``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    /// Position, quotes included.
    pub span: Span,
    /// The name, without its quotes.
    pub value: String,
    /// Is it between quotes?
    pub quoted: bool,
}

/// Name with those that qualify it: `library.book`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    /// Position.
    pub span: Span,
    /// Its parts, the most general first; never empty.
    pub parts: Vec<Ident>,
}

impl Name {
    /// Its last part: the table of `library.book`.
    pub fn last(&self) -> &Ident {
        &self.parts[self.parts.len() - 1]
    }

    /// Its parts, without their quotes.
    pub fn values(&self) -> Vec<&str> {
        self.parts.iter().map(|part| part.value.as_str()).collect()
    }

    /// Is it this name alone, in any case?
    pub fn is(&self, name: &str) -> bool {
        self.parts.len() == 1 && self.parts[0].value.eq_ignore_ascii_case(name)
    }
}

/// Part of a statement that the tree does not detail: an option, a clause of
/// one engine. `name` says which, in capitals (`SETTINGS`, `PARTITION`).
#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    /// Position.
    pub span: Span,
    /// The words that open it, in capitals.
    pub name: &'static str,
    /// The expressions it holds, in order.
    pub exprs: Vec<Expr>,
}
