//! Functions that the engines name or spell otherwise: each one has a
//! canonical form, which carries the meaning, and `write` spells it for an
//! engine. Adding a function is a variant of `Call`, its spellings in
//! `read`, those of the engines in `write`, and in `differences` what the
//! servers do not compute alike. Of the others, the lists of
//! `functions/<engine>.yaml` tell which engine has a function of their name.
//!
//! The values were compared on 2026-12-31 on MySQL 8.0.11 and 26.10.0,
//! MariaDB 10.6.3 and 13.0.2, PostgreSQL 12.0 and 19.0, SQLite 3.50.4,
//! DuckDB 2.0.1, ClickHouse 25.3.1.2703 and 26.12.4.14.

use crate::dialect::{Dialect, Engine};
use crate::tree::{CastForm, Expr, ExprKind, Function, Literal};
use crate::version::Bounds;
use crate::writing::WarningKind;

use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};

/// A call in its canonical form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Call<'a> {
    /// `SUBSTRING(value FROM start FOR length)`.
    Substring {
        value: &'a Expr,
        /// The first character without one.
        start: Option<&'a Expr>,
        /// Up to the end without one.
        length: Option<&'a Expr>,
    },
    /// `TRIM(BOTH characters FROM value)`.
    Trim {
        side: Side,
        /// The spaces without them.
        characters: Option<&'a Expr>,
        value: &'a Expr,
    },
    /// `POSITION(searched IN value)`.
    Position { searched: &'a Expr, value: &'a Expr },
    /// `toStartOfMonth(value)` of ClickHouse: a date.
    StartOfMonth { value: &'a Expr },
}

/// Side that `TRIM` cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Both,
    Leading,
    Trailing,
}

impl Side {
    fn word(self) -> &'static str {
        match self {
            Self::Both => "BOTH",
            Self::Leading => "LEADING",
            Self::Trailing => "TRAILING",
        }
    }

    /// Function that cuts this side alone.
    fn function(self) -> &'static str {
        match self {
            Self::Both => "TRIM",
            Self::Leading => "LTRIM",
            Self::Trailing => "RTRIM",
        }
    }
}

