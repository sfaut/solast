//! Tables that a statement reads and those it writes, as it names them.
//!
//! The name of a common table expression hides that of a table where the
//! expression is visible: in those that follow it and in its query, in itself
//! only when it is recursive.

use crate::tree::{
    Action, Body, Cte, CteBody, ExprKind, Ident, Name, Node, Object, ObjectKind, Query, Statement,
    StatementKind, Table, TableKind, Update, With,
};

/// Tables of a statement, in the order of the text; one named twice is there
/// twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tables<'a> {
    /// Those it reads.
    pub read: Vec<&'a Name>,
    /// Those it creates, fills, changes or drops, with the other objects it
    /// acts on.
    pub written: Vec<&'a Name>,
}

impl Statement {
    /// Tables that the statement reads and writes. Those of a statement that
    /// is not recognised are all its names, as both.
    pub fn tables(&self) -> Tables<'_> {
        let mut finder = Finder::default();
        finder.statement(self);
        finder.tables
    }
}

/// Collects the tables of a tree.
#[derive(Default)]
struct Finder<'a> {
    tables: Tables<'a>,
    /// Names of the common table expressions visible here.
    visible: Vec<&'a str>,
}

impl<'a> Finder<'a> {
    fn node(&mut self, node: Node<'a>) {
        match node {
            Node::Statement(statement) => self.statement(statement),
            Node::Query(query) => self.query(query),
            Node::Table(table) => self.table(table),
            Node::Expr(_) => self.children(node),
        }
    }

    fn children(&mut self, node: Node<'a>) {
        node.children(&mut |child| self.node(child));
    }

    fn read(&mut self, name: &'a Name) {
        if !self.visible.iter().any(|visible| name.is(visible)) {
            self.tables.read.push(name);
        }
    }

    fn table(&mut self, table: &'a Table) {
        if let TableKind::Name(name) = &table.kind {
            self.read(name);
        }
        self.children(Node::Table(table));
    }

    /// Target of a write: a name.
    fn target(&mut self, table: &'a Table) {
        match &table.kind {
            TableKind::Name(name) => self.tables.written.push(name),
            _ => self.children(Node::Table(table)),
        }
    }

    /// Reads the expressions of a `WITH`, then `rest`, which sees them all.
    fn with(&mut self, with: Option<&'a With>, rest: impl FnOnce(&mut Self)) {
        let outer = self.visible.len();
        if let Some(with) = with {
            for Cte { name, body, .. } in &with.ctes {
                if with.recursive {
                    self.visible.push(&name.value);
                }
                match body {
                    CteBody::Statement(statement) => self.statement(statement),
                    CteBody::Expr(expr) => self.node(Node::Expr(expr)),
                }
                if !with.recursive {
                    self.visible.push(&name.value);
                }
            }
        }
        rest(self);
        self.visible.truncate(outer);
    }

    fn query(&mut self, query: &'a Query) {
        self.with(query.with.as_ref(), |finder| {
            if let Body::Table(name) = &query.body {
                finder.read(name);
            }
            finder.without_ctes(Node::Query(query), query.with.as_ref());
        });
    }

    /// What a node holds, but the common table expressions, already read.
    fn without_ctes(&mut self, node: Node<'a>, with: Option<&'a With>) {
        let end = with.map_or(0, |with| with.span.end);
        node.children(&mut |child| {
            if child.span().start >= end || with.is_none() {
                self.node(child);
            }
        });
    }

