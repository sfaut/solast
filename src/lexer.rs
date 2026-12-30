//! Lexer: cuts a text into tokens, by the lexical rules of its dialect
//! (`LexicalRules`) and by its symbols.
//!
//! The scan goes byte by byte: every character that starts or ends a token is
//! ASCII, and the bytes of a UTF-8 character of several bytes are at least
//! 0x80, so that they are never mistaken for one. The tokens cover the whole
//! text: nothing is lost, and a string or a comment left open runs to the end
//! of the text, with an error.
//!
//! A comment that the server runs (`/*!80000 ... */`) is code when the
//! version **asked for** reaches the one it tells, that of the server, not
//! the one whose rules are applied: a write hidden there must be seen.

use crate::dialect::{Dialect, Engine};
use crate::error::{ErrorCode, SyntaxError};
use crate::lexical::LexicalRules;
use crate::token::{Span, StringKind, Token, TokenKind};
use crate::version::Version;

/// Default separator of the statements.
const SEPARATOR: &str = ";";

/// Tokens of a text, and its lexical errors.
pub(crate) struct Lexed {
    /// Tokens, which cover the text.
    pub(crate) tokens: Vec<Token>,
    /// Strings, names and comments left open, characters unknown.
    pub(crate) errors: Vec<SyntaxError>,
}

/// Cuts `text` into tokens.
pub(crate) fn tokenize(text: &str, dialect: Dialect) -> Lexed {
    let mut lexer = Lexer {
        text,
        bytes: text.as_bytes(),
        at: 0,
        dialect,
        rules: dialect.lexical_rules(),
        separator: SEPARATOR.to_string(),
        started: false,
        conditional: false,
        tokens: Vec::new(),
        errors: Vec::new(),
    };
    while lexer.at < lexer.bytes.len() {
        lexer.next();
    }
    Lexed {
        tokens: lexer.tokens,
        errors: lexer.errors,
    }
}

/// State of the scan.
struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    /// Next byte to read.
    at: usize,
    dialect: Dialect,
    rules: LexicalRules,
    /// Separator in force.
    separator: String,
    /// Has the statement under way a significant token? A `DELIMITER` is a
    /// command before it only.
    started: bool,
    /// Inside a comment that the server runs?
    conditional: bool,
    tokens: Vec<Token>,
    errors: Vec<SyntaxError>,
}

