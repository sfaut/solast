//! Outline of a tree: what each node is, without its position nor its
//! spelling. Two texts with the same outline say the same thing in the forms
//! of the same tree, in two dialects or not.

use crate::functions::argument_words;
use crate::token::Span;
use crate::tree::{
    Body, Expr, ExprKind, Extra, InList, LimitForm, Literal, Name, Node, OrderItem, Query, Select,
    Statement, StatementKind, Table, TableKind, WindowReference,
};

/// Name that takes the place of the calls written another way, to compare the
/// rest of two trees.
pub(crate) const CALL: &str = "solast_call";

/// One line per node, in the order of the tree, with its position. A call of
/// `calls` has the line of `CALL`: only its arguments count.
pub(crate) fn outline(statement: &Statement, calls: &[Span]) -> Vec<(String, Span)> {
    let mut lines = Vec::new();
    visit(Node::Statement(statement), calls, 0, &mut lines);
    lines
}

fn visit(node: Node<'_>, calls: &[Span], depth: usize, lines: &mut Vec<(String, Span)>) {
    let line = match node {
        Node::Expr(Expr {
            kind: ExprKind::Function(function),
            span,
        }) if function.name.is(CALL) || calls.contains(span) => Some(CALL.to_string()),
        Node::Statement(statement) => Some(statement_line(statement)),
        Node::Query(query) => query_line(query),
        Node::Table(table) => table_line(table),
        Node::Expr(expr) => expr_line(expr),
    };
    // Parentheses alone change nothing: the depth tells the grouping.
    let depth = match line {
        Some(line) => {
            lines.push((format!("{depth} {line}"), node.span()));
            depth + 1
        }
        None => depth,
    };
    node.children(&mut |child| visit(child, calls, depth, lines));
}

fn statement_line(statement: &Statement) -> String {
    match &statement.kind {
        StatementKind::Query(_) => "Query".to_string(),
        StatementKind::Insert(insert) => format!(
            "Insert {} {} {} {}",
            insert.replace,
            insert.conflicts.len(),
            insert.returning.len(),
            names(&insert.extras)
        ),
        StatementKind::Update(update) => format!(
            "Update {} {} {} {}",
            update.assignments.len(),
            update.from.len(),
            update.returning.len(),
            names(&update.extras)
        ),
        StatementKind::Delete(delete) => format!(
            "Delete {} {} {} {}",
            delete.targets.len(),
            delete.using.len(),
            delete.returning.len(),
            names(&delete.extras)
        ),
        StatementKind::Merge(merge) => {
            let clauses: Vec<String> = merge
                .clauses
                .iter()
                .map(|clause| {
                    let action = std::mem::discriminant(&clause.action);
                    format!("{} {} {action:?}", clause.not_matched, clause.by_source)
                })
                .collect();
            format!("Merge {}", clauses.join(", "))
        }
        StatementKind::Object(object) => format!("{:?} {:?}", object.action, object.object),
        StatementKind::Command(command) => format!("Command {}", command.name),
        StatementKind::Unknown(_) => "Unknown".to_string(),
    }
}

/// `None` for a query between parentheses.
fn query_line(query: &Query) -> Option<String> {
    let body = match &query.body {
        Body::Nested(_) if query.limit.is_none() && query.order_by.is_empty() => return None,
        Body::Nested(_) => "Nested".to_string(),
        Body::Select(select) => select_line(select),
        Body::Set {
            operator,
            all,
            by_name,
            operands,
        } => {
            let all = all.unwrap_or(false);
            format!("{operator:?} {all} {by_name} {}", operands.len())
        }
        Body::Values { row, rows } => format!("Values {row} {}", rows.len()),
        Body::Table(name) => format!("Table {}", lower(name)),
        Body::Command(_) => "Command".to_string(),
        Body::Missing => "Missing".to_string(),
    };
    let with: Vec<String> = query
        .with
        .iter()
        .flat_map(|with| &with.ctes)
        .map(|cte| {
            let columns: Vec<&str> = cte.columns.iter().map(|c| c.value.as_str()).collect();
            format!(
                "{} ({}) {}",
                cte.name.value,
                columns.join(","),
                names(&cte.extras)
            )
        })
        .collect();
    let limit = query.limit.as_ref().and_then(|limit| {
        let every = limit.form == LimitForm::All && limit.skip.is_none();
        (!every).then(|| {
            format!(
                "limit {} {} {} {} {}",
                limit.skip.is_some(),
                limit.take.is_some(),
                limit.with_ties,
                limit.percent,
                names(&limit.extras)
            )
        })
    });
    Some(format!(
        "{body} with [{}] order [{}] {} {}",
        with.join("; "),
        order(&query.order_by),
        limit.unwrap_or_default(),
        names(&query.extras)
    ))
}

