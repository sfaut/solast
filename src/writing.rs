//! Writing of a text for another dialect: the same forms, spelled as the
//! target spells them (`` `a` `` becomes `"a"`, `LIMIT 5, 10` becomes `LIMIT
//! 10 OFFSET 5`).
//!
//! A form that the target does not have is an error: `forms.rs` says who has
//! what. The functions of `functions.rs` take another spelling, with a
//! warning when the servers may not give the same value. Then the new text,
//! read in the target, must give the same tree (`outline`) around them: a
//! priority that differs, a word read another way are errors too. The
//! comments, the case and the spaces stay.

use crate::dialect::{Dialect, Engine};
use crate::edit::{Edit, Edited, quote_name};
use crate::forms::missing;
use crate::functions::{self, Call, Piece};
use crate::outline::{CALL, outline};
use crate::script::Script;
use crate::token::{Span, StringKind, Token, TokenKind};
use crate::tree::{
    BinaryOperator, Body, CastForm, CteBody, Expr, ExprKind, Function, Ident, Limit, LimitForm,
    Literal, LogicalOperator, Node, Query, Statement, StatementKind, Table, TableKind,
    UnaryOperator,
};

use Engine::{ClickHouse, DuckDb, MariaDb, MySql, PostgreSql, Sqlite};

/// How a text is written for a dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    /// Gives the functions their canonical name, even when the target reads
    /// the alias: `SUBSTR(a, 3)` becomes a `SUBSTRING`.
    pub canonical: bool,
    /// Prefers words to commas, where the target reads them: `SUBSTRING(a
    /// FROM 3 FOR 5)`.
    pub verbose: bool,
    /// Makes every warning an error.
    pub strict: bool,
}

impl Default for WriteOptions {
    /// Canonical and verbose, not strict.
    fn default() -> Self {
        Self {
            canonical: true,
            verbose: true,
            strict: false,
        }
    }
}

/// Text written for a dialect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The text.
    pub text: String,
    /// What may give another value there, in the order of the text.
    pub warnings: Vec<Warning>,
    edited: Edited,
}

impl Written {
    /// Byte of the first text that a byte of the new one comes from; in what
    /// was added, the place where it was.
    pub fn origin(&self, position: usize) -> usize {
        self.edited.origin(position)
    }
}

/// What a writing has to say about a place of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Warning {
    /// What it is about.
    pub kind: WarningKind,
    /// Its position in the first text.
    pub span: Span,
    /// The same thing in a sentence, to show.
    pub message: String,
}

/// What a [`Warning`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum WarningKind {
    /// The target does not have this form, or reads it another way: always an
    /// error.
    Unsupported,
    /// `TRIM` with several characters: the whole string in MySQL and
    /// MariaDB, each of its characters elsewhere.
    TrimCharacters,
    /// `SUBSTRING` from under 1, or on a length under 0, written so or not
    /// known.
    SubstringBounds,
    /// `POSITION` in any case, in MySQL and MariaDB.
    PositionCase,
    /// `SUBSTRING`, `POSITION` and `TRIM` of ClickHouse, which count bytes.
    CountsBytes,
    /// A function that gives another value in the target, for a call at least,
    /// that the message tells.
    DifferentValue,
    /// A function that Solast does not know in the target: one of the source,
    /// or one that somebody created.
    UnknownFunction,
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Warning {}

impl Dialect {
    /// A name between the quotes of the engine.
    pub fn quote_name(self, name: &str) -> String {
        quote_name(self.engine(), name)
    }

    /// A string of the engine.
    pub fn quote_string(self, value: &str) -> String {
        let value = if self.lexical_rules().backslash_escapes {
            value.replace('\\', "\\\\")
        } else {
            value.to_string()
        };
        format!("'{}'", value.replace('\'', "''"))
    }
}

