//! Tokens of a text.

use solast::{Dialect, Engine, ErrorCode, Script, StringKind, TokenKind};

use crate::common::{COMMANDS, Random, commands, dialects};

/// Significant tokens of a text, with their kinds.
fn tokens(engine: Engine, text: &str) -> Vec<(TokenKind, &str)> {
    tokens_of(Dialect::latest(engine), text)
}

fn tokens_of(dialect: Dialect, text: &str) -> Vec<(TokenKind, &str)> {
    Script::new(text, dialect)
        .tokens()
        .iter()
        .filter(|token| token.kind.is_significant())
        .map(|token| (token.kind, token.span.of(text)))
        .collect()
}

/// Texts of the significant tokens.
fn cut(engine: Engine, text: &str) -> Vec<&str> {
    tokens(engine, text)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// The tokens follow one another and cover the text.
fn check_cover(text: &str, dialect: Dialect) {
    let script = Script::new(text, dialect);
    let mut at = 0;
    for token in script.tokens() {
        assert_eq!(token.span.start, at, "{dialect:?}: {text:?}");
        assert!(token.span.end > at, "{dialect:?}: {text:?}");
        assert!(
            text.is_char_boundary(token.span.end),
            "{dialect:?}: {text:?}"
        );
        at = token.span.end;
    }
    assert_eq!(at, text.len(), "{dialect:?}: {text:?}");
}

#[test]
fn covers_the_reference_files_without_an_error() {
    for (engine, text) in COMMANDS {
        check_cover(text, Dialect::latest(engine));
    }
    for (engine, command) in commands() {
        let script = Script::new(command, Dialect::latest(engine));
        assert_eq!(script.lexical_errors(), [], "{engine}: {command}");
    }
}

#[test]
fn covers_texts_drawn_at_random() {
    let mut random = Random::new(1);
    for _ in 0..20_000 {
        let text = random.text();
        for dialect in dialects() {
            check_cover(&text, dialect);
        }
    }
}

#[test]
fn reads_the_numbers_of_each_engine() {
    for engine in Engine::ALL {
        for number in ["1", "1.5", ".5", "1.", "1e5", "1.5E-3", "1e+5", "0x1F"] {
            assert_eq!(
                tokens(engine, number),
                [(TokenKind::Number, number)],
                "{engine}"
            );
        }
    }
    // A name of MySQL can start with digits.
    assert_eq!(tokens(Engine::MySql, "1a"), [(TokenKind::Word, "1a")]);
    assert_eq!(cut(Engine::MySql, "t.1a"), ["t", ".", "1a"]);
    assert_eq!(cut(Engine::MySql, "1e5a"), ["1e5a"]);
    // The element of a tuple, the bounds of a range.
    assert_eq!(cut(Engine::Clickhouse, "t.1.2"), ["t", ".", "1", ".", "2"]);
    assert_eq!(cut(Engine::MariaDb, "1..10"), ["1", "..", "10"]);
    assert_eq!(cut(Engine::Postgresql, "1_000"), ["1_000"]);
}

#[test]
fn reads_the_strings_of_each_engine() {
    use StringKind::{Bit, Dollar, Double, Escape, Hex, National, Single, Unicode};
    for (engine, text, kind) in [
        (Engine::MySql, r"'it\'s'", Single),
        (Engine::MySql, r#""it's""#, Double),
        (Engine::MySql, "N'a'", National),
        (Engine::MariaDb, "x'4A'", Hex),
        (Engine::Postgresql, r"'a\'", Single),
        (Engine::Postgresql, r"E'it\'s'", Escape),
        (Engine::Postgresql, "$f$ it's $$ $f$", Dollar),
        (Engine::Postgresql, "U&'d\\0061t'", Unicode),
        (Engine::Postgresql, "B'01'", Bit),
        (Engine::Duckdb, "$$a$$", Dollar),
        (Engine::Sqlite, "x'4a'", Hex),
        (Engine::Clickhouse, r"'a\'b'", Single),
    ] {
        assert_eq!(
            tokens(engine, text),
            [(TokenKind::String(kind), text)],
            "{engine}"
        );
    }
    let plain = Dialect::latest(Engine::MySql).backslash_escapes(false);
    assert_eq!(tokens_of(plain, r"'a\' b").len(), 2);
    let name = Dialect::latest(Engine::MySql).ansi_quotes(true);
    assert_eq!(tokens_of(name, "\"a\""), [(TokenKind::QuotedName, "\"a\"")]);
}

#[test]
fn reads_the_operators_of_each_engine() {
    for (engine, text, expected) in [
        (Engine::MySql, "a<=>b", vec!["a", "<=>", "b"]),
        (Engine::MySql, "a->>'$.b'", vec!["a", "->>", "'$.b'"]),
        (Engine::MySql, "5--2", vec!["5", "-", "-", "2"]),
        (Engine::MariaDb, "a->b", vec!["a", "-", ">", "b"]),
        (Engine::Postgresql, "a::int", vec!["a", "::", "int"]),
        (Engine::Postgresql, "a @> b", vec!["a", "@>", "b"]),
        // An operator ends with a sign only beside certain characters.
        (Engine::Postgresql, "a=-1", vec!["a", "=", "-", "1"]),
        (Engine::Postgresql, "a@-1", vec!["a", "@-", "1"]),
        (Engine::Postgresql, "a*--b", vec!["a", "*"]),
        (Engine::Duckdb, "a**b", vec!["a", "**", "b"]),
        (Engine::Clickhouse, "x->x+1", vec!["x", "->", "x", "+", "1"]),
        (Engine::Clickhouse, "a?b:c", vec!["a", "?", "b", ":", "c"]),
    ] {
        assert_eq!(cut(engine, text), expected, "{engine}: {text}");
    }
}

#[test]
fn reads_the_parameters_of_each_engine() {
    for (engine, text) in [
        (Engine::MySql, "@a.b"),
        (Engine::MySql, "@'a b'"),
        (Engine::MySql, "@@global.sql_mode"),
        (Engine::MariaDb, "@`a`"),
        (Engine::Postgresql, "$1"),
        (Engine::Duckdb, "$name"),
        (Engine::Sqlite, ":name"),
        (Engine::Sqlite, "?12"),
        (Engine::Sqlite, "@name"),
    ] {
        assert_eq!(
            tokens(engine, text),
            [(TokenKind::Parameter, text)],
            "{engine}"
        );
    }
}

#[test]
fn reads_as_code_the_comments_that_the_server_runs() {
    let words = |engine, version, text| -> usize {
        tokens_of(Dialect::parse(engine, version).unwrap(), text).len()
    };
    let text = "SELECT 1 /*!80018 , 2 */";
    assert_eq!(words(Engine::MySql, "8.0.18", text), 4);
    assert_eq!(words(Engine::MySql, "8.0.17", text), 2);
    // MariaDB leaves aside the versions of MySQL from 5.7 on.
    assert_eq!(words(Engine::MariaDb, "11.4.2", text), 2);
    assert_eq!(words(Engine::MariaDb, "11.4.2", "/*M!100500 a */"), 1);
    assert_eq!(words(Engine::MariaDb, "11.4.2", "/*!50000 a */"), 1);
    // A later server runs what the latest version known would not.
    assert_eq!(words(Engine::MySql, "27.1.0", "/*!270100 DROP */"), 1);
    assert_eq!(words(Engine::Postgresql, "19", "/*! a */"), 0);
}

#[test]
fn tells_what_is_left_open() {
    for (engine, text, code) in [
        (Engine::MySql, "SELECT 'a", ErrorCode::UnclosedString),
        (Engine::Postgresql, "SELECT $$a", ErrorCode::UnclosedString),
        (Engine::Sqlite, "SELECT [a", ErrorCode::UnclosedName),
        (
            Engine::Duckdb,
            "SELECT /* /* */",
            ErrorCode::UnclosedComment,
        ),
        (
            Engine::Postgresql,
            "SELECT \u{1}",
            ErrorCode::UnknownCharacter,
        ),
    ] {
        let script = Script::new(text, Dialect::latest(engine));
        let codes: Vec<ErrorCode> = script.lexical_errors().iter().map(|e| e.code).collect();
        assert_eq!(codes, [code], "{engine}: {text}");
    }
}
