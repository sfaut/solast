//! Writing of the functions that each engine names or spells its own way.

use solast::{Dialect, Engine, Script, WarningKind, WriteOptions, Written};

use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};
use WarningKind::{CountsBytes, PositionCase, SubstringBounds, TrimCharacters, UnknownFunction};

const DEFAULT: WriteOptions = WriteOptions {
    canonical: true,
    verbose: true,
    strict: false,
};

/// `SELECT <call> FROM t` written for another engine.
fn write(from: Engine, to: Engine, call: &str, options: WriteOptions) -> Result<Written, String> {
    let text = format!("SELECT {call} FROM t");
    let script = Script::new(&text, Dialect::latest(from));
    script
        .write_for(Dialect::latest(to), options)
        .map_err(|errors| errors[0].span.of(&text).to_string())
}

fn written(from: Engine, to: Engine, call: &str, options: WriteOptions) -> Result<String, String> {
    write(from, to, call, options).map(|written| {
        let text = written.text.strip_prefix("SELECT ").unwrap();
        text.strip_suffix(" FROM t").unwrap().to_string()
    })
}

#[test]
fn writes_the_canonical_form_as_the_target_spells_it() {
    for (from, to, call, expected) in [
        (
            MySql,
            MariaDb,
            "substr(a, 3, 5)",
            "substring(a from 3 for 5)",
        ),
        (MySql, Postgresql, "SUBSTR(a FROM 3)", "SUBSTRING(a FROM 3)"),
        (
            MySql,
            Clickhouse,
            "MID(a, 3, 5)",
            "SUBSTRING(a FROM 3 FOR 5)",
        ),
        (
            MySql,
            Sqlite,
            "substring(a from 3 for 5)",
            "substring(a, 3, 5)",
        ),
        (
            Postgresql,
            MySql,
            "SUBSTRING(a FOR 5)",
            "SUBSTRING(a FROM 1 FOR 5)",
        ),
        (
            Postgresql,
            Duckdb,
            "SUBSTRING(a FOR 5 FROM 3)",
            "SUBSTRING(a FROM 3 FOR 5)",
        ),
        (
            MySql,
            Postgresql,
            "TRIM('x' FROM a)",
            "TRIM(BOTH 'x' FROM a)",
        ),
        (MySql, Postgresql, "LTRIM(a)", "TRIM(LEADING FROM a)"),
        (MySql, Clickhouse, "TRIM(LEADING FROM a)", "LTRIM(a)"),
        (MySql, Sqlite, "TRIM(BOTH 'x' FROM a)", "TRIM(a, 'x')"),
        (MySql, Sqlite, "TRIM(TRAILING 'x' FROM a)", "RTRIM(a, 'x')"),
        (Sqlite, MySql, "LTRIM(a, 'x')", "TRIM(LEADING 'x' FROM a)"),
        (Postgresql, MySql, "BTRIM(a, 'x')", "TRIM(BOTH 'x' FROM a)"),
        (
            Postgresql,
            MySql,
            "TRIM(BOTH a, 'x')",
            "TRIM(BOTH 'x' FROM a)",
        ),
        (MySql, Sqlite, "TRIM(a)", "TRIM(a)"),
        (MySql, Sqlite, "POSITION('x' IN a)", "INSTR(a, 'x')"),
        (MySql, Postgresql, "locate('x', a)", "position('x' in a)"),
        (Sqlite, Postgresql, "INSTR(a, 'x')", "POSITION('x' IN a)"),
        (Clickhouse, MySql, "position(a, 'x')", "position('x' in a)"),
        (
            Clickhouse,
            MySql,
            "toStartOfMonth(a)",
            "CAST(DATE_FORMAT(a, '%Y-%m-01') AS DATE)",
        ),
        (
            Clickhouse,
            Postgresql,
            "toStartOfMonth(a)",
            "CAST(date_trunc('month', a) AS DATE)",
        ),
        (
            Clickhouse,
            Sqlite,
            "toStartOfMonth(a)",
            "date(a, 'start of month')",
        ),
        (
            Clickhouse,
            Clickhouse,
            "toStartOfMonth(a)",
            "toStartOfMonth(a)",
        ),
        // `IN` is an operator too.
        (
            Sqlite,
            Postgresql,
            "INSTR(a, b = c)",
            "POSITION((b = c) IN a)",
        ),
    ] {
        let result = written(from, to, call, DEFAULT);
        assert_eq!(result.as_deref(), Ok(expected), "{call}");
    }
}

