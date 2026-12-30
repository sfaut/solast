//! Parser: reads the tokens of one statement into its tree.
//!
//! Written by hand, one function per element of SQL. It never fails: where
//! something is missing, it notes an error, puts a `Missing` in the tree and
//! goes on at the next clause it knows, so that a text being typed still
//! gives the tables it names.

mod block;
mod command;
mod commands;
mod data_type;
mod expression;
mod features;
mod function;
mod object;
mod precedence;
mod query;
mod table;
mod write;

use std::collections::HashSet;

use crate::dialect::{Dialect, Engine};
use crate::error::{ErrorCode, SyntaxError, VersionIssue};
use crate::token::{Span, StringKind, Token, TokenKind};
use crate::tree::{Expr, ExprKind, Extra, Ident, Name, Statement, StatementKind, Unknown};

/// Deepest nesting read: far beyond what is written by hand, and within the
/// stack of a thread.
const MAX_DEPTH: usize = 100;

/// Tallest tree built: `a + b + c` nests once per operator without going
/// deeper in the parser, but whoever walks the tree goes down each time.
const MAX_HEIGHT: usize = 500;

/// What the parser reads of a statement.
pub(crate) struct Parsed {
    pub(crate) statement: Statement,
    pub(crate) errors: Vec<SyntaxError>,
    pub(crate) issues: Vec<VersionIssue>,
    pub(crate) words: Vec<(Span, WordRole)>,
}

/// What the parser read a word as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "snake_case")
)]
pub enum WordRole {
    /// The name of something, even one that the language uses elsewhere
    /// (`date`, `status`).
    Name,
    /// The name of a type, of the engine (`INTEGER`) or of the user.
    Type,
    /// A word of the grammar (`SELECT`).
    Keyword,
    /// A word gone past, in an option that the tree does not detail.
    Unread,
}

/// Reads one statement, whose tokens are all in `tokens`, without its
/// separator.
pub(crate) fn parse(text: &str, dialect: Dialect, tokens: &[Token]) -> Parsed {
    let tokens = significant(tokens);
    let mut parser = Parser::new(text, dialect, &tokens);
    let mut statement = parser.statement();
    if parser.is_word(0, "PARALLEL") {
        statement = parser.parallel(statement);
    }
    if parser.at < tokens.len() {
        parser.error(ErrorCode::ExpectedEnd);
    }
    let words = tokens
        .iter()
        .zip(&parser.roles)
        .filter(|(token, _)| token.kind == TokenKind::Word)
        .map(|(token, &role)| (token.span, role))
        .collect();
    Parsed {
        statement,
        errors: parser.errors,
        issues: parser.issues,
        words,
    }
}

/// How many of the tokens the statement that starts them holds.
pub(crate) fn length(text: &str, dialect: Dialect, tokens: &[Token]) -> usize {
    let read = significant(tokens);
    let mut parser = Parser::new(text, dialect, &read);
    parser.statement();
    let Some(last) = parser.at.checked_sub(1).and_then(|last| read.get(last)) else {
        return 0;
    };
    tokens.partition_point(|token| token.span.start <= last.span.start)
}

fn significant(tokens: &[Token]) -> Vec<Token> {
    tokens
        .iter()
        .copied()
        .filter(|token| token.kind.is_significant())
        .collect()
}

