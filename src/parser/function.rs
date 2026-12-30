//! Calls of functions: arguments, those with a syntax of their own
//! (`EXTRACT(YEAR FROM a)`), aggregates and windows.

use super::features::Feature;
use super::{Parser, WordRole};
use crate::dialect::Engine;
use crate::token::{Span, TokenKind};
use crate::tree::{
    Argument, Arguments, Expr, ExprKind, Extra, Function, Ident, Name, OrderItem, Window,
    WindowReference,
};

/// Words that separate the arguments of the functions with a syntax of their
/// own.
const SEPARATORS: &[&str] = &["FROM", "FOR", "IN", "PLACING", "USING", "SIMILAR", "ESCAPE"];

/// Words before the first argument of `TRIM`.
const SIDES: &[&str] = &["BOTH", "LEADING", "TRAILING"];

/// Clauses at the end of the arguments that need no detail: they are those
/// of the functions on JSON and XML.
const JSON_CLAUSES: &[&str] = &[
    "RETURNING",
    "PASSING",
    "COLUMNS",
    "DEFAULT",
    "ERROR",
    "NULL",
    "ABSENT",
    "EMPTY",
    "KEEP",
    "OMIT",
    "WITH",
    "WITHOUT",
    "FORMAT",
    "TRUE",
    "FALSE",
    "UNKNOWN",
    "PLAN",
    "VERSION",
    "STANDALONE",
    "CONTENT",
    "DOCUMENT",
    "INDENT",
    "NO",
    "ON",
];

