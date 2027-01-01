# Developer guide

How Solast is made, and how to change it. `README.md` is for who uses it.

## Course of a text

1. `lexer.rs` cuts the text into tokens, spaces and comments included, by the rules of its engine (`lexical.rs`). Nothing is lost.
2. `script.rs` groups them into statements: `;`, `DELIMITER`, bodies of triggers and routines.
3. `parser/` reads each statement into a tree (`tree/`), one function per element of SQL. What it does not know is told in the errors, and it goes on.
4. The rest reads the tree: `tables.rs` (tables read and written), `effect.rs` (what a statement does), `edit.rs` (changes), `writing.rs`, `forms.rs` and `functions.rs` (the text for another engine).

## Folders

```
src/             the package
keywords/        words of each engine, with their versions; build.rs makes Rust tables of them
functions/       one file per engine, the functions it knows and its calls for each meaning; values that differ: asked to the servers
examples/        tree (shows the tree of a text), write (writes it for another engine), wasm (module for a page, and its JavaScript)
tests/fixtures/  reference texts: commands.sql (every command), forms.sql (forms inside the queries)
tests/integration/
tests/site.rs    runs the examples of the site
site/            the site
```

## Decisions

- **One tree for the six engines.** Same meaning, same node: `a::int` and `CAST(a AS int)` both give a `Cast`, which keeps the form written.
- **The tree tells what is written, never what the server computes**: no type, no value, no conversion. The writing for another engine goes further for the functions of `functions/`: it knows their equals, and warns where the values may differ.
- **Never a hidden doubt.** A statement not recognised is `Unknown`, never a read.
- **An unsupported version is accepted**, and read with the rules of the nearest one. `Dialect::warning` says so.
- **One fact, one place**: a word added by a version is a line of `keywords/`, a function a line of `functions/`, a form a line of `parser/features.rs`, a command a line of `parser/commands.rs`.
- **Nothing is copied from a grammar under the GPL**, those of MySQL and MariaDB: the documentation and the servers are the sources.

## Adding a form

1. Try it on the server, on the oldest and on the latest version. Its exact version is read from the server itself.
2. Add it to `tests/fixtures/<engine>/forms.sql`: every test then reads it.
3. Read it in `parser/`, with a node of its own only when no node has its meaning.
4. When a version brought it, give its bound (`parser/features.rs`).
5. When another engine lacks it, `forms.rs` says so: it is refused there, never written as it is.

The priorities of the operators (`parser/precedence.rs`) are tried with expressions drawn at random: the server must give the same value to an expression and to the same one between the parentheses of its tree (`tests/integration/priorities.rs`).

A server can read a text without running it: with a last `)` added, it reads the whole text, then stops at the `)`.

## Adding a function to the writing

`functions/<engine>.yaml` tells how each engine writes a meaning: six engines, never thirty pairs.

```yaml
meanings:
  start of the month:
    comment: DATE_FORMAT puts the day at 01 and gives a string, hence the CAST.
    calls:
      - CAST(DATE_FORMAT({a}, '%Y-%m-01') AS DATE)
  concatenation, NULL gives NULL:
    calls:
      - CONCAT([{a}, ...])
```

- A meaning has the same words in the file of each engine: that is the link between them. The build stops on a meaning that one engine alone has.
- The first call whose functions are in the version of the target is written. Those made of one function are read too: `SHA2({a}, 256)` is, `(DAYOFWEEK({a}) - 1)` is not.
- `{a}` to `{d}` are the arguments, each one once, so that it is computed once; a string alone can be there twice.
- `{a:string}` takes this kind of argument alone, and `{a:!string}` the others: `string`, `ascii` (a string without an accent), `number` (a whole one), `boolean` (a comparison), `compact` (a time without its colons). When the target has no call for the kind, the text is refused.
- `[{a}, ...]` comes again for each argument, with what is before `...` between two; a string is written there without what goes around it. `JSON_SET({a}, {b}, {c}, ...)` takes other pairs of its last two arguments: each one applies to what the one before gives.
- `{ call: "TRIM({a}, {b})", since: '26.12.4' }` is for a syntax that a version brings. That of a function is in `functions` already.
- With `verbose` off, the call of the same name with commas alone is written, `LTRIM` and `RTRIM` being those of `TRIM`.
- `near` is the meaning to write in the engines that do not have this one: the characters for the bytes of ClickHouse. With `warning`, a `WarningKind`, the comment is told to the user.
- `comment`, on one line, explains the calculation, or what a name hides. A calculation has one, or the build stops.
- An engine without a meaning has no equal: the call stays as it is, with its warnings.

