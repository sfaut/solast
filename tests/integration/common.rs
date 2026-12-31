//! What the tests share: the reference files, and texts drawn at random.

use solast::{Dialect, Engine};

/// Reference files, one statement per line, with their engine: every form of
/// every command, run on the servers (`tests/fixtures/`).
pub(crate) const COMMANDS: [(Engine, &str); 13] = [
    (
        Engine::MySql,
        include_str!("../fixtures/mysql/commands.sql"),
    ),
    (
        Engine::MariaDb,
        include_str!("../fixtures/mariadb/commands.sql"),
    ),
    (
        Engine::PostgreSql,
        include_str!("../fixtures/postgresql/commands.sql"),
    ),
    (
        Engine::PostgreSql,
        include_str!("../fixtures/postgresql/corpus.sql"),
    ),
    (
        Engine::Sqlite,
        include_str!("../fixtures/sqlite/commands.sql"),
    ),
    (
        Engine::DuckDb,
        include_str!("../fixtures/duckdb/commands.sql"),
    ),
    (
        Engine::ClickHouse,
        include_str!("../fixtures/clickhouse/commands.sql"),
    ),
    (Engine::MySql, include_str!("../fixtures/mysql/forms.sql")),
    (
        Engine::MariaDb,
        include_str!("../fixtures/mariadb/forms.sql"),
    ),
    (
        Engine::PostgreSql,
        include_str!("../fixtures/postgresql/forms.sql"),
    ),
    (Engine::Sqlite, include_str!("../fixtures/sqlite/forms.sql")),
    (Engine::DuckDb, include_str!("../fixtures/duckdb/forms.sql")),
    (
        Engine::ClickHouse,
        include_str!("../fixtures/clickhouse/forms.sql"),
    ),
];

/// Every dialect, in its latest version, and the modes of MySQL.
pub(crate) fn dialects() -> Vec<Dialect> {
    let mut dialects: Vec<Dialect> = Engine::ALL.map(Dialect::latest).to_vec();
    let mysql = Dialect::latest(Engine::MySql);
    dialects.push(mysql.ansi_quotes(true).backslash_escapes(false));
    dialects
}

/// Statements of the reference files, with their engine.
pub(crate) fn commands() -> impl Iterator<Item = (Engine, &'static str)> {
    COMMANDS.into_iter().flat_map(|(engine, text)| {
        text.lines()
            .filter(|line| !line.is_empty() && !line.starts_with("--"))
            .map(move |line| (engine, line))
    })
}

/// Numbers drawn at random, the same at every run (xorshift).
pub(crate) struct Random(u64);

impl Random {
    /// Series of a seed.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// A number under `limit`.
    pub(crate) fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).unwrap()
    }

    /// An item of a list.
    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// A text of pieces that matter to a lexer and to a parser.
    pub(crate) fn text(&mut self) -> String {
        const PIECES: &[&str] = &[
            "SELECT",
            "FROM",
            "WHERE",
            "BEGIN",
            "END",
            "CREATE",
            "TRIGGER",
            "FUNCTION",
            "CASE",
            "DELIMITER",
            "WITH",
            "AS",
            "INSERT",
            "UPDATE",
            "a",
            "été",
            "E",
            "N",
            "U&",
            "x",
            "1",
            "1.5e3",
            "0x1F",
            ".",
            ",",
            ";",
            "(",
            ")",
            "[",
            "]",
            "{",
            "}",
            "'",
            "\"",
            "`",
            "$$",
            "$a$",
            "$1",
            "@",
            "@@",
            ":",
            "::",
            "?",
            "--",
            "-",
            "#",
            "/*",
            "*/",
            "/*!",
            "/*!80000",
            "//",
            "\\",
            "\n",
            "\t",
            "|",
            "||",
            "=",
            "<",
            ">",
            "*",
            "+",
            "%",
            "\u{0}",
            "\u{1f600}",
            " ",
            " ",
            " ",
            " ",
        ];
        (0..self.below(40)).map(|_| *self.pick(PIECES)).collect()
    }
}
