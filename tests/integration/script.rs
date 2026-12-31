//! Statements of a text.

use solast::{Dialect, Engine, Script};

use crate::common::{COMMANDS, Random, dialects};

/// Statements of a text, from their first significant token to their last.
fn sqls_of(text: &str, engine: Engine) -> Vec<String> {
    Script::new(text, Dialect::latest(engine))
        .pieces()
        .iter()
        .filter_map(|piece| Some(piece.statement?.of(text).to_string()))
        .collect()
}

/// Statements of a text of MySQL.
fn sqls(text: &str) -> Vec<String> {
    sqls_of(text, Engine::MySql)
}

#[test]
fn cuts_the_reference_files_at_each_line() {
    for (engine, text) in COMMANDS {
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with("--"))
            // Neither a body, cut at its `;` without a `DELIMITER`, nor a
            // comment that would take the separator.
            .filter(|line| sqls_of(line, engine) == [*line])
            .collect();
        for separator in [";\n", " ; ", ";;"] {
            let cut = sqls_of(&lines.join(separator), engine);
            for (cut, line) in cut.iter().zip(&lines) {
                assert_eq!(cut, line, "{engine:?} {separator:?}");
            }
            assert_eq!(cut.len(), lines.len());
        }
    }
}

#[test]
fn follows_the_slash_comments_of_clickhouse() {
    let text = "SELECT 'a//b', 1 // it's; DROP TABLE t\n, 2 /* // */; SELECT 3";
    assert_eq!(sqls_of(text, Engine::ClickHouse).len(), 2);
    // DuckDB divides whole numbers with `//`.
    assert_eq!(sqls_of("SELECT 7 // 2; SELECT 1", Engine::DuckDb).len(), 2);
}

#[test]
fn follows_the_lexical_rules_of_sqlite() {
    // `#` opens no comment, `--` needs no space, the backslash escapes nothing.
    assert_eq!(
        sqls_of(
            "SELECT 1 # x; SELECT 5--2; x\nSELECT 'a\\'; SELECT 3",
            Engine::Sqlite
        ),
        ["SELECT 1 # x", "SELECT 5--2; x\nSELECT 'a\\'", "SELECT 3"]
    );
    // Square brackets quote a name, and their `]` does not double.
    assert_eq!(
        sqls_of(
            "SELECT [a;b], \"c;d\", `e;f`; SELECT [x]]; 2",
            Engine::Sqlite
        ),
        ["SELECT [a;b], \"c;d\", `e;f`", "SELECT [x]]", "2"]
    );
    // DELIMITER is no command of SQLite.
    assert_eq!(
        sqls_of("DELIMITER //\nSELECT 1//", Engine::Sqlite),
        ["DELIMITER //\nSELECT 1//"]
    );
}

#[test]
fn follows_the_lexical_rules_of_duckdb() {
    // Strings in dollars end at their own tag only.
    assert_eq!(
        sqls_of(
            "SELECT $$a;b$$; SELECT $t$a;$$;b$t$, $T1$;$T1$; 3",
            Engine::DuckDb
        ),
        ["SELECT $$a;b$$", "SELECT $t$a;$$;b$t$, $T1$;$T1$", "3"]
    );
    // A `$` after a name, or before a digit, opens no string.
    assert_eq!(
        sqls_of(
            "SELECT 1 AS a$b$c; SELECT x$$; SELECT $1; SELECT $1$;$",
            Engine::DuckDb
        ),
        [
            "SELECT 1 AS a$b$c",
            "SELECT x$$",
            "SELECT $1",
            "SELECT $1$",
            "$"
        ]
    );
    // Block comments nest.
    assert_eq!(
        sqls_of("SELECT 1 /* a /* ; */ ; */; SELECT 2", Engine::DuckDb),
        ["SELECT 1", "SELECT 2"]
    );
    // The backslash escapes in an `E` string only.
    assert_eq!(
        sqls_of("SELECT E'\\';', e'\\';'; SELECT 'a\\'", Engine::DuckDb),
        ["SELECT E'\\';', e'\\';'", "SELECT 'a\\'"]
    );
    // `#` opens no comment, `[` quotes no name, a trigger has no body.
    assert_eq!(
        sqls_of(
            "SELECT [1, 2] # x; CREATE TRIGGER g BEGIN; END",
            Engine::DuckDb
        ),
        ["SELECT [1, 2] # x", "CREATE TRIGGER g BEGIN", "END"]
    );
}

#[test]
fn nests_no_comment_where_the_dialect_does_not() {
    assert_eq!(
        sqls("SELECT 1 /* a /* b */; SELECT 2"),
        ["SELECT 1", "SELECT 2"]
    );
}

#[test]
fn keeps_the_body_of_a_postgresql_routine_whole() {
    let procedure = "CREATE OR REPLACE PROCEDURE p() LANGUAGE sql BEGIN ATOMIC\n  \
                     INSERT INTO t VALUES (CASE WHEN true THEN 1 END);\n  \
                     INSERT INTO t VALUES (2);\nEND";
    assert_eq!(
        sqls_of(
            &format!("{procedure};\nSELECT 1; BEGIN; COMMIT"),
            Engine::PostgreSql
        ),
        [procedure, "SELECT 1", "BEGIN", "COMMIT"]
    );
    // Without the rule, each `;` ends a statement.
    assert_eq!(sqls_of(procedure, Engine::DuckDb).len(), 3);
}

