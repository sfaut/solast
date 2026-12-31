use solast::tree::{ExprKind, Node};
use solast::{Dialect, Engine, Script};

fn main() {
    let text = "SELECT UPPER(title) FROM book
        WHERE price > (SELECT AVG(price) FROM book)";
    let script = Script::new(text, Dialect::latest(Engine::PostgreSql));
    let statements = script.statements();

    let mut functions = Vec::new();
    Node::Statement(&statements[0].tree).walk(&mut |node| {
        if let Node::Expr(expr) = node
            && let ExprKind::Function(function) = &expr.kind
        {
            functions.push(function.name.span.of(text));
        }
        true // `false` leaves aside what the node holds.
    });
    assert_eq!(functions, ["UPPER", "AVG"]);
}