To add one:

1. Compare the **values** on the servers, oldest and latest version, with NULL, an empty string, accents, and the ends of what the function takes.
2. Write it in the file of each engine that has it, and add its lines to `tests/integration/functions.rs`.
3. Run `tools/compare_functions.py`.

`functions.rs` applies these files and names no function, but in `told`: the warnings that depend on the value of an argument, as a start under 1 in `SUBSTRING`.

`tools/compare_functions.py` calls on the servers the functions that several engines have under one name, and the calls of one meaning. It says when two names of one meaning differ, and writes `functions/differences.yaml`, which gives the `DifferentValue` warnings and the page of the site. Run it again after a change of `meanings`, or for a new version; its head tells how. A name whose calls `meanings` writes for every engine is in its `LEFT_OUT`, or in its `WRITTEN` when it is for some engines alone; a meaning that `told` knows is in its `TOLD`.

The other functions are written as they are, with a warning when the target has none of their name in `functions/<engine>.yaml`. The head of each file tells how its names were asked, and to which versions: a new version is asked the same way.

## Adding an engine

Its reference file first (`tests/fixtures/<engine>/commands.sql`), run on its servers; then its variant of `Engine` with its versions, its words (`keywords/`), its lexical rules, its priorities (`parser/precedence.rs`), its commands (`parser/commands.rs`), then what the tests refuse. An engine is always one of its own, even when it is close to another one.

## The site

[sfaut.github.io/solast](https://sfaut.github.io/solast/) is made with [Astro](https://astro.build/) and [Starlight](https://starlight.astro.build/), in `site/`, as that of [Abscisse](https://github.com/sfaut/abscisse), whose look it shares. Nothing runs on a server: the build writes files.

```
site/
  wasm/              the package for the pages: a text in, a JSON answer out
  astro.config.ts    the menu
  src/content/docs/  the pages of the manual
  src/examples/      their examples, whole programs that tests/site.rs runs
  src/components/    Reader (a text and its tree, in the home page and the playground), home/ (parts of the home page)
  src/parser/        the module of wasm/ in JavaScript, and what a page shows of its answer
  src/markdown/      each page in Markdown, and llms.txt
  src/styles/        colors (theme.css), manual, home page
```

After `npm install` and `rustup target add wasm32-unknown-unknown`, in `site/`:

```
npm run wasm         # the package compiled for the pages: first, and after a change of src/
npm run dev          # http://localhost:4321/solast/
npm run format       # Prettier
npm run type-check
npm run build        # site/dist/
npm run preview      # what the build wrote, search included
```

What the pages show of a tree, of an error or of a translation is given by the package when the site is built, or in the page: never written by hand. A page added takes its place in the menu, and an example its line in `tests/site.rs`. A page changed is looked at by day, by night and at the width of a phone.

`.github/workflows/site.yaml` puts it online when the release of a version is made public, or by hand (**Actions > Site > Run workflow**).

## Checks

```
cargo fmt
cargo clippy --all-targets --all-features
cargo test --all-features
```

All three pass before a commit. The tests take a SQL text in and compare what comes out; they also draw texts at random, which must never stop the parser.

## Publishing a version

`/github-release:publish vX.Y.Z`, a command of Claude Code set by `.claude/github-release.yaml`, runs the checks, writes the changelog, then pushes the tag and makes the release. The release starts two workflows: `site.yaml` puts the site online, `crates.yaml` publishes the package on [crates.io](https://crates.io/crates/solast), which trusts this file under its name (**Settings > Trusted Publishing**). A version published there can never be replaced.

## Held-back dependencies

Dependencies kept below their latest version: version kept, version tried, cause, date.

- **TypeScript** (site): 6.0.3 kept, 7.1.2 tried on 2026-12-30. `@astrojs/check` 0.9.12 only accepts the versions 5 and 6.

## Known advisories

Read with `cargo audit`, at the root and in `site/wasm/`, and with `npm audit` in `site/`.

- **`css-what` and `domutils`** (site, 2026-12-30): 7 packages reported by `npm audit`, 2 high and 5 moderate, for the time or the stack that deeply nested documents and selectors take, and for selectors written without escape. They come with Astro, through `svgo` and `css-select`. The package `solast` does not depend on them. The only fix proposed goes back to Astro 5: waiting for a newer version of `svgo` or of Astro.

## Workarounds

Code written around a bug of a dependency, to remove once it is fixed; the draft of its ticket goes in `docs/upstream/`. None.
