//! A text cut into statements.
//!
//! A separator ends a statement, except inside the body of a trigger of
//! SQLite and of a routine of PostgreSQL, whose statements end with `;` too.

use crate::dialect::{Dialect, Engine};
use crate::error::{SyntaxError, VersionIssue};
use crate::lexer::{Lexed, tokenize};
use crate::parser::{self, WordRole};
use crate::token::{Span, Token, TokenKind};
use crate::tree::Statement;

/// Text read, cut into statements.
#[derive(Debug, Clone)]
pub struct Script<'a> {
    text: &'a str,
    dialect: Dialect,
    tokens: Vec<Token>,
    pieces: Vec<Piece>,
    errors: Vec<SyntaxError>,
}

/// Statement of a script, or what lies between two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// The whole piece: comments and spaces before the statement, separator.
    /// Put end to end, the pieces and the `DELIMITER` commands give the text
    /// back.
    pub span: Span,
    /// The statement alone, from its first significant token to its last
    /// one; `None` for a piece of comments and spaces.
    pub statement: Option<Span>,
    /// Its separator, `None` at the end of the text and for a `DELIMITER`.
    pub separator: Option<Span>,
    /// First token of the piece, and the one after its last.
    pub(crate) tokens: (usize, usize),
}

/// Statement read into its tree.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedStatement {
    /// Its piece of the text.
    pub piece: Piece,
    /// Its tree, partial when it has errors.
    pub tree: Statement,
    /// What is wrong, lexical errors included, in the order of the text.
    pub errors: Vec<SyntaxError>,
    /// What the version asked for does not have.
    pub version_issues: Vec<VersionIssue>,
    /// What each word without quotes was read as, in the order of the text.
    pub words: Vec<(Span, WordRole)>,
}

impl<'a> Script<'a> {
    /// Cuts a text into statements.
    pub fn new(text: &'a str, dialect: Dialect) -> Self {
        let Lexed { tokens, errors } = tokenize(text, dialect);
        let pieces = cut(text, dialect.engine(), &tokens);
        Self {
            text,
            dialect,
            tokens,
            pieces,
            errors,
        }
    }

    /// Reads a text as a server receives it, without a client that cuts it:
    /// a routine of MySQL and MariaDB keeps its `;` without a `DELIMITER`,
    /// as the grammar tells where a statement ends. The same as `new` for
    /// the other engines.
    pub fn received(text: &'a str, dialect: Dialect) -> Self {
        let mut script = Self::new(text, dialect);
        if !dialect.engine().is_mysql_family() || script.pieces.len() < 2 {
            return script;
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let mut index = 0;
        while let Some(&first) = script.pieces.get(index) {
            // The tokens that the statement holds, up to the end of a piece.
            let from = first.tokens.0;
            let end = from + parser::length(text, dialect, &script.tokens[from..]);
            let last = script.pieces[index..]
                .iter()
                .take_while(|piece| piece.tokens.0 < end)
                .last()
                .unwrap_or(&first);
            index += script.pieces[index..]
                .iter()
                .take_while(|piece| piece.tokens.0 < end)
                .count()
                .max(1);
            pieces.push(Piece {
                span: first.span.to(last.span),
                statement: first
                    .statement
                    .map(|span| last.statement.map_or(span, |end| span.to(end))),
                separator: last.separator,
                tokens: (from, last.tokens.1),
            });
        }
        script.pieces = pieces;
        script
    }

    /// The text.
    pub fn text(&self) -> &'a str {
        self.text
    }

    /// Its dialect; `Dialect::warning` tells an unsupported version.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// Tokens, which cover the text.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Pieces, in order.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Lexical errors: strings, names and comments left open, characters
    /// unknown.
    pub fn lexical_errors(&self) -> &[SyntaxError] {
        &self.errors
    }

    /// Statements, each one read into its tree.
    pub fn statements(&self) -> Vec<ParsedStatement> {
        self.pieces
            .iter()
            .filter_map(|&piece| {
                let statement = piece.statement?;
                let tokens: Vec<Token> = self.tokens[piece.tokens.0..piece.tokens.1]
                    .iter()
                    .copied()
                    .filter(|token| token.span.end <= statement.end)
                    .collect();
                let parsed = parser::parse(self.text, self.dialect, &tokens);
                let lexical = self.errors.iter().filter(|error| {
                    error.span.start >= piece.span.start && error.span.start < piece.span.end
                });
                let mut errors: Vec<SyntaxError> = lexical.cloned().chain(parsed.errors).collect();
                errors.sort_by_key(|error| error.span.start);
                Some(ParsedStatement {
                    piece,
                    tree: parsed.statement,
                    errors,
                    version_issues: parsed.issues,
                    words: parsed.words,
                })
            })
            .collect()
    }

    /// Separator in force at the end of the text: `;`, or that of the last
    /// `DELIMITER`.
    pub fn separator(&self) -> &'a str {
        self.tokens
            .iter()
            .rev()
            .find(|token| token.kind == TokenKind::DelimiterCommand)
            .and_then(|token| token.span.of(self.text).split_whitespace().nth(1))
            .unwrap_or(";")
    }
}

