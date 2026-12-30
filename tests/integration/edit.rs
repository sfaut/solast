//! Changes of a text.

use solast::tree::{Node, Query, StatementKind};
use solast::{Dialect, Edit, Engine, Script};

/// Text of the only query of `text`, once `change` made.
fn edited(engine: Engine, text: &str, change: impl Fn(&mut Edit, &Query)) -> String {
    let script = Script::new(text, Dialect::latest(engine));
    let statements = script.statements();
    let StatementKind::Query(query) = &statements[0].tree.kind else {
        panic!("a query: {text}");
    };
    let mut edit = Edit::new(&script);
    change(&mut edit, query);
    edit.finish().text
}

#[test]
fn sets_the_limit_and_leaves_the_rest() {
    use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql};
    for (engine, text, expected) in [
        (
            MySql,
            "select a  from t -- end",
            "select a  from t LIMIT 9 -- end",
        ),
        (MySql, "SELECT a FROM t;", "SELECT a FROM t LIMIT 9;"),
        (
            MySql,
            "SELECT a FROM t LIMIT 5, 10",
            "SELECT a FROM t LIMIT 5, 9",
        ),
        (
            MySql,
            "SELECT a FROM t LIMIT 10 OFFSET 5",
            "SELECT a FROM t LIMIT 9 OFFSET 5",
        ),
        (
            MySql,
            "SELECT a FROM t /* b */ FOR UPDATE",
            "SELECT a FROM t LIMIT 9 /* b */ FOR UPDATE",
        ),
        (
            MySql,
            "SELECT 1 UNION SELECT 2",
            "SELECT 1 UNION SELECT 2 LIMIT 9",
        ),
        (MySql, "(SELECT 1 LIMIT 1)", "(SELECT 1 LIMIT 1) LIMIT 9"),
        (
            MariaDb,
            "SELECT a FROM t PROCEDURE ANALYSE()",
            "SELECT a FROM t LIMIT 9 PROCEDURE ANALYSE()",
        ),
        (
            Postgresql,
            "SELECT a FROM t LIMIT ALL OFFSET 2",
            "SELECT a FROM t LIMIT 9 OFFSET 2",
        ),
        (
            Postgresql,
            "SELECT a FROM t OFFSET 2",
            "SELECT a FROM t LIMIT 9 OFFSET 2",
        ),
        (
            Postgresql,
            "SELECT a FROM t FETCH FIRST 5 ROWS ONLY",
            "SELECT a FROM t FETCH FIRST 9 ROWS ONLY",
        ),
        (Duckdb, "FROM t", "FROM t LIMIT 9"),
        (
            Clickhouse,
            "SELECT a FROM t LIMIT 1 BY a SETTINGS b = 1",
            "SELECT a FROM t LIMIT 1 BY a LIMIT 9 SETTINGS b = 1",
        ),
        (
            Clickhouse,
            "FROM t |> WHERE a SETTINGS b = 1",
            "FROM t |> WHERE a |> LIMIT 9 SETTINGS b = 1",
        ),
        (Clickhouse, "FROM t |> LIMIT 5", "FROM t |> LIMIT 9"),
    ] {
        let limited = edited(engine, text, |edit, query| {
            edit.set_limit(query, 9);
        });
        assert_eq!(limited, expected, "{engine}: {text}");
    }
}

#[test]
fn adds_a_common_table_expression() {
    let add = |text| {
        edited(Engine::MySql, text, |edit, query| {
            edit.add_cte(query, "found", "SELECT 1");
        })
    };
    assert_eq!(
        add("SELECT * FROM found"),
        "WITH `found` AS (SELECT 1) SELECT * FROM found"
    );
    assert_eq!(
        add("WITH a AS (SELECT * FROM found) SELECT * FROM a"),
        "WITH `found` AS (SELECT 1), a AS (SELECT * FROM found) SELECT * FROM a"
    );
}

#[test]
fn renames_the_tables_and_finds_the_origin_of_a_position() {
    let text = "SELECT é, x FROM book JOIN book ON y";
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    let statements = script.statements();
    let mut edit = Edit::new(&script);
    for name in statements[0].tree.tables().read {
        edit.replace(name.span, "library.old_book");
    }
    let edited = edit.finish();
    assert_eq!(
        edited.text,
        "SELECT é, x FROM library.old_book JOIN library.old_book ON y"
    );
    let origin = |word: &str| &text[edited.origin(edited.text.rfind(word).unwrap())..];
    assert_eq!(origin("y"), "y");
    assert_eq!(origin("JOIN"), "JOIN book ON y");
    assert_eq!(origin("library"), "book ON y");
    assert_eq!(origin("x FROM"), "x FROM book JOIN book ON y");
}

#[test]
fn every_node_covers_what_it_holds() {
    for (engine, text) in crate::common::commands() {
        for statement in Script::new(text, Dialect::latest(engine)).statements() {
            Node::Statement(&statement.tree).walk(&mut |node| {
                let span = node.span();
                assert!(text.is_char_boundary(span.start) && span.end <= text.len());
                node.children(&mut |child| {
                    let child = child.span();
                    assert!(
                        child.start >= span.start && child.end <= span.end,
                        "{engine}: {:?} in {:?}",
                        &text[child.start..child.end],
                        &text[span.start..span.end]
                    );
                });
                true
            });
        }
    }
}
