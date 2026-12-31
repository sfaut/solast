# Solast

A SQL parser for MySQL, MariaDB, PostgreSQL, SQLite, DuckDB and ClickHouse, version by version, written in Rust. It gives the tree of a text, says which tables it reads and writes, tells where it is wrong, changes a query without touching the rest, and writes it for another engine.

- **Every command** of the six engines, from `SELECT` to `GRANT` and `CREATE TRIGGER`.
- **The version counts**: `VALUES ROW(1)` is read for MySQL 8.0.19, and reported for MySQL 8.0.18.
- **Nothing is lost**: comments, spaces, case and positions are kept. A text that is read then written comes back byte for byte.
- **Never a global failure**: a wrong text gives the tree of what is right, and its errors with their positions.
- **No dependency.** `serde` is an option.

[Documentation](https://sfaut.github.io/solast/) and [playground](https://sfaut.github.io/solast/playground/), to try it in your browser.

## Install

```sh
cargo add solast
```

It needs Rust 1.88 or later, and compiles to WebAssembly. The examples below are written for the 2024 edition of Rust.

## With an AI assistant

[`docs/GUIDE.md`](https://github.com/sfaut/solast/blob/master/docs/GUIDE.md) is written for a language model too: which call for which need, and what goes wrong easily. Give it to your assistant, or [`llms.txt`](https://sfaut.github.io/solast/llms.txt), which lists every page of the manual in Markdown.

## From a text to its tree

This query:

```sql
SELECT title FROM book WHERE year > 1950
```

gives this tree:

```text
Statement {
    span: 0..40,
    kind: Query(
        Query {
            span: 0..40,
            body: Select(
                Select {
                    span: 0..40,
                    items: [
                        SelectItem {
                            span: 7..12,
                            expr: Expr {
                                span: 7..12,
                                kind: Column(
                                    Name {
                                        span: 7..12,
                                        parts: [
                                            Ident {
                                                span: 7..12,
                                                value: "title",
                                            },
                                        ],
                                    },
                                ),
                            },
                        },
                    ],
                    from: [
                        Table {
                            span: 18..22,
                            kind: Name(
                                Name {
                                    span: 18..22,
                                    parts: [
                                        Ident {
                                            span: 18..22,
                                            value: "book",
                                        },
                                    ],
                                },
                            ),
                        },
                    ],
                    filter: Some(
                        Expr {
                            span: 29..40,
                            kind: Binary {
                                operator: Greater,
                                at: 34..35,
                                left: Expr {
                                    span: 29..33,
                                    kind: Column(
                                        Name {
                                            span: 29..33,
                                            parts: [
                                                Ident {
                                                    span: 29..33,
                                                    value: "year",
                                                },
                                            ],
                                        },
                                    ),
                                },
                                right: Expr {
                                    span: 36..40,
                                    kind: Literal(
                                        Number(
                                            "1950",
                                        ),
                                    ),
                                },
                            },
                        },
                    ),
                },
            ),
        },
    ),
}
```

It is shown here without what the query does not have (`limit: None`, `group_by: []`), and with each position on one line: `29..40` is `year > 1950`. The whole tree of any text:

```sh
cargo run --example tree -- postgresql "SELECT title FROM book WHERE year > 1950"
```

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

## Explore a tree

`Node::walk` goes through a tree at any depth, and `Span::of` gives the text of a node. Here, the columns and the functions of a query, those of its subquery included:

```rust
use solast::tree::{ExprKind, Node};
use solast::{Dialect, Engine, Script};

let text = "SELECT UPPER(title) FROM book
            WHERE price > (SELECT AVG(price) FROM book)";
let script = Script::new(text, Dialect::latest(Engine::PostgreSql));
let statements = script.statements();

let (mut columns, mut functions) = (Vec::new(), Vec::new());
Node::Statement(&statements[0].tree).walk(&mut |node| {
    if let Node::Expr(expr) = node {
        match &expr.kind {
            ExprKind::Column(name) => columns.push(name.span.of(text)),
            ExprKind::Function(function) => functions.push(function.name.span.of(text)),
            _ => {}
        }
    }
    true // `false` leaves aside what the node holds.
});
assert_eq!(columns, ["title", "price", "price"]);
assert_eq!(functions, ["UPPER", "AVG"]);
```

A `match` finds a precise place. Here, the writes that would touch every row:

```rust
use solast::tree::StatementKind;
use solast::{Dialect, Engine, Script};

let text = "UPDATE book SET price = 0;
            DELETE FROM loan WHERE returned = 1;
            DELETE FROM author";
let script = Script::new(text, Dialect::latest(Engine::MySql));
let mut dangerous = Vec::new();
for statement in script.statements() {
    let filter = match &statement.tree.kind {
        StatementKind::Update(update) => &update.filter,
        StatementKind::Delete(delete) => &delete.filter,
        _ => continue,
    };
    if filter.is_none() {
        dangerous.push(statement.tree.span.of(text));
    }
}
assert_eq!(dangerous, ["UPDATE book SET price = 0", "DELETE FROM author"]);
```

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

Only what changes is written again: the comment stays, and so does the case. `Edit` takes several changes, and makes them all at once.

### Limit its rows

```sql
-- Before
select title from book -- the whole shelf
-- After
select title from book LIMIT 100 -- the whole shelf
```

```rust
use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "select title from book -- the whole shelf",
    Dialect::latest(Engine::PostgreSql),
);
let statements = script.statements();
if let StatementKind::Query(query) = &statements[0].tree.kind {
    let edited = Edit::new(&script).set_limit(query, 100).finish();
    assert_eq!(edited.text, "select title from book LIMIT 100 -- the whole shelf");
}
```

A limit already there is replaced, and its `OFFSET` stays.

### Add a condition

```sql
-- Before
SELECT title FROM book WHERE year > 1950 OR signed ORDER BY title
-- After
SELECT title FROM book WHERE (year > 1950 OR signed) AND library_id = 7 ORDER BY title
```

```rust
use solast::tree::{Body, StatementKind};
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "SELECT title FROM book WHERE year > 1950 OR signed ORDER BY title",
    Dialect::latest(Engine::PostgreSql),
);
let statements = script.statements();
let mut edit = Edit::new(&script);
if let StatementKind::Query(query) = &statements[0].tree.kind
    && let Body::Select(select) = &query.body
    && let Some(filter) = &select.filter
{
    edit.insert(filter.span.start, "(");
    edit.insert(filter.span.end, ") AND library_id = 7");
}
assert_eq!(
    edit.finish().text,
    "SELECT title FROM book WHERE (year > 1950 OR signed) AND library_id = 7 ORDER BY title",
);
```

### Rename a table

```sql
-- Before
SELECT b.title FROM book b JOIN loan ON loan.book_id = b.id
-- After
SELECT b.title FROM archive.book b JOIN loan ON loan.book_id = b.id
```

```rust
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "SELECT b.title FROM book b JOIN loan ON loan.book_id = b.id",
    Dialect::latest(Engine::MySql),
);
let statements = script.statements();
let mut edit = Edit::new(&script);
for name in statements[0].tree.tables().read {
    if name.is("book") {
        edit.replace(name.span, "archive.book");
    }
}
assert_eq!(
    edit.finish().text,
    "SELECT b.title FROM archive.book b JOIN loan ON loan.book_id = b.id",
);
```

`tables` gives the tables alone: the column `loan.book_id` is not taken for one. A column qualified by the name of the table, `book.title`, is an `ExprKind::Column`, to rename apart.

### Replace the values

To group the queries of a log that differ only by their values:

```sql
-- Before
SELECT title FROM book WHERE year > 1950 AND genre IN ('poetry', 'essay')
-- After
SELECT title FROM book WHERE year > ? AND genre IN (?, ?)
```

```rust
use solast::tree::{ExprKind, Literal, Node};
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new(
    "SELECT title FROM book WHERE year > 1950 AND genre IN ('poetry', 'essay')",
    Dialect::latest(Engine::MySql),
);
let statements = script.statements();
let mut edit = Edit::new(&script);
Node::Statement(&statements[0].tree).walk(&mut |node| {
    if let Node::Expr(expr) = node
        && let ExprKind::Literal(Literal::Number(_) | Literal::String { .. }) = &expr.kind
    {
        edit.replace(expr.span, "?");
    }
    true
});
assert_eq!(
    edit.finish().text,
    "SELECT title FROM book WHERE year > ? AND genre IN (?, ?)",
);
```

### Put a query in place of a table

```sql
-- Before
SELECT title FROM book
-- After
WITH "book" AS (SELECT 'Emma' AS title) SELECT title FROM book
```

```rust
use solast::tree::StatementKind;
use solast::{Dialect, Edit, Engine, Script};

let script = Script::new("SELECT title FROM book", Dialect::latest(Engine::PostgreSql));
let statements = script.statements();
if let StatementKind::Query(query) = &statements[0].tree.kind {
    let edited = Edit::new(&script)
        .add_cte(query, "book", "SELECT 'Emma' AS title")
        .finish();
    assert_eq!(
        edited.text,
        r#"WITH "book" AS (SELECT 'Emma' AS title) SELECT title FROM book"#,
    );
}
```

### Go back to the original text

`Edited::origin` takes a position of the new text back to the original one: the error of a server falls on the right word.

```rust
use solast::{Dialect, Edit, Engine, Script};

let text = "SELECT title FROM book WHERE yaer > 1950";
let script = Script::new(text, Dialect::latest(Engine::MySql));
let statements = script.statements();
let mut edit = Edit::new(&script);
edit.replace(statements[0].tree.tables().read[0].span, "archive.book");
let edited = edit.finish();
assert_eq!(edited.text, "SELECT title FROM archive.book WHERE yaer > 1950");

// The server does not know `yaer`, at the byte 37 of what it received.
assert!(edited.text[37..].starts_with("yaer"));
assert!(text[edited.origin(37)..].starts_with("yaer"));
```

## Write for another engine

```sql
-- Before, for MySQL
SELECT `title` FROM book LIMIT 5, 10
-- After, for PostgreSQL
SELECT "title" FROM book LIMIT 10 OFFSET 5
```

```rust
use solast::{Dialect, Engine, Script, WarningKind, WriteOptions};

let options = WriteOptions::default();
let mysql = Dialect::latest(Engine::MySql);
let postgresql = Dialect::latest(Engine::PostgreSql);

let script = Script::new("SELECT `title` FROM book LIMIT 5, 10", mysql);
assert_eq!(
    script.write_for(postgresql, options).unwrap().text,
    r#"SELECT "title" FROM book LIMIT 10 OFFSET 5"#,
);

// A function takes its canonical form, then the spelling of the target. What
// may give another value there is told.
let script = Script::new("SELECT SUBSTR(title, 3), TRIM('xy' FROM title) FROM book", mysql);
let written = script.write_for(postgresql, options).unwrap();
assert_eq!(
    written.text,
    "SELECT SUBSTRING(title FROM 3), TRIM(BOTH 'xy' FROM title) FROM book",
);
assert_eq!(written.warnings[0].kind, WarningKind::TrimCharacters);
println!("{}", written.warnings[0].message);

// What the target does not have is an error.
let script = Script::new("SELECT * FROM book PROCEDURE ANALYSE()", Dialect::latest(Engine::MariaDb));
assert!(script.write_for(postgresql, options).is_err());
```

The spelling changes: quotes, operators, casts, limits, and the functions that Solast knows under several names. The other functions stay as they are, with a warning when the target has none of this name, or when it gives another value under this name: `GREATEST(1, NULL)` is `NULL` in MySQL and `1` in PostgreSQL. The [list](https://sfaut.github.io/solast/functions/) was measured on the servers. The types stay as they are.

| `WriteOptions` | Default | Effect |
| -------------- | ------- | ------ |
| `canonical`    | `true`  | `SUBSTR(a, 3)` becomes a `SUBSTRING`, even when the target reads `SUBSTR` |
| `verbose`      | `true`  | `SUBSTRING(a FROM 3)` rather than `SUBSTRING(a, 3)`, where the target reads it |
| `strict`       | `false` | A warning is an error |

They count for the engine of the text too. Without `canonical` nor `verbose`, a text written for its own engine and version stays as it is.

## Use in WebAssembly

Solast runs in a page, without a server. This module writes a query of MySQL for PostgreSQL (`examples/wasm.rs`):

```rust
use std::cell::RefCell;

use solast::{Dialect, Engine, Script, WriteOptions};

thread_local! {
    /// Text exchanged with JavaScript, in UTF-8.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Makes room for a text of `length` bytes, and gives its address.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(length: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        *text = vec![0; length];
        text.as_mut_ptr()
    })
}

/// Puts the query for PostgreSQL in place of that for MySQL, and gives its
/// length; 0 when PostgreSQL has no equal spelling.
#[unsafe(no_mangle)]
pub extern "C" fn translate() -> usize {
    TEXT.with_borrow_mut(|text| {
        let query = String::from_utf8_lossy(text);
        let written = Script::new(&query, Dialect::latest(Engine::MySql))
            .write_for(Dialect::latest(Engine::PostgreSql), WriteOptions::default())
            .map_or_else(|_| String::new(), |written| written.text);
        *text = written.into_bytes();
        text.len()
    })
}

/// Address of the text.
#[unsafe(no_mangle)]
pub extern "C" fn address() -> *const u8 {
    TEXT.with_borrow(|text| text.as_ptr())
}
```

It is a library of the type `cdylib`. Built from this repository:

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown --example wasm
```

JavaScript writes the query in the memory of the module, and reads the answer there. Here, with Node (`node examples/wasm.mjs`):

```js
import { readFile } from 'node:fs/promises'

const file = 'target/wasm32-unknown-unknown/release/examples/wasm.wasm'
const { instance } = await WebAssembly.instantiate(await readFile(file))
const { memory, reserve, translate, address } = instance.exports

function toPostgresql(query) {
  const bytes = new TextEncoder().encode(query)
  const start = reserve(bytes.length)
  new Uint8Array(memory.buffer, start, bytes.length).set(bytes)
  const length = translate()
  return new TextDecoder().decode(new Uint8Array(memory.buffer, address(), length))
}

console.log(toPostgresql('SELECT `title` FROM book LIMIT 5, 10'))
```

It shows:

```text
SELECT "title" FROM book LIMIT 10 OFFSET 5
```

In a browser, `WebAssembly.instantiateStreaming(fetch(url))` takes the place of the reading of the file.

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
