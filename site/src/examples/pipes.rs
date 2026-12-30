use solast::tree::{Body, ExprKind, LogicalOperator, StatementKind};
use solast::{Dialect, Engine, Script};

fn operator(engine: Engine) -> Option<LogicalOperator> {
    let script = Script::new("SELECT a || b", Dialect::latest(engine));
    let statements = script.statements();
    let StatementKind::Query(query) = &statements[0].tree.kind else {
        return None;
    };
    let Body::Select(select) = &query.body else {
        return None;
    };
    match &select.items[0].expr.kind {
        ExprKind::Logical { operator, .. } => Some(*operator),
        _ => None,
    }
}

fn main() {
    assert_eq!(operator(Engine::Postgresql), Some(LogicalOperator::Concat));
    assert_eq!(operator(Engine::MySql), Some(LogicalOperator::Or));
}