impl Script<'_> {
    /// The text written for a dialect, another one or its own.
    ///
    /// # Errors
    ///
    /// Returns the forms that the target does not have, or reads another
    /// way; with `strict`, the warnings too.
    pub fn write_for(
        &self,
        target: Dialect,
        options: WriteOptions,
    ) -> Result<Written, Vec<Warning>> {
        let mut writer = Writer {
            script: self,
            source: self.dialect(),
            target,
            edit: Edit::new(self),
            options,
            calls: Vec::new(),
            renamed: Vec::new(),
            unsupported: Vec::new(),
            warnings: Vec::new(),
        };
        let statements = self.statements();
        let other = target.engine() != self.dialect().engine();
        for statement in &statements {
            for error in &statement.errors {
                writer.refuse(error.span);
            }
            if other {
                writer.statement(&statement.tree);
            } else {
                Node::Statement(&statement.tree).walk(&mut |node| {
                    if let Node::Expr(expr) = node
                        && !writer.call(expr)
                    {
                        writer.rename(expr);
                    }
                    true
                });
            }
        }
        if other {
            writer.tokens();
        }
        if !writer.unsupported.is_empty() {
            return Err(writer.unsupported);
        }
        let mut warnings = writer.warnings;
        warnings.sort_by_key(|warning| warning.span.start);
        if options.strict && !warnings.is_empty() {
            return Err(warnings);
        }
        // The calls within a call first: they go with its arguments.
        let mut compared = writer.edit.clone();
        for (_, name, written) in &writer.renamed {
            writer.edit.replace(*name, written.clone());
            compared.replace(*name, CALL.to_string());
        }
        for call in writer.calls.iter().rev() {
            call.place(&mut writer.edit, self);
            call.compared().place(&mut compared, self);
        }
        let renamed = writer.renamed.iter().map(|(call, _, _)| *call);
        let calls: Vec<Span> = writer
            .calls
            .iter()
            .map(|call| call.span)
            .chain(renamed)
            .collect();
        let mut edited = writer.edit.finish();
        let trees: Vec<_> = statements
            .iter()
            .map(|statement| outline(&statement.tree, &calls))
            .collect();
        self.check(&edited, &compared.finish(), &trees, target)?;
        Ok(Written {
            text: std::mem::take(&mut edited.text),
            warnings,
            edited,
        })
    }

    /// Reads the new text again: no error, and the same trees but for the
    /// calls written another way, that `compared` holds under one name.
    fn check(
        &self,
        edited: &Edited,
        compared: &Edited,
        trees: &[Vec<(String, Span)>],
        target: Dialect,
    ) -> Result<(), Vec<Warning>> {
        let written = Script::new(&edited.text, target);
        let read = written.statements();
        let form = |span: Span| unsupported(span, self.text(), target);
        let mut refused: Vec<Warning> = Vec::new();
        for statement in &read {
            let errors = statement.errors.iter().map(|error| error.span);
            let issues = statement.version_issues.iter().map(|issue| issue.span);
            for span in errors.chain(issues) {
                let start = edited.origin(span.start);
                refused.push(form(Span::new(start, edited.origin(span.end).max(start))));
            }
        }
        if !refused.is_empty() {
            return Err(refused);
        }
        // The first node that reads another way.
        let compared = Script::new(&compared.text, target);
        for (before, after) in trees.iter().zip(&compared.statements()) {
            let after = outline(&after.tree, &[]);
            let same = before
                .iter()
                .zip(&after)
                .take_while(|(a, b)| a.0 == b.0)
                .count();
            if same < before.len().max(after.len()) {
                let node = before.get(same).or(before.last());
                return Err(node.map(|(_, span)| form(*span)).into_iter().collect());
            }
        }
        Ok(())
    }
}

/// The form at `span`, that the target does not have.
fn unsupported(span: Span, text: &str, target: Dialect) -> Warning {
    Warning {
        kind: WarningKind::Unsupported,
        span,
        message: format!("{} has no equal for `{}`", target.engine(), span.of(text)),
    }
}

/// A call to write another way.
struct Rewritten<'a> {
    span: Span,
    /// Those of the first text, in their order: a piece may write one itself.
    arguments: Vec<&'a Expr>,
    pieces: Vec<Piece<'a>>,
}

