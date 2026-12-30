//! Expressions.

use super::{Extra, Ident, Name, Query};
use crate::token::{Span, StringKind};

/// Expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// Position.
    pub span: Span,
    /// What it is.
    pub kind: ExprKind,
}

/// Kind of an expression.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// `title`, `b.title`.
    Column(Name),
    /// `*`, `b.*`, with what follows it (`EXCEPT (a)`, `REPLACE (...)`).
    Wildcard {
        /// What it is limited to.
        qualifier: Option<Name>,
        /// Its options.
        extras: Vec<Extra>,
    },
    /// Value written.
    Literal(Literal),
    /// `?`, `$1`, `:name`, `@variable`, `@@variable`, `{name:Type}`.
    Parameter,
    /// `-a`, `NOT a`.
    Unary {
        /// Operator.
        operator: UnaryOperator,
        /// What it applies to.
        operand: Box<Expr>,
    },
    /// `a = b`.
    Binary {
        /// Operator.
        operator: BinaryOperator,
        /// Position of the operator.
        at: Span,
        /// Left side.
        left: Box<Expr>,
        /// Right side.
        right: Box<Expr>,
    },
    /// `a AND b AND c`, in one node, however long; `||` too.
    Logical {
        /// Operator.
        operator: LogicalOperator,
        /// Two operands at least.
        operands: Vec<Expr>,
    },
    /// `a IS NULL`, `a IS NOT TRUE`.
    Is {
        /// What is tested.
        operand: Box<Expr>,
        /// `NOT`.
        negated: bool,
        /// The test.
        test: IsTest,
    },
    /// `a BETWEEN b AND c`.
    Between {
        /// What is tested.
        operand: Box<Expr>,
        /// `NOT`.
        negated: bool,
        /// `SYMMETRIC`.
        symmetric: bool,
        /// Lower bound.
        low: Box<Expr>,
        /// Upper bound.
        high: Box<Expr>,
    },
    /// `a IN (1, 2)`.
    In {
        /// What is tested.
        operand: Box<Expr>,
        /// `NOT`.
        negated: bool,
        /// `GLOBAL IN` (ClickHouse).
        global: bool,
        /// Where it is looked for.
        list: InList,
    },
    /// `a LIKE 'x%' ESCAPE '!'`.
    Like {
        /// What is tested.
        operand: Box<Expr>,
        /// `NOT`.
        negated: bool,
        /// `LIKE` or another match by words.
        operator: LikeOperator,
        /// Pattern.
        pattern: Box<Expr>,
        /// Character after `ESCAPE`.
        escape: Option<Box<Expr>>,
    },
    /// `ANY (...)`, `ALL (...)` on the right of a comparison.
    Quantified {
        /// `ANY`, `SOME` or `ALL`.
        quantifier: Quantifier,
        /// A query, or an array.
        operand: Box<Expr>,
    },
    /// `CASE a WHEN b THEN c ELSE d END`.
    Case {
        /// What the branches compare, without which they are conditions.
        operand: Option<Box<Expr>>,
        /// Branches.
        branches: Vec<When>,
        /// `ELSE`.
        otherwise: Option<Box<Expr>>,
    },
    /// `CAST(a AS int)`, `a::int`.
    Cast {
        /// How it is written.
        form: CastForm,
        /// What is converted.
        operand: Box<Expr>,
        /// Type asked for.
        data_type: DataType,
        /// `FORMAT`, `AT TIME ZONE`, `ARRAY`...
        extras: Vec<Extra>,
    },
    /// Call of a function, `COUNT(*)`, `CURRENT_DATE` with its parentheses.
    Function(Box<Function>),
    /// `EXISTS (SELECT ...)`.
    Exists(Box<Query>),
    /// `(SELECT ...)` as a value.
    Subquery(Box<Query>),
    /// `(a)`.
    Nested(Box<Expr>),
    /// `a AS b` inside an expression (ClickHouse).
    Named {
        /// The value.
        operand: Box<Expr>,
        /// Its name.
        name: Ident,
    },
    /// `(a, b)`, `ROW(a, b)`.
    Row(Vec<Expr>),
    /// `[1, 2]`, `ARRAY[1, 2]`.
    Array(Vec<Expr>),
    /// `ARRAY(SELECT ...)`.
    ArrayQuery(Box<Query>),
    /// `{'a': 1}`, `MAP {...}`: each key with its value.
    Struct(Vec<(Expr, Expr)>),
    /// `[x * 2 FOR x IN list IF x > 1]` (DuckDB).
    Comprehension {
        /// Value of each element.
        value: Box<Expr>,
        /// Names given to the element.
        names: Vec<Ident>,
        /// The list.
        list: Box<Expr>,
        /// `IF`.
        condition: Option<Box<Expr>>,
    },
    /// `x -> x + 1`, `(x, y) -> x + y`, `lambda x: x + 1`.
    Lambda {
        /// Its parameters.
        parameters: Vec<Ident>,
        /// Its value.
        body: Box<Expr>,
    },
    /// `a[1]`.
    Element {
        /// The array or the map.
        operand: Box<Expr>,
        /// Position or key.
        index: Box<Expr>,
    },
    /// `a[1:2]`, whose bounds may be missing.
    Slice {
        /// The array.
        operand: Box<Expr>,
        /// First, last, and step (DuckDB).
        bounds: Vec<Option<Expr>>,
    },
    /// `(a).b`, `t.1`: a field of a value, not a column of a table.
    Field {
        /// The value.
        operand: Box<Expr>,
        /// Its field, `*` for all.
        field: Ident,
    },
    /// `INTERVAL 1 DAY`, `INTERVAL '1 day'`.
    Interval {
        /// The quantity.
        value: Box<Expr>,
        /// Unit written after it, in capitals (`DAY`, `YEAR TO MONTH`),
        /// empty when the quantity holds it.
        unit: String,
    },
    /// `DATE '2026-01-01'`: a type, then a string.
    Typed {
        /// The type.
        data_type: DataType,
        /// The string, a `Literal`.
        value: Box<Expr>,
    },
    /// `a COLLATE c`.
    Collate {
        /// The text.
        operand: Box<Expr>,
        /// The collation.
        collation: Name,
    },
    /// `a AT TIME ZONE z`; without a zone, `a AT LOCAL`.
    AtTimeZone {
        /// The moment.
        operand: Box<Expr>,
        /// The zone.
        zone: Option<Box<Expr>>,
    },
    /// Nothing, where an expression was expected: its error says so.
    Missing,
}

