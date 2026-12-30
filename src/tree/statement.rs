//! Statements.
//!
//! The writes of data have a tree of their own. What acts on an object
//! (`CREATE TABLE`, `DROP USER`) is an `Object`: the action, the kind and
//! the names of the objects, the queries and the expressions it holds. Every
//! other command is a `Command`, by its first words.

use super::{Alias, DataType, Expr, Extra, Ident, Name, Node, Query, SelectItem, Table, With};
use crate::effect::Effect;
use crate::token::Span;

/// Statement.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    /// Position, from its first word to its last.
    pub span: Span,
    /// What it is.
    pub kind: StatementKind,
}

/// Kind of a statement.
#[derive(Debug, Clone, PartialEq)]
pub enum StatementKind {
    /// `SELECT`, `WITH`, `VALUES`, `TABLE`.
    Query(Box<Query>),
    /// `INSERT`, `REPLACE`.
    Insert(Box<Insert>),
    /// `UPDATE`.
    Update(Box<Update>),
    /// `DELETE`.
    Delete(Box<Delete>),
    /// `MERGE`.
    Merge(Box<Merge>),
    /// `CREATE`, `ALTER`, `DROP`... of an object.
    Object(Box<Object>),
    /// Any other command.
    Command(Box<Command>),
    /// A statement that no rule recognises.
    Unknown(Unknown),
}

/// Statement not recognised: nothing proves what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    /// The names it holds.
    pub names: Vec<Name>,
}

/// `INSERT INTO t (a, b) VALUES (1, 2)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Insert {
    /// `WITH`, before or after `INSERT`.
    pub with: Option<With>,
    /// Are the rows with the same key deleted first: `REPLACE`, `INSERT OR
    /// REPLACE`?
    pub replace: bool,
    /// The table; `INSERT INTO FUNCTION f(...)` writes through a function.
    pub table: Table,
    /// Columns.
    pub columns: Vec<Expr>,
    /// Its rows.
    pub source: Source,
    /// Name of the new row (`AS new (a, b)`, MySQL), the alias of the table
    /// being its own.
    pub row_alias: Option<Alias>,
    /// `ON DUPLICATE KEY UPDATE`, `ON CONFLICT`: SQLite takes several.
    pub conflicts: Vec<Conflict>,
    /// `RETURNING`.
    pub returning: Vec<SelectItem>,
    /// `IGNORE`, `LOW_PRIORITY`, `BY NAME`, `OVERRIDING`, `SETTINGS`...
    pub extras: Vec<Extra>,
}

/// Rows of an `INSERT`.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// `VALUES`, `SELECT`, `TABLE`.
    Query(Box<Query>),
    /// `SET a = 1` (MySQL, MariaDB).
    Assignments(Vec<Assignment>),
    /// `DEFAULT VALUES`.
    Default,
    /// Data outside of the text, or in a format: `FORMAT JSONEachRow ...`
    /// (ClickHouse).
    External(Extra),
}

/// What an `INSERT` does with a row whose key exists.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// Position.
    pub span: Span,
    /// `ON DUPLICATE KEY`, rather than `ON CONFLICT`.
    pub duplicate_key: bool,
    /// The key: columns, `ON CONSTRAINT c`, `WHERE`.
    pub target: Vec<Expr>,
    /// `UPDATE SET`: the assignments; empty for `DO NOTHING`.
    pub assignments: Vec<Assignment>,
    /// `WHERE` of the `UPDATE`.
    pub filter: Option<Expr>,
}

/// `a = 1`, `(a, b) = (1, 2)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    /// Column, or several between parentheses.
    pub target: Expr,
    /// Value.
    pub value: Expr,
}

/// `UPDATE t SET a = 1 WHERE b = 2`.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// `WITH`.
    pub with: Option<With>,
    /// `UPDATE OR REPLACE` (SQLite): the rows that conflict are deleted.
    pub replace: bool,
    /// Tables, several in MySQL.
    pub tables: Vec<Table>,
    /// `SET`.
    pub assignments: Vec<Assignment>,
    /// `FROM`.
    pub from: Vec<Table>,
    /// `WHERE`.
    pub filter: Option<Expr>,
    /// `RETURNING`.
    pub returning: Vec<SelectItem>,
    /// `ORDER BY`, `LIMIT`, `IGNORE`, `SETTINGS`...
    pub extras: Vec<Extra>,
}