fn select_line(select: &Select) -> String {
    let aliases: Vec<&str> = select
        .items
        .iter()
        .map(|item| item.alias.as_ref().map_or("", |alias| alias.value.as_str()))
        .collect();
    let windows: Vec<&str> = select
        .windows
        .iter()
        .map(|window| window.name.value.as_str())
        .collect();
    format!(
        "Select {} {} [{}] {} from {} {} {} group {} {} [{}] {} {}",
        select.distinct,
        select.distinct_on.len(),
        aliases.join(","),
        select.into.is_some(),
        select.from.len(),
        select.prewhere.is_some(),
        select.filter.is_some(),
        select.group_by.len(),
        select.having.is_some(),
        windows.join(","),
        select.qualify.is_some(),
        names(&select.extras)
    )
}

/// `None` for a table between parentheses.
fn table_line(table: &Table) -> Option<String> {
    let kind = match &table.kind {
        TableKind::Name(name) => format!("Name {}", lower(name)),
        TableKind::Functions(functions) => format!("Functions {}", functions.len()),
        TableKind::File(file) => format!("File {file}"),
        TableKind::Query { lateral, .. } => format!("Query {lateral}"),
        TableKind::Join(join) => {
            let words = if join.kind == crate::tree::JoinKind::Other {
                join.words.as_str()
            } else {
                ""
            };
            let constraint = match &join.constraint {
                Some(crate::tree::JoinConstraint::Using(columns)) => {
                    let columns: Vec<&str> = columns.iter().map(|c| c.value.as_str()).collect();
                    format!("using {}", columns.join(","))
                }
                Some(crate::tree::JoinConstraint::On(_)) => "on".to_string(),
                None => String::new(),
            };
            format!("Join {:?} {} {words} {constraint}", join.kind, join.natural)
        }
        TableKind::Nested(_) if table.alias.is_none() => return None,
        TableKind::Nested(_) => "Nested".to_string(),
        TableKind::List(tables) => format!("List {}", tables.len()),
        TableKind::Missing => "Missing".to_string(),
    };
    let alias = table.alias.as_ref().map(|alias| {
        let parts: Vec<&str> = alias
            .name
            .iter()
            .chain(&alias.columns)
            .map(|part| part.value.as_str())
            .collect();
        parts.join(",")
    });
    Some(format!(
        "{kind} as {} {}",
        alias.unwrap_or_default(),
        names(&table.extras)
    ))
}