impl<'a> Rewritten<'a> {
    /// The same arguments under the name of `CALL`, in the order of the text.
    fn compared(&self) -> Self {
        let mut pieces = vec![Piece::Text(CALL), Piece::Text("(")];
        for (index, argument) in self.arguments.iter().enumerate() {
            if index > 0 {
                pieces.push(Piece::Text(", "));
            }
            pieces.push(Piece::Argument(argument));
        }
        pieces.push(Piece::Text(")"));
        Self {
            span: self.span,
            arguments: self.arguments.clone(),
            pieces,
        }
    }

    /// Writes the call, its comments kept.
    fn place(&self, edit: &mut Edit<'a>, script: &'a Script<'a>) {
        // `substr` gives `substring`.
        let name = self.span.of(script.text()).split('(').next();
        let lower = !name.is_some_and(|name| name.contains(|c: char| c.is_ascii_uppercase()));
        let spelled = |piece: &'static str| {
            if lower {
                piece.to_ascii_lowercase()
            } else {
                piece.to_string()
            }
        };
        let kept: Vec<Span> = self
            .pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Argument(argument) => Some(argument.span),
                Piece::Text(_) | Piece::Exact(_) => None,
            })
            .collect();
        let arguments: Vec<Span> = self.arguments.iter().map(|one| one.span).collect();
        let mut at = self.span.start;
        let mut written = String::new();
        // Arguments in the same order stay where they are, so that each one
        // keeps its position: only what is between them changes.
        if kept == arguments {
            for piece in &self.pieces {
                match piece {
                    Piece::Text(piece) => written += &spelled(piece),
                    Piece::Exact(piece) => written += piece,
                    Piece::Argument(argument) => {
                        let gap = Span::new(at, argument.span.start);
                        let comments = comments_in(gap, edit, script);
                        // After the name of the function, before a word.
                        let whole = match comments.strip_prefix(' ') {
                            Some(comments) if at == self.span.start => {
                                format!("{written}{comments} ")
                            }
                            _ => format!("{comments}{written}"),
                        };
                        edit.replace(gap, whole);
                        written.clear();
                        at = argument.span.end;
                    }
                }
            }
            let gap = Span::new(at, self.span.end);
            let comments = comments_in(gap, edit, script);
            edit.replace(gap, format!("{comments}{written}"));
            return;
        }
        let mut comments = String::new();
        for span in arguments {
            comments += &comments_in(Span::new(at, span.start), edit, script);
            at = span.end;
            // Written by a piece: its own changes are no longer to make.
            if !kept.contains(&span) {
                edit.take(span);
            }
        }
        comments += &comments_in(Span::new(at, self.span.end), edit, script);
        for piece in &self.pieces {
            match piece {
                Piece::Text(piece) => written += &spelled(piece),
                Piece::Exact(piece) => written += piece,
                Piece::Argument(argument) => written += &edit.take(argument.span),
            }
        }
        edit.replace(self.span, written + &comments);
    }
}

/// Comments of a part, each one after a space, as the target writes them.
fn comments_in(part: Span, edit: &mut Edit<'_>, script: &Script<'_>) -> String {
    let mut comments = String::new();
    for token in script.tokens() {
        let within = part.start <= token.span.start && token.span.end <= part.end;
        if within && token.kind == TokenKind::Comment {
            let comment = edit
                .take_change(token.span)
                .unwrap_or_else(|| token.span.of(script.text()).to_string());
            comments.push(' ');
            comments += &comment;
            if !comment.starts_with("/*") && !comment.ends_with('\n') {
                comments.push('\n');
            }
        }
    }
    comments
}

/// Writes the nodes that the target spells another way.
struct Writer<'a> {
    script: &'a Script<'a>,
    source: Dialect,
    target: Dialect,
    options: WriteOptions,
    edit: Edit<'a>,
    /// Calls to write another way, each one before those it holds.
    calls: Vec<Rewritten<'a>>,
    /// Calls whose name alone changes: the call, its name, the new one.
    renamed: Vec<(Span, Span, String)>,
    unsupported: Vec<Warning>,
    warnings: Vec<Warning>,
}

impl<'a> Writer<'a> {
    fn refuse(&mut self, span: Span) {
        self.unsupported
            .push(unsupported(span, self.script.text(), self.target));
    }