#[test]
fn writes_a_call_in_a_call() {
    for (from, to, call, expected) in [
        (
            MySql,
            Sqlite,
            "TRIM(BOTH 'x' FROM SUBSTR(`a b` FROM LOCATE(\"-\", c)))",
            "TRIM(SUBSTRING(`a b`, INSTR(c, '-')), 'x')",
        ),
        (
            Postgresql,
            MySql,
            "SUBSTR(a::char, POSITION('x' IN \"b\"), 2)",
            "SUBSTRING(CAST(a AS char) FROM POSITION('x' IN `b`) FOR 2)",
        ),
        (
            Clickhouse,
            Duckdb,
            "substring(toStartOfMonth(a), 1, 4)",
            "substring(CAST(date_trunc('month', a) AS DATE) from 1 for 4)",
        ),
        (
            MySql,
            Postgresql,
            "SUBSTR((SELECT SUBSTR(b, 2) FROM u), 3)",
            "SUBSTRING((SELECT SUBSTRING(b FROM 2) FROM u) FROM 3)",
        ),
    ] {
        let result = written(from, to, call, DEFAULT);
        assert_eq!(result.as_deref(), Ok(expected), "{call}");
    }
}

#[test]
fn keeps_the_comments_of_a_call() {
    for (to, call, expected) in [
        (
            Postgresql,
            "SUBSTR(/* a */ a /* b */, 3 # c\n)",
            "SUBSTRING(/* a */ a /* b */ FROM 3 -- c\n)",
        ),
        (
            Sqlite,
            "TRIM(BOTH /* a */ 'x' FROM a /* b */)",
            "TRIM(a, 'x') /* a */ /* b */",
        ),
    ] {
        let result = written(MySql, to, call, DEFAULT);
        assert_eq!(result.as_deref(), Ok(expected), "{call}");
    }
}

#[test]
fn follows_the_options() {
    let options = |canonical, verbose| WriteOptions {
        canonical,
        verbose,
        strict: false,
    };
    for (to, call, both, canonical, verbose, none) in [
        // Its own engine too.
        (
            MySql,
            "SUBSTR(a, 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
            "SUBSTR(a FROM 3)",
            "SUBSTR(a, 3)",
        ),
        (
            MariaDb,
            "SUBSTRING(a, 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
        ),
        // PostgreSQL reads no `FROM` in `SUBSTR`.
        (
            Postgresql,
            "SUBSTR(a, 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
            "SUBSTR(a, 3)",
            "SUBSTR(a, 3)",
        ),
        (
            Postgresql,
            "SUBSTR(a FROM 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
            "SUBSTRING(a FROM 3)",
            "SUBSTRING(a, 3)",
        ),
        (
            MariaDb,
            "LTRIM(a)",
            "TRIM(LEADING FROM a)",
            "LTRIM(a)",
            "LTRIM(a)",
            "LTRIM(a)",
        ),
        (
            MariaDb,
            "LOCATE('x', a)",
            "POSITION('x' IN a)",
            "POSITION('x' IN a)",
            "LOCATE('x', a)",
            "LOCATE('x', a)",
        ),
    ] {
        for (options, expected) in [
            (options(true, true), both),
            (options(true, false), canonical),
            (options(false, true), verbose),
            (options(false, false), none),
        ] {
            let result = written(MySql, to, call, options);
            assert_eq!(result.as_deref(), Ok(expected), "{call} {options:?}");
        }
    }
}

#[test]
fn warns_of_another_value() {
    for (from, to, call, expected) in [
        (
            MySql,
            Postgresql,
            "TRIM(BOTH 'xy' FROM a)",
            &[TrimCharacters][..],
        ),
        (MySql, Postgresql, "TRIM(BOTH b FROM a)", &[TrimCharacters]),
        (MySql, Postgresql, "TRIM(BOTH 'é' FROM a)", &[]),
        (MySql, MariaDb, "TRIM(BOTH 'xy' FROM a)", &[]),
        (Postgresql, Clickhouse, "TRIM(BOTH 'x' FROM a)", &[]),
        (
            Postgresql,
            Clickhouse,
            "TRIM(BOTH 'é' FROM a)",
            &[CountsBytes],
        ),
        (Postgresql, Sqlite, "TRIM(BOTH 'xy' FROM a)", &[]),
        (MySql, Postgresql, "SUBSTRING(a, 3, 5)", &[]),
        (MySql, Postgresql, "SUBSTRING(a, -3)", &[SubstringBounds]),
        (MySql, Postgresql, "SUBSTRING(a, b)", &[SubstringBounds]),
        (MySql, Postgresql, "SUBSTRING(a, 1, b)", &[SubstringBounds]),
        (MySql, Clickhouse, "SUBSTRING(a, -3)", &[CountsBytes]),
        (Sqlite, Duckdb, "SUBSTRING(a, b, c)", &[]),
        (MySql, Postgresql, "POSITION('x' IN a)", &[PositionCase]),
        (MySql, Postgresql, "POSITION(',' IN a)", &[]),
        (Postgresql, Clickhouse, "POSITION('x' IN a)", &[CountsBytes]),
    ] {
        let warnings = write(from, to, call, DEFAULT).unwrap().warnings;
        let kinds: Vec<WarningKind> = warnings.iter().map(|warning| warning.kind).collect();
        assert_eq!(kinds, expected, "{call}");
        assert!(warnings.iter().all(|warning| warning.span.start == 7));
        let strict = WriteOptions {
            strict: true,
            ..DEFAULT
        };
        assert_eq!(write(from, to, call, strict).is_err(), !expected.is_empty());
    }
}

