# Changelog

Versions follow [semantic versioning](https://semver.org/). Until v1.0.0, a minor version may change the API: its notes say how to follow.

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