    fn statement(&mut self, statement: &'a Statement) {
        let known = matches!(
            statement.kind,
            StatementKind::Query(_)
                | StatementKind::Insert(_)
                | StatementKind::Update(_)
                | StatementKind::Delete(_)
                | StatementKind::Merge(_)
        );
        // The options of the others are not all in the tree: nothing would
        // prove that the target reads the same.
        if !known {
            return self.refuse(statement.span);
        }
        Node::Statement(statement).walk(&mut |node| {
            if let Node::Expr(expr) = node
                && self.call(expr)
            {
                return true;
            }
            if let Some(span) = missing(node, self.target.engine(), self.script.text()) {
                self.refuse(span);
            }
            match node {
                Node::Expr(expr) => {
                    self.rename(expr);
                    self.expr(expr);
                }
                Node::Query(query) => self.query(query),
                Node::Table(table) => self.table(table),
                Node::Statement(_) => {}
            }
            true
        });
    }

    // Names.

    /// Writes a name that the target reserves, or that is written as a
    /// string.
    fn name(&mut self, ident: &Ident) {
        let written = ident.span.of(self.script.text());
        let is_string = ident.quoted
            && (written.starts_with('\'')
                || written.starts_with('"') && self.source.lexical_rules().double_quoted_strings);
        // `1a`, `$a` and letters without ASCII: names without quotes in some
        // engines only.
        let first = ident.value.chars().next().unwrap_or('a');
        let odd = first.is_ascii_digit()
            || first == '$'
            || self.target.engine() == ClickHouse && !ident.value.is_ascii();
        if is_string || !ident.quoted && (odd || self.target.is_reserved(&ident.value)) {
            let quoted = self.target.quote_name(&ident.value);
            self.edit.replace(ident.span, quoted);
        }
    }

    fn table(&mut self, table: &Table) {
        if let TableKind::Name(name) = &table.kind {
            name.parts.iter().for_each(|part| self.name(part));
        }
        if let Some(alias) = &table.alias {
            alias
                .name
                .iter()
                .chain(&alias.columns)
                .for_each(|part| self.name(part));
        }
    }

    // Queries.

    fn query(&mut self, query: &Query) {
        for cte in query.with.iter().flat_map(|with| &with.ctes) {
            self.name(&cte.name);
            cte.columns.iter().for_each(|column| self.name(column));
            if let CteBody::Expr(expr) = &cte.body {
                self.refuse(expr.span);
            }
        }
        if let Body::Select(select) = &query.body {
            for alias in select.items.iter().filter_map(|item| item.alias.as_ref()) {
                self.name(alias);
            }
        }
        if let Body::Table(name) = &query.body {
            name.parts.iter().for_each(|part| self.name(part));
        }
        if let Some(limit) = &query.limit {
            self.limit(limit);
        }
    }

    fn limit(&mut self, limit: &Limit) {
        let engine = self.target.engine();
        let comma = !matches!(engine, PostgreSql | DuckDb);
        // `FETCH` and `LIMIT ALL` are in the standard, or close to it.
        let fetch = matches!(engine, MariaDb | PostgreSql | ClickHouse);
        let all = matches!(engine, PostgreSql | DuckDb);
        let text = |expr: &Expr| expr.span.of(self.script.text()).to_string();
        let written = match (limit.form, &limit.skip, &limit.take) {
            (LimitForm::Comma, Some(skip), Some(take)) if !comma => {
                format!("LIMIT {} OFFSET {}", text(take), text(skip))
            }
            (LimitForm::Fetch, skip, Some(take))
                if !fetch && !limit.with_ties && !limit.percent =>
            {
                let skip = skip.as_ref().map(|skip| format!(" OFFSET {}", text(skip)));
                format!("LIMIT {}{}", text(take), skip.unwrap_or_default())
            }
            (LimitForm::All, None, _) if !all => String::new(),
            _ => return,
        };
        self.edit.replace(limit.span, written);
    }

    // Expressions.

