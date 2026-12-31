//! Solast for the pages of the site: reads a text, and answers in JSON.
//!
//! A page writes its question where `reserve` says, calls `answer`, and reads
//! what `address` gives, as `examples/wasm.rs` does.

use std::cell::RefCell;

use serde::{Deserialize, Serialize};
use solast::tree::{ExprKind, Name, Node, StatementKind};
use solast::{Dialect, Edit, Engine, ErrorCode, Script, Span, Warning, WriteOptions};

/// What the page asks.
#[derive(Deserialize)]
struct Question {
    #[serde(flatten)]
    from: Target,
    text: String,
    /// Engines to write the text for.
    targets: Vec<Target>,
}

/// An engine, in a version.
#[derive(Deserialize)]
struct Target {
    engine: Engine,
    /// Empty for the latest one.
    version: String,
}

impl Target {
    fn dialect(&self) -> Dialect {
        Dialect::parse(self.engine, &self.version).unwrap_or_else(|_| Dialect::latest(self.engine))
    }
}

#[derive(Serialize)]
struct Answer {
    /// Version whose rules are applied.
    version: String,
    /// Is it out of those supported?
    unsupported: bool,
    statements: Vec<Read>,
    /// The text for each engine asked.
    written: Vec<Written>,
    /// The text, whose queries are limited to 100 rows.
    limited: String,
}

/// A statement read.
#[derive(Serialize)]
struct Read {
    nodes: Vec<Shown>,
    tables_read: Vec<String>,
    tables_written: Vec<String>,
    errors: Vec<Wrong>,
    issues: Vec<Issue>,
}

/// A node of the tree, where it stands in the text.
#[derive(Serialize)]
struct Shown {
    depth: usize,
    name: String,
    span: Span,
}

#[derive(Serialize)]
struct Wrong {
    code: ErrorCode,
    expected: &'static str,
    span: Span,
}

#[derive(Serialize)]
struct Issue {
    feature: &'static str,
    span: Span,
}

/// The text for an engine, or what it does not have.
#[derive(Serialize)]
struct Written {
    engine: Engine,
    text: Option<String>,
    refused: Vec<Told>,
    warnings: Vec<Told>,
}

/// A place of the text, and what is to be said about it.
#[derive(Serialize)]
struct Told {
    what: String,
    message: String,
    span: Span,
}

fn told(warnings: &[Warning], text: &str) -> Vec<Told> {
    warnings
        .iter()
        .map(|warning| Told {
            what: warning.span.of(text).to_string(),
            message: warning.message.clone(),
            span: warning.span.to_utf16(text),
        })
        .collect()
}

fn read(question: &Question) -> Answer {
    let text = question.text.as_str();
    let dialect = question.from.dialect();
    let script = Script::new(text, dialect);
    let statements = script.statements();
    let mut edit = Edit::new(&script);
    for statement in &statements {
        if let StatementKind::Query(query) = &statement.tree.kind {
            edit.set_limit(query, 100);
        }
    }
    Answer {
        version: dialect.version().to_string(),
        unsupported: dialect.warning().is_some(),
        limited: edit.finish().text,
        written: question
            .targets
            .iter()
            .map(|target| {
                let engine = target.engine;
                match script.write_for(target.dialect(), WriteOptions::default()) {
                    Ok(written) => Written {
                        engine,
                        refused: Vec::new(),
                        warnings: told(&written.warnings, text),
                        text: Some(written.text),
                    },
                    Err(errors) => Written {
                        engine,
                        refused: told(&errors, text),
                        warnings: Vec::new(),
                        text: None,
                    },
                }
            })
            .collect(),
        statements: statements
            .iter()
            .map(|statement| {
                let mut nodes = Vec::new();
                show(Node::Statement(&statement.tree), 0, text, &mut nodes);
                let tables = statement.tree.tables();
                Read {
                    nodes,
                    tables_read: names(&tables.read),
                    tables_written: names(&tables.written),
                    errors: statement
                        .errors
                        .iter()
                        .map(|error| Wrong {
                            code: error.code,
                            expected: error.expected,
                            span: error.span.to_utf16(text),
                        })
                        .collect(),
                    issues: statement
                        .version_issues
                        .iter()
                        .map(|issue| Issue {
                            feature: issue.feature,
                            span: issue.span.to_utf16(text),
                        })
                        .collect(),
                }
            })
            .collect(),
    }
}

fn names(names: &[&Name]) -> Vec<String> {
    names.iter().map(|name| name.values().join(".")).collect()
}

/// Notes a node, then those it holds.
fn show(node: Node<'_>, depth: usize, text: &str, nodes: &mut Vec<Shown>) {
    let (family, kind) = match node {
        Node::Statement(statement) => ("Statement", variant(&statement.kind)),
        Node::Query(query) => ("Query", variant(&query.body)),
        Node::Table(table) => ("Table", variant(&table.kind)),
        Node::Expr(expr) => (
            "Expr",
            match &expr.kind {
                ExprKind::Logical { operator, .. } => format!("Logical {operator:?}"),
                ExprKind::Binary { operator, .. } => format!("Binary {operator:?}"),
                kind => variant(kind),
            },
        ),
    };
    nodes.push(Shown {
        depth,
        name: format!("{family}::{kind}"),
        span: node.span().to_utf16(text),
    });
    node.children(&mut |child| show(child, depth + 1, text, nodes));
}

/// Name of the variant of an enum: what its `Debug` starts with.
fn variant(kind: &impl std::fmt::Debug) -> String {
    let written = format!("{kind:?}");
    let end = written.find(|c: char| !c.is_alphanumeric());
    written[..end.unwrap_or(written.len())].to_string()
}

thread_local! {
    /// Text exchanged with JavaScript, in UTF-8.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Makes room for a question of `length` bytes, and gives its address.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(length: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        *text = vec![0; length];
        text.as_mut_ptr()
    })
}

/// Puts the answer in place of the question, and gives its length; 0 for a
/// question that is not one.
#[unsafe(no_mangle)]
pub extern "C" fn answer() -> usize {
    TEXT.with_borrow_mut(|text| {
        *text = serde_json::from_slice(text)
            .ok()
            .and_then(|question| serde_json::to_vec(&read(&question)).ok())
            .unwrap_or_default();
        text.len()
    })
}

/// Address of the answer.
#[unsafe(no_mangle)]
pub extern "C" fn address() -> *const u8 {
    TEXT.with_borrow(|text| text.as_ptr())
}