    fn statement(&mut self, statement: &'a Statement) {
        match &statement.kind {
            StatementKind::Insert(insert) => self.with(insert.with.as_ref(), |finder| {
                finder.target(&insert.table);
                finder.after(statement, insert.with.as_ref(), &[&insert.table]);
            }),
            StatementKind::Update(update) => self.with(update.with.as_ref(), |finder| {
                let targets: Vec<&Table> = update.tables.iter().collect();
                if let [table] = targets[..]
                    && matches!(table.kind, TableKind::Name(_))
                {
                    finder.target(table);
                    finder.after(statement, update.with.as_ref(), &targets);
                } else {
                    finder.updated(update);
                    finder.after(statement, update.with.as_ref(), &[]);
                }
            }),
            StatementKind::Delete(delete) => self.with(delete.with.as_ref(), |finder| {
                let targets: Vec<&Table> = delete.targets.iter().collect();
                let sources = names(&delete.using);
                for table in &targets {
                    // `DELETE a FROM author a`: `a` is `author`.
                    let named = match &table.kind {
                        TableKind::Name(target) => sources
                            .iter()
                            .find(|(source, name)| source.is_known_as(&target.parts, name)),
                        _ => None,
                    };
                    match named {
                        Some((_, name)) => finder.tables.written.push(name),
                        None => finder.target(table),
                    }
                }
                finder.after(statement, delete.with.as_ref(), &targets);
            }),
            StatementKind::Merge(merge) => self.with(merge.with.as_ref(), |finder| {
                finder.target(&merge.target);
                finder.after(statement, merge.with.as_ref(), &[&merge.target]);
            }),
            StatementKind::Object(object) => self.object(statement, object),
            StatementKind::Command(command) => {
                if command.effect.reads() {
                    self.tables.read.extend(&command.names);
                } else {
                    self.tables.written.extend(&command.names);
                }
                self.children(Node::Statement(statement));
            }
            StatementKind::Unknown(unknown) => {
                self.tables.read.extend(&unknown.names);
                self.tables.written.extend(&unknown.names);
            }
            StatementKind::Query(_) => self.children(Node::Statement(statement)),
        }
    }

    /// Tables that an `UPDATE` of several tables changes: those whose name
    /// qualifies a column assigned; all of them when one is not qualified.
    fn updated(&mut self, update: &'a Update) {
        let tables = names(&update.tables);
        let mut columns = Vec::new();
        for assignment in &update.assignments {
            match &assignment.target.kind {
                ExprKind::Column(name) => columns.push(Some(name)),
                _ => columns.push(None),
            }
        }
        for (table, name) in &tables {
            let changed = columns.iter().any(|column| {
                let qualifier =
                    column.map_or(&[][..], |column| &column.parts[..column.parts.len() - 1]);
                qualifier.is_empty() || table.is_known_as(qualifier, name)
            });
            if changed {
                self.tables.written.push(name);
            }
        }
    }

    /// What a write holds, but its `WITH` and its targets, already read.
    fn after(&mut self, statement: &'a Statement, with: Option<&'a With>, targets: &[&'a Table]) {
        let end = with.map_or(0, |with| with.span.end);
        Node::Statement(statement).children(&mut |child| {
            let is_target = matches!(child, Node::Table(table)
                if targets.iter().any(|target| std::ptr::eq(*target, table)));
            let in_with = with.is_some_and(|with| child.span().start >= with.span.start)
                && child.span().start < end;
            if !is_target && !in_with {
                self.node(child);
            }
        });
    }

    fn object(&mut self, statement: &'a Statement, object: &'a Object) {
        // An index, a trigger or a policy belongs to its table.
        match &object.table {
            Some(table) => self.tables.written.push(table),
            None => self.tables.written.extend(&object.names),
        }
        if object.action == Action::Rename || object.object == ObjectKind::Table {
            self.tables.written.extend(&object.new_names);
        }
        self.children(Node::Statement(statement));
    }
}

/// Tables that a `FROM` names, those of its joins included.
fn names(tables: &[Table]) -> Vec<(&Table, &Name)> {
    fn collect<'a>(table: &'a Table, found: &mut Vec<(&'a Table, &'a Name)>) {
        match &table.kind {
            TableKind::Name(name) => found.push((table, name)),
            TableKind::Join(join) => {
                collect(&join.left, found);
                collect(&join.right, found);
            }
            TableKind::Nested(table) => collect(table, found),
            TableKind::List(tables) => tables.iter().for_each(|table| collect(table, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for table in tables {
        collect(table, &mut found);
    }
    found
}

impl Table {
    /// Does `qualifier` name this table, called `name`, in its query: by its
    /// alias, or by the end of its name when it has none?
    fn is_known_as(&self, qualifier: &[Ident], name: &Name) -> bool {
        let alias = self.alias.as_ref().and_then(|alias| alias.name.as_ref());
        match alias {
            Some(alias) => {
                qualifier.len() == 1 && qualifier[0].value.eq_ignore_ascii_case(&alias.value)
            }
            None => {
                name.parts.len() >= qualifier.len()
                    && name.parts[name.parts.len() - qualifier.len()..]
                        .iter()
                        .zip(qualifier)
                        .all(|(a, b)| a.value.eq_ignore_ascii_case(&b.value))
            }
        }
    }
}