    fn expr(&mut self, expr: &'a Expr) {
        match &expr.kind {
            ExprKind::Column(name) => name.parts.iter().for_each(|part| self.name(part)),
            ExprKind::Binary {
                operator, at, left, ..
            } => self.binary(*operator, *at, left),
            ExprKind::Logical { operator, operands } => self.logical(*operator, operands),
            ExprKind::Unary { operator, operand } => {
                let sign = Span::new(expr.span.start, operand.span.start);
                match operator {
                    UnaryOperator::Not if sign.of(self.script.text()).starts_with('!') => {
                        self.edit.replace(sign, "NOT ");
                    }
                    UnaryOperator::Binary | UnaryOperator::Prior | UnaryOperator::Other
                        if !self.same_family() =>
                    {
                        self.refuse(expr.span);
                    }
                    _ => {}
                }
            }
            ExprKind::Cast {
                form,
                operand,
                data_type,
                extras,
            } => self.cast(expr, *form, operand, data_type.span, extras.is_empty()),
            ExprKind::Literal(Literal::String { value, kind }) => {
                self.string(expr.span, value, *kind);
            }
            // `{d '2026-01-01'}`.
            ExprKind::Typed { data_type, value }
                if expr.span.of(self.script.text()).starts_with('{') && !self.same_family() =>
            {
                let opening = Span::new(expr.span.start, value.span.start);
                self.edit.replace(opening, format!("{} ", data_type.name));
                self.edit
                    .replace(Span::new(value.span.end, expr.span.end), String::new());
            }
            // `INTERVAL 5 DAYS`.
            ExprKind::Interval { value, unit } if self.target.engine().is_mysql_family() => {
                let rest = Span::new(value.span.end, expr.span.end);
                let mut words = self
                    .tokens_in(rest)
                    .iter()
                    .filter(|token| token.kind == TokenKind::Word);
                if let Some(plural) = words.next()
                    && !same_words(plural.span.of(self.script.text()), unit)
                {
                    self.edit.replace(plural.span, unit.clone());
                }
            }
            ExprKind::Lambda { parameters, body } => {
                let names: Vec<&str> = parameters.iter().map(|name| name.value.as_str()).collect();
                let names = names.join(", ");
                // ClickHouse takes `x -> x` without parentheses as a first
                // argument only.
                let opening = match self.target.engine() {
                    DuckDb => format!("lambda {names}: "),
                    _ => format!("({names}) -> "),
                };
                self.edit
                    .replace(Span::new(expr.span.start, body.span.start), opening);
            }
            _ => {}
        }
    }

    /// Writes a call that `functions.rs` knows; `false` when it does not.
    fn call(&mut self, expr: &'a Expr) -> bool {
        let ExprKind::Function(function) = &expr.kind else {
            return false;
        };
        let call = functions::read(function, self.source)
            .filter(|call| functions::is_to_write(call, self.source.engine(), self.target));
        let Some(call) = call else {
            return false;
        };
        // `/*!80000 , 3 */`: what the server reads depends on its version.
        let conditional = self
            .tokens_in(expr.span)
            .iter()
            .any(|token| token.kind == TokenKind::ConditionalStart);
        if conditional {
            return false;
        }
        let (source, target) = (self.source.engine(), self.target.engine());
        for (kind, message) in functions::differences(&call, source, target) {
            self.warnings.push(Warning {
                kind,
                span: expr.span,
                message,
            });
        }
        let Some(pieces) = functions::write(&call, self.target, self.options.verbose) else {
            self.refuse(expr.span);
            return true;
        };
        // A digest that the target does not have stays as it is.
        if let (Call::Digest { .. }, Piece::Text(before)) = (call, &pieces[0]) {
            let name = before.split('(').next().unwrap_or_default();
            if source != target && !functions::is_known(name, self.target) {
                self.unknown(expr.span, name);
            }
        }
        let readable = functions::read(function, self.target) == Some(call);
        if let Some(pieces) = self.chosen(function, pieces, readable)
            && !self.is_written(expr, &pieces)
        {
            // `f(SELECT 1)`: a query without its parentheses.
            let is_bare = |argument: &Expr| {
                matches!(argument.kind, ExprKind::Subquery(_))
                    && !argument.span.of(self.script.text()).starts_with('(')
            };
            let pieces = pieces
                .into_iter()
                .flat_map(|piece| match piece {
                    Piece::Argument(argument) if is_bare(argument) => {
                        vec![Piece::Text("("), piece, Piece::Text(")")]
                    }
                    _ => vec![piece],
                })
                .collect();
            self.calls.push(Rewritten {
                span: expr.span,
                arguments: function
                    .arguments
                    .iter()
                    .flat_map(|all| &all.list)
                    .map(|one| &one.value)
                    .collect(),
                pieces,
            });
        }
        true
    }

