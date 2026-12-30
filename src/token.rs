//! Tokens of a text. Put end to end, they give the text back: spaces and
//! comments are tokens too, and nothing is dropped, even what is wrong.

/// Part of a text, in bytes: from `start` to `end`, left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Span {
    /// First byte.
    pub start: usize,
    /// Byte after the last one.
    pub end: usize,
}

impl Span {
    /// Part of a text from `start` to `end`.
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Part that covers both.
    #[must_use]
    pub fn to(self, other: Self) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// The text of this part.
    pub fn of(self, text: &str) -> &str {
        &text[self.start..self.end]
    }

    /// Position of the part in UTF-16 units, those of the editors.
    #[must_use]
    pub fn to_utf16(self, text: &str) -> Self {
        let units = |byte: usize| text[..byte].encode_utf16().count();
        Self::new(units(self.start), units(self.end))
    }
}

/// Token, with its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// What it is.
    pub kind: TokenKind,
    /// Position, quotes and prefixes included.
    pub span: Span,
}

/// Kind of a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Word without quotes: a keyword or a name, which only the parser tells
    /// apart.
    Word,
    /// Name between quotes (`` `a` ``, `"a"`, `[a]`, `U&"a"`).
    QuotedName,
    /// String.
    String(StringKind),
    /// Number.
    Number,
    /// Parameter, or variable: `$1`, `:name`, `@name`, `@@global.name`, `?1`.
    Parameter,
    /// Operator or punctuation, as one token when it has several characters
    /// (`<=`, `->>`, `::`).
    Symbol,
    /// Separator of the statements: `;`, or that of the last `DELIMITER`.
    Separator,
    /// Command `DELIMITER` of the `mysql` client, up to the end of its line.
    DelimiterCommand,
    /// Opening of a comment that the server runs: `/*!`, `/*!80000`, `/*M!`.
    /// What follows is read as code, up to its `ConditionalEnd`.
    ConditionalStart,
    /// End `*/` of a comment that the server runs.
    ConditionalEnd,
    /// Comment.
    Comment,
    /// Spaces and line breaks.
    Space,
    /// Character that starts no token.
    Unknown,
}

/// How a string is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringKind {
    /// `'a'`.
    Single,
    /// `"a"`, in MySQL and MariaDB.
    Double,
    /// `$$a$$`, `$tag$a$tag$`: read as is.
    Dollar,
    /// `E'a\n'`: the backslash escapes.
    Escape,
    /// `N'a'`.
    National,
    /// `U&'\0061'`.
    Unicode,
    /// `X'4A'`: the digits of the bytes.
    Hex,
    /// `B'01'`: the digits of the bits.
    Bit,
}

impl TokenKind {
    /// Is it something the grammar reads? Spaces, comments and the markers of
    /// the conditional comments are not.
    pub fn is_significant(self) -> bool {
        !matches!(
            self,
            Self::Space
                | Self::Comment
                | Self::ConditionalStart
                | Self::ConditionalEnd
                | Self::DelimiterCommand
        )
    }
}