/// `None` for an expression between parentheses.
fn expr_line(expr: &Expr) -> Option<String> {
    use ExprKind as K;
    Some(match &expr.kind {
        K::Nested(_) => return None,
        K::Column(name) => format!("Column {}", lower(name)),
        K::Wildcard { qualifier, extras } => format!(
            "Wildcard {} {}",
            qualifier.as_ref().map(lower).unwrap_or_default(),
            names(extras)
        ),
        K::Literal(Literal::String { value, .. }) => format!("String {value:?}"),
        K::Literal(literal) => format!("{literal:?}"),
        K::Parameter => "Parameter".to_string(),
        K::Unary { operator, .. } => format!("Unary {operator:?}"),
        K::Binary { operator, .. } => format!("Binary {operator:?}"),
        K::Logical { operator, operands } => format!("Logical {operator:?} {}", operands.len()),
        K::Is { negated, test, .. } => format!("Is {negated} {test:?}"),
        K::Between {
            negated, symmetric, ..
        } => format!("Between {negated} {symmetric}"),
        K::In {
            negated,
            global,
            list,
            ..
        } => {
            let list = match list {
                InList::Values(values) => format!("values {}", values.len()),
                InList::Query(_) => "query".to_string(),
                InList::Expr(_) => "expression".to_string(),
            };
            format!("In {negated} {global} {list}")
        }
        K::Like {
            negated,
            operator,
            escape,
            ..
        } => format!("Like {negated} {operator:?} {}", escape.is_some()),
        K::Quantified { quantifier, .. } => format!("{quantifier:?}"),
        K::Case {
            operand,
            branches,
            otherwise,
        } => format!(
            "Case {} {} {}",
            operand.is_some(),
            branches.len(),
            otherwise.is_some()
        ),
        K::Cast {
            form,
            data_type,
            extras,
            ..
        } => format!(
            "Cast {} {} {} {}",
            *form == crate::tree::CastForm::TryCast,
            data_type.name,
            data_type.arrays,
            names(extras)
        ),
        K::Function(function) => {
            let over = match &function.over {
                Some(WindowReference::Named(name)) => format!("over {}", name.value),
                Some(WindowReference::Inline(window)) => format!(
                    "over ({} {} {} {})",
                    window.base.as_ref().map_or("", |base| base.value.as_str()),
                    window.partition_by.len(),
                    order(&window.order_by),
                    names(window.frame.as_slice())
                ),
                None => String::new(),
            };
            let arguments = function.arguments.as_ref().map(|arguments| {
                let words = argument_words(function);
                format!(
                    "({} {}; {}; {})",
                    arguments.distinct,
                    words.join(","),
                    order(&arguments.order_by),
                    names(&arguments.extras)
                )
            });
            format!(
                "Function {} {} {} {} {over}",
                lower(&function.name),
                arguments.unwrap_or_default(),
                order(&function.within_group),
                function.filter.is_some()
            )
        }
        K::Exists(_) => "Exists".to_string(),
        K::Subquery(_) => "Subquery".to_string(),
        K::Named { name, .. } => format!("Named {}", name.value),
        K::Row(items) => format!("Row {}", items.len()),
        K::Array(items) => format!("Array {}", items.len()),
        K::ArrayQuery(_) => "ArrayQuery".to_string(),
        K::Struct(items) => format!("Struct {}", items.len()),
        K::Comprehension { names, .. } => format!("Comprehension {}", names.len()),
        K::Lambda { parameters, .. } => format!("Lambda {}", parameters.len()),
        K::Element { .. } => "Element".to_string(),
        K::Slice { bounds, .. } => {
            let given: Vec<bool> = bounds.iter().map(Option::is_some).collect();
            format!("Slice {given:?}")
        }
        K::Field { field, .. } => format!("Field {}", field.value),
        K::Interval { unit, .. } => format!("Interval {unit}"),
        K::Typed { data_type, .. } => format!("Typed {}", data_type.name),
        K::Collate { collation, .. } => format!("Collate {}", lower(collation)),
        K::AtTimeZone { zone, .. } => format!("AtTimeZone {}", zone.is_some()),
        K::Missing => "Missing".to_string(),
    })
}

fn order(items: &[OrderItem]) -> String {
    let items: Vec<String> = items
        .iter()
        .map(|item| {
            format!(
                "{} {:?} {}",
                item.descending.unwrap_or(false),
                item.nulls_first,
                names(&item.extras)
            )
        })
        .collect();
    items.join(",")
}

fn names(extras: &[Extra]) -> String {
    let names: Vec<&str> = extras.iter().map(|extra| extra.name).collect();
    names.join(",")
}

fn lower(name: &Name) -> String {
    name.values().join(".").to_lowercase()
}