    /// Gives a function the name that the target has for its meaning, and
    /// tells the one that the target does not have, or computes otherwise.
    fn rename(&mut self, expr: &Expr) {
        let ExprKind::Function(function) = &expr.kind else {
            return;
        };
        let (source, target) = (self.source.engine(), self.target.engine());
        let name = function.name.last();
        let meaning = functions::meaning(function, source).filter(|one| one.is_in(self.target));
        if let Some(meaning) = meaning
            && let Some(new) = meaning.name(&name.value, self.target, self.options.canonical)
            // `MEDIAN` is `median` in ClickHouse, where the case counts.
            && !(new.eq_ignore_ascii_case(&name.value)
                && functions::is_known(&name.value, self.target))
        {
            let small = !name.value.contains(|c: char| c.is_ascii_uppercase());
            let any_case = !new.contains(|c: char| c.is_ascii_lowercase());
            let new = if small && any_case {
                new.to_ascii_lowercase()
            } else {
                new.to_string()
            };
            self.renamed.push((expr.span, name.span, new));
        }
        // `CURRENT_DATE`, `GROUPING SETS (...)`: words of the grammar.
        let grammar = function.arguments.is_none() || name.value.contains(' ');
        if source == target || grammar {
            return;
        }
        if meaning.is_none() && !functions::is_known(&name.value, self.target) {
            self.unknown(expr.span, &name.value);
            return;
        }
        let label = meaning.map_or(name.value.as_str(), |one| one.label());
        if let Some(message) = functions::difference(label, function, source, target) {
            self.warnings.push(Warning {
                kind: WarningKind::DifferentValue,
                span: expr.span,
                message,
            });
        }
    }

    /// Tells a function that the target may not have.
    fn unknown(&mut self, span: Span, name: &str) {
        self.warnings.push(Warning {
            kind: WarningKind::UnknownFunction,
            span,
            message: format!(
                "{} {} has no function `{name}` that Solast knows",
                self.target.engine(),
                self.target.version()
            ),
        });
    }

