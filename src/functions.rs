//! Functions that the engines name or spell otherwise: each one has a
//! canonical form, which carries the meaning, and `write` spells it for an
//! engine. Adding a function is a variant of `Call`, its spellings in
//! `read`, those of the engines in `write`, and in `differences` what the
//! servers do not compute alike.
//!
//! What a name alone tells is in the files of `functions/`: the names that
//! the engines give to one meaning (`meanings.yaml`), the calls whose values
//! differ (`differences.yaml`), and the functions of each engine.
//!
//! The values were compared on 2026-12-31 on MySQL 8.0.11 and 26.10.0,
//! MariaDB 10.6.3 and 13.0.2, PostgreSQL 12.0 and 19.0, SQLite 3.50.4,
//! DuckDB 2.0.1, ClickHouse 25.3.1.2703 and 26.12.4.14.

use crate::dialect::{Dialect, Engine};
use crate::tree::{Argument, CastForm, Expr, ExprKind, Function, Literal};
use crate::version::Bounds;
use crate::writing::WarningKind;

use Engine::{ClickHouse, DuckDb, MariaDb, MySql, PostgreSql, Sqlite};

/// A call in its canonical form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Call<'a> {
    /// `SUBSTRING(value FROM start FOR length)`.
    Substring {
        /// Of ClickHouse, which counts bytes there.
        bytes: bool,
        value: &'a Expr,
        /// The first character without one.
        start: Option<&'a Expr>,
        /// Up to the end without one.
        length: Option<&'a Expr>,
    },
    /// `TRIM(BOTH characters FROM value)`.
    Trim {
        /// Of ClickHouse, which cuts bytes.
        bytes: bool,
        side: Side,
        /// The spaces without them.
        characters: Option<&'a Expr>,
        value: &'a Expr,
    },
    /// `POSITION(searched IN value)`.
    Position {
        /// Of ClickHouse, which counts bytes there.
        bytes: bool,
        searched: &'a Expr,
        value: &'a Expr,
    },
    /// `toStartOfMonth(value)` of ClickHouse: a date.
    StartOfMonth { value: &'a Expr },
    /// Number of the day in the week.
    DayOfWeek { days: Days, value: &'a Expr },
    /// Digest of a text, in hexadecimal small letters.
    Digest { digest: Digest, value: &'a Expr },
    /// `CONCAT(a, b)`.
    Concat {
        /// Is it NULL when one of its arguments is? The others skip it.
        null: bool,
        values: &'a [Argument],
    },
}

/// First day of the week, and its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Days {
    Sunday0,
    Sunday1,
    Monday0,
    Monday1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Digest {
    Md5,
    Sha1,
    Sha256,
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
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece<'a> {
    /// In small letters when the call is.
    Text(&'static str),
    /// Its case counts.
    Exact(String),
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
    let exact = name.value.as_str();
    let name = name.value.to_ascii_uppercase();
    let bytes = engine == ClickHouse;
    let mysql = engine.is_mysql_family();
    let postgresql_like = matches!(engine, PostgreSql | DuckDb);
    match name.as_str() {
        "SUBSTRING" | "SUBSTR" | "MID" => {
            let standard = name == "SUBSTRING";
            let named = match name.as_str() {
                "SUBSTRING" => engine != Sqlite || dialect.has(SQLITE_SUBSTRING),
                "MID" => mysql || engine == ClickHouse,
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
                ["", "FOR", "FROM"] if standard && engine == PostgreSql => {
                    (Some(values[2]), Some(values[1]))
                }
                _ => return None,
            };
            // `SUBSTRING(a FROM 'x.')`: a regular expression (PostgreSQL).
            (named && start.is_none_or(|start| string(start).is_none())).then_some(
                Call::Substring {
                    bytes,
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
                || engine == ClickHouse && dialect.has(CLICKHOUSE_TRIM);
            let (side, characters, value) = match words[..] {
                [""] => (alone, None, values[0]),
                ["", ""] if commas => (alone, Some(values[1]), values[0]),
                _ if name != "TRIM" || engine == Sqlite => return None,
                [first @ ("BOTH" | "LEADING" | "TRAILING"), "FROM"] => {
                    (side(first), Some(values[0]), values[1])
                }
                ["", "FROM"] if engine != ClickHouse => (Side::Both, Some(values[0]), values[1]),
                [first @ ("BOTH FROM" | "LEADING FROM" | "TRAILING FROM")]
                    if engine != ClickHouse =>
                {
                    (side(first), None, values[0])
                }
                [first] if postgresql_like => (side(first), None, values[0]),
                [first, ""] if postgresql_like => (side(first), Some(values[1]), values[0]),
                _ => return None,
            };
            (name != "BTRIM" || engine == PostgreSql).then_some(Call::Trim {
                bytes,
                side,
                characters,
                value,
            })
        }
        "POSITION" if engine != Sqlite && words == ["", "IN"] => Some(Call::Position {
            bytes,
            searched: values[0],
            value: values[1],
        }),
        "LOCATE" if mysql && words == ["", ""] => Some(Call::Position {
            bytes,
            searched: values[0],
            value: values[1],
        }),
        // The `INSTR` of ClickHouse compares in any case: another function.
        "POSITION" | "INSTR" | "STRPOS" if words == ["", ""] => {
            let known = match name.as_str() {
                "POSITION" => engine == ClickHouse,
                "INSTR" => mysql || matches!(engine, Sqlite | DuckDb),
                _ => postgresql_like,
            };
            known.then_some(Call::Position {
                bytes,
                searched: values[1],
                value: values[0],
            })
        }
        // Its name counts with its case there.
        "TOSTARTOFMONTH" if engine == ClickHouse && words == [""] && exact == "toStartOfMonth" => {
            Some(Call::StartOfMonth { value: values[0] })
        }
        "SUBSTRINGUTF8" if exact == "substringUTF8" && matches!(values.len(), 2 | 3) => {
            Some(Call::Substring {
                bytes: false,
                value: values[0],
                start: Some(values[1]),
                length: values.get(2).copied(),
            })
        }
        "POSITIONUTF8" if exact == "positionUTF8" && values.len() == 2 => Some(Call::Position {
            bytes: false,
            searched: values[1],
            value: values[0],
        }),
        "DAYOFWEEK" | "WEEKDAY" | "ISODOW" | "TODAYOFWEEK" => {
            let days = match (name.as_str(), engine, &values[1..]) {
                ("DAYOFWEEK", MySql | MariaDb, []) => Days::Sunday1,
                ("WEEKDAY", MySql | MariaDb, []) => Days::Monday0,
                ("DAYOFWEEK" | "WEEKDAY", DuckDb, []) => Days::Sunday0,
                ("ISODOW", DuckDb, []) => Days::Monday1,
                ("DAYOFWEEK", ClickHouse, []) => Days::Monday1,
                ("TODAYOFWEEK", ClickHouse, mode) if exact == "toDayOfWeek" => match mode {
                    [] => Days::Monday1,
                    [mode] => match number(mode)? {
                        0 => Days::Monday1,
                        1 => Days::Monday0,
                        2 => Days::Sunday0,
                        3 => Days::Sunday1,
                        _ => return None,
                    },
                    _ => return None,
                },
                _ => return None,
            };
            Some(Call::DayOfWeek {
                days,
                value: values[0],
            })
        }
        "CONCAT" if words.iter().all(|word| word.is_empty()) => Some(Call::Concat {
            null: mysql || engine == ClickHouse,
            values: &arguments.list,
        }),
        "MD5" | "SHA" | "SHA1" | "SHA2" | "SHA256" => {
            let digest = match (name.as_str(), &values[1..]) {
                // The bytes, and not their digits, in ClickHouse; so are
                // those of `sha256` in PostgreSQL.
                ("MD5", []) if engine != ClickHouse && engine != Sqlite => Digest::Md5,
                ("SHA", []) if mysql => Digest::Sha1,
                ("SHA1", []) if mysql || engine == DuckDb => Digest::Sha1,
                ("SHA2", [size]) if mysql && number(size) == Some(256) => Digest::Sha256,
                ("SHA256", []) if engine == DuckDb => Digest::Sha256,
                _ => return None,
            };
            Some(Call::Digest {
                digest,
                value: values[0],
            })
        }
        _ => None,
    }
}

/// The call as `target` spells its canonical form, with words between the
/// arguments when `verbose` asks for them and the target reads them; `None`
/// when the target has no such call.
pub(crate) fn write<'a>(call: &Call<'a>, target: Dialect, verbose: bool) -> Option<Vec<Piece<'a>>> {
    use Piece::{Argument, Exact, Text};
    let engine = target.engine();
    let exact = |text: &str| Exact(text.to_string());
    Some(match *call {
        // The characters of ClickHouse have their own functions, in one
        // spelling.
        Call::Substring {
            bytes: false,
            value,
            start,
            length,
        } if engine == ClickHouse => {
            let mut pieces = vec![exact("substringUTF8("), Argument(value), Text(", ")];
            pieces.push(start.map_or(Text("1"), Argument));
            if let Some(length) = length {
                pieces.extend([Text(", "), Argument(length)]);
            }
            pieces.push(Text(")"));
            pieces
        }
        Call::Position {
            bytes: false,
            searched,
            value,
        } if engine == ClickHouse => vec![
            exact("positionUTF8("),
            Argument(value),
            Text(", "),
            Argument(searched),
            Text(")"),
        ],
        // Its `TRIM` would cut a half of `à` for `é`.
        Call::Trim {
            bytes: false,
            side,
            characters: Some(characters),
            value,
        } if engine == ClickHouse && string(characters).is_some_and(|text| !text.is_ascii()) => {
            let mut set = String::new();
            for letter in string(characters)?.chars() {
                // Once for the expression, once for the string.
                match letter {
                    '\\' => set += r"\\\\",
                    '[' | ']' | '^' | '-' => set.extend([r"\\", letter.to_string().as_str()]),
                    '\'' => set += "''",
                    _ => set.push(letter),
                }
            }
            let pattern = match side {
                Side::Both => format!("^[{set}]+|[{set}]+$"),
                Side::Leading => format!("^[{set}]+"),
                Side::Trailing => format!("[{set}]+$"),
            };
            vec![
                exact("replaceRegexpAll("),
                Argument(value),
                Exact(format!(", '{pattern}', '')")),
            ]
        }
        Call::Substring {
            value,
            start,
            length,
            ..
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
            ..
        } => {
            let words = match engine {
                Sqlite => false,
                PostgreSql | DuckDb => verbose,
                // No comma in MySQL, nor in every version of ClickHouse.
                MySql | MariaDb | ClickHouse => true,
            };
            match characters {
                // ClickHouse refuses any other value.
                Some(characters) if engine == ClickHouse && string(characters).is_none() => {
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
                None if verbose && side != Side::Both && !matches!(engine, Sqlite | ClickHouse) => {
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
        Call::Position {
            searched, value, ..
        } if engine == Sqlite => vec![
            Text("INSTR("),
            Argument(value),
            Text(", "),
            Argument(searched),
            Text(")"),
        ],
        Call::Position {
            searched, value, ..
        } => {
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
                ClickHouse => ("toStartOfMonth(", ")"),
                // `DATE_FORMAT` gives a string.
                MySql | MariaDb => ("CAST(DATE_FORMAT(", ", '%Y-%m-01') AS DATE)"),
                PostgreSql | DuckDb => ("CAST(date_trunc('month', ", ") AS DATE)"),
                Sqlite => ("date(", ", 'start of month')"),
            };
            vec![Text(before), Argument(value), Text(after)]
        }
        Call::DayOfWeek { days, value } => {
            use Days::{Monday0, Monday1, Sunday0, Sunday1};
            let (before, after) = match (engine, days) {
                (MySql | MariaDb, Sunday0) => ("(DAYOFWEEK(", ") - 1)"),
                (MySql | MariaDb, Sunday1) => ("DAYOFWEEK(", ")"),
                (MySql | MariaDb, Monday0) => ("WEEKDAY(", ")"),
                (MySql | MariaDb, Monday1) => ("(WEEKDAY(", ") + 1)"),
                (PostgreSql, Sunday0) => ("CAST(EXTRACT(DOW FROM ", ") AS INTEGER)"),
                (PostgreSql, Sunday1) => ("(CAST(EXTRACT(DOW FROM ", ") AS INTEGER) + 1)"),
                (PostgreSql, Monday0) => ("(CAST(EXTRACT(ISODOW FROM ", ") AS INTEGER) - 1)"),
                (PostgreSql, Monday1) => ("CAST(EXTRACT(ISODOW FROM ", ") AS INTEGER)"),
                (Sqlite, Sunday0) => ("CAST(strftime('%w', ", ") AS INTEGER)"),
                (Sqlite, Sunday1) => ("(CAST(strftime('%w', ", ") AS INTEGER) + 1)"),
                (Sqlite, Monday0) => ("((CAST(strftime('%w', ", ") AS INTEGER) + 6) % 7)"),
                (Sqlite, Monday1) => ("((CAST(strftime('%w', ", ") AS INTEGER) + 6) % 7 + 1)"),
                (DuckDb, Sunday0) => ("dayofweek(", ")"),
                (DuckDb, Sunday1) => ("(dayofweek(", ") + 1)"),
                (DuckDb, Monday0) => ("(isodow(", ") - 1)"),
                (DuckDb, Monday1) => ("isodow(", ")"),
                (ClickHouse, Sunday0) => ("toDayOfWeek(", ", 2)"),
                (ClickHouse, Sunday1) => ("toDayOfWeek(", ", 3)"),
                (ClickHouse, Monday0) => ("toDayOfWeek(", ", 1)"),
                (ClickHouse, Monday1) => ("toDayOfWeek(", ")"),
            };
            vec![exact(before), Argument(value), exact(after)]
        }
        Call::Concat { null, values } => {
            let literal = |one: &crate::tree::Argument| string(&one.value).is_some();
            let target_null = engine.is_mysql_family() || engine == ClickHouse;
            // The start, what goes around a value, what is between two, the end.
            let (before, open, between, close, after) = match engine {
                _ if null == target_null || values.iter().all(literal) => {
                    ("CONCAT(", "", ", ", "", ")")
                }
                MySql | MariaDb => ("CONCAT_WS('', ", "", ", ", "", ")"),
                ClickHouse => ("CONCAT(", "ifNull(toString(", ", ", "), '')", ")"),
                PostgreSql | Sqlite | DuckDb => ("(", "CAST(", " || ", " AS TEXT)", ")"),
            };
            let mut pieces = vec![Text(before)];
            for (place, one) in values.iter().enumerate() {
                if place > 0 {
                    pieces.push(Text(between));
                }
                // A string is a text already, and is not NULL.
                if open.is_empty() || literal(one) {
                    pieces.push(Argument(&one.value));
                } else {
                    pieces.extend([exact(open), Argument(&one.value), Text(close)]);
                }
            }
            pieces.push(Text(after));
            pieces
        }
        Call::Digest { digest, value } => {
            let (before, after) = match (engine, digest) {
                (ClickHouse, Digest::Md5) => ("lower(hex(MD5(", ")))"),
                (ClickHouse, Digest::Sha1) => ("lower(hex(SHA1(", ")))"),
                (ClickHouse, Digest::Sha256) => ("lower(hex(SHA256(", ")))"),
                (_, Digest::Md5) => ("MD5(", ")"),
                (_, Digest::Sha1) => ("SHA1(", ")"),
                (MySql | MariaDb, Digest::Sha256) => ("SHA2(", ", 256)"),
                (PostgreSql, Digest::Sha256) => ("ENCODE(SHA256(CONVERT_TO(", ", 'UTF8')), 'hex')"),
                (_, Digest::Sha256) => ("SHA256(", ")"),
            };
            if engine == ClickHouse {
                vec![exact(before), Argument(value), exact(after)]
            } else {
                vec![Text(before), Argument(value), Text(after)]
            }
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
    let mut count = |bytes: bool, function: &str| {
        if bytes && target != ClickHouse {
            found.push((
                WarningKind::CountsBytes,
                format!("{function} counts bytes in ClickHouse, and characters elsewhere"),
            ));
        }
    };
    match *call {
        Call::Substring {
            bytes,
            start,
            length,
            ..
        } => {
            count(bytes, "SUBSTRING");
            // What a start under 1 gives.
            let under = |engine| match engine {
                MySql | MariaDb | ClickHouse => 0,
                PostgreSql => 1,
                Sqlite | DuckDb => 2,
            };
            // What a length under 0 gives.
            let negative = |engine| match engine {
                MySql | MariaDb => 0,
                PostgreSql => 1,
                Sqlite | DuckDb => 2,
                ClickHouse => 3,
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
        Call::Trim {
            bytes, characters, ..
        } => {
            // `é` cuts a half of `à`.
            if characters
                .and_then(string)
                .is_some_and(|text| !text.is_ascii())
            {
                count(bytes, "TRIM");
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
        Call::Position {
            bytes, searched, ..
        } => {
            count(bytes, "POSITION");
            let letters = string(searched).is_none_or(|text| text.chars().any(char::is_alphabetic));
            if mysql && letters {
                found.push((
                    WarningKind::PositionCase,
                    "POSITION follows the collation in MySQL and MariaDB, often in any case, and compares exactly elsewhere"
                        .to_string(),
                ));
            }
        }
        Call::StartOfMonth { .. }
        | Call::DayOfWeek { .. }
        | Call::Digest { .. }
        | Call::Concat { .. } => {}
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

/// Names that the engines give to one function.
pub(crate) struct Meaning {
    meaning: &'static str,
    arguments: usize,
    /// By engine, in the order of `Engine::ALL`: the first one is written.
    names: [&'static [&'static str]; 6],
}

/// A call that gives several values, measured on the servers.
struct Difference {
    /// Name of the function, or its meaning.
    label: &'static str,
    /// `('Été', 2)`.
    call: &'static str,
    arguments: usize,
    /// Places of the arguments under 0.
    negative: &'static [usize],
    /// With NULL.
    null: bool,
    /// With a letter out of ASCII.
    accent: bool,
    /// Each value, with the engines that give it.
    values: &'static [(&'static [usize], &'static str)],
}

/// Tables written by `build.rs`.
mod tables {
    use super::{Difference, Known, Meaning};
    use crate::version::{Bounds, Version};

    include!(concat!(env!("OUT_DIR"), "/functions.rs"));
}

/// Does the version have a function of this name?
pub(crate) fn is_known(name: &str, dialect: Dialect) -> bool {
    let known = match dialect.engine() {
        MySql => tables::MYSQL,
        MariaDb => tables::MARIADB,
        PostgreSql => tables::POSTGRESQL,
        Sqlite => tables::SQLITE,
        DuckDb => tables::DUCKDB,
        ClickHouse => tables::CLICKHOUSE,
    };
    let capitals = name.to_ascii_uppercase();
    let start = known.partition_point(|one| one.name.to_ascii_uppercase() < capitals);
    known[start..]
        .iter()
        .take_while(|one| one.name.eq_ignore_ascii_case(name))
        .any(|one| (one.any_case || one.name == name) && dialect.has(one.bounds))
}

/// The meaning of a call that a name alone tells.
pub(crate) fn meaning(function: &Function, engine: Engine) -> Option<&'static Meaning> {
    let arguments = function.arguments.as_ref()?;
    let [name] = &function.name.parts[..] else {
        return None;
    };
    // `a.upper()` of DuckDB: the argument comes first.
    let first = arguments.list.first()?;
    if name.quoted || first.value.span.start < name.span.start {
        return None;
    }
    tables::MEANINGS
        .iter()
        .find(|one| one.arguments == arguments.list.len() && one.has(&name.value, engine))
}

impl Meaning {
    fn has(&self, name: &str, engine: Engine) -> bool {
        self.names[engine as usize].iter().any(|one| {
            // `lengthUTF8` counts with its case.
            let exact = one.contains(|c: char| c.is_ascii_lowercase());
            *one == name || !exact && one.eq_ignore_ascii_case(name)
        })
    }

    /// The name that `target` gives it, its own one or `name` if it has it.
    pub(crate) fn name(
        &self,
        name: &str,
        target: Dialect,
        canonical: bool,
    ) -> Option<&'static str> {
        let engine = target.engine();
        let known = self.names[engine as usize]
            .iter()
            .find(|name| is_known(name, target))?;
        (canonical || !self.has(name, engine)).then_some(known)
    }

    /// Does an engine have a function of this meaning?
    pub(crate) fn is_in(&self, target: Dialect) -> bool {
        let names = self.names[target.engine() as usize];
        names.iter().any(|name| is_known(name, target))
    }

    pub(crate) fn label(&self) -> &'static str {
        self.meaning
    }
}

/// What the servers were seen to give otherwise for a function, of this name
/// or of this meaning: `LENGTH('Été') gives 5 in MySQL and 3 in PostgreSQL`.
pub(crate) fn difference(
    label: &str,
    function: &Function,
    source: Engine,
    target: Engine,
) -> Option<String> {
    let arguments = &function.arguments.as_ref()?.list;
    let cases = || {
        let all = tables::DIFFERENCES.iter();
        all.filter(|one| one.label.eq_ignore_ascii_case(label))
    };
    let most = cases().map(|one| one.arguments).max()?;
    let known = |expr: &Expr| string(expr).is_some() || number(expr).is_some();
    let known = arguments.iter().all(|one| known(&one.value));
    let ascii = |one: &Argument| string(&one.value).is_none_or(str::is_ascii);
    let ascii = known && arguments.iter().all(ascii);
    cases()
        // A function of many arguments was tried with three of them.
        .filter(|one| one.arguments == arguments.len().min(most.max(1)))
        .filter(|one| function.over.is_some() || !one.call.contains(" OVER "))
        // What the text itself excludes.
        .filter(|one| !(one.null && known || one.accent && ascii))
        .filter(|one| {
            let mut places = one.negative.iter();
            !places.any(|at| {
                arguments
                    .get(*at)
                    .is_some_and(|one| number(&one.value).is_some())
            })
        })
        .find_map(|one| {
            let value = |engine: Engine| {
                let mut values = one.values.iter();
                values.find(|(engines, _)| engines.contains(&(engine as usize)))
            };
            let (before, after) = (value(source)?.1, value(target)?.1);
            let shown = |value: &str| match value {
                "" => "an empty string".to_string(),
                "\\N" => "NULL".to_string(),
                _ => value.to_string(),
            };
            (!std::ptr::eq(value(source)?, value(target)?)).then(|| {
                format!(
                    "{}{} gives {} in {source} and {} in {target}",
                    function.name.last().value,
                    one.call,
                    shown(before),
                    shown(after)
                )
            })
        })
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