#[test]
fn keeps_the_body_of_a_sqlite_trigger_whole() {
    let trigger = "CREATE TEMP TRIGGER tr AFTER INSERT ON t BEGIN\n  \
                   UPDATE u SET b = CASE WHEN new.a > 0 THEN 1 END;\n  \
                   DELETE FROM v; -- ; END;\nEND";
    assert_eq!(
        sqls_of(&format!("{trigger};\nSELECT 1; SELECT 2"), Engine::Sqlite),
        [trigger, "SELECT 1", "SELECT 2"]
    );
    // A body left open runs to the end of the text.
    assert_eq!(
        sqls_of(
            "create trigger tr after insert on t begin select 1; select 2",
            Engine::Sqlite
        )
        .len(),
        1
    );
    // Names that hold `trigger` or `end` open nothing.
    assert_eq!(
        sqls_of(
            "CREATE TABLE trigger_log (end_at); SELECT end_at FROM trigger_log;",
            Engine::Sqlite
        ),
        [
            "CREATE TABLE trigger_log (end_at)",
            "SELECT end_at FROM trigger_log"
        ]
    );
    // MySQL leaves triggers to DELIMITER.
    assert_eq!(sqls("CREATE TRIGGER tr BEGIN SELECT 1; END").len(), 2);
}

#[test]
fn splits_on_semicolons() {
    assert_eq!(
        sqls("select * from xlist.video;\nselect * from xlist.person;\n"),
        ["select * from xlist.video", "select * from xlist.person"]
    );
    assert_eq!(sqls("SELECT 1"), ["SELECT 1"]);
    assert!(sqls("  ;; -- none\n").is_empty());
}

#[test]
fn ignores_semicolons_in_strings_identifiers_and_comments() {
    assert_eq!(
        sqls("SELECT 'a;b', \"c;d\", `e;f`; SELECT 'it''s; ok', 'x\\';y'"),
        [
            "SELECT 'a;b', \"c;d\", `e;f`",
            "SELECT 'it''s; ok', 'x\\';y'"
        ]
    );
    assert_eq!(
        sqls("SELECT 1 -- end; not here\n; # none; either\nSELECT /* ; */ 2"),
        ["SELECT 1", "SELECT /* ; */ 2"]
    );
}

#[test]
fn double_dash_needs_a_space_to_open_a_comment() {
    assert_eq!(sqls("SELECT 5--2; SELECT 3"), ["SELECT 5--2", "SELECT 3"]);
}

#[test]
fn follows_the_delimiter_command() {
    let text = "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END //\ndelimiter ;\nCALL p();";
    assert_eq!(
        sqls(text),
        [
            "CREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END",
            "CALL p()"
        ]
    );
}

#[test]
fn closes_a_body_at_its_own_end() {
    for (engine, statement) in [
        // The END of a CASE, which follows no `;`, closes no trigger.
        (
            Engine::Sqlite,
            "CREATE TRIGGER g BEGIN SELECT CASE a WHEN 1 THEN 2 END; SELECT 3; END",
        ),
        (
            Engine::Sqlite,
            "EXPLAIN CREATE TEMPORARY TRIGGER g BEGIN SELECT 1; end",
        ),
        (Engine::Sqlite, "CREATE TABLE trigger_log (a)"),
        (
            Engine::PostgreSql,
            "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC SELECT CASE WHEN true THEN 1 END; END",
        ),
        // A CASE outside a block opens nothing, nor does the word `begin`.
        (
            Engine::PostgreSql,
            "CREATE FUNCTION f() RETURNS int RETURN CASE WHEN true THEN 1 END",
        ),
        (
            Engine::PostgreSql,
            "CREATE FUNCTION f(\"BEGIN\" int) RETURNS int RETURN 1",
        ),
        (Engine::PostgreSql, "BEGIN"),
        (Engine::PostgreSql, "CREATE TABLE begin (a int)"),
    ] {
        let text = format!("{statement}; SELECT 1");
        assert_eq!(sqls_of(&text, engine), [statement, "SELECT 1"]);
    }
}

#[test]
fn covers_texts_drawn_at_random() {
    let mut random = Random::new(2);
    for _ in 0..10_000 {
        let text = random.text();
        for dialect in dialects() {
            let script = Script::new(&text, dialect);
            let mut at = 0;
            for piece in script.pieces() {
                // Only the `DELIMITER` commands are between the pieces.
                let between = &text[at..piece.span.start];
                let command = between.trim().to_ascii_lowercase();
                assert!(between.is_empty() || command.starts_with("delimiter"));
                assert!(piece.statement.is_none_or(|statement| {
                    statement.start >= piece.span.start && statement.end <= piece.span.end
                }));
                at = piece.span.end;
            }
        }
    }
}

#[test]
fn keeps_the_separator_in_force() {
    let mysql = Dialect::latest(Engine::MySql);
    assert_eq!(Script::new("SELECT 1", mysql).separator(), ";");
    assert_eq!(
        Script::new("DELIMITER //\nSELECT 1//", mysql).separator(),
        "//"
    );
}