/// State of the reading.
struct Parser<'a> {
    text: &'a str,
    dialect: Dialect,
    engine: Engine,
    /// Significant tokens.
    tokens: &'a [Token],
    /// Next token.
    at: usize,
    /// Nesting under way.
    depth: usize,
    /// Height of the tree built since the last `nested`.
    height: usize,
    errors: Vec<SyntaxError>,
    issues: Vec<VersionIssue>,
    /// What each token was read as, for the words.
    roles: Vec<WordRole>,
    /// Tokens `INTERVAL`, `CAST`, `CONVERT` that call a function, which only
    /// the end of their value tells: known, they are not tried twice.
    calls: HashSet<usize>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, dialect: Dialect, tokens: &'a [Token]) -> Self {
        Self {
            text,
            dialect,
            engine: dialect.engine(),
            tokens,
            at: 0,
            depth: 0,
            height: 0,
            errors: Vec::new(),
            issues: Vec::new(),
            roles: vec![WordRole::Unread; tokens.len()],
            calls: HashSet::new(),
        }
    }

    /// Goes back to the token `at`, which calls a function after all, with
    /// what was found since then forgotten.
    fn is_a_call(&mut self, at: usize, errors: usize, issues: usize) {
        self.calls.insert(at);
        self.at = at;
        self.errors.truncate(errors);
        self.issues.truncate(issues);
    }

    /// The statement at the next token.
    fn statement(&mut self) -> Statement {
        let start = self.at;
        let kind = self
            .nested(|parser| {
                // One of the readers goes on; without one, nothing is read.
                let kind = parser
                    .query_or_write()
                    .or_else(|| parser.block())
                    .or_else(|| parser.object())
                    .or_else(|| parser.command());
                kind.unwrap_or_else(|| {
                    parser.error(ErrorCode::UnknownStatement);
                    parser.unknown()
                })
            })
            .unwrap_or(StatementKind::Unknown(Unknown { names: Vec::new() }));
        Statement {
            span: self.span_from(start),
            kind,
        }
    }

    /// A query, or a write of data, after its `WITH`.
    fn query_or_write(&mut self) -> Option<StatementKind> {
        let start = self.at;
        if self.is_word(0, "WITH") {
            let with = self.with();
            return Some(match self.write(with.clone()) {
                Some(write) => write,
                None => StatementKind::Query(Box::new(self.query_with(start, with))),
            });
        }
        if self.starts_query() {
            return Some(StatementKind::Query(Box::new(self.query())));
        }
        self.write(None)
    }

    /// The rest of the statement, not recognised, with the names it holds.
    fn unknown(&mut self) -> StatementKind {
        let mut names = Vec::new();
        while !self.at_end() && !self.is_symbol(0, ";") {
            match self.name() {
                Some(name) => names.push(name),
                None => self.at += 1,
            }
        }
        StatementKind::Unknown(Unknown { names })
    }

    // Tokens.

    fn at_end(&self) -> bool {
        self.at >= self.tokens.len()
    }

    /// Goes past `count` tokens, whose words belong to the grammar.
    fn pass(&mut self, count: usize) {
        let end = (self.at + count).min(self.tokens.len());
        self.roles[self.at..end].fill(WordRole::Keyword);
        self.at = end;
    }

    /// Kind of the `n`th token from the next one.
    fn kind(&self, n: usize) -> Option<TokenKind> {
        self.tokens.get(self.at + n).map(|token| token.kind)
    }

    /// Text of the `n`th token from the next one, empty past the end.
    fn text(&self, n: usize) -> &'a str {
        self.tokens
            .get(self.at + n)
            .map_or("", |token| token.span.of(self.text))
    }

    /// Is the `n`th token this word, given in capitals?
    fn is_word(&self, n: usize, word: &str) -> bool {
        self.kind(n) == Some(TokenKind::Word) && self.text(n).eq_ignore_ascii_case(word)
    }

    /// Do these words, separated by a space, start at the `n`th token?
    fn are_words(&self, n: usize, words: &str) -> bool {
        words
            .split(' ')
            .enumerate()
            .all(|(index, word)| self.is_word(n + index, word))
    }

    /// Is the `n`th token one of these words?
    fn is_any(&self, n: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is_word(n, word))
    }

    /// Is the `n`th token this symbol?
    fn is_symbol(&self, n: usize, symbol: &str) -> bool {
        matches!(self.kind(n), Some(TokenKind::Symbol | TokenKind::Separator))
            && self.text(n) == symbol
    }

    /// Goes past these words, separated by a space, if they are next.
    fn accept(&mut self, words: &str) -> bool {
        let found = self.are_words(0, words);
        if found {
            self.pass(words.split(' ').count());
        }
        found
    }

    /// Goes past the first of these groups of words that is next.
    fn accept_any(&mut self, words: &[&'static str]) -> Option<&'static str> {
        words.iter().copied().find(|words| self.accept(words))
    }

    /// Goes past this symbol if it is next.
    fn accept_symbol(&mut self, symbol: &str) -> bool {
        let found = self.is_symbol(0, symbol);
        self.at += usize::from(found);
        found
    }

    /// Goes past these words, or notes that they are missing.
    fn expect(&mut self, words: &'static str) -> bool {
        let found = self.accept(words);
        if !found {
            self.expected(words);
        }
        found
    }

    /// Goes past this symbol, or notes that it is missing.
    fn expect_symbol(&mut self, symbol: &'static str) -> bool {
        let found = self.accept_symbol(symbol);
        if !found {
            self.expected(symbol);
        }
        found
    }

    // Positions.

    /// Position of the next token; past the end, right after the last one.
    fn here(&self) -> Span {
        self.tokens
            .get(self.at)
            .map_or_else(|| self.after_last(), |token| token.span)
    }

    fn after_last(&self) -> Span {
        let end = self.at.checked_sub(1).map_or(0, |last| {
            self.tokens[last.min(self.tokens.len() - 1)].span.end
        });
        Span::new(end, end)
    }

    /// Position from the token `start` to the last one read; empty when none
    /// was.
    fn span_from(&self, start: usize) -> Span {
        match self.tokens.get(start) {
            Some(first) if self.at > start => first.span.to(self.tokens[self.at - 1].span),
            Some(first) => Span::new(first.span.start, first.span.start),
            None => self.after_last(),
        }
    }

    /// Position from the start of an expression to the last token read.
    fn span_to_here(&self, start: Span) -> Span {
        Span::new(start.start, self.after_last().end.max(start.end))
    }

    // Errors.

    /// Notes an error at the next token: only the first one at a place.
    fn error(&mut self, code: ErrorCode) {
        self.push_error(SyntaxError::new(code, self.here()));
    }

    fn expected(&mut self, expected: &'static str) {
        self.push_error(SyntaxError {
            code: ErrorCode::Expected,
            span: self.here(),
            expected,
        });
    }

    fn push_error(&mut self, error: SyntaxError) {
        if self
            .errors
            .last()
            .is_none_or(|last| last.span != error.span)
        {
            self.errors.push(error);
        }
    }

    // Names.

    /// A name between quotes, or any word that is not reserved.
    fn ident(&mut self) -> Option<Ident> {
        // `SELECT 1 PARALLEL WITH DROP TABLE t` (ClickHouse).
        if self.engine == Engine::Clickhouse && self.are_words(0, "PARALLEL WITH") {
            return None;
        }
        let is_name = match self.kind(0)? {
            TokenKind::QuotedName => true,
            TokenKind::Word => !self.dialect.is_reserved(self.text(0)),
            _ => false,
        };
        is_name.then(|| self.any_ident()).flatten()
    }

    /// A name between quotes, or any word, reserved or not: after a `.` or an
    /// `AS`, no doubt is left.
    fn any_ident(&mut self) -> Option<Ident> {
        let token = *self.tokens.get(self.at)?;
        let text = token.span.of(self.text);
        let value = match token.kind {
            TokenKind::QuotedName => unquoted(text),
            TokenKind::Word => text.to_string(),
            _ => return None,
        };
        self.roles[self.at] = WordRole::Name;
        self.at += 1;
        Some(Ident {
            span: token.span,
            value,
            quoted: token.kind == TokenKind::QuotedName,
        })
    }

    /// A name after `AS`: a string too, where the engine takes one.
    fn alias_ident(&mut self) -> Option<Ident> {
        if self.takes_string_alias() && matches!(self.kind(0), Some(TokenKind::String(_))) {
            let span = self.here();
            let value = self.string_value(0);
            self.at += 1;
            return Some(Ident {
                span,
                value,
                quoted: true,
            });
        }
        self.any_ident()
    }

    fn takes_string_alias(&self) -> bool {
        matches!(
            self.engine,
            Engine::MySql | Engine::MariaDb | Engine::Sqlite | Engine::Duckdb
        )
    }

    fn expect_ident(&mut self) -> Ident {
        self.any_ident().unwrap_or_else(|| {
            self.error(ErrorCode::ExpectedName);
            Ident {
                span: self.after_last(),
                value: String::new(),
                quoted: false,
            }
        })
    }

    /// A name with those that qualify it: `library.book`.
    fn name(&mut self) -> Option<Name> {
        let start = self.at;
        let first = self.name_parameter().or_else(|| self.ident())?;
        Some(self.name_after(start, first))
    }

    /// A parameter that gives a name: `{t:Identifier}` (ClickHouse).
    fn name_parameter(&mut self) -> Option<Ident> {
        if self.engine != Engine::Clickhouse
            || !self.is_symbol(0, "{")
            || !self.is_symbol(2, ":")
            || !self.is_symbol(4, "}")
        {
            return None;
        }
        let start = self.at;
        self.at += 5;
        let span = self.span_from(start);
        Some(Ident {
            span,
            value: span.of(self.text).to_string(),
            quoted: false,
        })
    }

    /// The rest of a name whose first part is read.
    fn name_after(&mut self, start: usize, first: Ident) -> Name {
        let mut parts = vec![first];
        while self.is_symbol(0, ".")
            && matches!(self.kind(1), Some(TokenKind::Word | TokenKind::QuotedName))
        {
            let dot = self.here();
            self.at += 1;
            // `SELECT b. FROM book b`, being typed: the name is still to come.
            let apart = self.here().start > dot.end;
            if apart
                && self.kind(0) == Some(TokenKind::Word)
                && self.dialect.is_reserved(self.text(0))
            {
                self.error(ErrorCode::ExpectedName);
                break;
            }
            parts.extend(self.any_ident());
        }
        Name {
            span: self.span_from(start),
            parts,
        }
    }

    /// `(a, b)`: names between parentheses.
    fn ident_list(&mut self) -> Vec<Ident> {
        self.parenthesized(|parser| parser.expect_ident())
    }

    // Lists.

    /// Items separated by commas, one at least.
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let mut items = vec![item(self)];
        while self.accept_symbol(",") {
            items.push(item(self));
        }
        items
    }

    /// Items between parentheses, none allowed.
    fn parenthesized<T>(&mut self, item: impl FnMut(&mut Self) -> T) -> Vec<T> {
        self.expect_symbol("(");
        let items = if self.is_symbol(0, ")") {
            Vec::new()
        } else {
            self.list(item)
        };
        self.close(")");
        items
    }

    /// Goes past a closing bracket; without one, notes an error and goes to
    /// the end of the brackets under way.
    fn close(&mut self, symbol: &'static str) {
        if !self.expect_symbol(symbol) {
            self.skip_until(|_| false);
            self.accept_symbol(symbol);
        }
    }

    /// Skips tokens, brackets balanced, up to one that `stop` tells, a
    /// closing bracket or the end.
    fn skip_until(&mut self, stop: impl Fn(&Self) -> bool) {
        let mut open = 0usize;
        while !self.at_end() {
            if self.kind(0) == Some(TokenKind::Symbol) {
                match self.text(0) {
                    "(" | "[" | "{" => open += 1,
                    ")" | "]" | "}" if open == 0 => return,
                    ")" | "]" | "}" => open -= 1,
                    _ if open == 0 && stop(self) => return,
                    _ => {}
                }
            } else if open == 0 && stop(self) {
                return;
            }
            self.at += 1;
        }
    }

    /// Goes past `(...)`, whatever it holds.
    fn skip_parentheses(&mut self) {
        if self.accept_symbol("(") {
            self.skip_until(|_| false);
            self.close(")");
        }
    }

    /// What `read` reads, as an `Extra` that starts at the token `start`.
    fn extra(
        &mut self,
        start: usize,
        name: &'static str,
        read: impl FnOnce(&mut Self) -> Vec<Expr>,
    ) -> Extra {
        let exprs = read(self);
        Extra {
            span: self.span_from(start),
            name,
            exprs,
        }
    }

    /// The first of these groups of words that is next, as an `Extra`.
    fn extra_words(&mut self, words: &[&'static str]) -> Option<Extra> {
        let start = self.at;
        let name = self.accept_any(words)?;
        Some(self.extra(start, name, |_| Vec::new()))
    }

    /// Goes to the end of the statement, brackets balanced: options that the
    /// tree does not detail. A `)` in excess is an error.
    fn skip_rest(&mut self) {
        self.skip_until(|parser| parser.is_symbol(0, ";"));
    }

    // Strings.

    /// Content of the string that is the `n`th token.
    fn string_value(&self, n: usize) -> String {
        match self.kind(n) {
            Some(TokenKind::String(kind)) => string_content(
                self.text(n),
                kind,
                self.dialect.lexical_rules().backslash_escapes,
            ),
            _ => String::new(),
        }
    }

    /// Runs `read` one level deeper; too deep, notes an error and skips what
    /// is left.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            self.too_deep();
            return None;
        }
        self.depth += 1;
        let height = std::mem::take(&mut self.height);
        let value = read(self);
        self.height = height.max(self.height + 1);
        self.depth -= 1;
        Some(value)
    }

    /// Notes that a node takes the tree built on its left; `false` when the
    /// tree is too tall.
    fn grow(&mut self) -> bool {
        self.height += 1;
        let fits = self.height <= MAX_HEIGHT;
        if !fits {
            self.too_deep();
        }
        fits
    }

    fn too_deep(&mut self) {
        self.error(ErrorCode::TooDeep);
        self.at = self.tokens.len();
    }
}