/// Part of a call that is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Piece<'a> {
    Text(&'static str),
    /// An argument of the first text, written for the target too.
    Argument(&'a Expr),
}

/// First version tried whose `TRIM` takes a comma.
const CLICKHOUSE_TRIM: Bounds = Bounds::since(26, 12, 4);

/// `SUBSTR` alone before it. Tried on 3.33.0 and 3.34.0.
const SQLITE_SUBSTRING: Bounds = Bounds::since(3, 34, 0);

/// The words before the arguments: `["BOTH", "FROM"]` for `TRIM(BOTH 'x'
/// FROM a)`.
pub(crate) fn argument_words(function: &Function) -> Vec<&str> {
    let arguments = function.arguments.iter().flat_map(|all| &all.list);
    arguments.map(|argument| argument.word.as_str()).collect()
}

/// The canonical form of a call, when `dialect` has this spelling and gives
/// it this meaning.
pub(crate) fn read(function: &Function, dialect: Dialect) -> Option<Call<'_>> {
    let engine = dialect.engine();
    let arguments = function.arguments.as_ref()?;
    let [name] = &function.name.parts[..] else {
        return None;
    };
    let plain = !name.quoted
        && !arguments.distinct
        && arguments.order_by.is_empty()
        && arguments.extras.is_empty()
        && function.parameters.is_empty()
        && function.within_group.is_empty()
        && function.filter.is_none()
        && function.over.is_none()
        && arguments.list.iter().all(|argument| {
            argument.name.is_none() && !matches!(argument.value.kind, ExprKind::Wildcard { .. })
        })
        // `a.lower()` of DuckDB: the argument comes first.
        && arguments.list.first().is_some_and(|first| first.value.span.start > name.span.start);
    if !plain {
        return None;
    }
    let values: Vec<&Expr> = arguments.list.iter().map(|one| &one.value).collect();
    let words = argument_words(function);
    let name = name.value.to_ascii_uppercase();
    let mysql = engine.is_mysql_family();
    let postgresql_like = matches!(engine, Postgresql | Duckdb);
    match name.as_str() {
        "SUBSTRING" | "SUBSTR" | "MID" => {
            let standard = name == "SUBSTRING";
            let named = match name.as_str() {
                "SUBSTRING" => engine != Sqlite || dialect.has(SQLITE_SUBSTRING),
                "MID" => mysql || engine == Clickhouse,
                _ => true,
            };
            let (start, length) = match words[..] {
                ["", ""] => (Some(values[1]), None),
                ["", "", ""] => (Some(values[1]), Some(values[2])),
                ["", "FROM"] if mysql || standard && engine != Sqlite => (Some(values[1]), None),
                ["", "FROM", "FOR"] if mysql || standard && engine != Sqlite => {
                    (Some(values[1]), Some(values[2]))
                }
                ["", "FOR"] if standard && postgresql_like => (None, Some(values[1])),
                // DuckDB 1.4.4 reads it, 2.0.1 does not.
                ["", "FOR", "FROM"] if standard && engine == Postgresql => {
                    (Some(values[2]), Some(values[1]))
                }
                _ => return None,
            };
            // `SUBSTRING(a FROM 'x.')`: a regular expression (PostgreSQL).
            (named && start.is_none_or(|start| string(start).is_none())).then_some(
                Call::Substring {
                    value: values[0],
                    start,
                    length,
                },
            )
        }
        "TRIM" | "LTRIM" | "RTRIM" | "BTRIM" => {
            let alone = match name.as_str() {
                "LTRIM" => Side::Leading,
                "RTRIM" => Side::Trailing,
                _ => Side::Both,
            };
            let side = |words: &str| match words.split(' ').next() {
                Some("LEADING") => Side::Leading,
                Some("TRAILING") => Side::Trailing,
                _ => Side::Both,
            };
            let commas = postgresql_like
                || engine == Sqlite
                || engine == Clickhouse && dialect.has(CLICKHOUSE_TRIM);
            let (side, characters, value) = match words[..] {
                [""] => (alone, None, values[0]),
                ["", ""] if commas => (alone, Some(values[1]), values[0]),
                _ if name != "TRIM" || engine == Sqlite => return None,
                [first @ ("BOTH" | "LEADING" | "TRAILING"), "FROM"] => {
                    (side(first), Some(values[0]), values[1])
                }
                ["", "FROM"] if engine != Clickhouse => (Side::Both, Some(values[0]), values[1]),
                [first @ ("BOTH FROM" | "LEADING FROM" | "TRAILING FROM")]
                    if engine != Clickhouse =>
                {
                    (side(first), None, values[0])
                }
                [first] if postgresql_like => (side(first), None, values[0]),
                [first, ""] if postgresql_like => (side(first), Some(values[1]), values[0]),
                _ => return None,
            };
            (name != "BTRIM" || engine == Postgresql).then_some(Call::Trim {
                side,
                characters,
                value,
            })
        }
        "POSITION" if engine != Sqlite && words == ["", "IN"] => Some(Call::Position {
            searched: values[0],
            value: values[1],
        }),
        "LOCATE" if mysql && words == ["", ""] => Some(Call::Position {
            searched: values[0],
            value: values[1],
        }),
        // The `INSTR` of ClickHouse compares in any case: another function.
        "POSITION" | "INSTR" | "STRPOS" if words == ["", ""] => {
            let known = match name.as_str() {
                "POSITION" => engine == Clickhouse,
                "INSTR" => mysql || matches!(engine, Sqlite | Duckdb),
                _ => postgresql_like,
            };
            known.then_some(Call::Position {
                searched: values[1],
                value: values[0],
            })
        }
        // Its name counts with its case there.
        "TOSTARTOFMONTH"
            if engine == Clickhouse
                && words == [""]
                && function.name.last().value == "toStartOfMonth" =>
        {
            Some(Call::StartOfMonth { value: values[0] })
        }
        _ => None,
    }
}

