//! Changes of a text: only what changes is written again, the comments, the
//! case and the spaces of the rest stay as they are.

use crate::dialect::Engine;
use crate::script::Script;
use crate::token::Span;
use crate::tree::{Limit, LimitForm, Query};

/// Clauses that stand after the limit of a query.
const AFTER_LIMIT: &[&str] = &[
    "FOR UPDATE",
    "FOR SHARE",
    "FOR NO KEY UPDATE",
    "FOR KEY SHARE",
    "LOCK IN SHARE MODE",
    "PROCEDURE",
    "SETTINGS",
    "FORMAT",
    "INTO",
    "INTO OUTFILE",
    "INTO DUMPFILE",
];

/// Changes asked for on the text of a script, applied all at once.
#[derive(Debug, Clone)]
pub struct Edit<'a> {
    script: &'a Script<'a>,
    /// Each change: the part replaced, and what takes its place.
    changes: Vec<(Span, String)>,
}

/// Text changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    /// The text.
    pub text: String,
    /// Each change: the part replaced in the first text, and the length of
    /// what takes its place, in the order of the text.
    changes: Vec<(Span, usize)>,
}

impl<'a> Edit<'a> {
    /// Changes of the text of a script.
    pub fn new(script: &'a Script<'a>) -> Self {
        Self {
            script,
            changes: Vec::new(),
        }
    }

    /// Replaces a part of the text, that of any node: `edit.replace(expr.span,
    /// "1")`.
    pub fn replace(&mut self, span: Span, text: impl Into<String>) -> &mut Self {
        self.changes.push((span, text.into()));
        self
    }

    /// Inserts a text at a byte.
    pub fn insert(&mut self, at: usize, text: impl Into<String>) -> &mut Self {
        self.replace(Span::new(at, at), text)
    }

    /// Takes a part of the text off.
    pub fn remove(&mut self, span: Span) -> &mut Self {
        self.replace(span, "")
    }

    /// Limits a query to `rows` rows, in place of the limit it has; what it
    /// skips stays.
    pub fn set_limit(&mut self, query: &Query, rows: u64) -> &mut Self {
        match &query.limit {
            Some(Limit {
                take: Some(take), ..
            }) => self.replace(take.span, rows.to_string()),
            // `LIMIT ALL`, whose `OFFSET` may follow.
            Some(Limit {
                form: LimitForm::All,
                span,
                skip,
                ..
            }) => {
                let end = skip
                    .as_ref()
                    .map_or(span.end, |skip| self.end_before(skip.span.start));
                let offset = if skip.is_some() { " OFFSET" } else { "" };
                self.replace(Span::new(span.start, end), format!("LIMIT {rows}{offset}"))
            }
            _ => {
                let at = self.limit_position(query);
                // After a step of ClickHouse, a limit is a step too.
                let steps = query.extras.iter().any(|extra| extra.name == "|>");
                let mark = if steps { " |>" } else { "" };
                self.insert(at, format!("{mark} LIMIT {rows}"))
            }
        }
    }

    /// Byte where a `LIMIT` goes in a query that has none: before its
    /// `OFFSET`, its locks, its settings.
    pub fn limit_position(&self, query: &Query) -> usize {
        let clauses = query
            .extras
            .iter()
            .filter(|extra| AFTER_LIMIT.contains(&extra.name))
            .map(|extra| extra.span.start);
        clauses
            .chain(query.limit.as_ref().map(|limit| limit.span.start))
            .min()
            .map_or(query.span.end, |start| self.end_before(start))
    }

    /// End of the last significant token before a byte.
    fn end_before(&self, at: usize) -> usize {
        self.script
            .tokens()
            .iter()
            .rev()
            .find(|token| token.kind.is_significant() && token.span.end <= at)
            .map_or(at, |token| token.span.end)
    }

    /// Adds a common table expression to a query, before those it has: they
    /// can read it. `query_text` is its query, without parentheses.
    pub fn add_cte(&mut self, query: &Query, name: &str, query_text: &str) -> &mut Self {
        let cte = format!(
            "{} AS ({query_text})",
            quote_name(self.script.dialect().engine(), name)
        );
        match query.with.as_ref().and_then(|with| with.ctes.first()) {
            Some(first) => self.insert(first.span.start, format!("{cte}, ")),
            None => self.insert(query.span.start, format!("WITH {cte} ")),
        }
    }

    /// What takes the place of exactly this part, which is no longer to make.
    pub(crate) fn take_change(&mut self, part: Span) -> Option<String> {
        let at = self.changes.iter().position(|(span, _)| *span == part)?;
        Some(self.changes.remove(at).1)
    }

    /// Text of a part with its changes made, which are no longer to make: it
    /// goes elsewhere.
    pub(crate) fn take(&mut self, part: Span) -> String {
        let (inside, rest) = std::mem::take(&mut self.changes)
            .into_iter()
            .partition(|(span, _)| part.start <= span.start && span.end <= part.end);
        self.changes = rest;
        let taken = Self {
            script: self.script,
            changes: inside,
        };
        // Nothing changes out of the part: its ends are those of the text.
        let text = taken.finish().text;
        let after = self.script.text().len() - part.end;
        text[part.start..text.len() - after].to_string()
    }

    /// Text with every change made. Of two changes that overlap, only the
    /// first asked for is made.
    pub fn finish(&self) -> Edited {
        let mut changes: Vec<&(Span, String)> = Vec::new();
        for change in &self.changes {
            let overlaps = |(kept, _): &&(Span, String)| {
                change.0.start < kept.end && kept.start < change.0.end
            };
            if !changes.iter().any(overlaps) {
                changes.push(change);
            }
        }
        // Two insertions at one place keep their order, before what is
        // replaced from there.
        changes.sort_by_key(|(span, _)| (span.start, span.end));
        let source = self.script.text();
        let mut text = String::with_capacity(source.len());
        let mut at = 0;
        for (span, new) in &changes {
            text.push_str(&source[at..span.start]);
            text.push_str(new);
            at = span.end;
        }
        text.push_str(&source[at..]);
        Edited {
            text,
            changes: changes
                .iter()
                .map(|(span, new)| (*span, new.len()))
                .collect(),
        }
    }
}

impl Edited {
    /// Byte of the first text that a byte of the new one comes from; in what
    /// was added, the place where it was.
    pub fn origin(&self, position: usize) -> usize {
        let (mut old, mut new) = (0, 0);
        for &(span, length) in &self.changes {
            let kept = span.start - old;
            if position < new + kept {
                break;
            }
            if position < new + kept + length {
                return span.start;
            }
            new += kept + length;
            old = span.end;
        }
        old + position - new
    }
}

/// A name between the quotes of an engine.
pub(crate) fn quote_name(engine: Engine, name: &str) -> String {
    let quote = if engine.is_mysql_family() { '`' } else { '"' };
    let doubled: String = [quote, quote].iter().collect();
    let name = if engine == Engine::Clickhouse {
        name.replace('\\', "\\\\")
    } else {
        name.to_string()
    };
    format!("{quote}{}{quote}", name.replace(quote, &doubled))
}