/// Cuts tokens into pieces.
fn cut(text: &str, engine: Engine, tokens: &[Token]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut first = 0;
    let mut statement: Option<Span> = None;
    let mut body = Body::new(engine);
    let mut close = |first: usize, after: usize, statement: &mut Option<Span>, separator| {
        if first < after {
            pieces.push(Piece {
                span: tokens[first].span.to(tokens[after - 1].span),
                statement: statement.take(),
                separator,
                tokens: (first, after),
            });
        }
    };
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::DelimiterCommand => {
                close(first, index, &mut statement, None);
                first = index + 1;
            }
            TokenKind::Separator if !body.holds_separator() => {
                close(first, index + 1, &mut statement, Some(token.span));
                first = index + 1;
                body = Body::new(engine);
            }
            // The markers of a comment that the server runs belong to the
            // statement, which would not be whole without them.
            TokenKind::ConditionalStart | TokenKind::ConditionalEnd => {
                statement = Some(statement.map_or(token.span, |span| span.to(token.span)));
            }
            kind if kind.is_significant() => {
                statement = Some(statement.map_or(token.span, |span| span.to(token.span)));
                body.read(kind, token.span.of(text));
            }
            _ => {}
        }
    }
    close(first, tokens.len(), &mut statement, None);
    pieces
}

/// Where a statement stands with respect to a body that holds separators.
#[derive(Debug)]
enum Body {
    /// The engine has none.
    None,
    /// SQLite.
    Trigger(Trigger),
    /// PostgreSQL.
    Routine(Routine),
}

impl Body {
    fn new(engine: Engine) -> Self {
        match engine {
            Engine::Sqlite => Self::Trigger(Trigger::Start),
            Engine::Postgresql => Self::Routine(Routine::default()),
            _ => Self::None,
        }
    }

    /// Goes past a token.
    fn read(&mut self, kind: TokenKind, text: &str) {
        // A name between quotes, a string, a number are no keyword.
        let word = if kind == TokenKind::Word { text } else { "" };
        match self {
            Self::None => {}
            Self::Trigger(state) => *state = state.next(word, kind),
            Self::Routine(state) => state.read(word, text),
        }
    }

    /// Is a separator here part of the statement?
    fn holds_separator(&mut self) -> bool {
        match self {
            Self::None => false,
            Self::Trigger(state) => {
                let holds = matches!(state, Trigger::Body | Trigger::Separator);
                if holds {
                    *state = Trigger::Separator;
                }
                holds
            }
            Self::Routine(state) => state.blocks > 0 || state.rule && state.parentheses > 0,
        }
    }
}

/// Where a statement of SQLite stands, word after word, as
/// `sqlite3_complete` follows it: inside the body of a `CREATE [TEMP]
/// TRIGGER`, only `; END ;` ends the statement. The `END` of a `CASE`
/// follows no `;`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    /// Start of the statement.
    Start,
    /// After `EXPLAIN`.
    Explain,
    /// After `CREATE`, and `TEMP` or `TEMPORARY`.
    Create,
    /// A statement without a body.
    Other,
    /// Inside the body of a trigger.
    Body,
    /// Right after a `;` of the body.
    Separator,
    /// After `; END`.
    End,
}

impl Trigger {
    fn next(self, word: &str, kind: TokenKind) -> Self {
        let is = |keyword: &str| word.eq_ignore_ascii_case(keyword);
        match self {
            // The `;` of the body, already counted by `holds_separator`.
            Self::Separator if kind == TokenKind::Separator => Self::Separator,
            Self::Start if is("EXPLAIN") => Self::Explain,
            Self::Start | Self::Explain if is("CREATE") => Self::Create,
            Self::Create if is("TEMP") || is("TEMPORARY") => Self::Create,
            Self::Create if is("TRIGGER") => Self::Body,
            Self::Separator if is("END") => Self::End,
            Self::Body | Self::Separator | Self::End => Self::Body,
            _ => Self::Other,
        }
    }
}

/// Where a statement of PostgreSQL stands with respect to the blocks of a
/// routine, as psql follows them
/// ([psqlscan.l](https://github.com/postgres/postgres/blob/master/src/fe_utils/psqlscan.l)):
/// in a `CREATE [OR REPLACE] FUNCTION` or `PROCEDURE`, a `BEGIN` outside
/// parentheses opens a block, a `CASE` inside a block too, and an `END`
/// closes one. The parentheses of a `CREATE RULE` hold separators too.
#[derive(Debug, Default)]
struct Routine {
    /// Words read at the start, as many as were expected there.
    words: usize,
    /// Does the statement create a routine? `None` while it may.
    routine: Option<bool>,
    /// Does it create a rule, whose statements stand between parentheses?
    rule: bool,
    parentheses: usize,
    blocks: usize,
}

impl Routine {
    fn read(&mut self, word: &str, text: &str) {
        let is = |keyword: &str| word.eq_ignore_ascii_case(keyword);
        if self.routine.is_none() {
            let routine = is("FUNCTION") || is("PROCEDURE");
            match self.words {
                0 if is("CREATE") => self.words = 1,
                1 if is("OR") => self.words = 2,
                2 if is("REPLACE") => self.words = 3,
                1 | 3 if routine => self.routine = Some(true),
                1 | 3 if is("RULE") => {
                    self.rule = true;
                    self.routine = Some(false);
                }
                _ => self.routine = Some(false),
            }
            return;
        }
        match text {
            "(" => self.parentheses += 1,
            ")" => self.parentheses = self.parentheses.saturating_sub(1),
            _ => {}
        }
        if self.routine == Some(true) && self.parentheses == 0 {
            if is("BEGIN") || is("CASE") && self.blocks > 0 {
                self.blocks += 1;
            } else if is("END") {
                self.blocks = self.blocks.saturating_sub(1);
            }
        }
    }
}