impl Lexer<'_> {
    /// Byte `offset` after the next one, 0 past the end.
    fn peek(&self, offset: usize) -> u8 {
        self.bytes.get(self.at + offset).copied().unwrap_or(0)
    }

    /// Does the rest of the text start with `prefix`, in any case?
    fn starts_with(&self, prefix: &str) -> bool {
        self.bytes[self.at..]
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
    }

    /// Adds the token that ends at byte `end`.
    fn push(&mut self, kind: TokenKind, end: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(self.at, end),
        });
        self.at = end;
        match kind {
            TokenKind::Separator => self.started = false,
            kind if kind.is_significant() => self.started = true,
            _ => {}
        }
    }

    /// Reads the next token.
    fn next(&mut self) {
        if self.rules.delimiter_command && !self.started && self.delimiter_command() {
            return;
        }
        if !self.conditional && self.bytes[self.at..].starts_with(self.separator.as_bytes()) {
            self.push(TokenKind::Separator, self.at + self.separator.len());
            return;
        }
        let byte = self.peek(0);
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c => {
                let end = self.end_of(|byte| matches!(byte, b' ' | b'\t'..=b'\r'));
                self.push(TokenKind::Space, end);
            }
            b'-' if self.peek(1) == b'-'
                && (!self.rules.space_after_dashes
                    || self.at + 2 >= self.bytes.len()
                    || self.peek(2) <= b' ') =>
            {
                self.line_comment();
            }
            b'#' if self.rules.hash_comments && self.opens_hash_comment() => self.line_comment(),
            b'/' if self.rules.slash_comments && self.peek(1) == b'/' => self.line_comment(),
            b'/' if self.peek(1) == b'*' => self.block_comment(),
            b'*' if self.conditional && self.peek(1) == b'/' => {
                self.conditional = false;
                self.push(TokenKind::ConditionalEnd, self.at + 2);
            }
            b'\'' => {
                let escapes = self.rules.backslash_escapes;
                self.quoted(TokenKind::String(StringKind::Single), 0, escapes);
            }
            b'"' if self.rules.double_quoted_strings => {
                let escapes = self.rules.backslash_escapes;
                self.quoted(TokenKind::String(StringKind::Double), 0, escapes);
            }
            b'"' | b'`' if self.rules.identifier_quotes.as_bytes().contains(&byte) => {
                // ClickHouse alone escapes in its names too.
                let escapes = self.dialect.engine() == Engine::Clickhouse;
                self.quoted(TokenKind::QuotedName, 0, escapes);
            }
            b'[' if self.rules.bracket_identifiers => {
                match self.bytes[self.at..].iter().position(|&byte| byte == b']') {
                    Some(length) => self.push(TokenKind::QuotedName, self.at + length + 1),
                    None => self.unclosed(TokenKind::QuotedName, ErrorCode::UnclosedName),
                }
            }
            b'$' if self.rules.dollar_quoted_strings && self.dollar_tag().is_some() => {
                self.dollar_string();
            }
            b'0'..=b'9' => self.number(),
            b'.' if self.peek(1).is_ascii_digit() && !self.follows_name() => self.number(),
            b'?' | b':' | b'@' | b'$' if self.parameter() => {}
            _ if self.prefixed_string() => {}
            _ if self.starts_word(byte) => {
                let end = self.word_end();
                self.push(TokenKind::Word, end);
            }
            _ => self.symbol(),
        }
    }

    /// First byte from the next one that is not `within`.
    fn end_of(&self, within: impl Fn(u8) -> bool) -> usize {
        self.bytes[self.at..]
            .iter()
            .position(|&byte| !within(byte))
            .map_or(self.bytes.len(), |length| self.at + length)
    }

    /// `#` opens a comment, but for ClickHouse only before a space or a `!`.
    fn opens_hash_comment(&self) -> bool {
        self.dialect.engine() != Engine::Clickhouse || matches!(self.peek(1), b' ' | b'!')
    }

    fn line_comment(&mut self) {
        let end = self.end_of(|byte| byte != b'\n');
        self.push(TokenKind::Comment, end);
    }

    /// `/* ... */`, or the opening of a comment that the server runs.
    fn block_comment(&mut self) {
        if let Some(end) = self.conditional_start() {
            self.conditional = true;
            self.push(TokenKind::ConditionalStart, end);
            return;
        }
        let mut depth = 0;
        let mut at = self.at;
        while at + 1 < self.bytes.len() {
            match &self.bytes[at..at + 2] {
                b"/*" if depth == 0 || self.rules.nested_comments => {
                    depth += 1;
                    at += 2;
                }
                b"*/" => {
                    depth -= 1;
                    at += 2;
                    if depth == 0 {
                        self.push(TokenKind::Comment, at);
                        return;
                    }
                }
                _ => at += 1,
            }
        }
        // SQLite closes a comment at the end of the text.
        if self.dialect.engine() == Engine::Sqlite {
            self.push(TokenKind::Comment, self.bytes.len());
        } else {
            self.unclosed(TokenKind::Comment, ErrorCode::UnclosedComment);
        }
    }

    /// End of the opening of a comment that the server runs, `None` when it
    /// is an ordinary one.
    fn conditional_start(&self) -> Option<usize> {
        let engine = self.dialect.engine();
        if self.conditional || !engine.is_mysql_family() {
            return None;
        }
        let marker = match (self.peek(2), self.peek(3)) {
            (b'!', _) => 3,
            (b'M', b'!') if engine == Engine::MariaDb => 4,
            _ => return None,
        };
        let from = self.at + marker;
        let digits = self.bytes[from..]
            .iter()
            .take(6)
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits < 5 {
            return Some(from);
        }
        let number: u32 = self.text[from..from + digits].parse().ok()?;
        // MariaDB leaves aside the versions of MySQL it does not follow.
        let foreign = engine == Engine::MariaDb && (50700..=99999).contains(&number) && marker == 3;
        let version = Version([number / 10000, number / 100 % 100, number % 100, 0]);
        (!foreign && self.dialect.requested() >= version).then_some(from + digits)
    }

    /// Adds a token left open, up to the end of the text, with its error.
    fn unclosed(&mut self, kind: TokenKind, code: ErrorCode) {
        let end = self.bytes.len();
        self.errors
            .push(SyntaxError::new(code, Span::new(self.at, end)));
        self.push(kind, end);
    }

    /// String or name between quotes, its quote after `prefix` bytes. A
    /// doubled quote belongs to it.
    fn quoted(&mut self, kind: TokenKind, prefix: usize, escapes: bool) {
        let quote = self.peek(prefix);
        let mut at = self.at + prefix + 1;
        while let Some(&byte) = self.bytes.get(at) {
            if byte == b'\\' && escapes {
                at += 2;
            } else if byte != quote {
                at += 1;
            } else if self.bytes.get(at + 1) == Some(&quote) {
                at += 2;
            } else {
                self.push(kind, at + 1);
                return;
            }
        }
        let code = match kind {
            TokenKind::QuotedName => ErrorCode::UnclosedName,
            _ => ErrorCode::UnclosedString,
        };
        self.unclosed(kind, code);
    }

    /// String or name opened by letters right before its quote (`E'a'`,
    /// `X'4A'`, `U&"a"`); `false` when there is none.
    fn prefixed_string(&mut self) -> bool {
        let engine = self.dialect.engine();
        let postgresql = engine.is_postgresql_family();
        let unicode = engine == Engine::Postgresql
            && matches!(self.peek(0), b'U' | b'u')
            && self.peek(1) == b'&';
        let (kind, prefix) = match (self.peek(0).to_ascii_uppercase(), self.peek(1)) {
            (b'E', b'\'') if self.rules.escape_strings => {
                (TokenKind::String(StringKind::Escape), 1)
            }
            (b'X', b'\'') => (TokenKind::String(StringKind::Hex), 1),
            (b'B', b'\'') if engine != Engine::Sqlite => (TokenKind::String(StringKind::Bit), 1),
            (b'N', b'\'') if postgresql || engine.is_mysql_family() => {
                (TokenKind::String(StringKind::National), 1)
            }
            _ if unicode && self.peek(2) == b'\'' => (TokenKind::String(StringKind::Unicode), 2),
            _ if unicode && self.peek(2) == b'"' => (TokenKind::QuotedName, 2),
            _ => return false,
        };
        let escapes = match kind {
            TokenKind::String(StringKind::Escape) => true,
            TokenKind::String(StringKind::National) => self.rules.backslash_escapes,
            _ => false,
        };
        self.quoted(kind, prefix, escapes);
        true
    }

    /// Opening `$$` or `$tag$` of a string at the next byte.
    fn dollar_tag(&self) -> Option<&[u8]> {
        let rest = &self.bytes[self.at..];
        let length = rest[1..]
            .iter()
            .position(|&byte| byte == b'$' || !is_word_byte(byte))?
            + 1;
        (rest[length] == b'$' && !rest[1].is_ascii_digit()).then(|| &rest[..=length])
    }

    fn dollar_string(&mut self) {
        let tag = self.dollar_tag().unwrap_or(b"$").to_vec();
        let content = self.at + tag.len();
        let kind = TokenKind::String(StringKind::Dollar);
        match self.bytes[content..]
            .windows(tag.len())
            .position(|window| window == tag)
        {
            Some(length) => self.push(kind, content + length + tag.len()),
            None => self.unclosed(kind, ErrorCode::UnclosedString),
        }
    }

    /// Does the next byte come right after a name, a closing bracket or the
    /// element of a tuple, so that a `.` there reads a part of it?
    fn follows_name(&self) -> bool {
        let is_dot = |token: &Token| token.span.of(self.text) == ".";
        match self.tokens.as_slice() {
            [.., dot, token] if token.kind == TokenKind::Number => is_dot(dot),
            [.., token] => match token.kind {
                TokenKind::Word | TokenKind::QuotedName | TokenKind::Parameter => true,
                TokenKind::Symbol => matches!(token.span.of(self.text), ")" | "]" | "}"),
                _ => false,
            },
            [] => false,
        }
    }

    /// Is the next byte right after a `.`?
    fn follows_dot(&self) -> bool {
        self.tokens
            .last()
            .is_some_and(|token| token.kind == TokenKind::Symbol && token.span.of(self.text) == ".")
    }

    /// Number, or, in MySQL and MariaDB, a name that starts with digits.
    fn number(&mut self) {
        let engine = self.dialect.engine();
        if engine.is_mysql_family() && self.peek(0) != b'.' {
            let end = self.word_end();
            let word = &self.bytes[self.at..end];
            let digits = word.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let number = digits == word.len()
                || is_radix(word, |byte| byte == b'x', u8::is_ascii_hexdigit)
                || is_radix(
                    word,
                    |byte| byte == b'b',
                    |byte| matches!(byte, b'0' | b'1'),
                )
                || is_exponent(&word[digits..], self.bytes.get(end..).unwrap_or_default());
            if !number || (self.follows_dot() && digits < word.len()) {
                self.push(TokenKind::Word, end);
                return;
            }
        }
        // The element of a tuple: `t.1.2`.
        if self.follows_dot() {
            let end = self.end_of(|byte| byte.is_ascii_digit());
            self.push(TokenKind::Number, end);
            return;
        }
        let digit = |byte: u8| byte.is_ascii_digit() || byte == b'_';
        let radix = self.peek(1).to_ascii_lowercase();
        if self.peek(0) == b'0'
            && (radix == b'x' || matches!(radix, b'b' | b'o') && engine != Engine::Sqlite)
            && (self.peek(2).is_ascii_hexdigit() || self.peek(2) == b'_')
        {
            let mut end = self.end_of(|byte| {
                byte.is_ascii_hexdigit() || digit(byte) || { byte.to_ascii_lowercase() == radix }
            });
            // ClickHouse writes hexadecimal floating-point numbers.
            if engine == Engine::Clickhouse && radix == b'x' {
                end = self.hexadecimal_float(end);
            }
            self.push(TokenKind::Number, end);
            return;
        }
        let mut end = self.end_of(digit);
        let at = |index: usize| self.bytes.get(index).copied().unwrap_or(0);
        // `1..10` is a range, not two decimals.
        if at(end) == b'.' && at(end + 1) != b'.' {
            end += 1;
            while digit(at(end)) {
                end += 1;
            }
        }
        if matches!(at(end), b'e' | b'E') {
            let sign = usize::from(matches!(at(end + 1), b'+' | b'-'));
            if at(end + 1 + sign).is_ascii_digit() {
                end += 1 + sign;
                while digit(at(end)) {
                    end += 1;
                }
            }
        }
        self.push(TokenKind::Number, end);
    }

    /// End of `0x1.8p3`, whose digits up to `end` are read.
    fn hexadecimal_float(&self, mut end: usize) -> usize {
        let at = |index: usize| self.bytes.get(index).copied().unwrap_or(0);
        if at(end) == b'.' && at(end + 1).is_ascii_hexdigit() {
            end += 1;
            while at(end).is_ascii_hexdigit() {
                end += 1;
            }
        }
        if matches!(at(end), b'p' | b'P') {
            end += 1 + usize::from(matches!(at(end + 1), b'+' | b'-'));
            while at(end).is_ascii_digit() {
                end += 1;
            }
        }
        end
    }

    /// Parameter or variable; `false` when the character is an operator.
    fn parameter(&mut self) -> bool {
        let engine = self.dialect.engine();
        let next = self.peek(1);
        let word = is_word_byte(next);
        let length = match (self.peek(0), engine) {
            (b'?', Engine::Sqlite | Engine::Duckdb) if next.is_ascii_digit() => 1,
            (b':', Engine::Sqlite) if word => 1,
            (b'$', Engine::Postgresql) if next.is_ascii_digit() => 1,
            (b'$', Engine::Duckdb | Engine::Sqlite) if word => 1,
            (b'@', Engine::Sqlite) if word => 1,
            (b'@', Engine::MySql | Engine::MariaDb) => {
                let system = usize::from(next == b'@');
                match self.peek(1 + system) {
                    quote @ (b'\'' | b'"' | b'`') => {
                        let escapes = quote != b'`' && self.rules.backslash_escapes;
                        self.quoted(TokenKind::Parameter, 1 + system, escapes);
                        return true;
                    }
                    _ => 1 + system,
                }
            }
            _ => return false,
        };
        let dotted = engine.is_mysql_family();
        let rest = &self.bytes[self.at + length..];
        let name = rest
            .iter()
            .position(|&byte| !(is_word_byte(byte) || dotted && byte == b'.'))
            .unwrap_or(rest.len());
        self.push(TokenKind::Parameter, self.at + length + name);
        true
    }

    /// Can a word start with this byte?
    fn starts_word(&self, byte: u8) -> bool {
        byte.is_ascii_alphabetic()
            || byte == b'_'
            || byte >= 0x80
            || byte == b'$' && self.dialect.engine().is_mysql_family()
    }

    /// End of the word that starts here. A separator of the `mysql` client
    /// cuts it, whatever its characters.
    fn word_end(&self) -> usize {
        let end = self.end_of(is_word_byte);
        if self.separator == SEPARATOR {
            return end;
        }
        self.bytes[self.at + 1..end]
            .windows(self.separator.len())
            .position(|window| window == self.separator.as_bytes())
            .map_or(end, |length| self.at + 1 + length)
    }

    /// Operator or punctuation: the longest one of the engine that starts
    /// here.
    fn symbol(&mut self) {
        let engine = self.dialect.engine();
        if engine.is_postgresql_family() && is_operator_byte(self.peek(0)) {
            let end = self.operator_end();
            self.push(TokenKind::Symbol, end);
            return;
        }
        let symbols: &[&str] = match engine {
            Engine::MySql => &[
                "->>", "<=>", "->", "<=", ">=", "<>", "!=", "<<", ">>", ":=", "||", "&&",
            ],
            Engine::MariaDb => &[
                "<=>", "<=", ">=", "<>", "!=", "<<", ">>", ":=", "||", "&&", "..", "=>",
            ],
            Engine::Sqlite => &["->>", "->", "<=", ">=", "<>", "!=", "==", "<<", ">>", "||"],
            Engine::Clickhouse => &[
                "<=>", "->", "::", "<=", ">=", "<>", "!=", "==", "||", "@@", "|>",
            ],
            Engine::Postgresql | Engine::Duckdb => &["::", ":=", ".."],
        };
        let length = symbols
            .iter()
            .find(|symbol| self.starts_with(symbol))
            .map_or(1, |symbol| symbol.len());
        let known = b"()[]{},.;:+-*/%<>=!~^&|?@$#\\".contains(&self.peek(0));
        if known {
            self.push(TokenKind::Symbol, self.at + length);
            return;
        }
        // A character that starts nothing: a control character, a quote that
        // the dialect does not have.
        self.errors.push(SyntaxError::new(
            ErrorCode::UnknownCharacter,
            Span::new(self.at, self.at + 1),
        ));
        self.push(TokenKind::Unknown, self.at + 1);
    }

    /// End of an operator of PostgreSQL, made of any run of its characters
    /// ([lexical structure](https://www.postgresql.org/docs/19/sql-syntax-lexical.html#SQL-SYNTAX-OPERATORS)):
    /// a comment ends it, and it ends with `+` or `-` only when it also has
    /// one of ``~ ! @ # % ^ & | ` ?``.
    fn operator_end(&self) -> usize {
        let mut end = self.end_of(is_operator_byte);
        let run = &self.bytes[self.at..end];
        if let Some(comment) = run
            .windows(2)
            .position(|pair| pair == b"--" || pair == b"/*")
            .filter(|&length| length > 0)
        {
            end = self.at + comment;
        }
        while end > self.at + 1
            && matches!(self.bytes[end - 1], b'+' | b'-')
            && !self.bytes[self.at..end]
                .iter()
                .any(|byte| b"~!@#%^&|`?".contains(byte))
        {
            end -= 1;
        }
        end
    }

    /// `DELIMITER x`, alone on its line: `false` when there is none here.
    fn delimiter_command(&mut self) -> bool {
        if !self.starts_with("DELIMITER") || !self.at_line_start() {
            return false;
        }
        let end = self.end_of(|byte| byte != b'\n');
        let line = &self.text[self.at + "DELIMITER".len()..end];
        if !line.starts_with(char::is_whitespace) {
            return false;
        }
        let Some(separator) = line.split_whitespace().next() else {
            return false;
        };
        self.separator = separator.to_string();
        self.push(TokenKind::DelimiterCommand, end);
        true
    }

    /// Is the next byte only preceded, on its line, by spaces?
    fn at_line_start(&self) -> bool {
        self.bytes[..self.at]
            .iter()
            .rev()
            .take_while(|&&byte| byte != b'\n')
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
    }
}

/// Can the byte be part of a word: a letter, a digit, `_`, `$`, or a byte of
/// a character beyond ASCII?
pub(crate) fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

/// Can the byte be part of an operator of PostgreSQL?
fn is_operator_byte(byte: u8) -> bool {
    b"+-*/<>=~!@#%^&|`?".contains(&byte)
}

/// Is the word `0x…` or `0b…`, with at least a digit?
fn is_radix(word: &[u8], letter: impl Fn(u8) -> bool, digit: impl Fn(&u8) -> bool) -> bool {
    word.len() > 2 && word[0] == b'0' && letter(word[1]) && word[2..].iter().all(digit)
}

/// Is `rest`, what follows the digits of a word, the exponent of a number,
/// whose sign and digits may come `after` the word?
fn is_exponent(rest: &[u8], after: &[u8]) -> bool {
    match rest {
        [b'e' | b'E'] => {
            matches!(after, [b'+' | b'-', digit, ..] if digit.is_ascii_digit())
        }
        [b'e' | b'E', digits @ ..] => digits.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}