/// Value written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// `NULL`.
    Null,
    /// `TRUE`, `FALSE`.
    Boolean(bool),
    /// A number, as it is written (`1_000`, `0x1F`).
    Number(String),
    /// A string: its content, the escapes resolved.
    String {
        /// Content.
        value: String,
        /// How it is written.
        kind: StringKind,
    },
    /// `DEFAULT`, in the values of a write.
    Default,
}

/// Operator before its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOperator {
    /// `-a`.
    Minus,
    /// `+a`.
    Plus,
    /// `NOT a`, `!a` in MySQL.
    Not,
    /// `~a`.
    BitNot,
    /// `BINARY a` (MySQL, MariaDB).
    Binary,
    /// `PRIOR a`.
    Prior,
    /// Another one, written as in the text (`|/ 16`, `@ -1`).
    Other,
}

/// Operator between two operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOperator {
    /// `=`, `==`.
    Equal,
    /// `<>`, `!=`.
    NotEqual,
    /// `<`.
    Less,
    /// `<=`.
    LessOrEqual,
    /// `>`.
    Greater,
    /// `>=`.
    GreaterOrEqual,
    /// Equality that takes NULL for a value: `<=>`, `IS NOT DISTINCT FROM`,
    /// `IS` of SQLite.
    NullSafeEqual,
    /// Its contrary: `IS DISTINCT FROM`, `IS NOT` of SQLite.
    NullSafeNotEqual,
    /// `a + b`.
    Add,
    /// `a - b`.
    Subtract,
    /// `a * b`.
    Multiply,
    /// `a / b`.
    Divide,
    /// `a DIV b`, `a // b` in DuckDB.
    IntegerDivide,
    /// `a % b`, `a MOD b`.
    Modulo,
    /// `a ^ b` in PostgreSQL, `a ** b`.
    Power,
    /// `a & b`.
    BitAnd,
    /// `a | b`.
    BitOr,
    /// `a ^ b` in MySQL, `a # b` in PostgreSQL.
    BitXor,
    /// `a << b`.
    ShiftLeft,
    /// `a >> b`.
    ShiftRight,
    /// `a -> b` on JSON.
    JsonGet,
    /// `a ->> b`.
    JsonGetText,
    /// `a := b`, or `=` where it assigns.
    Assign,
    /// Match by a regular expression: `REGEXP`, `RLIKE`, `~` in PostgreSQL.
    Matches,
    /// Another one, written as in the text (`@>`, `&&`,
    /// `OPERATOR(pg_catalog.+)`).
    Other,
}

/// Operator whose operands stand side by side in one node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalOperator {
    /// `AND`, `&&` in MySQL.
    And,
    /// `OR`, and `||` in MySQL by default.
    Or,
    /// `XOR` (MySQL, MariaDB).
    Xor,
    /// `||` that joins strings.
    Concat,
}

/// Test after `IS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsTest {
    /// `NULL`; `ISNULL`, `NOTNULL` too.
    Null,
    /// `TRUE`.
    True,
    /// `FALSE`.
    False,
    /// `UNKNOWN`.
    Unknown,
    /// `JSON`, `NORMALIZED`, `DOCUMENT`..., as in the text.
    Other,
}

