//! What the `README.md` shows beside its Rust examples, which run as
//! documentation tests: the tree of a query, and the SQL before and after.

use solast::{Dialect, Engine, Script};

const README: &str = include_str!("../../README.md");

/// Blocks of code of the `README.md`: their language and their text.
fn blocks() -> Vec<(&'static str, &'static str)> {
    README
        .split("```")
        .skip(1)
        .step_by(2)
        .filter_map(|block| block.split_once('\n'))
        .map(|(language, text)| (language.trim_end(), text))
        .collect()
}

/// Tree as the `README.md` shows it: a position on one line, and nothing of
/// what the query does not have.
fn short(tree: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut rest = tree.lines();
    while let Some(line) = rest.next() {
        if let Some(start) = line.strip_suffix("Span {") {
            let mut bound = || {
                let line = rest.next().unwrap();
                line.trim_matches(|sign: char| !sign.is_ascii_digit())
            };
            let (from, to) = (bound(), bound());
            rest.next();
            lines.push(format!("{start}{from}..{to},"));
        } else if ![": None,", ": [],", ": false,"]
            .iter()
            .any(|absent| line.ends_with(absent))
        {
            lines.push(line.to_string());
        }
    }
    lines.join("\n")
}

#[test]
fn shows_the_tree_that_is_read() {
    let blocks = blocks();
    let shown = blocks
        .iter()
        .position(|(_, text)| text.starts_with("Statement {"))
        .expect("the tree of a query");
    let (_, sql) = blocks[shown - 1];
    let script = Script::new(sql, Dialect::latest(Engine::PostgreSql));
    let tree = short(&format!("{:#?}", script.statements()[0].tree));
    assert_eq!(blocks[shown].1.trim_end(), tree, "expected:\n{tree}");
}

/// The SQL shown before and after is that of the Rust example that follows.
#[test]
fn shows_the_sql_of_its_examples() {
    let mut compared = 0;
    for pair in blocks().windows(2) {
        let [("sql", sql), ("rust", code)] = pair else {
            continue;
        };
        for line in sql.lines().filter(|line| !line.starts_with("-- ")) {
            assert!(code.contains(line), "not in the example: {line}");
            compared += 1;
        }
    }
    assert!(compared > 0);
}

/// The module and its JavaScript are the files that the CI builds and runs.
#[test]
fn shows_the_files_of_the_web_assembly_example() {
    let module = include_str!("../../examples/wasm.rs");
    let code = &module[module.find("use std").unwrap()..];
    for shown in [code, include_str!("../../examples/wasm.mjs")] {
        assert!(blocks().iter().any(|(_, text)| *text == shown), "{shown}");
    }
}