/// The call as `target` spells its canonical form, with words between the
/// arguments when `verbose` asks for them and the target reads them; `None`
/// when the target has no such call.
pub(crate) fn write<'a>(call: &Call<'a>, target: Dialect, verbose: bool) -> Option<Vec<Piece<'a>>> {
    use Piece::{Argument, Text};
    let engine = target.engine();
    Some(match *call {
        Call::Substring {
            value,
            start,
            length,
        } => {
            let name = if engine == Sqlite && !target.has(SQLITE_SUBSTRING) {
                "SUBSTR("
            } else {
                "SUBSTRING("
            };
            let (from, to) = if verbose && engine != Sqlite {
                (" FROM ", " FOR ")
            } else {
                (", ", ", ")
            };
            let mut pieces = vec![Text(name), Argument(value), Text(from)];
            pieces.push(start.map_or(Text("1"), Argument));
            if let Some(length) = length {
                pieces.extend([Text(to), Argument(length)]);
            }
            pieces.push(Text(")"));
            pieces
        }
        Call::Trim {
            side,
            characters,
            value,
        } => {
            let words = match engine {
                Sqlite => false,
                Postgresql | Duckdb => verbose,
                // No comma in MySQL, nor in every version of ClickHouse.
                MySql | MariaDb | Clickhouse => true,
            };
            match characters {
                // ClickHouse refuses any other value.
                Some(characters) if engine == Clickhouse && string(characters).is_none() => {
                    return None;
                }
                Some(characters) if words => vec![
                    Text("TRIM("),
                    Text(side.word()),
                    Text(" "),
                    Argument(characters),
                    Text(" FROM "),
                    Argument(value),
                    Text(")"),
                ],
                Some(characters) => vec![
                    Text(side.function()),
                    Text("("),
                    Argument(value),
                    Text(", "),
                    Argument(characters),
                    Text(")"),
                ],
                None if verbose && side != Side::Both && !matches!(engine, Sqlite | Clickhouse) => {
                    vec![
                        Text("TRIM("),
                        Text(side.word()),
                        Text(" FROM "),
                        Argument(value),
                        Text(")"),
                    ]
                }
                None => vec![Text(side.function()), Text("("), Argument(value), Text(")")],
            }
        }
        Call::Position { searched, value } if engine == Sqlite => vec![
            Text("INSTR("),
            Argument(value),
            Text(", "),
            Argument(searched),
            Text(")"),
        ],
        Call::Position { searched, value } => {
            let mut pieces = vec![Text("POSITION(")];
            // `IN` is an operator too.
            for (argument, after) in [(searched, " IN "), (value, ")")] {
                if is_operand(argument) {
                    pieces.push(Argument(argument));
                } else {
                    pieces.extend([Text("("), Argument(argument), Text(")")]);
                }
                pieces.push(Text(after));
            }
            pieces
        }
        Call::StartOfMonth { value } => {
            let (before, after) = match engine {
                Clickhouse => ("toStartOfMonth(", ")"),
                // `DATE_FORMAT` gives a string.
                MySql | MariaDb => ("CAST(DATE_FORMAT(", ", '%Y-%m-01') AS DATE)"),
                Postgresql | Duckdb => ("CAST(date_trunc('month', ", ") AS DATE)"),
                Sqlite => ("date(", ", 'start of month')"),
            };
            vec![Text(before), Argument(value), Text(after)]
        }
    })
}