/// `DELETE FROM t WHERE a = 1`.
#[derive(Debug, Clone, PartialEq)]
pub struct Delete {
    /// `WITH`.
    pub with: Option<With>,
    /// Tables whose rows go. In `DELETE a FROM a JOIN b`, `a`.
    pub targets: Vec<Table>,
    /// Tables read: `USING`, or the `FROM` of `DELETE a FROM a JOIN b`.
    pub using: Vec<Table>,
    /// `WHERE`.
    pub filter: Option<Expr>,
    /// `RETURNING`.
    pub returning: Vec<SelectItem>,
    /// `ORDER BY`, `LIMIT`, `QUICK`, `HISTORY`...
    pub extras: Vec<Extra>,
}

/// `MERGE INTO t USING u ON ... WHEN MATCHED THEN ...`.
#[derive(Debug, Clone, PartialEq)]
pub struct Merge {
    /// `WITH`.
    pub with: Option<With>,
    /// The table changed.
    pub target: Table,
    /// The rows compared.
    pub source: Table,
    /// `ON`, `USING`.
    pub condition: Expr,
    /// Its clauses.
    pub clauses: Vec<MergeClause>,
    /// `RETURNING`.
    pub returning: Vec<SelectItem>,
}

/// `WHEN [NOT] MATCHED ... THEN ...`.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeClause {
    /// Position.
    pub span: Span,
    /// `NOT MATCHED`.
    pub not_matched: bool,
    /// `BY SOURCE`.
    pub by_source: bool,
    /// `AND`.
    pub condition: Option<Expr>,
    /// What it does.
    pub action: MergeAction,
}

/// What a clause of a `MERGE` does.
#[derive(Debug, Clone, PartialEq)]
pub enum MergeAction {
    /// `INSERT (a) VALUES (1)`.
    Insert {
        /// Columns.
        columns: Vec<Expr>,
        /// Values; empty for `DEFAULT VALUES`, `*`, `BY NAME`.
        values: Vec<Expr>,
    },
    /// `UPDATE SET a = 1`.
    Update(Vec<Assignment>),
    /// `DELETE`.
    Delete,
    /// `DO NOTHING`.
    Nothing,
    /// `ERROR` (DuckDB): the statement fails.
    Error,
}

/// Action on an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// What it does.
    pub action: Action,
    /// Kind of the object.
    pub object: ObjectKind,
    /// `OR REPLACE`: the object of the same name is dropped first.
    pub replace: bool,
    /// `TEMPORARY`, `TEMP`, `LOCAL`: an object of the session. So is a
    /// secret of DuckDB, unless it is `PERSISTENT` or names a storage other
    /// than the memory.
    pub temporary: bool,
    /// `IF EXISTS`, `IF NOT EXISTS`.
    pub conditional: bool,
    /// Names of the objects.
    pub names: Vec<Name>,
    /// Names after `TO` in a renaming, one per name.
    pub new_names: Vec<Name>,
    /// Table of an index, a trigger, a policy, a rule.
    pub table: Option<Name>,
    /// Columns defined between parentheses.
    pub columns: Vec<ColumnDefinition>,
    /// The constraints, and the commands of an `ALTER` by their first word,
    /// each with the expressions read in it.
    pub extras: Vec<Extra>,
    /// Statements it holds: the query of a view or of `CREATE TABLE ... AS`,
    /// the body of a routine or of a trigger.
    pub body: Vec<Statement>,
}

/// Column of a `CREATE TABLE`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDefinition {
    /// Position, options included.
    pub span: Span,
    /// Its name.
    pub name: Ident,
    /// Its type; SQLite and the copy of a query need none.
    pub data_type: Option<DataType>,
    /// Its options that hold an expression: `DEFAULT`, `CHECK`, `AS`...
    pub extras: Vec<Extra>,
}

/// What a statement does to an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// `CREATE`, `ATTACH`, `UNDROP`.
    Create,
    /// `ALTER`, `COMMENT ON`.
    Alter,
    /// `DROP`, `DETACH`.
    Drop,
    /// `RENAME`, `EXCHANGE`.
    Rename,
    /// `TRUNCATE`.
    Truncate,
}

