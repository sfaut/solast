# Write code with Solast

A short guide for who writes code with Solast, a person or a language model: which call for which need, and what goes wrong easily. Every example is a whole one, and is run by the tests.

The [manual](https://sfaut.github.io/solast/) goes further, page by page. A language model reads the same pages in Markdown, listed in [`llms.txt`](https://sfaut.github.io/solast/llms.txt).

```rust
use solast::{Dialect, Engine, Script};

let text = "SELECT title FROM book WHERE year > 1950";
let script = Script::new(text, Dialect::latest(Engine::Postgresql));
for statement in script.statements() {
    assert_eq!(statement.errors, []);
    println!("{:#?}", statement.tree);
}
```

## Method

1. Choose the `Engine`: `MySql`, `MariaDb`, `Postgresql`, `Sqlite`, `Duckdb`, `Clickhouse`. MySQL and MariaDB are two engines.
2. Give the version of the server when it is known, with `Dialect::parse(engine, "8.0.36")`; else take `Dialect::latest(engine)`.
3. Make a `Script`, then call `statements()` once, and keep what it returns: the tree is borrowed from there.
4. Look at `errors` before trusting the tree: reading never fails, and gives what it could read.
5. To know the shape of a tree, print it (`{:#?}`) rather than guess the names of its fields.

## Which call

| Need | Call |
| --- | --- |
| Cut a script into statements | `Script::new(text, dialect).statements()` |
| Read a text sent to the server as it is, without `DELIMITER` | `Script::received(text, dialect)` |
| Know what a statement is | `statement.tree.kind` |
| Know the tables read and written | `statement.tree.tables()` |
| Tell a mistake, and its place | `statement.errors` |
| Tell what the version does not have | `statement.version_issues` |
| Find every node of a kind | `Node::Statement(&statement.tree).walk(...)` |
| Get the text of a node | `node.span.of(text)` |
| Limit the rows of a query | `Edit::new(&script).set_limit(query, 100)` |
| Put a query in place of a table | `Edit::new(&script).add_cte(query, "book", "SELECT ...")` |
| Change any part of a text | `edit.replace(span, "...")`, `insert`, `remove`, then `finish()` |
| Write a query for another engine | `script.write_for(target, WriteOptions::default())` |
| Quote a name or a string | `dialect.quote_name(name)`, `dialect.quote_string(value)` |

## What goes wrong easily

- **A `Span` counts bytes**, as Rust does. An editor in a browser counts otherwise: `span.to_utf16(text)`.
- **`StatementKind::Unknown` is not a read**: nothing proves what the statement does.
- **`errors` and `version_issues` are apart.** `VALUES ROW(1)` for MySQL 8.0.18 has no error, and one version issue.
- **A version out of those supported is accepted**, and read as the nearest one: `dialect.warning()` says so.
- **Change a query with `Edit`**, never by searching words in its text: `LIMIT` can stand in a string, a comment or a subquery.
- **The spans of an `Edit` are those of the first text**, even after several changes. Make them all, then call `finish()` once.
- **`write_for` gives an error for what the target does not have**: show it, and do not fall back on the first text.
- **It gives warnings with its text** for what may give another value in the target: show them, or ask for `strict` to refuse the text. `DifferentValue` tells a function that has the same name in the target and another value. The functions that it does not know, and the types, stay as they are.
- **Solast knows no database**: neither whether a table exists, nor the type of a column.

## Accept only what reads

A `SELECT` can write, through a `WITH` of PostgreSQL for instance, and an `EXPLAIN ANALYZE` runs what it explains. The kind of the statement is not enough: look at the tables written, and inside the commands.

```rust
use solast::tree::{Statement, StatementKind};
use solast::{Dialect, Engine, Script};

fn reads(statement: &Statement) -> bool {
    match &statement.kind {
        StatementKind::Query(_) => statement.tables().written.is_empty(),
        StatementKind::Command(command) => {
            command.effect.reads() && command.body.iter().all(reads)
        }
        _ => false,
    }
}

fn accepts(text: &str) -> bool {
    let script = Script::new(text, Dialect::latest(Engine::Postgresql));
    let statements = script.statements();
    statements
        .iter()
        .all(|statement| statement.errors.is_empty() && reads(&statement.tree))
}

assert!(accepts("SELECT title FROM book; EXPLAIN SELECT 1"));
assert!(!accepts("DELETE FROM loan"));
assert!(!accepts("WITH gone AS (DELETE FROM loan RETURNING id) SELECT * FROM gone"));
assert!(!accepts("EXPLAIN ANALYZE DELETE FROM loan"));
assert!(!accepts("SELECT 1; FROBNICATE book"));
```

A function called by a query can still write: only the server knows. Give the connection an account that may only read, too.

## Change every query of a script

```rust
use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "SELECT title FROM book; -- the shelf\nSELECT name FROM author LIMIT 5000",
    Dialect::latest(Engine::MySql),
);
let statements = script.statements();
let mut edit = Edit::new(&script);
for statement in &statements {
    if let StatementKind::Query(query) = &statement.tree.kind {
        edit.set_limit(query, 100);
    }
}
assert_eq!(
    edit.finish().text,
    "SELECT title FROM book LIMIT 100; -- the shelf\nSELECT name FROM author LIMIT 100",
);
```

## Write for another engine, or say why not

```rust
use solast::{Dialect, Engine, Script, WriteOptions};

fn for_sqlite(text: &str) -> Result<String, String> {
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    match script.write_for(Dialect::latest(Engine::Sqlite), WriteOptions::default()) {
        Ok(written) => Ok(written.text),
        Err(errors) => Err(errors
            .iter()
            .map(|error| format!("{error}, at byte {}", error.span.start))
            .collect::<Vec<_>>()
            .join(", ")),
    }
}

assert_eq!(
    for_sqlite("SELECT a <=> b FROM book"),
    Ok("SELECT a IS b FROM book".to_string()),
);
assert_eq!(for_sqlite("SELECT a DIV b"), Err("SQLite has no equal for `DIV`, at byte 9".to_string()));
```
