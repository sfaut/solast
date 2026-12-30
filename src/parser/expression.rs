//! Expressions, read by the priorities of the operators (`precedence.rs`).

use super::features::Feature;
use super::precedence::{Levels, POSTFIX, levels};
use super::{Parser, missing};
use crate::dialect::Engine;
use crate::error::ErrorCode;
use crate::token::{Span, TokenKind};
use crate::tree::{
    BinaryOperator as B, CastForm, DataType, Expr, ExprKind, Extra, Ident, InList, IsTest,
    LikeOperator, Literal, LogicalOperator, Name, Quantifier, UnaryOperator, When,
};

/// Reserved words that start no expression, even before a parenthesis.
const NOT_AN_EXPRESSION: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "AND",
    "OR",
    "ON",
    "USING",
    "WHEN",
    "THEN",
    "ELSE",
    "AS",
    "BY",
    "IN",
    "IS",
    "BETWEEN",
    "LIKE",
    "JOIN",
    "INTO",
    "WITH",
    "FETCH",
    "WINDOW",
    "SET",
];

/// Is this word, in capitals, a unit of time?
pub(super) fn is_unit(word: &str) -> bool {
    UNITS.contains(&word) || COMPOUND_UNITS.contains(&word)
}

/// Units of MySQL and MariaDB that hold several parts.
const COMPOUND_UNITS: &[&str] = &[
    "SECOND_MICROSECOND",
    "MINUTE_MICROSECOND",
    "MINUTE_SECOND",
    "HOUR_MICROSECOND",
    "HOUR_SECOND",
    "HOUR_MINUTE",
    "DAY_MICROSECOND",
    "DAY_SECOND",
    "DAY_MINUTE",
    "DAY_HOUR",
    "YEAR_MONTH",
];

/// Units of an `INTERVAL`, in one part.
const UNITS: &[&str] = &[
    "MICROSECOND",
    "MILLISECOND",
    "NANOSECOND",
    "SECOND",
    "MINUTE",
    "HOUR",
    "DAY",
    "WEEK",
    "MONTH",
    "QUARTER",
    "YEAR",
    "MICROSECONDS",
    "MILLISECONDS",
    "NANOSECONDS",
    "SECONDS",
    "MINUTES",
    "HOURS",
    "DAYS",
    "WEEKS",
    "MONTHS",
    "QUARTERS",
    "YEARS",
    "DECADE",
    "DECADES",
    "CENTURY",
    "CENTURIES",
    "MILLENNIUM",
    "MILLENNIA",
];

/// `DAYS` and `DAY` are the same unit.
fn singular(unit: String) -> String {
    match unit.as_str() {
        "CENTURIES" => "CENTURY".to_string(),
        "MILLENNIA" => "MILLENNIUM".to_string(),
        _ => unit.trim_end_matches('S').to_string(),
    }
}

/// Types that a string may follow, to make a value (`DATE '2026-01-01'`).
const TYPED: &[&str] = &[
    "DATE",
    "TIME",
    "TIMESTAMP",
    "DATETIME",
    "TIMESTAMPTZ",
    "TIMETZ",
];

/// Next operator, once recognised: how many tokens it takes, and its
/// priority.
struct Infix {
    operator: Operator,
    tokens: usize,
    level: u8,
}

/// Operator after an operand.
enum Operator {
    Binary(B),
    Logical(LogicalOperator),
    Is,
    IsNull {
        negated: bool,
    },
    Between {
        negated: bool,
    },
    In {
        negated: bool,
        global: bool,
    },
    Like {
        negated: bool,
        operator: LikeOperator,
    },
    Collate,
    AtTimeZone,
    AtLocal,
    Cast,
    Bracket,
    Dot,
    Ternary,
    Arrow,
}