impl Parser<'_> {
    /// Call of the function `name`, whose parenthesis is next.
    pub(super) fn call(&mut self, name: Name) -> ExprKind {
        if name.is("JSON_TABLE") {
            self.uses(Feature::JsonTable, name.span);
        }
        let mut arguments = self.arguments(&name);
        if name.is("MATCH") && self.engine.is_mysql_family() {
            self.against(&mut arguments);
        }
        let mut parameters = Vec::new();
        // `quantile(0.9)(a)`.
        if self.engine == Engine::Clickhouse && self.is_symbol(0, "(") {
            parameters = arguments
                .list
                .into_iter()
                .map(|argument| argument.value)
                .collect();
            arguments = self.arguments(&name);
        }
        self.after_arguments(name, parameters, Some(arguments))
    }

    /// `MATCH (a) AGAINST ('x' IN BOOLEAN MODE)` (MySQL, MariaDB).
    fn against(&mut self, arguments: &mut Arguments) {
        let start = self.at;
        if !self.expect("AGAINST") {
            return;
        }
        let extra = self.extra(start, "AGAINST", |parser| {
            parser.expect_symbol("(");
            // Above `IN`, which opens the mode.
            let searched = parser.expression_from(super::precedence::POSITION);
            for mode in [
                "IN NATURAL LANGUAGE MODE",
                "IN BOOLEAN MODE",
                "WITH QUERY EXPANSION",
            ] {
                parser.accept(mode);
            }
            parser.close(")");
            vec![searched]
        });
        arguments.extras.push(extra);
    }

    /// Call of `name` by a method: `a.lower()` gives `lower(a)` (DuckDB).
    pub(super) fn call_on(&mut self, operand: Expr, name: Name) -> ExprKind {
        let mut arguments = self.arguments(&name);
        arguments.list.insert(0, argument(operand));
        self.after_arguments(name, Vec::new(), Some(arguments))
    }

    /// Function `name` applied to values that have no parentheses.
    pub(super) fn function_of(&mut self, name: Name, values: Vec<Expr>) -> ExprKind {
        let arguments = Arguments {
            span: Span::new(name.span.end, name.span.end),
            list: values.into_iter().map(argument).collect(),
            ..Arguments::default()
        };
        self.after_arguments(name, Vec::new(), Some(arguments))
    }

    /// `CURRENT_DATE`, `CURRENT_TIMESTAMP(6)`.
    pub(super) fn function_without_parentheses(&mut self, name: Ident) -> ExprKind {
        self.roles[self.at - 1] = WordRole::Keyword;
        let name = Name {
            span: name.span,
            parts: vec![name],
        };
        let arguments = self.is_symbol(0, "(").then(|| self.arguments(&name));
        ExprKind::Function(Box::new(Function {
            name,
            parameters: Vec::new(),
            arguments,
            within_group: Vec::new(),
            filter: None,
            over: None,
        }))
    }

    /// `(DISTINCT a, b ORDER BY c SEPARATOR ',')`.
    fn arguments(&mut self, name: &Name) -> Arguments {
        let start = self.at;
        let mut arguments = Arguments::default();
        self.expect_symbol("(");
        arguments.distinct = self.accept("DISTINCT");
        if !arguments.distinct {
            self.accept("ALL");
        }
        if let Some(side) = self.accept_any(SIDES) {
            if self.accept("FROM") {
                let mut value = argument(self.expression());
                value.word = format!("{side} FROM");
                arguments.list.push(value);
            } else {
                let mut value = argument(self.expression());
                value.word = side.to_string();
                arguments.list.push(value);
            }
        } else if self.is_word(0, "NAME") && self.kind(1) == Some(TokenKind::Word) {
            // `xmlelement(NAME a, ...)`.
            self.at += 2;
            self.accept_symbol(",");
        } else if (name.is("EXTRACT")
            || self.engine.is_mysql_family()
                && (name.is("TIMESTAMPDIFF") || name.is("TIMESTAMPADD")))
            && self.kind(0) == Some(TokenKind::Word)
        {
            // The unit may be a reserved word: `EXTRACT(YEAR_MONTH FROM a)`.
            let known = super::expression::is_unit(&self.text(0).to_ascii_uppercase());
            if self.engine.is_mysql_family() && !known {
                self.expected("YEAR");
            }
            let unit = self.expect_ident();
            self.roles[self.at - 1] = WordRole::Keyword;
            arguments.list.push(argument(Expr {
                span: unit.span,
                kind: ExprKind::Column(Name {
                    span: unit.span,
                    parts: vec![unit],
                }),
            }));
        } else if name.is("XMLPARSE") {
            self.accept_any(&["DOCUMENT", "CONTENT"]);
        }
        // `a IN b` is a test, but in `POSITION(a IN b)`.
        let position = name.is("POSITION");
        // `count(ORDER BY a)`.
        let sorted_alone =
            matches!(self.engine, Engine::Sqlite | Engine::Duckdb) && self.are_words(0, "ORDER BY");
        while !sorted_alone && !self.is_symbol(0, ")") && !self.at_end() {
            let separator = if arguments.list.is_empty() {
                None
            } else if self.accept_symbol(",") {
                if self.is_symbol(0, ")") {
                    break;
                }
                None
            } else if let Some(word) = self.accept_any(SEPARATORS) {
                Some(word)
            } else {
                break;
            };
            let mut value = if position && separator.is_none() {
                argument(self.expression_from(super::precedence::POSITION))
            } else {
                self.argument()
            };
            value.word = separator.unwrap_or_default().to_string();
            arguments.list.push(value);
        }
        self.argument_clauses(&mut arguments);
        self.close(")");
        arguments.span = self.span_from(start);
        arguments
    }

    /// Argument: a value, a query, or a value with its name.
    fn argument(&mut self) -> Argument {
        let named = matches!(self.kind(0), Some(TokenKind::Word | TokenKind::QuotedName))
            && (self.is_symbol(1, "=>") || self.is_symbol(1, ":="))
            && !self.engine.is_mysql_family();
        let name = if named { self.any_ident() } else { None };
        self.at += usize::from(named);
        if self.starts_query() && !self.is_symbol(0, "(") {
            let start = self.at;
            let query = self.query();
            let mut value = argument(Expr {
                span: self.span_from(start),
                kind: ExprKind::Subquery(Box::new(query)),
            });
            value.name = name;
            return value;
        }
        let value = self.named_expression();
        // `JSON_OBJECT('a' : 1)`, `JSON_OBJECT('a' VALUE 1)`, `f(a: 1)`.
        if self.accept_symbol(":") || self.accept("VALUE") {
            let pair = self.expression();
            return argument(Expr {
                span: value.span.to(pair.span),
                kind: ExprKind::Struct(vec![(value, pair)]),
            });
        }
        Argument {
            word: String::new(),
            name,
            value,
        }
    }

    /// Clauses at the end of the arguments.
    fn argument_clauses(&mut self, arguments: &mut Arguments) {
        while !self.is_symbol(0, ")") && !self.at_end() {
            let start = self.at;
            if self.accept("ORDER BY") {
                arguments.order_by = self.order_items();
                continue;
            }
            if let Some(extra) = self.extra_words(&["IGNORE NULLS", "RESPECT NULLS"]) {
                arguments.extras.push(extra);
                continue;
            }
            if let Some(name) = self.accept_any(&["SEPARATOR", "LIMIT", "OFFSET"]) {
                arguments
                    .extras
                    .push(self.extra(start, name, |parser| parser.list(Self::expression)));
                continue;
            }
            // `COLUMN_CREATE('a', 1 AS INT)`, `WEIGHT_STRING(a AS CHAR(3))`,
            // `xmlforest(a AS b)`: a type or a name, which reads as one.
            if self.accept("AS") {
                let extra = self.extra(start, "AS", |parser| {
                    parser.data_type();
                    Vec::new()
                });
                arguments.extras.push(extra);
                while self.accept_symbol(",") {
                    let value = self.argument();
                    arguments.list.push(value);
                }
                continue;
            }
            // `HAVING MAX a` of `ANY_VALUE`, and the clauses on JSON.
            if self.is_any(0, JSON_CLAUSES) {
                let name = JSON_CLAUSES
                    .iter()
                    .find(|word| self.is_word(0, word))
                    .copied()
                    .unwrap_or_default();
                let extra = self.extra(start, name, |parser| {
                    parser.skip_until(|_| false);
                    Vec::new()
                });
                arguments.extras.push(extra);
            }
            break;
        }
    }

    /// `WITHIN GROUP`, `FILTER`, `OVER` after the arguments.
    fn after_arguments(
        &mut self,
        name: Name,
        parameters: Vec<Expr>,
        arguments: Option<Arguments>,
    ) -> ExprKind {
        let mut within_group = Vec::new();
        if self.accept("WITHIN GROUP") {
            self.expect_symbol("(");
            self.expect("ORDER BY");
            within_group = self.order_items();
            self.close(")");
        }
        let mut arguments = arguments;
        if let Some(arguments) = &mut arguments {
            // `FIRST_VALUE(a) FROM FIRST IGNORE NULLS`.
            while let Some(extra) =
                self.extra_words(&["FROM FIRST", "FROM LAST", "RESPECT NULLS", "IGNORE NULLS"])
            {
                arguments.extras.push(extra);
            }
        }
        let filter = (self.is_word(0, "FILTER") && self.is_symbol(1, "(")).then(|| {
            self.pass(2);
            self.accept("WHERE");
            let filter = self.expression();
            self.close(")");
            filter
        });
        let span = self.here();
        let over = self.accept("OVER").then(|| {
            self.uses(Feature::Window, span);
            if self.is_symbol(0, "(") {
                WindowReference::Inline(self.window())
            } else {
                WindowReference::Named(self.expect_ident())
            }
        });
        ExprKind::Function(Box::new(Function {
            name,
            parameters,
            arguments,
            within_group,
            filter,
            over,
        }))
    }

    /// `(PARTITION BY a ORDER BY b ROWS UNBOUNDED PRECEDING)`.
    pub(super) fn window(&mut self) -> Window {
        let start = self.at;
        self.expect_symbol("(");
        let clause = self.is_any(0, &["PARTITION", "ORDER", "ROWS", "RANGE", "GROUPS"]);
        let base = if clause { None } else { self.ident() };
        let partition_by = if self.accept("PARTITION BY") {
            self.list(Self::expression)
        } else {
            Vec::new()
        };
        let order_by = if self.accept("ORDER BY") {
            self.order_items()
        } else {
            Vec::new()
        };
        let frame = self.at;
        let frame = self
            .accept_any(&["ROWS", "RANGE", "GROUPS"])
            .map(|name| self.extra(frame, name, Self::frame));
        self.close(")");
        Window {
            span: self.span_from(start),
            base,
            partition_by,
            order_by,
            frame,
        }
    }

    /// Bounds of a frame, `EXCLUDE` included; the expressions are those
    /// before `PRECEDING` and `FOLLOWING`.
    fn frame(&mut self) -> Vec<Expr> {
        let mut exprs = Vec::new();
        let mut bound = |parser: &mut Self| {
            let words = ["UNBOUNDED PRECEDING", "UNBOUNDED FOLLOWING", "CURRENT ROW"];
            if parser.accept_any(&words).is_none() {
                exprs.push(parser.expression_from(super::precedence::POSITION));
                if parser.accept_any(&["PRECEDING", "FOLLOWING"]).is_none() {
                    parser.expected("PRECEDING");
                }
            }
        };
        if self.accept("BETWEEN") {
            bound(self);
            self.expect("AND");
        }
        bound(self);
        if self.accept("EXCLUDE")
            && self
                .accept_any(&["CURRENT ROW", "GROUP", "TIES", "NO OTHERS"])
                .is_none()
        {
            self.expected("NO OTHERS");
        }
        exprs
    }

    /// `a DESC NULLS LAST, b`.
    pub(super) fn order_items(&mut self) -> Vec<OrderItem> {
        self.list(Self::order_item)
    }

    fn order_item(&mut self) -> OrderItem {
        let start = self.at;
        let expr = self.named_expression();
        let mut extras: Vec<Extra> = Vec::new();
        if self.engine == Engine::Postgresql && self.accept("USING") {
            // Any operator: `USING <`, `USING OPERATOR(pg_catalog.<)`.
            self.pass(1);
            self.skip_parentheses();
        }
        let mut descending = None;
        if self.accept("DESC") || self.engine == Engine::Clickhouse && self.accept("DESCENDING") {
            descending = Some(true);
        } else if self.accept("ASC")
            || self.engine == Engine::Clickhouse && self.accept("ASCENDING")
        {
            descending = Some(false);
        }
        let nulls_first = self
            .accept_any(&["NULLS FIRST", "NULLS LAST"])
            .map(|words| words == "NULLS FIRST");
        if self.engine == Engine::Clickhouse {
            let start = self.at;
            if self.accept("COLLATE") {
                extras.push(self.extra(start, "COLLATE", |parser| vec![parser.operand()]));
            }
            let start = self.at;
            if self.accept("WITH FILL") {
                extras.push(self.extra(start, "WITH FILL", |parser| {
                    let mut exprs = Vec::new();
                    while parser
                        .accept_any(&["FROM", "TO", "STEP", "STALENESS"])
                        .is_some()
                    {
                        exprs.push(parser.expression());
                    }
                    exprs
                }));
            }
        }
        OrderItem {
            span: self.span_from(start),
            expr,
            descending,
            nulls_first,
            extras,
        }
    }
}

/// Argument without a word nor a name.
fn argument(value: Expr) -> Argument {
    Argument {
        word: String::new(),
        name: None,
        value,
    }
}
