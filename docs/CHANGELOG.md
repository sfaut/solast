# Changelog

Versions follow [semantic versioning](https://semver.org/). Until v1.0.0, a minor version may change the API: its notes say how to follow.

## v0.2.0 (2027-01-01)

### 🚀 Launch

We are proud to announce Solast v0.2.0, which writes the functions of a query for another engine. Hundreds of functions were called on the servers, to know which ones give the same value: Solast takes the name or the calculation that keeps this value, and warns where it may differ. Two changes of the API break a code written for v0.1.0: read them before upgrading.

### ✨ New features

- **Functions written for another engine**: `SUBSTRING`, `TRIM` and `POSITION`, under any of their names (`SUBSTR`, `MID`, `LTRIM`, `LOCATE`, `INSTR`...), take a canonical form, then the spelling of the target. `SUBSTR(a FROM 3)` becomes `SUBSTRING(a FROM 3)` for PostgreSQL, and `POSITION('x' IN a)` becomes `INSTR(a, 'x')` for SQLite. A function that the target does not have is written with those it has: `toStartOfMonth(a)` of ClickHouse becomes `CAST(DATE_FORMAT(a, '%Y-%m-01') AS DATE)` for MySQL.
- **Warnings**: what may give another value in the target is told with its place, as `TRIM(BOTH 'xy' FROM a)`, which cuts the whole string in MySQL and each of its characters in PostgreSQL. A function that the target does not have, as `cityHash64` for MySQL, is told too, where it was written without a word.
- **Functions by their meaning**: `LENGTH(a)` of MySQL becomes `OCTET_LENGTH(a)` for PostgreSQL, where `LENGTH` counts characters, `LOG(a)` becomes `LN(a)`, and `STDDEV(a)` becomes `STDDEV_POP(a)`. `DAYOFWEEK`, `WEEKDAY`, `MD5`, `SHA1` and `SHA2(a, 256)` are written with the functions of the target, where it has what it takes.
- **`CONCAT` and NULL**: in MySQL, MariaDB and ClickHouse, a NULL gives NULL; the others skip it. `CONCAT(a, b)` of MySQL becomes `(CAST(a AS TEXT) || CAST(b AS TEXT))` for PostgreSQL, and that of PostgreSQL becomes `CONCAT_WS('', a, b)` for MySQL. SQLite before 3.44, without `CONCAT`, takes `||` too.
- **Differences of dates**: `DATEDIFF(a, b)` of MySQL and MariaDB becomes `(CAST(a AS DATE) - CAST(b AS DATE))` for PostgreSQL, and `date_diff('day', CAST(b AS DATE), CAST(a AS DATE))` for DuckDB. The days and the years of `date_diff` are written for the six engines, and its months for MySQL, MariaDB, DuckDB and ClickHouse. A week is seven days in DuckDB, and goes from Monday to Monday in ClickHouse: each one keeps its value in the other.
- **Functions that one engine takes otherwise**: `TIME(a)`, `TIMESTAMP(a)`, `CHAR(65, 66)` and `BIT_COUNT(a)` of MySQL, `MEDIAN(a)` and `mode(a)` of DuckDB are written for PostgreSQL, which refused them, and `ST_GeomFromText(a)` for DuckDB. `JSON_SET`, `JSON_INSERT` and `JSON_REPLACE` go between MySQL, MariaDB, SQLite and DuckDB, with the JSON values and the single path of DuckDB, and the booleans that SQLite does not have.
- **Characters in ClickHouse**: `SUBSTRING`, `POSITION`, `UPPER`, `LEFT`... of the other engines become `substringUTF8`, `positionUTF8`, `upperUTF8`, `leftUTF8`..., since its own ones count bytes.
- **Functions of one name and several values**: the functions that several engines share were compared on the servers. Those that differ give a `DifferentValue` warning with an example, as `ROUND(2.5)`, 3 in PostgreSQL and 2 in ClickHouse. The [site](https://sfaut.github.io/solast/functions/) lists them.
- **Options of the writing**: `canonical` (`SUBSTR` becomes `SUBSTRING`), `verbose` (`FROM` and `FOR` rather than commas) and `strict` (a warning is an error). They count for the engine of the text too.

### 💥 Breaking changes

- **`write_for` takes its options**: `script.write_for(target)` becomes `script.write_for(target, WriteOptions::default())`. It gives a `Written`, with the text, its warnings and `origin`. Its errors are `Warning`s, with a `kind` to test and a `message` to show, in place of `Unsupported`: the form is `error.span.of(text)`.
- **The engines are written as their own names cut their words**: `Engine::Postgresql`, `Engine::Duckdb` and `Engine::Clickhouse` become `Engine::PostgreSql`, `Engine::DuckDb` and `Engine::ClickHouse`, as `MySql` and `MariaDb`. Their texts (`"postgresql"`...) stay the same.

### 🐞 Bug fixes

- **Writing for another engine**: `CONVERT(a USING utf8mb4)` and `CHAR(65 USING utf8mb4)` go from MySQL to MariaDB and back. `SUBSTRING(a FROM 'x.')` of PostgreSQL and `POSITION(a, 'x', 3)` of ClickHouse are refused for the engines that read them another way.

### ⚙️ Internal improvements

- **One file per engine**, `functions/<engine>.yaml`, holds the functions that it knows and how it writes each meaning.
- The site goes from Astro 7.5.5 to 7.5.8, and reads these files with `yaml` 2.9.1, added. The package `solast` has no new dependency.

### 📝 Documentation

- [Functions](https://sfaut.github.io/solast/functions/): a new page of the site, with the names of each meaning in the six engines, and the functions of one name that give several values.
- [Write for another engine](https://sfaut.github.io/solast/translate/) tells the options and the warnings.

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