/// What `source` and `target` do not compute alike in a call, whatever its
/// spelling.
pub(crate) fn differences(
    call: &Call<'_>,
    source: Engine,
    target: Engine,
) -> Vec<(WarningKind, String)> {
    let mut found = Vec::new();
    let mysql = source.is_mysql_family() != target.is_mysql_family();
    let bytes = (source == Clickhouse) != (target == Clickhouse);
    let mut count = |function: &str| {
        if bytes {
            found.push((
                WarningKind::CountsBytes,
                format!("{function} counts bytes in ClickHouse, and characters elsewhere"),
            ));
        }
    };
    match *call {
        Call::Substring { start, length, .. } => {
            count("SUBSTRING");
            // What a start under 1 gives.
            let under = |engine| match engine {
                MySql | MariaDb | Clickhouse => 0,
                Postgresql => 1,
                Sqlite | Duckdb => 2,
            };
            // What a length under 0 gives.
            let negative = |engine| match engine {
                MySql | MariaDb => 0,
                Postgresql => 1,
                Sqlite | Duckdb => 2,
                Clickhouse => 3,
            };
            let start = start.is_some_and(|start| number(start).is_none_or(|n| n == 0));
            let length = length.is_some_and(|length| number(length).is_none());
            if start && under(source) != under(target) {
                found.push((
                    WarningKind::SubstringBounds,
                    format!("SUBSTRING does not read a start under 1 the same way in {source} and {target}"),
                ));
            } else if length && negative(source) != negative(target) {
                found.push((
                    WarningKind::SubstringBounds,
                    format!("SUBSTRING does not read a length under 0 the same way in {source} and {target}"),
                ));
            }
        }
        Call::Trim { characters, .. } => {
            // `é` cuts a half of `à`.
            if characters
                .and_then(string)
                .is_some_and(|text| !text.is_ascii())
            {
                count("TRIM");
            }
            let several = characters.is_some_and(|characters| {
                string(characters).is_none_or(|text| text.chars().count() > 1)
            });
            if mysql && several {
                found.push((
                    WarningKind::TrimCharacters,
                    "TRIM with several characters cuts the whole string in MySQL and MariaDB, and each of its characters elsewhere"
                        .to_string(),
                ));
            }
        }
        Call::Position { searched, .. } => {
            count("POSITION");
            let letters = string(searched).is_none_or(|text| text.chars().any(char::is_alphabetic));
            if mysql && letters {
                found.push((
                    WarningKind::PositionCase,
                    "POSITION follows the collation in MySQL and MariaDB, often in any case, and compares exactly elsewhere"
                        .to_string(),
                ));
            }
        }
        Call::StartOfMonth { .. } => {}
    }
    found
}

/// Function that the servers of an engine know.
struct Known {
    name: &'static str,
    /// Does its name count in any case?
    any_case: bool,
    bounds: Bounds,
}

/// Tables written by `build.rs`.
mod tables {
    use super::Known;
    use crate::version::{Bounds, Version};

    include!(concat!(env!("OUT_DIR"), "/functions.rs"));
}

/// Does the version have a function of this name?
pub(crate) fn is_known(name: &str, dialect: Dialect) -> bool {
    let known = match dialect.engine() {
        MySql => tables::MYSQL,
        MariaDb => tables::MARIADB,
        Postgresql => tables::POSTGRESQL,
        Sqlite => tables::SQLITE,
        Duckdb => tables::DUCKDB,
        Clickhouse => tables::CLICKHOUSE,
    };
    let capitals = name.to_ascii_uppercase();
    let start = known.partition_point(|one| one.name.to_ascii_uppercase() < capitals);
    known[start..]
        .iter()
        .take_while(|one| one.name.eq_ignore_ascii_case(name))
        .any(|one| (one.any_case || one.name == name) && dialect.has(one.bounds))
}

/// Does it stand as it is before and after `IN`?
fn is_operand(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Literal(_)
            | ExprKind::Column(_)
            | ExprKind::Function(_)
            | ExprKind::Nested(_)
            | ExprKind::Subquery(_)
            | ExprKind::Cast {
                form: CastForm::Cast,
                ..
            }
    )
}

/// Value of a string written as it is.
fn string(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Literal(Literal::String { value, .. }) => Some(value),
        ExprKind::Nested(inner) => string(inner),
        _ => None,
    }
}

/// Value of a whole number written as it is, 0 or more.
fn number(expr: &Expr) -> Option<u64> {
    match &expr.kind {
        ExprKind::Literal(Literal::Number(number)) => number.parse().ok(),
        ExprKind::Nested(inner) => self::number(inner),
        _ => None,
    }
}