#[test]
fn tells_a_function_that_the_target_may_not_have() {
    for (from, to, call, known) in [
        (Clickhouse, MySql, "cityHash64(a)", false),
        (MySql, Postgresql, "my_function(a)", false),
        (MySql, Postgresql, "IFNULL(a, b)", false),
        (MySql, Sqlite, "IFNULL(a, b)", true),
        // Words of the grammars, in no list of a server.
        (MySql, Postgresql, "COALESCE(a, b), CURRENT_DATE", true),
        (Postgresql, Duckdb, "EXTRACT(YEAR FROM a), count(*)", true),
        (MySql, Clickhouse, "UPPER(a), CONCAT(a, b)", true),
        // The case counts there.
        (Duckdb, Clickhouse, "tostring(a)", false),
        // Its own engine: nothing to tell.
        (MySql, MySql, "my_function(a)", true),
    ] {
        let warnings = write(from, to, call, DEFAULT).unwrap().warnings;
        let expected: &[WarningKind] = if known { &[] } else { &[UnknownFunction] };
        let kinds: Vec<WarningKind> = warnings.iter().map(|warning| warning.kind).collect();
        assert_eq!(kinds, expected, "{call} for {to}");
    }
}

#[test]
fn knows_the_common_functions_everywhere() {
    for name in [
        "abs",
        "avg",
        "coalesce",
        "concat",
        "count",
        "lag",
        "lower",
        "max",
        "min",
        "nullif",
        "rank",
        "replace",
        "round",
        "row_number",
        "sum",
        "upper",
    ] {
        for to in Engine::ALL {
            let from = if to == MySql { MariaDb } else { MySql };
            let warnings = write(from, to, &format!("{name}(a)"), DEFAULT)
                .unwrap()
                .warnings;
            assert_eq!(warnings, [], "{name} for {to}");
        }
    }
}

#[test]
fn refuses_a_call_without_an_equal() {
    for (from, to, call) in [
        // Constant characters alone.
        (MySql, Clickhouse, "TRIM(BOTH b FROM a)"),
        // A regular expression.
        (Postgresql, MySql, "SUBSTRING(a FROM 'x.')"),
        (Postgresql, MySql, "SUBSTRING(a, 'x.')"),
        (Clickhouse, Postgresql, "position(a, 'x', 3)"),
        (MySql, Postgresql, "CONVERT(a USING utf8mb4)"),
        (Postgresql, MySql, "OVERLAY(a PLACING 'x' FROM 2)"),
        // Not a call of PostgreSQL.
        (Postgresql, MySql, "SUBSTR(a FROM 3)"),
    ] {
        assert_eq!(
            written(from, to, call, DEFAULT),
            Err(call.to_string()),
            "{call}"
        );
    }
}

#[test]
fn follows_the_version_of_the_target() {
    let script = Script::new("SELECT SUBSTRING(a, 2)", Dialect::latest(MySql));
    let write = |version| {
        let target = Dialect::parse(Sqlite, version).unwrap();
        script.write_for(target, DEFAULT).unwrap().text
    };
    assert_eq!(write("3.33.0"), "SELECT SUBSTR(a, 2)");
    assert_eq!(write("3.34.0"), "SELECT SUBSTRING(a, 2)");
}

#[test]
fn tells_where_a_written_argument_comes_from() {
    let text = "SELECT SUBSTR(yaer, 3) FROM t";
    let script = Script::new(text, Dialect::latest(MySql));
    let target = Dialect::latest(Postgresql);
    let written = script.write_for(target, DEFAULT).unwrap();
    let at = written.text.find("yaer").unwrap();
    assert_eq!(written.origin(at), text.find("yaer").unwrap());
}

#[test]
fn keeps_what_two_engines_alone_have() {
    let call = "CONVERT(a USING utf8mb4), CHAR(65, 66 USING utf8mb4)";
    let result = written(MySql, MariaDb, call, DEFAULT);
    assert_eq!(result.as_deref(), Ok(call));
}
