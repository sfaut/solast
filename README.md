# Solast

A SQL parser for MySQL, MariaDB, PostgreSQL, SQLite, DuckDB and ClickHouse, version by version, written in Rust. It gives the tree of a text, says which tables it reads and writes, tells where it is wrong, changes a query without touching the rest, and writes it for another engine.

- **Every command** of the six engines, from `SELECT` to `GRANT` and `CREATE TRIGGER`.
- **The version counts**: `VALUES ROW(1)` is read for MySQL 8.0.19, and reported for MySQL 8.0.18.
- **Nothing is lost**: comments, spaces, case and positions are kept. A text that is read then written comes back byte for byte.
- **Never a global failure**: a wrong text gives the tree of what is right, and its errors with their positions.
- **No dependency.** `serde` is an option.

## Install

Solast is not on crates.io yet. From its repository:

```toml
[dependencies]
solast = { git = "https://github.com/sfaut/solast" }
```

It needs Rust 1.88 or later, and compiles to WebAssembly.

## Read

```rust
use solast::{Dialect, Engine, Script};

let mysql = Dialect::parse(Engine::MySql, "8.4.3")?;
let script = Script::new(
    "SELECT b.title, a.name
     FROM book b JOIN author a ON a.id = b.author_id;
     DELETE FROM loan WHERE returned = 1",
    mysql,
);
let statements = script.statements();

let tables = statements[0].tree.tables();
assert_eq!(tables.read.len(), 2);
assert!(statements[0].tree.is_read());

// The second one writes.
assert!(!statements[1].tree.is_read());
assert_eq!(statements[1].tree.tables().written[0].last().value, "loan");
# Ok::<(), solast::InvalidVersion>(())
```

`tree` is an ordinary Rust structure (`solast::tree`), that a `match` goes through. The same operator is read as its engine reads it: `a || b` joins two texts in PostgreSQL, and is an `OR` in MySQL.

## Find what is wrong

```rust
use solast::{Dialect, Engine, ErrorCode, Script};

let text = "SELECT title, FROM book";
let script = Script::new(text, Dialect::latest(Engine::MySql));
let error = &script.statements()[0].errors[0];
assert_eq!(error.code, ErrorCode::ExpectedExpression);
assert_eq!(&text[error.span.start..], "FROM book");
```

An error is a code and a position: the words are yours, in the language of your users. `Span::to_utf16` gives the position that an editor in a browser counts.

A form that the version does not have is no error of syntax. It is told apart, with the versions that have it:

```rust
use solast::{Dialect, Engine, Script};

let old = Dialect::parse(Engine::MySql, "8.0.18")?;
let statement = &Script::new("VALUES ROW(1)", old).statements()[0];
assert_eq!(statement.errors, []);
assert_eq!(statement.version_issues[0].feature, "VALUES ROW");
# Ok::<(), solast::InvalidVersion>(())
```

## Change a query

Only what changes is written again: the comment stays, and so does the case.

```rust
use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "select title from book -- the whole shelf",
    Dialect::latest(Engine::Postgresql),
);
let statements = script.statements();
if let StatementKind::Query(query) = &statements[0].tree.kind {
    let edited = Edit::new(&script).set_limit(query, 100).finish();
    assert_eq!(edited.text, "select title from book LIMIT 100 -- the whole shelf");
}
```

`Edited::origin` takes a position of the new text back to the original one: the error of a server falls on the right word.

## Write for another engine

```rust
use solast::{Dialect, Engine, Script};

let mysql = Dialect::latest(Engine::MySql);
let postgresql = Dialect::latest(Engine::Postgresql);

let script = Script::new("SELECT `title` FROM book LIMIT 5, 10", mysql);
assert_eq!(
    script.write_for(postgresql).unwrap().text,
    r#"SELECT "title" FROM book LIMIT 10 OFFSET 5"#,
);

// What the target does not have is an error, never an approximation.
let script = Script::new("SELECT * FROM book PROCEDURE ANALYSE()", Dialect::latest(Engine::MariaDb));
assert!(script.write_for(postgresql).is_err());
```

The spelling changes: quotes, operators, casts, limits. The names of the functions and of the types stay as they are.

## Versions

| Engine     | From   | To          |
| ---------- | ------ | ----------- |
| MySQL      | 8.0.0  | 26.10.0     |
| MariaDB    | 10.5   | 13.0.2      |
| PostgreSQL | 12.0   | 19.0        |
| SQLite     | 3.26   | 3.54.1      |
| DuckDB     | 2.0    | 2.0.1       |
| ClickHouse | 25.3   | 26.12.4.14  |

Another version is read with the rules of the nearest one, and `Dialect::warning` says so.

## What it does not do

- It does not check that a table or a column exists, nor the types: it reads what is written.
- It is more lenient than a server on the options of the commands: a value that an option does not take can go unnoticed. A statement that it does not recognise is told as such, never taken for a read.
- The body of a PL/pgSQL routine is kept as a text.
- It is young: in v0.x, a minor version may change the API.

## Origin

Solast was born in [Prisme](https://github.com/sfaut/prisme), a SQL notebook for these six engines. Prisme first read its queries with [`sqlparser`](https://github.com/apache/datafusion-sqlparser-rs), a fine library, open to many dialects, which carried it for eleven weeks. The need then changed: every command of six engines, version by version, without losing a comma. That is another tool, and here it is.

## License

[MIT](https://github.com/sfaut/solast/blob/master/LICENSE), Sébastien Faut.
