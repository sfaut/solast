//! Expression written with all its parentheses, which show how it is read.

use solast::tree::{Expr, ExprKind, InList, LogicalOperator, UnaryOperator};

/// The expression `expr` of `text`, each operation between parentheses. What
/// is not an operation is written as in the text.
pub(crate) fn shape(expr: &Expr, text: &str) -> String {
    let one = |expr: &Expr| shape(expr, text);
    let not = |negated: bool| if negated { "NOT " } else { "" };
    match &expr.kind {
        ExprKind::Nested(inner) => one(inner),
        ExprKind::Unary { operator, operand } => {
            let operator = match operator {
                UnaryOperator::Not => "NOT ",
                UnaryOperator::Minus => "- ",
                UnaryOperator::Plus => "+ ",
                UnaryOperator::BitNot => "~ ",
                UnaryOperator::Binary => "BINARY ",
                _ => "? ",
            };
            format!("({operator}{})", one(operand))
        }
        ExprKind::Binary {
            at, left, right, ..
        } => format!("({} {} {})", one(left), at.of(text), one(right)),
        ExprKind::Logical { operator, operands } => {
            let operator = match operator {
                LogicalOperator::And => " AND ",
                LogicalOperator::Or => " OR ",
                LogicalOperator::Xor => " XOR ",
                LogicalOperator::Concat => " || ",
            };
            let operands: Vec<String> = operands.iter().map(one).collect();
            format!("({})", operands.join(operator))
        }
        ExprKind::Is {
            operand,
            negated,
            test,
        } => format!(
            "({} IS {}{})",
            one(operand),
            not(*negated),
            format!("{test:?}").to_uppercase()
        ),
        ExprKind::Between {
            operand,
            negated,
            low,
            high,
            ..
        } => format!(
            "({} {}BETWEEN {} AND {})",
            one(operand),
            not(*negated),
            one(low),
            one(high)
        ),
        ExprKind::In {
            operand,
            negated,
            list: InList::Values(values),
            ..
        } => {
            let values: Vec<String> = values.iter().map(one).collect();
            format!(
                "({} {}IN ({}))",
                one(operand),
                not(*negated),
                values.join(", ")
            )
        }
        ExprKind::Like {
            operand,
            negated,
            operator,
            pattern,
            ..
        } => format!(
            "({} {}{} {})",
            one(operand),
            not(*negated),
            format!("{operator:?}").to_uppercase(),
            one(pattern)
        ),
        ExprKind::Cast {
            operand, data_type, ..
        } => format!("CAST({} AS {})", one(operand), data_type.span.of(text)),
        ExprKind::Element { operand, index } => format!("({})[{}]", one(operand), one(index)),
        ExprKind::Lambda { parameters, body } => {
            let names: Vec<&str> = parameters.iter().map(|name| name.value.as_str()).collect();
            format!("(({}) -> {})", names.join(", "), one(body))
        }
        ExprKind::Collate { operand, collation } => {
            format!("({} COLLATE {})", one(operand), collation.span.of(text))
        }
        ExprKind::Missing => "<missing>".to_string(),
        _ => expr.span.of(text).to_string(),
    }
}