/// Where `IN` looks.
#[derive(Debug, Clone, PartialEq)]
pub enum InList {
    /// `(1, 2)`.
    Values(Vec<Expr>),
    /// `(SELECT ...)`.
    Query(Box<Query>),
    /// `IN list`: a table (SQLite, ClickHouse) or a value (DuckDB).
    Expr(Box<Expr>),
}

/// Match by words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LikeOperator {
    /// `LIKE`.
    Like,
    /// `ILIKE`.
    ILike,
    /// `SIMILAR TO`.
    SimilarTo,
    /// `REGEXP`, `RLIKE`.
    Regexp,
    /// `GLOB` (SQLite, DuckDB).
    Glob,
    /// `MATCH` (SQLite).
    Match,
    /// `SOUNDS LIKE` (MySQL, MariaDB).
    SoundsLike,
    /// `MEMBER OF` (MySQL).
    MemberOf,
}

/// Quantifier of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantifier {
    /// `ANY`, `SOME`.
    Any,
    /// `ALL`.
    All,
}

/// Branch of a `CASE`.
#[derive(Debug, Clone, PartialEq)]
pub struct When {
    /// After `WHEN`.
    pub condition: Expr,
    /// After `THEN`.
    pub result: Expr,
}

/// How a conversion is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastForm {
    /// `CAST(a AS t)`.
    Cast,
    /// `TRY_CAST(a AS t)`.
    TryCast,
    /// `a::t`.
    Colons,
    /// `CONVERT(a, t)`.
    Convert,
}

/// Type, as it is written.
#[derive(Debug, Clone, PartialEq)]
pub struct DataType {
    /// Position, everything included.
    pub span: Span,
    /// Its name, in capitals without quotes (`DOUBLE PRECISION`, `INT`).
    pub name: String,
    /// What is between its parentheses.
    pub arguments: Vec<TypeArgument>,
    /// Number of `[]` after it, `ARRAY` included.
    pub arrays: usize,
}

/// Argument of a type.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeArgument {
    /// `DECIMAL(10, 2)`, `ENUM('a')`.
    Value(Expr),
    /// `Nullable(UInt8)`, `STRUCT(a int)`: a type, with the name of its field.
    Type(Option<Ident>, DataType),
}

/// Call of a function.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Name.
    pub name: Name,
    /// First parentheses of `quantile(0.9)(a)` (ClickHouse).
    pub parameters: Vec<Expr>,
    /// Its arguments; `None` for a function without parentheses
    /// (`CURRENT_DATE`).
    pub arguments: Option<Arguments>,
    /// `WITHIN GROUP (ORDER BY ...)`.
    pub within_group: Vec<OrderItem>,
    /// `FILTER (WHERE ...)`.
    pub filter: Option<Expr>,
    /// `OVER (...)`, `OVER w`.
    pub over: Option<WindowReference>,
}

/// Arguments of a function.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arguments {
    /// Position, parentheses included.
    pub span: Span,
    /// `DISTINCT`.
    pub distinct: bool,
    /// Arguments.
    pub list: Vec<Argument>,
    /// `ORDER BY`.
    pub order_by: Vec<OrderItem>,
    /// `SEPARATOR ','`, `LIMIT 1`, `IGNORE NULLS`, `COLUMNS (...)`...
    pub extras: Vec<Extra>,
}

/// Argument of a function.
#[derive(Debug, Clone, PartialEq)]
pub struct Argument {
    /// Words before it, in capitals, in a function that has its own syntax:
    /// `FROM` in `TRIM(BOTH ' ' FROM a)`; empty otherwise.
    pub word: String,
    /// Its name, in `f(a => 1)`.
    pub name: Option<Ident>,
    /// Its value.
    pub value: Expr,
}

/// Item of an `ORDER BY`.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderItem {
    /// Position.
    pub span: Span,
    /// What it sorts by.
    pub expr: Expr,
    /// `DESC`: `Some(true)`, `ASC`: `Some(false)`.
    pub descending: Option<bool>,
    /// `NULLS FIRST`: `Some(true)`, `NULLS LAST`: `Some(false)`.
    pub nulls_first: Option<bool>,
    /// `COLLATE`, `USING <`, `WITH FILL`...
    pub extras: Vec<Extra>,
}

/// Window of a function.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowReference {
    /// `OVER w`.
    Named(Ident),
    /// `OVER (...)`.
    Inline(Window),
}

/// Definition of a window.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Position, parentheses included.
    pub span: Span,
    /// Window it starts from.
    pub base: Option<Ident>,
    /// `PARTITION BY`.
    pub partition_by: Vec<Expr>,
    /// `ORDER BY`.
    pub order_by: Vec<OrderItem>,
    /// `ROWS BETWEEN ... AND ...`: `name` is `ROWS`, `RANGE` or `GROUPS`.
    pub frame: Option<Extra>,
}
