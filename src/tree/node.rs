//! Walk through a tree: `Node::children` gives what a node holds, in the
//! order of its fields. It is the only place that knows every field, so that
//! whoever looks for something writes a few lines, not a visitor.

use super::{
    Arguments, Assignment, Body, Conflict, CteBody, DataType, Expr, ExprKind, Extra, Function,
    InList, JoinConstraint, Limit, MergeAction, OrderItem, Query, Select, SelectItem, Source,
    Statement, StatementKind, Table, TableKind, TypeArgument, Window, WindowReference, With,
};
use crate::token::Span;

/// Node of a tree.
#[derive(Debug, Clone, Copy)]
pub enum Node<'a> {
    /// A statement.
    Statement(&'a Statement),
    /// A query.
    Query(&'a Query),
    /// A table of a `FROM`, or the target of a write.
    Table(&'a Table),
    /// An expression.
    Expr(&'a Expr),
}

impl<'a> Node<'a> {
    /// Its position.
    pub fn span(self) -> Span {
        match self {
            Self::Statement(statement) => statement.span,
            Self::Query(query) => query.span,
            Self::Table(table) => table.span,
            Self::Expr(expr) => expr.span,
        }
    }

    /// Gives `visit` each node it holds, without those that these hold.
    pub fn children(self, visit: &mut dyn FnMut(Node<'a>)) {
        self.fields(visit, &mut |_| {});
    }

    /// Gives `visit` its options and its clauses, without those of the nodes
    /// it holds.
    pub fn extras(self, visit: &mut dyn FnMut(&'a Extra)) {
        self.fields(&mut |_| {}, visit);
    }

    fn fields(self, visit: &mut dyn FnMut(Node<'a>), extra: &mut dyn FnMut(&'a Extra)) {
        let mut walk = Walk { visit, extra };
        match self {
            Self::Statement(statement) => walk.statement(statement),
            Self::Query(query) => walk.query(query),
            Self::Table(table) => walk.table(table),
            Self::Expr(expr) => walk.expr(expr),
        }
    }

    /// Gives `visit` the node, then all it holds, at any depth. `visit`
    /// returns `false` to leave aside what a node holds.
    pub fn walk(self, visit: &mut dyn FnMut(Node<'a>) -> bool) {
        if visit(self) {
            self.children(&mut |child| child.walk(visit));
        }
    }
}

/// Walk through the fields of a node.
struct Walk<'v, 'a> {
    visit: &'v mut dyn FnMut(Node<'a>),
    extra: &'v mut dyn FnMut(&'a Extra),
}

impl<'a> Walk<'_, 'a> {
    fn one(&mut self, expr: &'a Expr) {
        (self.visit)(Node::Expr(expr));
    }

    fn all(&mut self, exprs: impl IntoIterator<Item = &'a Expr>) {
        for expr in exprs {
            self.one(expr);
        }
    }

    fn tables(&mut self, tables: impl IntoIterator<Item = &'a Table>) {
        for table in tables {
            (self.visit)(Node::Table(table));
        }
    }

    fn statements(&mut self, statements: &'a [Statement]) {
        for statement in statements {
            (self.visit)(Node::Statement(statement));
        }
    }

    fn extras(&mut self, extras: &'a [Extra]) {
        for extra in extras {
            (self.extra)(extra);
            self.all(&extra.exprs);
        }
    }

    fn order(&mut self, items: &'a [OrderItem]) {
        for item in items {
            self.one(&item.expr);
            self.extras(&item.extras);
        }
    }

    fn items(&mut self, items: &'a [SelectItem]) {
        self.all(items.iter().map(|item| &item.expr));
    }

    fn assignments(&mut self, assignments: &'a [Assignment]) {
        self.all(assignments.iter().flat_map(|a| [&a.target, &a.value]));
    }

    fn window(&mut self, window: &'a Window) {
        self.all(&window.partition_by);
        self.order(&window.order_by);
        self.extras(window.frame.as_slice());
    }

    fn data_type(&mut self, data_type: &'a DataType) {
        for argument in &data_type.arguments {
            match argument {
                TypeArgument::Value(expr) => self.one(expr),
                TypeArgument::Type(_, data_type) => self.data_type(data_type),
            }
        }
    }

    fn with(&mut self, with: Option<&'a With>) {
        for cte in with.iter().flat_map(|with| &with.ctes) {
            match &cte.body {
                CteBody::Statement(statement) => (self.visit)(Node::Statement(statement)),
                CteBody::Expr(expr) => self.one(expr),
            }
            self.extras(&cte.extras);
        }
    }

    fn limit(&mut self, limit: &'a Limit) {
        self.all(&limit.skip);
        self.all(&limit.take);
        self.extras(&limit.extras);
    }

    fn query(&mut self, query: &'a Query) {
        self.with(query.with.as_ref());
        match &query.body {
            Body::Select(select) => self.select(select),
            Body::Set { operands, .. } => {
                for operand in operands {
                    (self.visit)(Node::Query(operand));
                }
            }
            Body::Values { rows, .. } => self.all(rows.iter().flatten()),
            Body::Nested(query) => (self.visit)(Node::Query(query)),
            Body::Command(statement) => {
                (self.visit)(Node::Statement(statement));
            }
            Body::Table(_) | Body::Missing => {}
        }
        self.order(&query.order_by);
        if let Some(limit) = &query.limit {
            self.limit(limit);
        }
        self.extras(&query.extras);
    }

    fn select(&mut self, select: &'a Select) {
        self.all(&select.distinct_on);
        self.items(&select.items);
        self.extras(select.into.as_slice());
        self.tables(&select.from);
        self.all(&select.prewhere);
        self.all(&select.filter);
        self.all(&select.group_by);
        self.all(&select.having);
        for window in &select.windows {
            self.window(&window.window);
        }
        self.all(&select.qualify);
        self.extras(&select.extras);
    }

    fn table(&mut self, table: &'a Table) {
        match &table.kind {
            TableKind::Functions(functions) => self.all(functions),
            TableKind::Query { query, .. } => (self.visit)(Node::Query(query)),
            TableKind::Join(join) => {
                self.tables([&join.left, &join.right]);
                if let Some(JoinConstraint::On(condition)) = &join.constraint {
                    self.one(condition);
                }
            }
            TableKind::Nested(table) => (self.visit)(Node::Table(table)),
            TableKind::List(tables) => self.tables(tables),
            TableKind::Name(_) | TableKind::File(_) | TableKind::Missing => {}
        }
        self.extras(&table.extras);
    }

    fn statement(&mut self, statement: &'a Statement) {
        match &statement.kind {
            StatementKind::Query(query) => (self.visit)(Node::Query(query)),
            StatementKind::Insert(insert) => {
                self.with(insert.with.as_ref());
                self.tables([&insert.table]);
                self.all(&insert.columns);
                match &insert.source {
                    Source::Query(query) => (self.visit)(Node::Query(query)),
                    Source::Assignments(assignments) => self.assignments(assignments),
                    Source::External(extra) => self.all(&extra.exprs),
                    Source::Default => {}
                }
                for conflict in &insert.conflicts {
                    self.conflict(conflict);
                }
                self.items(&insert.returning);
                self.extras(&insert.extras);
            }
            StatementKind::Update(update) => {
                self.with(update.with.as_ref());
                self.tables(&update.tables);
                self.assignments(&update.assignments);
                self.tables(&update.from);
                self.all(&update.filter);
                self.items(&update.returning);
                self.extras(&update.extras);
            }
            StatementKind::Delete(delete) => {
                self.with(delete.with.as_ref());
                self.tables(&delete.targets);
                self.tables(&delete.using);
                self.all(&delete.filter);
                self.items(&delete.returning);
                self.extras(&delete.extras);
            }
            StatementKind::Merge(merge) => {
                self.with(merge.with.as_ref());
                self.tables([&merge.target, &merge.source]);
                self.one(&merge.condition);
                for clause in &merge.clauses {
                    self.all(&clause.condition);
                    match &clause.action {
                        MergeAction::Insert { columns, values } => {
                            self.all(columns.iter().chain(values));
                        }
                        MergeAction::Update(assignments) => self.assignments(assignments),
                        MergeAction::Delete | MergeAction::Nothing | MergeAction::Error => {}
                    }
                }
                self.items(&merge.returning);
            }
            StatementKind::Object(object) => {
                for column in &object.columns {
                    if let Some(data_type) = &column.data_type {
                        self.data_type(data_type);
                    }
                    self.extras(&column.extras);
                }
                self.extras(&object.extras);
                self.statements(&object.body);
            }
            StatementKind::Command(command) => {
                self.all(command.settings.iter().flat_map(|setting| &setting.values));
                self.extras(&command.extras);
                self.statements(&command.body);
            }
            StatementKind::Unknown(_) => {}
        }
    }

    fn conflict(&mut self, conflict: &'a Conflict) {
        self.all(&conflict.target);
        self.assignments(&conflict.assignments);
        self.all(&conflict.filter);
    }

    fn function(&mut self, function: &'a Function) {
        self.all(&function.parameters);
        if let Some(Arguments {
            list,
            order_by,
            extras,
            ..
        }) = &function.arguments
        {
            self.all(list.iter().map(|argument| &argument.value));
            self.order(order_by);
            self.extras(extras);
        }
        self.order(&function.within_group);
        self.all(&function.filter);
        if let Some(WindowReference::Inline(window)) = &function.over {
            self.window(window);
        }
    }

    fn expr(&mut self, expr: &'a Expr) {
        use ExprKind as K;
        match &expr.kind {
            K::Column(_) | K::Literal(_) | K::Parameter | K::Missing => {}
            K::Wildcard { extras, .. } => self.extras(extras),
            K::Unary { operand, .. }
            | K::Is { operand, .. }
            | K::Quantified { operand, .. }
            | K::Nested(operand)
            | K::Named { operand, .. }
            | K::Field { operand, .. }
            | K::Collate { operand, .. }
            | K::Lambda { body: operand, .. }
            | K::Interval { value: operand, .. } => self.one(operand),
            K::Binary { left, right, .. } => self.all([&**left, &**right]),
            K::Logical { operands, .. } => self.all(operands),
            K::Between {
                operand, low, high, ..
            } => self.all([&**operand, &**low, &**high]),
            K::In { operand, list, .. } => {
                self.one(operand);
                match list {
                    InList::Values(values) => self.all(values),
                    InList::Query(query) => (self.visit)(Node::Query(query)),
                    InList::Expr(expr) => self.one(expr),
                }
            }
            K::Like {
                operand,
                pattern,
                escape,
                ..
            } => {
                self.all([&**operand, &**pattern]);
                self.all(escape.as_deref());
            }
            K::Case {
                operand,
                branches,
                otherwise,
            } => {
                self.all(operand.as_deref());
                self.all(branches.iter().flat_map(|b| [&b.condition, &b.result]));
                self.all(otherwise.as_deref());
            }
            K::Cast {
                operand,
                data_type,
                extras,
                ..
            } => {
                self.one(operand);
                self.data_type(data_type);
                self.extras(extras);
            }
            K::Function(function) => self.function(function),
            K::Exists(query) | K::Subquery(query) | K::ArrayQuery(query) => {
                (self.visit)(Node::Query(query));
            }
            K::Row(items) | K::Array(items) => self.all(items),
            K::Struct(entries) => self.all(entries.iter().flat_map(|(key, value)| [key, value])),
            K::Comprehension {
                value,
                list,
                condition,
                ..
            } => {
                self.all([&**value, &**list]);
                self.all(condition.as_deref());
            }
            K::Element { operand, index } => self.all([&**operand, &**index]),
            K::Slice { operand, bounds } => {
                self.one(operand);
                self.all(bounds.iter().flatten());
            }
            K::Typed { data_type, value } => {
                self.data_type(data_type);
                self.one(value);
            }
            K::AtTimeZone { operand, zone } => {
                self.one(operand);
                self.all(zone.as_deref());
            }
        }
    }
}