/// Expression that is not there.
fn missing(span: Span) -> Expr {
    Expr {
        span,
        kind: ExprKind::Missing,
    }
}

/// Content of a name between quotes: `my book` for `"my book"`.
pub fn unquoted(text: &str) -> String {
    // The name of `U&"d\0061t"` keeps its escapes.
    let text = text.trim_start_matches(['U', 'u', '&']);
    let Some(open) = text.chars().next() else {
        return String::new();
    };
    let close = if open == '[' { ']' } else { open };
    let content = &text[open.len_utf8()..];
    let content = content.strip_suffix(close).unwrap_or(content);
    let doubled: String = [close, close].iter().collect();
    if open == '[' || !content.contains(&doubled) {
        content.to_string()
    } else {
        content.replace(&doubled, &close.to_string())
    }
}

/// Content of a string, its quotes taken off and its escapes resolved.
fn string_content(text: &str, kind: StringKind, backslash: bool) -> String {
    if kind == StringKind::Dollar {
        let tag = text[1..].find('$').map_or(1, |length| length + 2);
        let end = text.len().saturating_sub(tag).max(tag);
        return text.get(tag..end).unwrap_or_default().to_string();
    }
    let open = text.find(['\'', '"']).unwrap_or(0);
    let quote = text[open..].chars().next().unwrap_or('\'');
    let content = text.get(open + 1..).unwrap_or_default();
    let content = content.strip_suffix(quote).unwrap_or(content);
    let escapes = kind == StringKind::Escape
        || backslash
            && matches!(
                kind,
                StringKind::Single | StringKind::Double | StringKind::National
            );
    let mut value = String::with_capacity(content.len());
    let mut characters = content.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' if escapes => match characters.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('r') => value.push('\r'),
                Some('b') => value.push('\u{8}'),
                Some('0') => value.push('\0'),
                // `\%` keeps its backslash, for `LIKE`.
                Some(wildcard @ ('%' | '_')) => value.extend(['\\', wildcard]),
                Some(other) => value.push(other),
                None => value.push('\\'),
            },
            _ if character == quote && characters.peek() == Some(&quote) => {
                characters.next();
                value.push(quote);
            }
            _ => value.push(character),
        }
    }
    value
}
