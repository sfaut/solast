# Changelog

Versions follow [semantic versioning](https://semver.org/). Until v1.0.0, a minor version may change the API: its notes say how to follow.

## Unreleased

### ⚠️ Changes to follow

- **`write_for` takes its options**: `script.write_for(target)` becomes `script.write_for(target, WriteOptions::default())`. It gives a `Written`, with the text, its warnings and `origin`. Its errors are `Warning`s, with a `kind` to test and a `message` to show, in place of `Unsupported`: the form is `error.span.of(text)`.

### 🐛 Fixes

- **Writing for another engine**: the functions with words between their arguments are written for the engines that have them, instead of being refused: `SUBSTRING(a FROM 3 FOR 5)`, `TRIM(BOTH 'x' FROM a)`, `POSITION('x' IN a)`, `CONVERT(a USING utf8mb4)`. Where only commas are read, `SUBSTRING(a FROM 3 FOR 5)` becomes `SUBSTRING(a, 3, 5)`.
- **Writing for another engine**: `SUBSTR(a FROM 3)`, `SUBSTRING(a FROM 'x.')`, `POSITION(a, 'x')` and `TRIM(LEADING FROM a)` are no longer written as they are for an engine that refuses them or reads them another way.

## v0.1.0 (2026-12-31)

### 🚀 Launch

We are proud to announce Solast v0.1.0, the first version of a SQL parser for MySQL, MariaDB, PostgreSQL, SQLite, DuckDB and ClickHouse, version by version, written in Rust. It gives the tree of a text, says which tables it reads and writes, tells where it is wrong, changes a query without touching the rest, and writes it for another engine. It was born in [Prisme](https://github.com/sfaut/prisme), a SQL notebook for these six engines.

### ✨ New features

- **Every command of six engines**, from `SELECT` to `GRANT` and `CREATE TRIGGER`, in one tree: the same meaning gives the same node.
- **Version by version**: a form that the version of the server does not have is told apart from an error of syntax.
- **Nothing is lost**: comments, spaces, case and positions are kept.
- **Errors with their positions**: a wrong text still gives the tree of what is right.
- **Tables read and written**, and what each statement does: one that is not recognised is never taken for a read.
- **Edits that keep the rest of the text**: limit the rows, add a condition, rename a table, put a query in place of a table, and go back to the original positions.
- **Writing for another engine**: what the target does not have is an error, never an approximation.
- **No mandatory dependency**, and it compiles to WebAssembly. `serde` is an option. Rust 1.88 or later.

### 📝 Documentation

- [Manual and playground](https://sfaut.github.io/solast/), to try Solast in the browser.
- [`docs/GUIDE.md`](https://github.com/sfaut/solast/blob/master/docs/GUIDE.md), a guide for who writes code with Solast, language models included.