    /// The pieces of a call by the options; `None` to leave it as it is.
    fn chosen(
        &self,
        function: &Function,
        mut pieces: Vec<Piece<'a>>,
        readable: bool,
    ) -> Option<Vec<Piece<'a>>> {
        let named = match &pieces[0] {
            Piece::Text(name) => function.name.is(name.trim_end_matches('(')),
            Piece::Exact(name) => function.name.is(name.trim_end_matches('(')),
            Piece::Argument(_) => false,
        };
        if !readable || self.options.canonical && !named {
            return Some(pieces);
        }
        if !self.options.verbose {
            return None;
        }
        // The alias stays, with its words when the target reads them.
        if !named {
            let alias = ["SUBSTR(", "MID("]
                .into_iter()
                .find(|alias| function.name.is(alias.trim_end_matches('(')))
                .filter(|_| self.target.engine().is_mysql_family())?;
            pieces[0] = Piece::Text(alias);
        }
        Some(pieces)
    }

    /// Is the call written so already, but for its case, its spaces and its
    /// comments?
    fn is_written(&self, expr: &Expr, pieces: &[Piece<'_>]) -> bool {
        let text = self.script.text();
        let mut at = expr.span.start;
        let mut left: String = String::new();
        let mut wanted = String::new();
        let gap = |from: usize, to: usize| -> String {
            self.tokens_in(Span::new(from, to))
                .iter()
                .filter(|token| token.kind.is_significant())
                .map(|token| token.span.of(text).to_ascii_uppercase())
                .collect()
        };
        for piece in pieces {
            match piece {
                Piece::Text(text) => wanted.extend(text.chars().filter(|c| *c != ' ')),
                Piece::Exact(text) => {
                    let text = text.to_ascii_uppercase();
                    wanted.extend(text.chars().filter(|c| *c != ' '));
                }
                Piece::Argument(argument) => {
                    if argument.span.start < at {
                        return false;
                    }
                    left += &gap(at, argument.span.start);
                    if left != wanted {
                        return false;
                    }
                    at = argument.span.end;
                }
            }
        }
        left += &gap(at, expr.span.end);
        left == wanted
    }

    fn same_family(&self) -> bool {
        let (source, target) = (self.source.engine(), self.target.engine());
        source == target || source.is_mysql_family() && target.is_mysql_family()
    }

    fn binary(&mut self, operator: BinaryOperator, at: Span, left: &Expr) {
        use BinaryOperator as B;
        let target = self.target.engine();
        let mysql = target.is_mysql_family();
        let spelling = match operator {
            B::Equal => Some("="),
            B::NotEqual => Some("<>"),
            B::Modulo => Some("%"),
            B::NullSafeEqual => Some(match target {
                MySql | MariaDb => "<=>",
                Sqlite => "IS",
                PostgreSql | DuckDb | ClickHouse => "IS NOT DISTINCT FROM",
            }),
            B::NullSafeNotEqual => match target {
                MySql | MariaDb => None,
                Sqlite => Some("IS NOT"),
                PostgreSql | DuckDb | ClickHouse => Some("IS DISTINCT FROM"),
            },
            B::IntegerDivide if mysql || target == ClickHouse => Some("DIV"),
            B::IntegerDivide => (target == DuckDb).then_some("//"),
            B::Power => matches!(target, PostgreSql | DuckDb).then_some("^"),
            B::BitXor if mysql => Some("^"),
            B::BitXor => (target == PostgreSql).then_some("#"),
            // Not the same rules from one engine to another.
            B::JsonGet | B::JsonGetText | B::Assign | B::Matches | B::Other => {
                if !self.same_family() {
                    self.refuse(at);
                }
                return;
            }
            _ => return,
        };
        let written = at.of(self.script.text());
        match spelling {
            // `a IS NULL` of SQLite holds no operator of its own.
            Some(spelling) if !same_words(written, spelling) => {
                // `a#b`: words need their spaces.
                let apart = |text: String| {
                    if left.span.end == at.start && spelling.starts_with(char::is_alphabetic) {
                        format!(" {text} ")
                    } else {
                        text
                    }
                };
                self.edit.replace(at, apart(spelling.to_string()));
            }
            Some(_) => {}
            None => self.refuse(at),
        }
    }

    fn logical(&mut self, operator: LogicalOperator, operands: &[Expr]) {
        let spelling = match operator {
            LogicalOperator::And => "AND",
            LogicalOperator::Or => "OR",
            LogicalOperator::Xor => return,
            LogicalOperator::Concat => {
                if !self.target.joins_with_pipes() {
                    let span = operands[0].span.to(operands[operands.len() - 1].span);
                    self.refuse(span);
                }
                return;
            }
        };
        for pair in operands.windows(2) {
            let between = Span::new(pair[0].span.end, pair[1].span.start);
            let symbol = self.tokens_in(between).iter().find(|token| {
                token.kind == TokenKind::Symbol
                    && matches!(token.span.of(self.script.text()), "||" | "&&")
            });
            if let Some(symbol) = symbol {
                let before = if symbol.span.start == between.start {
                    " "
                } else {
                    ""
                };
                let after = if symbol.span.end == between.end {
                    " "
                } else {
                    ""
                };
                self.edit
                    .replace(symbol.span, format!("{before}{spelling}{after}"));
            }
        }
    }

    fn cast(&mut self, expr: &Expr, form: CastForm, operand: &Expr, data_type: Span, bare: bool) {
        let target = self.target.engine();
        match form {
            CastForm::Cast => {}
            CastForm::TryCast => {
                if target != DuckDb {
                    self.refuse(expr.span);
                }
            }
            CastForm::Colons => {
                if !matches!(target, PostgreSql | DuckDb | ClickHouse) {
                    self.edit.insert(expr.span.start, "CAST(");
                    self.edit
                        .replace(Span::new(operand.span.end, data_type.start), " AS ");
                    self.edit.insert(expr.span.end, ")");
                }
            }
            CastForm::Convert => {
                if !bare {
                    self.refuse(expr.span);
                } else if !target.is_mysql_family() {
                    let word = Span::new(expr.span.start, expr.span.start + "CONVERT".len());
                    self.edit.replace(word, "CAST");
                    self.edit
                        .replace(Span::new(operand.span.end, data_type.start), " AS ");
                }
            }
        }
    }

    fn string(&mut self, span: Span, value: &str, kind: StringKind) {
        let target = self.target;
        let engine = target.engine();
        let kept = match kind {
            StringKind::Single | StringKind::National => {
                !value.contains('\\')
                    && !span.of(self.script.text()).contains('\\')
                    && (kind == StringKind::Single || engine != Sqlite && engine != ClickHouse)
            }
            StringKind::Double => target.lexical_rules().double_quoted_strings,
            StringKind::Dollar => matches!(engine, PostgreSql | DuckDb | ClickHouse),
            StringKind::Escape => matches!(engine, PostgreSql | DuckDb),
            // Bytes here, a string or bits there.
            StringKind::Hex | StringKind::Bit | StringKind::Unicode => {
                if !self.same_family() {
                    self.refuse(span);
                }
                true
            }
        };
        // `'a' 'b'`, one string in some engines.
        let pieces = self
            .tokens_in(span)
            .iter()
            .filter(|token| matches!(token.kind, TokenKind::String(_)));
        if !kept || pieces.count() > 1 {
            self.edit.replace(span, target.quote_string(value));
        }
    }

    /// Tokens between two bytes of the text.
    fn tokens_in(&self, span: Span) -> &'a [Token] {
        let tokens = self.script.tokens();
        let first = tokens.partition_point(|token| token.span.start < span.start);
        let end = tokens.partition_point(|token| token.span.end <= span.end);
        &tokens[first..end.max(first)]
    }

    // Tokens: the quotes and the comments, wherever they are.

    fn tokens(&mut self) {
        let text = self.script.text();
        let rules = self.target.lexical_rules();
        let mut number_ends = usize::MAX;
        for token in self.script.tokens() {
            let written = token.span.of(text);
            // `1e_1`: a number then a name here, an error there.
            if token.span.start == number_ends && token.kind == TokenKind::Word {
                self.refuse(token.span);
            }
            if token.kind == TokenKind::Number {
                number_ends = token.span.end;
            }
            match token.kind {
                TokenKind::QuotedName => {
                    let known = written.starts_with(['`', '"', '['])
                        && written.starts_with(|c| rules.identifier_quotes.contains(c));
                    // Every engine takes its own quotes; the content is the
                    // same, but for the quotes it holds.
                    if !known || written.contains('\\') {
                        let name = crate::parser::unquoted(written);
                        self.edit
                            .replace(token.span, quote_name(self.target.engine(), &name));
                    }
                }
                // A comment that opens another one ends elsewhere.
                TokenKind::Comment
                    if written.starts_with("/*")
                        && written[2..].contains("/*")
                        && rules.nested_comments != self.source.lexical_rules().nested_comments =>
                {
                    self.refuse(token.span);
                }
                TokenKind::Comment => {
                    let line = written.strip_prefix('#').filter(|_| !rules.hash_comments);
                    let slashes = written.strip_prefix("//").filter(|_| !rules.slash_comments);
                    if let Some(content) = line.or(slashes) {
                        self.edit
                            .replace(token.span, format!("-- {}", content.trim_start()));
                    }
                }
                // What the server runs or not depends on its version.
                TokenKind::ConditionalStart if !self.same_family() => self.refuse(token.span),
                TokenKind::DelimiterCommand if !rules.delimiter_command => {
                    self.refuse(token.span);
                }
                _ => {}
            }
        }
    }
}

/// Are the words the same, in any case and with any spaces?
fn same_words(a: &str, b: &str) -> bool {
    a.split_whitespace()
        .map(str::to_ascii_uppercase)
        .eq(b.split_whitespace().map(str::to_ascii_uppercase))
}