/// Kind of an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "each one bears the name SQL gives it")]
pub enum ObjectKind {
    AccessMethod,
    Aggregate,
    AvailabilityZone,
    Cast,
    Collation,
    Column,
    Constraint,
    Conversion,
    Database,
    DefaultPrivileges,
    Dictionary,
    Domain,
    Event,
    EventTrigger,
    Extension,
    ForeignDataWrapper,
    ForeignTable,
    Function,
    Handler,
    Index,
    Instance,
    JsonDualityView,
    Language,
    LargeObject,
    Library,
    LogfileGroup,
    Macro,
    MaskingPolicy,
    MaterializedView,
    NamedCollection,
    Operator,
    OperatorClass,
    OperatorFamily,
    Package,
    Policy,
    Procedure,
    Profile,
    PropertyGraph,
    Publication,
    Quota,
    Resource,
    ResourceGroup,
    Role,
    Routine,
    Rule,
    Schema,
    Secret,
    Sequence,
    Server,
    SpatialReferenceSystem,
    Statistics,
    Subscription,
    System,
    Table,
    Tablespace,
    TextSearch,
    Token,
    Transform,
    Trigger,
    Type,
    User,
    UserMapping,
    View,
    VirtualTable,
    Workload,
}

/// Command that is neither a write of data nor an action on an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    /// Its first words, in capitals, as the table of its engine gives them
    /// (`START TRANSACTION`).
    pub name: &'static str,
    /// What it does to the data and to the server.
    pub effect: Effect,
    /// The objects it names.
    pub names: Vec<Name>,
    /// Variables, settings, pragmas.
    pub settings: Vec<Setting>,
    /// Its other expressions, and its options by their words.
    pub extras: Vec<Extra>,
    /// Statements it holds: the query of an `EXPLAIN`, those of a block.
    pub body: Vec<Statement>,
}

/// `a = 1`, `GLOBAL a = 1`, `@a = 1` of a `SET`, `a = 1` of a `PRAGMA`.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// Position.
    pub span: Span,
    /// Where the value holds.
    pub scope: Scope,
    /// Its name.
    pub name: Name,
    /// Its values: PostgreSQL takes several.
    pub values: Vec<Expr>,
}

/// Where a setting holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Not written: in the session, for most.
    None,
    /// `SESSION`, `@@session.a`.
    Session,
    /// `LOCAL`: in the transaction for PostgreSQL, in the session elsewhere.
    Local,
    /// `GLOBAL`: in every session to come.
    Global,
    /// `PERSIST`, `PERSIST_ONLY`: kept by the server when it restarts.
    Persist,
    /// `@a`, `VARIABLE a`: a variable of the user.
    Variable,
}

impl Statement {
    /// The statement and those it holds that run with it, in the order of
    /// the text: a `DELETE` in a common table expression, the query of an
    /// `EXPLAIN ANALYZE`, the statements of a block. The body of a view, of a
    /// routine or of a trigger, and the query of an `EXPLAIN`, run later or
    /// never.
    pub fn executed(&self) -> Vec<&Statement> {
        let mut found = Vec::new();
        collect(Node::Statement(self), &mut found);
        found
    }

    /// Does nothing that runs with it write?
    pub fn is_read(&self) -> bool {
        self.executed()
            .iter()
            .all(|statement| match &statement.kind {
                StatementKind::Query(_) => true,
                StatementKind::Command(command) => command.effect.reads(),
                _ => false,
            })
    }
}

/// Commands that show how a statement runs, or what it gives, without running
/// it.
const PLANS: &[&str] = &["EXPLAIN", "EXPLAIN QUERY PLAN", "DESCRIBE", "DESC"];

fn collect<'a>(node: Node<'a>, found: &mut Vec<&'a Statement>) {
    if let Node::Statement(statement) = node {
        found.push(statement);
        let runs = match &statement.kind {
            // The query of `CREATE TABLE ... AS` runs, that of a view does not.
            StatementKind::Object(object) => matches!(
                object.object,
                ObjectKind::Table | ObjectKind::Schema | ObjectKind::MaterializedView
            ),
            StatementKind::Command(command) => !PLANS.contains(&command.name),
            _ => true,
        };
        if !runs {
            return;
        }
    }
    node.children(&mut |child| collect(child, found));
}