impl Parser<'_> {
    /// Expression at the next token.
    pub(super) fn expression(&mut self) -> Expr {
        self.expression_from(0)
    }

    /// Expression in a list or between parentheses, where ClickHouse takes a
    /// name after `AS`.
    pub(super) fn named_expression(&mut self) -> Expr {
        let expr = self.expression();
        if self.engine != Engine::Clickhouse || !self.accept("AS") {
            return expr;
        }
        let name = self.expect_ident();
        Expr {
            span: self.span_to_here(expr.span),
            kind: ExprKind::Named {
                operand: Box::new(expr),
                name,
            },
        }
    }

    /// `(a, b, c)`.
    pub(super) fn expression_list(&mut self) -> Vec<Expr> {
        self.parenthesized(Self::named_expression)
    }

    /// Expression whose operators all bind at least as tight as `level`.
    pub(super) fn expression_from(&mut self, level: u8) -> Expr {
        let start = self.here();
        self.nested(|parser| parser.climb(level))
            .unwrap_or_else(|| missing(start))
    }

    fn levels(&self) -> &'static Levels {
        levels(self.engine)
    }

    /// Reads an operand, then every operator that binds tight enough.
    fn climb(&mut self, level: u8) -> Expr {
        let left = self.operand();
        self.climb_from(left, level)
    }

    /// Reads every operator that binds tight enough, after an operand.
    fn climb_from(&mut self, mut left: Expr, level: u8) -> Expr {
        while let Some(infix) = self.infix(&left) {
            if infix.level < level || matches!(left.kind, ExprKind::Missing) {
                break;
            }
            // A chain of operators nests to the left.
            if !matches!(infix.operator, Operator::Logical(_)) && !self.grow() {
                break;
            }
            left = self.apply(left, infix);
        }
        left
    }

    // Operands.

    /// Operand: a value, a name, a call, a parenthesis, or an operator before
    /// its operand.
    pub(super) fn operand(&mut self) -> Expr {
        let start = self.at;
        let span = self.here();
        let kind = match self.kind(0) {
            Some(TokenKind::Number) => {
                let number = self.text(0).to_string();
                self.pass(1);
                ExprKind::Literal(Literal::Number(number))
            }
            Some(TokenKind::String(_)) => self.string(),
            Some(TokenKind::Parameter) => {
                self.pass(1);
                ExprKind::Parameter
            }
            Some(TokenKind::QuotedName) => self.name_or_call(),
            Some(TokenKind::Word) => self.word_operand(),
            Some(TokenKind::Symbol) => self.symbol_operand(),
            _ => {
                self.error(ErrorCode::ExpectedExpression);
                ExprKind::Missing
            }
        };
        Expr {
            span: if self.at > start {
                self.span_from(start)
            } else {
                Span::new(span.start, span.start)
            },
            kind,
        }
    }

    /// Strings side by side make one (`'a' 'b'`).
    fn string(&mut self) -> ExprKind {
        let Some(TokenKind::String(kind)) = self.kind(0) else {
            return ExprKind::Missing;
        };
        let mut value = self.string_value(0);
        self.pass(1);
        while !matches!(self.engine, Engine::Sqlite | Engine::Clickhouse)
            && matches!(self.kind(0), Some(TokenKind::String(_)))
        {
            value.push_str(&self.string_value(0));
            self.pass(1);
        }
        ExprKind::Literal(Literal::String { value, kind })
    }

    fn unary(&mut self, tokens: usize, operator: UnaryOperator, level: u8) -> ExprKind {
        self.pass(tokens);
        ExprKind::Unary {
            operator,
            operand: Box::new(self.expression_from(level)),
        }
    }

    fn symbol_operand(&mut self) -> ExprKind {
        let unary = self.levels().unary;
        match self.text(0) {
            "(" => self.parenthesis(),
            "[" => {
                self.pass(1);
                self.bracket_list()
            }
            "{" => self.brace(),
            // ClickHouse: `-1::String` casts the number `-1`.
            "-" if self.engine == Engine::Clickhouse
                && self.kind(1) == Some(TokenKind::Number)
                && self.is_symbol(2, "::") =>
            {
                self.unary(1, UnaryOperator::Minus, POSTFIX + 1)
            }
            "-" => self.unary(1, UnaryOperator::Minus, unary),
            "+" => self.unary(1, UnaryOperator::Plus, unary),
            "~" => {
                let level = if self.engine.is_postgresql_family() {
                    self.levels().shift + 1
                } else {
                    unary
                };
                self.unary(1, UnaryOperator::BitNot, level)
            }
            "!" if self.engine.is_mysql_family() => self.unary(1, UnaryOperator::Not, unary),
            "*" => {
                self.pass(1);
                ExprKind::Wildcard {
                    qualifier: None,
                    extras: self.wildcard_options(),
                }
            }
            "?" => {
                self.pass(1);
                ExprKind::Parameter
            }
            // DuckDB: `#1`, the first column.
            "#" if self.engine == Engine::Duckdb && self.kind(1) == Some(TokenKind::Number) => {
                self.pass(2);
                ExprKind::Parameter
            }
            symbol
                if self.engine.is_postgresql_family()
                    && symbol
                        .bytes()
                        .all(|byte| b"+-*/<>=~!@#%^&|`?".contains(&byte))
                    && !matches!(symbol, "=" | "<" | ">" | "<=" | ">=" | "<>") =>
            {
                // PostgreSQL and DuckDB: `@ a + b` is `@ (a + b)`, and `~` too.
                let level = self.levels().shift + 1;
                self.unary(1, UnaryOperator::Other, level)
            }
            _ => {
                self.error(ErrorCode::ExpectedExpression);
                ExprKind::Missing
            }
        }
    }

    /// `(a)`, `(a, b)`, `(SELECT ...)`, `()`.
    fn parenthesis(&mut self) -> ExprKind {
        if self.parenthesis_opens_query(0) {
            return ExprKind::Subquery(Box::new(self.parenthesized_query()));
        }
        self.pass(1);
        if self.accept_symbol(")") {
            return ExprKind::Row(Vec::new());
        }
        let first = self.named_expression();
        if !self.is_symbol(0, ",") {
            self.close(")");
            return ExprKind::Nested(Box::new(first));
        }
        let mut items = vec![first];
        while self.accept_symbol(",") {
            // `(1,)`, the tuple of one element.
            if self.is_symbol(0, ")") {
                break;
            }
            items.push(self.named_expression());
        }
        self.close(")");
        ExprKind::Row(items)
    }

    /// `[1, 2]`, or `[x FOR x IN list]`, once `[` is read.
    fn bracket_list(&mut self) -> ExprKind {
        if self.accept_symbol("]") {
            return ExprKind::Array(Vec::new());
        }
        let first = self.named_expression();
        if self.engine == Engine::Duckdb && self.accept("FOR") {
            let names = self.list(Self::expect_ident);
            self.expect("IN");
            let list = Box::new(self.expression());
            let condition = self.accept("IF").then(|| Box::new(self.expression()));
            self.close("]");
            return ExprKind::Comprehension {
                value: Box::new(first),
                names,
                list,
                condition,
            };
        }
        let mut items = vec![first];
        while self.accept_symbol(",") {
            if self.is_symbol(0, "]") {
                break;
            }
            items.push(self.named_expression());
        }
        self.close("]");
        ExprKind::Array(items)
    }

    /// `{'a': 1}`, `{name:Type}` (ClickHouse), `{d '2026-01-01'}` (ODBC).
    fn brace(&mut self) -> ExprKind {
        self.pass(1);
        if self.engine == Engine::Clickhouse
            && self.kind(0) == Some(TokenKind::Word)
            && self.is_symbol(1, ":")
        {
            self.at += 2;
            self.data_type();
            self.close("}");
            return ExprKind::Parameter;
        }
        // `{d '2026-01-01'}`, another spelling of `DATE '2026-01-01'`.
        if matches!(self.kind(1), Some(TokenKind::String(_)))
            && let Some(word) = self.accept_any(&["D", "TS", "T"])
        {
            let data_type = DataType {
                span: self.tokens[self.at - 1].span,
                name: match word {
                    "D" => "DATE",
                    "TS" => "TIMESTAMP",
                    _ => "TIME",
                }
                .to_string(),
                arguments: Vec::new(),
                arrays: 0,
            };
            let start = self.at;
            let kind = self.string();
            let value = Box::new(Expr {
                span: self.span_from(start),
                kind,
            });
            self.close("}");
            return ExprKind::Typed { data_type, value };
        }
        let mut entries = Vec::new();
        while !self.is_symbol(0, "}") {
            let key = self.expression_from(self.levels().ternary + 1);
            self.expect_symbol(":");
            entries.push((key, self.expression()));
            if !self.accept_symbol(",") {
                break;
            }
        }
        self.close("}");
        ExprKind::Struct(entries)
    }

    /// Operand that starts with a word.
    fn word_operand(&mut self) -> ExprKind {
        let word = self.text(0).to_ascii_uppercase();
        let opens = self.is_symbol(1, "(");
        let levels = self.levels();
        match word.as_str() {
            "NULL" => return self.literal(Literal::Null),
            "TRUE" if !opens => return self.literal(Literal::Boolean(true)),
            "FALSE" if !opens => return self.literal(Literal::Boolean(false)),
            "DEFAULT" if !opens => return self.literal(Literal::Default),
            "NOT" => return self.unary(1, UnaryOperator::Not, levels.not),
            "PRIOR" if self.engine == Engine::MariaDb && !opens && !self.is_symbol(1, ".") => {
                if matches!(self.kind(1), Some(TokenKind::Word | TokenKind::QuotedName)) {
                    return self.unary(1, UnaryOperator::Prior, levels.unary);
                }
            }
            "BINARY" if self.engine.is_mysql_family() => {
                return self.unary(1, UnaryOperator::Binary, levels.unary);
            }
            "CASE" => return self.case(),
            "EXISTS" if opens && self.parenthesis_opens_query(1) => {
                self.pass(1);
                return ExprKind::Exists(Box::new(self.parenthesized_query()));
            }
            "ANY" | "SOME" | "ALL" if opens => return self.quantified(word == "ALL"),
            "CAST" | "TRY_CAST" if opens => return self.cast(word == "TRY_CAST"),
            "CONVERT" if opens && self.engine.is_mysql_family() => {
                if let Some(cast) = self.convert() {
                    return cast;
                }
            }
            "ROW" if opens => {
                self.pass(1);
                return ExprKind::Row(self.expression_list());
            }
            "ARRAY" if self.is_symbol(1, "[") => {
                self.pass(2);
                return self.bracket_list();
            }
            "ARRAY" if opens && self.parenthesis_opens_query(1) => {
                self.pass(1);
                return ExprKind::ArrayQuery(Box::new(self.parenthesized_query()));
            }
            "MAP" if self.is_symbol(1, "{") => {
                self.pass(1);
                return self.brace();
            }
            "INTERVAL" => {
                if let Some(interval) = self.interval() {
                    return interval;
                }
            }
            "LAMBDA" if self.engine == Engine::Duckdb && !opens && !self.is_symbol(1, ".") => {
                if let Some(lambda) = self.lambda_with_colon() {
                    return lambda;
                }
            }
            "NEXT" | "PREVIOUS" if self.are_words(1, "VALUE FOR") => return self.next_value(),
            // `COLLATION FOR (a)`, a function in two words.
            "COLLATION" if self.is_word(1, "FOR") && self.is_symbol(2, "(") => {
                self.pass(1);
                return self.name_or_call();
            }
            _ if TYPED.contains(&word.as_str())
                && matches!(self.kind(1), Some(TokenKind::String(_))) =>
            {
                return self.typed();
            }
            _ => {}
        }
        // `_utf8mb4'a'`: a character set before a string.
        if self.engine.is_mysql_family()
            && word.starts_with('_')
            && matches!(self.kind(1), Some(TokenKind::String(_)))
        {
            return self.typed();
        }
        // PostgreSQL: any type before a string (`jsonb '{}'`).
        if self.engine.is_postgresql_family()
            && matches!(self.kind(1), Some(TokenKind::String(_)))
            && !self.dialect.is_reserved(&word)
        {
            return self.typed();
        }
        self.name_or_call()
    }

    fn literal(&mut self, literal: Literal) -> ExprKind {
        self.pass(1);
        ExprKind::Literal(literal)
    }

    /// `DATE '2026-01-01'`.
    fn typed(&mut self) -> ExprKind {
        let data_type = self.data_type();
        let start = self.at;
        let kind = self.string();
        ExprKind::Typed {
            data_type,
            value: Box::new(Expr {
                span: self.span_from(start),
                kind,
            }),
        }
    }

    /// `NEXT VALUE FOR s` (MariaDB): a function named after its first word.
    fn next_value(&mut self) -> ExprKind {
        let start = self.at;
        self.pass(3);
        let name = Name {
            span: self.span_from(start),
            parts: vec![Ident {
                span: self.span_from(start),
                value: "NEXT VALUE FOR".to_string(),
                quoted: false,
            }],
        };
        let argument = self.expression_from(POSTFIX);
        self.function_of(name, vec![argument])
    }

    /// `CASE ... END`.
    fn case(&mut self) -> ExprKind {
        self.pass(1);
        let operand = (!self.is_word(0, "WHEN")).then(|| Box::new(self.expression()));
        let mut branches = Vec::new();
        while self.accept("WHEN") {
            let condition = self.expression();
            self.expect("THEN");
            let result = self.expression();
            branches.push(When { condition, result });
        }
        if branches.is_empty() {
            self.expected("WHEN");
        }
        let otherwise = self.accept("ELSE").then(|| Box::new(self.expression()));
        self.expect("END");
        ExprKind::Case {
            operand,
            branches,
            otherwise,
        }
    }

    /// `ANY (...)`, `ALL (...)`.
    fn quantified(&mut self, all: bool) -> ExprKind {
        self.pass(1);
        let quantifier = if all {
            Quantifier::All
        } else {
            Quantifier::Any
        };
        let start = self.at;
        let kind = self.parenthesis();
        ExprKind::Quantified {
            quantifier,
            operand: Box::new(Expr {
                span: self.span_from(start),
                kind,
            }),
        }
    }

    /// `CAST(a AS t)`; ClickHouse also writes `CAST(a, 't')`, a function.
    fn cast(&mut self, tries: bool) -> ExprKind {
        let (at, errors, issues) = (self.at, self.errors.len(), self.issues.len());
        if self.calls.contains(&at) {
            return self.name_or_call();
        }
        self.pass(2);
        let operand = Box::new(self.expression());
        if self.engine == Engine::Clickhouse && self.is_symbol(0, ",") {
            self.is_a_call(at, errors, issues);
            return self.name_or_call();
        }
        let mut extras = Vec::new();
        let zone = self.at;
        if self.accept("AT TIME ZONE") {
            extras.push(self.extra(zone, "AT TIME ZONE", |parser| {
                parser.accept("INTERVAL");
                vec![parser.expression_from(POSTFIX)]
            }));
        }
        self.expect("AS");
        let data_type = self.data_type();
        while !self.is_symbol(0, ")") && !self.at_end() {
            let start = self.at;
            match self.accept_any(&["ARRAY", "FORMAT", "COLLATE", "DEFAULT"]) {
                Some("ARRAY") => extras.push(self.extra(start, "ARRAY", |_| Vec::new())),
                Some(name) => extras.push(self.extra(start, name, |parser| {
                    let value = parser.expression_from(POSTFIX);
                    parser.accept("ON CONVERSION ERROR");
                    vec![value]
                })),
                None => break,
            }
        }
        self.close(")");
        ExprKind::Cast {
            form: if tries {
                CastForm::TryCast
            } else {
                CastForm::Cast
            },
            operand,
            data_type,
            extras,
        }
    }

    /// `CONVERT(a, type)`; `None` for `CONVERT(a USING charset)`, a function
    /// with its own syntax.
    fn convert(&mut self) -> Option<ExprKind> {
        let (at, errors, issues) = (self.at, self.errors.len(), self.issues.len());
        if self.calls.contains(&at) {
            return None;
        }
        self.pass(2);
        let operand = Box::new(self.expression());
        if !self.accept_symbol(",") {
            self.is_a_call(at, errors, issues);
            return None;
        }
        let data_type = self.data_type();
        self.close(")");
        Some(ExprKind::Cast {
            form: CastForm::Convert,
            operand,
            data_type,
            extras: Vec::new(),
        })
    }

    /// `INTERVAL 1 DAY`, `INTERVAL '1 day'`; `None` for a name or a function.
    fn interval(&mut self) -> Option<ExprKind> {
        let (at, errors, issues) = (self.at, self.errors.len(), self.issues.len());
        let follows = |symbol| self.is_symbol(1, symbol);
        // Without a unit, only a string makes an interval.
        let bare = matches!(self.kind(1), Some(TokenKind::String(_)));
        let known = self.calls.contains(&at);
        if known && !bare || follows(",") || follows(")") || follows(".") {
            return None;
        }
        self.pass(1);
        // The precision of `INTERVAL(3) '1 s'`.
        if self.engine == Engine::Postgresql && self.is_symbol(0, "(") {
            self.skip_parentheses();
        }
        let is_string = matches!(self.kind(0), Some(TokenKind::String(_)));
        // `INTERVAL '1' + 1 DAY`.
        let whole = self.engine.is_mysql_family() || self.engine == Engine::Clickhouse;
        let value = if is_string && (known || !whole) {
            // The string alone: what follows is a unit, not an operand.
            let start = self.at;
            let kind = self.string();
            Expr {
                span: self.span_from(start),
                kind,
            }
        } else if whole {
            self.expression()
        } else {
            self.expression_from(self.levels().multiplicative + 1)
        };
        let unit = self.interval_unit();
        if unit.is_empty() && !is_string {
            // `INTERVAL(a, b)`, a function of MySQL; else a column.
            self.is_a_call(at, errors, issues);
            return None;
        }
        if unit.is_empty() && whole && !known {
            // `INTERVAL '1 day' + a`: the string alone.
            self.is_a_call(at, errors, issues);
            return self.interval();
        }
        Some(ExprKind::Interval {
            value: Box::new(value),
            unit,
        })
    }

    /// Unit of an interval, in capitals, empty when there is none.
    fn interval_unit(&mut self) -> String {
        let word = self.text(0).to_ascii_uppercase();
        if self.kind(0) != Some(TokenKind::Word) || !is_unit(&word) {
            return String::new();
        }
        self.pass(1);
        self.skip_parentheses();
        let ranges = matches!(
            self.engine,
            Engine::Postgresql | Engine::Duckdb | Engine::Clickhouse
        );
        if ranges && self.accept("TO") {
            let to = self.text(0).to_ascii_uppercase();
            self.pass(1);
            self.skip_parentheses();
            return format!("{word} TO {to}");
        }
        singular(word)
    }

    /// `lambda x, y: x + y` (DuckDB); `None` for a column of this name.
    fn lambda_with_colon(&mut self) -> Option<ExprKind> {
        let start = self.at;
        self.pass(1);
        let mut parameters = Vec::new();
        while let Some(name) = self.any_ident() {
            parameters.push(name);
            if !self.accept_symbol(",") {
                break;
            }
        }
        if parameters.is_empty() || !self.accept_symbol(":") {
            self.at = start;
            return None;
        }
        Some(ExprKind::Lambda {
            parameters,
            body: Box::new(self.expression()),
        })
    }

    /// `b.title`, `b.*`, `COUNT(*)`, `library.price(b)`.
    fn name_or_call(&mut self) -> ExprKind {
        let start = self.at;
        let opens = self.is_symbol(1, "(");
        // ClickHouse reserves nothing: `limit > 2`, `sum(order)`.
        let clause = self.engine == Engine::Clickhouse
            && self.kind(0) == Some(TokenKind::Word)
            && (self.is_any(0, super::query::CLICKHOUSE_NAMES) || self.is_symbol(1, ")"));
        let first =
            if opens && !self.is_any(0, NOT_AN_EXPRESSION) || self.is_symbol(1, ".") || clause {
                self.any_ident()
            } else if self.kind(0) == Some(TokenKind::Word) && self.is_bare_function() {
                let word = self.any_ident();
                return match word {
                    Some(name) => self.function_without_parentheses(name),
                    None => ExprKind::Missing,
                };
            } else {
                self.ident()
            };
        let Some(first) = first else {
            self.error(ErrorCode::ExpectedExpression);
            return ExprKind::Missing;
        };
        let name = self.name_after(start, first);
        if self.is_symbol(0, ".") && self.is_symbol(1, "*") {
            self.pass(2);
            return ExprKind::Wildcard {
                qualifier: Some(name),
                extras: self.wildcard_options(),
            };
        }
        if self.is_symbol(0, "(") {
            return self.call(name);
        }
        ExprKind::Column(name)
    }

    /// Is the next word a value given by a function without parentheses:
    /// `CURRENT_DATE`?
    pub(super) fn is_bare_function(&self) -> bool {
        const FUNCTIONS: &[&str] = &[
            "CURRENT_DATE",
            "CURRENT_TIME",
            "CURRENT_TIMESTAMP",
            "CURRENT_USER",
            "CURRENT_ROLE",
            "CURRENT_CATALOG",
            "CURRENT_SCHEMA",
            "LOCALTIME",
            "LOCALTIMESTAMP",
            "SESSION_USER",
            "SYSTEM_USER",
            "USER",
            "UTC_DATE",
            "UTC_TIME",
            "UTC_TIMESTAMP",
        ];
        self.engine != Engine::Clickhouse
            && self.is_any(0, FUNCTIONS)
            && (self.dialect.is_reserved(self.text(0))
                || self.text(0).to_ascii_uppercase().starts_with("CURRENT_"))
    }

    /// `* EXCEPT (a) REPLACE (b AS c)`.
    fn wildcard_options(&mut self) -> Vec<Extra> {
        let mut extras = Vec::new();
        if !matches!(self.engine, Engine::Duckdb | Engine::Clickhouse) {
            return extras;
        }
        loop {
            let start = self.at;
            // `EXCEPT` alone joins two queries.
            if self.is_word(0, "EXCEPT") && self.is_any(1, &["SELECT", "ALL", "DISTINCT", "FROM"]) {
                return extras;
            }
            if self.is_word(0, "EXCEPT") && self.parenthesis_opens_query(1) {
                return extras;
            }
            let Some(name) = self.accept_any(&["EXCEPT", "EXCLUDE", "REPLACE", "RENAME", "APPLY"])
            else {
                return extras;
            };
            self.accept("STRICT");
            extras.push(self.extra(start, name, |parser| {
                let item = |parser: &mut Self| {
                    let expr = parser.expression();
                    if parser.accept("AS") {
                        parser.expect_ident();
                    }
                    expr
                };
                if parser.is_symbol(0, "(") {
                    parser.parenthesized(item)
                } else {
                    vec![item(parser)]
                }
            }));
        }
    }

    // Operators after an operand.

    /// Operator at the next token, `None` when the expression is over.
    fn infix(&self, left: &Expr) -> Option<Infix> {
        match self.kind(0)? {
            TokenKind::Symbol => self.symbol_infix(left),
            TokenKind::Word => self.word_infix(),
            _ => None,
        }
    }

    fn symbol_infix(&self, left: &Expr) -> Option<Infix> {
        let levels = self.levels();
        let engine = self.engine;
        let mysql = engine.is_mysql_family();
        let postgresql = engine.is_postgresql_family();
        let binary = |operator, level| (Operator::Binary(operator), level);
        let logical = |operator, level| (Operator::Logical(operator), level);
        let (operator, level) = match self.text(0) {
            "=" | "==" => binary(B::Equal, levels.equality),
            "<>" | "!=" => binary(B::NotEqual, levels.equality),
            "<=>" => binary(B::NullSafeEqual, levels.equality),
            "<" => binary(B::Less, levels.order),
            "<=" => binary(B::LessOrEqual, levels.order),
            ">" => binary(B::Greater, levels.order),
            ">=" => binary(B::GreaterOrEqual, levels.order),
            "+" => binary(B::Add, levels.additive),
            "-" => binary(B::Subtract, levels.additive),
            "*" => binary(B::Multiply, levels.multiplicative),
            "/" => binary(B::Divide, levels.multiplicative),
            "//" if engine == Engine::Duckdb => binary(B::IntegerDivide, levels.multiplicative),
            "%" => binary(B::Modulo, levels.multiplicative),
            "^" if postgresql => binary(B::Power, levels.power),
            "**" if engine == Engine::Duckdb => binary(B::Power, levels.power),
            "^" if mysql => binary(B::BitXor, levels.power),
            "#" if engine == Engine::Postgresql => binary(B::BitXor, levels.other),
            "||" if self.dialect.joins_with_pipes() => {
                logical(LogicalOperator::Concat, levels.concat)
            }
            "||" => logical(LogicalOperator::Or, levels.or),
            "&&" if mysql => logical(LogicalOperator::And, levels.and),
            "&" => binary(B::BitAnd, levels.bit_and),
            "|" => binary(B::BitOr, levels.bit_or),
            "<<" => binary(B::ShiftLeft, levels.shift),
            ">>" => binary(B::ShiftRight, levels.shift),
            ":=" => binary(B::Assign, levels.assign),
            "->" if matches!(engine, Engine::Clickhouse | Engine::Duckdb) => {
                (Operator::Arrow, levels.arrow)
            }
            "->>" if engine == Engine::Duckdb => binary(B::JsonGetText, levels.json),
            "->" => binary(B::JsonGet, levels.json),
            "->>" => binary(B::JsonGetText, levels.json),
            "~" if engine == Engine::Duckdb => binary(B::Matches, levels.predicate),
            "~" if postgresql => binary(B::Matches, levels.other),
            "!~" | "~*" | "!~*" | "~~" | "!~~" | "~~~" if engine == Engine::Duckdb => {
                binary(B::Other, levels.predicate)
            }
            "::" => (Operator::Cast, POSTFIX),
            "[" => (Operator::Bracket, POSTFIX),
            // `t.1`, `(a).b`; a name is read whole by `name_after`.
            "." if !matches!(left.kind, ExprKind::Literal(Literal::Number(_))) => {
                (Operator::Dot, POSTFIX)
            }
            "?" if engine == Engine::Clickhouse => (Operator::Ternary, levels.ternary),
            symbol
                if postgresql
                    && symbol
                        .bytes()
                        .all(|byte| b"+-*/<>=~!@#%^&|`?".contains(&byte)) =>
            {
                binary(B::Other, levels.other)
            }
            _ => return None,
        };
        Some(Infix {
            operator,
            tokens: 1,
            level,
        })
    }

    fn word_infix(&self) -> Option<Infix> {
        let levels = self.levels();
        let engine = self.engine;
        let mysql = engine.is_mysql_family();
        let negated = self.is_word(0, "NOT");
        let at = usize::from(negated);
        let infix = |operator, tokens, level| {
            Some(Infix {
                operator,
                tokens,
                level,
            })
        };
        let like = |operator, tokens| {
            infix(
                Operator::Like { negated, operator },
                at + tokens,
                levels.predicate,
            )
        };
        let word = self.text(at).to_ascii_uppercase();
        match word.as_str() {
            "BETWEEN" => return infix(Operator::Between { negated }, at + 1, levels.between),
            "IN" => {
                let global = false;
                return infix(Operator::In { negated, global }, at + 1, levels.predicate);
            }
            "LIKE" => return like(LikeOperator::Like, 1),
            "ILIKE" if engine.is_postgresql_family() || engine == Engine::Clickhouse => {
                return like(LikeOperator::ILike, 1);
            }
            "SIMILAR" if self.is_word(at + 1, "TO") => return like(LikeOperator::SimilarTo, 2),
            "REGEXP" | "RLIKE" => return like(LikeOperator::Regexp, 1),
            "GLOB" if matches!(engine, Engine::Sqlite | Engine::Duckdb) => {
                return like(LikeOperator::Glob, 1);
            }
            "MATCH" if engine == Engine::Sqlite => return like(LikeOperator::Match, 1),
            _ if negated => {
                return if self.is_word(1, "NULL") && engine == Engine::Sqlite {
                    infix(Operator::IsNull { negated: true }, 2, levels.is)
                } else {
                    None
                };
            }
            _ => {}
        }
        match word.as_str() {
            "AND" => infix(Operator::Logical(LogicalOperator::And), 1, levels.and),
            "OR" => infix(Operator::Logical(LogicalOperator::Or), 1, levels.or),
            "XOR" if mysql => infix(Operator::Logical(LogicalOperator::Xor), 1, levels.xor),
            "IS" => infix(Operator::Is, 1, levels.is),
            "ISNULL" | "NOTNULL" if engine.is_postgresql_family() || engine == Engine::Sqlite => {
                let negated = word == "NOTNULL";
                infix(Operator::IsNull { negated }, 1, levels.is)
            }
            "DIV" if mysql || engine == Engine::Clickhouse => {
                infix(Operator::Binary(B::IntegerDivide), 1, levels.multiplicative)
            }
            "MOD" if mysql || engine == Engine::Clickhouse => {
                infix(Operator::Binary(B::Modulo), 1, levels.multiplicative)
            }
            "GLOBAL" if engine == Engine::Clickhouse => {
                let negated = self.is_word(1, "NOT");
                let global = true;
                let at = 1 + usize::from(negated);
                self.is_word(at, "IN").then_some(Infix {
                    operator: Operator::In { negated, global },
                    tokens: at + 1,
                    level: levels.predicate,
                })
            }
            "SOUNDS" if mysql && self.is_word(1, "LIKE") => like(LikeOperator::SoundsLike, 2),
            "MEMBER"
                if engine == Engine::MySql && (self.is_word(1, "OF") || self.is_symbol(1, "(")) =>
            {
                like(
                    LikeOperator::MemberOf,
                    1 + usize::from(self.is_word(1, "OF")),
                )
            }
            "COLLATE" => infix(Operator::Collate, 1, levels.collate),
            "AT" if self.are_words(1, "TIME ZONE") => {
                infix(Operator::AtTimeZone, 3, levels.at_time_zone)
            }
            "AT" if self.is_word(1, "LOCAL") => infix(Operator::AtLocal, 2, levels.at_time_zone),
            "OPERATOR" if engine.is_postgresql_family() && self.is_symbol(1, "(") => {
                infix(Operator::Binary(B::Other), 1, levels.other)
            }
            "OVERLAPS" if engine.is_postgresql_family() => {
                infix(Operator::Binary(B::Other), 1, levels.other)
            }
            _ => None,
        }
    }

    /// Reads the operator, and what is on its right.
    fn apply(&mut self, left: Expr, infix: Infix) -> Expr {
        let start = left.span;
        let at = self.here();
        let first = self.at;
        self.pass(infix.tokens);
        let level = infix.level;
        let operand = Box::new(left);
        let kind = match infix.operator {
            Operator::Logical(operator) => return self.logical(*operand, operator, level),
            Operator::Binary(operator) => {
                if self.is_word_at(first, "OPERATOR") {
                    self.skip_parentheses();
                }
                let at = Span::new(at.start, self.after_last().end);
                let level = level + u8::from(operator != B::Assign);
                if operator == B::JsonGetText || operator == B::JsonGet {
                    self.uses(Feature::JsonArrow, at);
                }
                ExprKind::Binary {
                    operator,
                    at,
                    left: operand,
                    right: Box::new(self.expression_from(level)),
                }
            }
            Operator::Is => self.is_test(operand, at, level),
            Operator::IsNull { negated } => ExprKind::Is {
                operand,
                negated,
                test: IsTest::Null,
            },
            Operator::Between { negated } => {
                let symmetric = self.accept("SYMMETRIC");
                self.accept("ASYMMETRIC");
                // What stands between `BETWEEN` and `AND` is closed on both
                // sides: some engines read tests there.
                let levels = self.levels();
                let low = match self.engine {
                    Engine::Sqlite => levels.and + 1,
                    Engine::MariaDb => levels.predicate,
                    Engine::Postgresql => levels.order.min(levels.equality),
                    _ => level + 1,
                };
                let low = Box::new(self.expression_from(low));
                self.expect("AND");
                // MySQL and MariaDB: `a BETWEEN 1 AND b LIKE c` ends with
                // `b LIKE c`.
                let high = level + u8::from(!self.engine.is_mysql_family());
                ExprKind::Between {
                    operand,
                    negated,
                    symmetric,
                    low,
                    high: Box::new(self.expression_from(high)),
                }
            }
            Operator::In { negated, global } => ExprKind::In {
                operand,
                negated,
                global,
                list: self.in_list(level),
            },
            Operator::Like { negated, operator } => {
                if operator == LikeOperator::MemberOf {
                    self.uses(Feature::MemberOf, at);
                }
                let mut pattern = self.expression_from(level + 1);
                // MariaDB: a test that starts with `NOT` belongs to what is
                // just before, `a LIKE b NOT LIKE c` ends with `b NOT LIKE c`.
                while self.engine == Engine::MariaDb
                    && self.is_word(0, "NOT")
                    && let Some(infix) = self.infix(&pattern)
                    && self.grow()
                {
                    pattern = self.apply(pattern, infix);
                }
                let pattern = Box::new(pattern);
                let escape = self
                    .accept("ESCAPE")
                    .then(|| Box::new(self.expression_from(level + 1)));
                ExprKind::Like {
                    operand,
                    negated,
                    operator,
                    pattern,
                    escape,
                }
            }
            Operator::Collate => {
                let start = self.at;
                let first = self.expect_ident();
                ExprKind::Collate {
                    operand,
                    collation: self.name_after(start, first),
                }
            }
            Operator::AtTimeZone => ExprKind::AtTimeZone {
                operand,
                zone: Some(Box::new(self.expression_from(level + 1))),
            },
            Operator::AtLocal => ExprKind::AtTimeZone {
                operand,
                zone: None,
            },
            Operator::Cast => ExprKind::Cast {
                form: CastForm::Colons,
                operand,
                data_type: self.data_type(),
                extras: Vec::new(),
            },
            Operator::Bracket => self.element(operand),
            Operator::Dot => self.field(operand),
            Operator::Ternary => {
                let result = self.expression_from(level + 1);
                self.expect_symbol(":");
                let otherwise = Some(Box::new(self.expression_from(level)));
                ExprKind::Case {
                    operand: None,
                    branches: vec![When {
                        condition: *operand,
                        result,
                    }],
                    otherwise,
                }
            }
            Operator::Arrow => self.arrow(operand, at, level),
        };
        Expr {
            span: self.span_to_here(start),
            kind,
        }
    }

    /// Is the token `index` this word?
    fn is_word_at(&self, index: usize, word: &str) -> bool {
        self.tokens.get(index).is_some_and(|token| {
            token.kind == TokenKind::Word && token.span.of(self.text).eq_ignore_ascii_case(word)
        })
    }

    /// Operand after `AND`, `OR`...: it joins those already read of the same
    /// operator.
    fn logical(&mut self, left: Expr, operator: LogicalOperator, level: u8) -> Expr {
        let right = self.expression_from(level + 1);
        let span = self.span_to_here(left.span);
        let operands = match left.kind {
            ExprKind::Logical {
                operator: same,
                mut operands,
            } if same == operator => {
                operands.push(right);
                operands
            }
            kind => vec![
                Expr {
                    span: left.span,
                    kind,
                },
                right,
            ],
        };
        Expr {
            span,
            kind: ExprKind::Logical { operator, operands },
        }
    }

    /// What follows `IS`.
    fn is_test(&mut self, operand: Box<Expr>, at: Span, level: u8) -> ExprKind {
        let negated = self.accept("NOT");
        if self.accept("DISTINCT FROM") {
            let at = Span::new(at.start, self.after_last().end);
            self.uses(Feature::DistinctFrom, at);
            return ExprKind::Binary {
                operator: if negated {
                    B::NullSafeEqual
                } else {
                    B::NullSafeNotEqual
                },
                at,
                left: operand,
                right: Box::new(self.expression_from(level + 1)),
            };
        }
        let value = self.at;
        let word = self.accept_any(&["NULL", "TRUE", "FALSE", "UNKNOWN"]);
        // SQLite: `a IS NULL + 1` is `a IS (NULL + 1)`.
        if self.engine == Engine::Sqlite && word.is_some() && self.binds_tighter(&operand, level) {
            self.at = value;
            return self.same_value(operand, negated, at, level);
        }
        let test = match word {
            Some("NULL") => IsTest::Null,
            Some("TRUE") => IsTest::True,
            Some("FALSE") => IsTest::False,
            Some(_) => IsTest::Unknown,
            // SQLite compares any two values.
            None if self.engine == Engine::Sqlite => {
                return self.same_value(operand, negated, at, level);
            }
            None if self.engine == Engine::Postgresql => {
                const WORDS: &[&str] = &[
                    "NFC",
                    "NFD",
                    "NFKC",
                    "NFKD",
                    "NORMALIZED",
                    "DOCUMENT",
                    "JSON",
                    "VALUE",
                    "SCALAR",
                    "ARRAY",
                    "OBJECT",
                    "WITH",
                    "WITHOUT",
                    "UNIQUE",
                    "KEYS",
                ];
                if self.accept_any(WORDS).is_none() {
                    self.expected("NULL");
                }
                while self.accept_any(WORDS).is_some() {}
                IsTest::Other
            }
            None => {
                self.expected("NULL");
                IsTest::Other
            }
        };
        ExprKind::Is {
            operand,
            negated,
            test,
        }
    }

    /// `a IS b`, `a IS NOT b` (SQLite), once `IS NOT` is read.
    fn same_value(&mut self, left: Box<Expr>, negated: bool, at: Span, level: u8) -> ExprKind {
        ExprKind::Binary {
            operator: if negated {
                B::NullSafeNotEqual
            } else {
                B::NullSafeEqual
            },
            at: Span::new(at.start, self.after_last().end),
            left,
            right: Box::new(self.expression_from(level + 1)),
        }
    }

    /// Does the next operator bind tighter than `level`?
    fn binds_tighter(&self, left: &Expr, level: u8) -> bool {
        self.infix(left).is_some_and(|infix| infix.level > level)
    }

    /// What `IN` looks into.
    fn in_list(&mut self, level: u8) -> InList {
        if self.parenthesis_opens_query(0) {
            return InList::Query(Box::new(self.parenthesized_query()));
        }
        if self.is_symbol(0, "(") {
            let start = self.at;
            let values = self.expression_list();
            let list = missing(self.here());
            // ClickHouse: `a IN (1, 2) - b` looks into `(1, 2) - b`.
            if self.engine != Engine::Clickhouse || !self.binds_tighter(&list, level) {
                return InList::Values(values);
            }
            let list = Expr {
                span: self.span_from(start),
                kind: ExprKind::Row(values),
            };
            return InList::Expr(Box::new(self.climb_from(list, level + 1)));
        }
        if self.engine.is_mysql_family() || self.engine == Engine::Postgresql {
            self.expected("(");
        }
        InList::Expr(Box::new(self.expression_from(level + 1)))
    }

    /// `a[1]`, `a[1:2]`, once `[` is read.
    fn element(&mut self, operand: Box<Expr>) -> ExprKind {
        let bound = |parser: &mut Self| {
            let ends = parser.is_symbol(0, ":") || parser.is_symbol(0, "]");
            // `[:-1]` of DuckDB, whose `-` alone means the end.
            if parser.is_symbol(0, "-") && parser.is_symbol(1, ":") {
                parser.at += 1;
                return None;
            }
            (!ends).then(|| parser.expression_from(parser.levels().ternary + 1))
        };
        let first = bound(self);
        if !self.is_symbol(0, ":") {
            self.close("]");
            let index = Box::new(first.unwrap_or_else(|| missing(self.after_last())));
            return ExprKind::Element { operand, index };
        }
        let mut bounds = vec![first];
        while self.accept_symbol(":") {
            bounds.push(bound(self));
        }
        self.close("]");
        ExprKind::Slice { operand, bounds }
    }

    /// `(a).b`, `t.1`, `(a).*`, once `.` is read.
    fn field(&mut self, operand: Box<Expr>) -> ExprKind {
        let span = self.here();
        let field = if self.is_symbol(0, "*") || self.kind(0) == Some(TokenKind::Number) {
            let value = self.text(0).to_string();
            self.at += 1;
            Ident {
                span,
                value,
                quoted: false,
            }
        } else {
            self.expect_ident()
        };
        // DuckDB calls a function on what is before the `.`.
        if self.is_symbol(0, "(") && self.engine == Engine::Duckdb {
            let name = Name {
                span: field.span,
                parts: vec![field],
            };
            return self.call_on(*operand, name);
        }
        ExprKind::Field { operand, field }
    }

    /// `x -> x + 1`: a lambda, or a key of a JSON in DuckDB when the left
    /// side cannot be a parameter.
    fn arrow(&mut self, left: Box<Expr>, at: Span, level: u8) -> ExprKind {
        let parameters = parameters_of(&left);
        if self.engine == Engine::Duckdb && (parameters.is_none() || !self.in_lambda_function()) {
            return ExprKind::Binary {
                operator: B::JsonGet,
                at,
                left,
                right: Box::new(self.arrow_body()),
            };
        }
        let Some(parameters) = parameters else {
            self.push_error(crate::error::SyntaxError::new(
                ErrorCode::ExpectedName,
                left.span,
            ));
            return left.kind;
        };
        let body = if self.engine == Engine::Duckdb {
            self.arrow_body()
        } else {
            self.expression_from(level)
        };
        ExprKind::Lambda {
            parameters,
            body: Box::new(body),
        }
    }

    /// What follows `->` in DuckDB: all that comes, up to another arrow.
    /// `a -> b = c` is `a -> (b = c)`.
    fn arrow_body(&mut self) -> Expr {
        let mut body = self.expression_from(self.levels().arrow + 1);
        while let Some(infix) = self.infix(&body)
            && !matches!(
                infix.operator,
                Operator::Arrow | Operator::Binary(B::JsonGetText)
            )
            && self.grow()
        {
            body = self.apply(body, infix);
        }
        body
    }

    /// Is the arrow just read in the arguments of a function of DuckDB that
    /// takes a lambda? Its name, before the parenthesis under way, tells.
    fn in_lambda_function(&self) -> bool {
        let mut open = 0usize;
        for index in (0..self.at - 1).rev() {
            match self.tokens[index].span.of(self.text) {
                ")" => open += 1,
                "(" if open > 0 => open -= 1,
                "(" => {
                    let Some(before) = index.checked_sub(1) else {
                        return false;
                    };
                    let name = self.tokens[before].span.of(self.text).to_ascii_lowercase();
                    return ["list_", "array_"]
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
                        || ["apply", "filter", "reduce"].contains(&name.as_str());
                }
                _ => {}
            }
        }
        false
    }
}

/// Parameters of a lambda whose left side is `left`: `x`, `(x)`, `(x, y)`.
fn parameters_of(left: &Expr) -> Option<Vec<Ident>> {
    match &left.kind {
        ExprKind::Column(name) if name.parts.len() == 1 => Some(name.parts.clone()),
        ExprKind::Nested(expr) => parameters_of(expr),
        ExprKind::Row(items) => items
            .iter()
            .map(|item| parameters_of(item).filter(|names| names.len() == 1))
            .collect::<Option<Vec<_>>>()
            .map(|names| names.into_iter().flatten().collect()),
        _ => None,
    }
}
