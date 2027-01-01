//! Functions that the engines name or spell otherwise, each one under its
//! meaning.
//!
//! The files of `functions/` hold the rules: for each engine, the functions it
//! knows and its calls for each meaning (`<engine>.yaml`), and the calls whose
//! values differ (`differences.yaml`). Here are what applies them, and the
//! warnings that depend on the value of an argument (`told`).
//!
//! The values were compared on 2026-12-31 on MySQL 8.0.11 and 26.10.0,
//! MariaDB 10.6.3 and 13.0.2, PostgreSQL 12.0 and 19.0, SQLite 3.50.4,
//! DuckDB 2.0.1, ClickHouse 25.3.1.2703 and 26.12.4.14.

use crate::dialect::{Dialect, Engine};
use crate::tree::{Argument, CastForm, Expr, ExprKind, Function, Literal};
use crate::version::Bounds;
use crate::writing::{WarningKind, WriteOptions};

use Engine::{ClickHouse, DuckDb, MariaDb, MySql, PostgreSql, Sqlite};

/// A call with its meaning.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Call<'a> {
    meaning: &'static Meaning,
    /// What was read.
    spelling: &'static Spelling,
    values: Values<'a>,
    /// Other pairs after the last two arguments, of a `chain`.
    pairs: &'a [Argument],
}

/// The arguments of a meaning.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Values<'a> {
    /// `{a}`, `{b}`...
    Places([Option<&'a Expr>; 4]),
    /// As many as there are: `[{a}, ...]`.
    Each(&'a [Argument]),
}

/// How a call goes to the target.
pub(crate) enum Writing<'a> {
    /// Under a name, its own one or another: the arguments stay.
    Name,
    /// As it is.
    Same,
    Pieces(Vec<Piece<'a>>),
    /// The target has nothing for these arguments.
    Refused,
}

/// Part of a call that is written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece<'a> {
    /// In small letters when the call is.
    Text(&'static str),
    /// Its case counts.
    Exact(&'static str),
    /// An argument of the first text, written for the target too.
    Argument(&'a Expr),
}

/// Function that the servers of an engine know.
struct Known {
    name: &'static str,
    /// Does its name count in any case?
    any_case: bool,
    bounds: Bounds,
}

/// What an engine computes, with the calls of each one that has it.
#[derive(Debug)]
struct Meaning {
    meaning: &'static str,
    /// By engine, in the order of `Engine::ALL`, as `spellings`.
    near: [Option<Near>; 6],
    /// The first one that the version has is written.
    spellings: [&'static [Spelling]; 6],
}

/// The meaning that the other engines have, when they lack one.
#[derive(Debug)]
struct Near {
    meaning: &'static str,
    /// What it changes.
    warning: Option<(WarningKind, &'static str)>,
}

/// A call of an engine, in `functions/<engine>.yaml`.
#[derive(Debug)]
struct Spelling {
    /// What it writes.
    parts: &'static [Part],
    /// The functions that it calls.
    functions: &'static [&'static str],
    bounds: Bounds,
    /// What an argument is, or is not.
    kinds: &'static [(usize, Kind, bool)],
    /// Can other pairs follow the last two arguments? Each one applies to what
    /// the one before gives.
    chain: bool,
    /// What it reads; `None` for a calculation, which is written only.
    pattern: Option<Pattern>,
}

#[derive(Debug)]
enum Part {
    /// In small letters when the call is.
    Text(&'static str),
    /// A string, or a name that counts with its case.
    Exact(&'static str),
    /// Place of the argument.
    Argument(usize),
    /// The same beside an operator.
    Operand(usize),
    /// What comes again for each argument.
    Each {
        parts: &'static [Part],
        separator: &'static str,
    },
}

/// What is written in the place of an argument.
#[derive(Debug)]
enum Kind {
    String,
    /// A string without an accent.
    Ascii,
    /// A whole number, 0 or more.
    Number,
    /// A comparison, or `TRUE`.
    Boolean,
    /// A time without its colons: `101112`, or `'101112'`.
    Compact,
}

/// A call to read.
#[derive(Debug, Clone, Copy)]
struct Pattern {
    name: &'static str,
    any_case: bool,
    /// Each one after its words: `LEADING`, `FROM`.
    arguments: &'static [(&'static str, Item)],
}

#[derive(Debug, PartialEq)]
enum Item {
    /// Place of the argument.
    Argument(usize),
    /// Every argument.
    Each,
    Number(u64),
    /// In any case.
    String(&'static str),
    /// The same without its quotes: `dateDiff(day, a, b)`.
    Word(&'static str),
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
    use super::{Difference, Item, Kind, Known, Meaning, Near, Part, Pattern, Spelling};
    use crate::version::{Bounds, Version};
    use crate::writing::WarningKind;

    include!(concat!(env!("OUT_DIR"), "/functions.rs"));
}

/// The words before the arguments: `["BOTH", "FROM"]` for `TRIM(BOTH 'x'
/// FROM a)`.
pub(crate) fn argument_words(function: &Function) -> Vec<&str> {
    let arguments = function.arguments.iter().flat_map(|all| &all.list);
    arguments.map(|argument| argument.word.as_str()).collect()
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

/// The meaning of a call that `engine` reads, when nothing goes with it: no
/// window, no `DISTINCT`.
pub(crate) fn read(function: &Function, engine: Engine) -> Option<Call<'_>> {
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
    find(&name.value, &arguments.list, engine)
}

fn find<'a>(name: &str, arguments: &'a [Argument], engine: Engine) -> Option<Call<'a>> {
    tables::MEANINGS.iter().find_map(|meaning| {
        let mut spellings = meaning.spellings[engine as usize].iter();
        spellings.find_map(|spelling| {
            let pattern = spelling.pattern.filter(|one| one.is_named(name))?;
            let count = pattern.arguments.len();
            let chained = spelling.chain && arguments.len() > count;
            if chained && (arguments.len() - count) % 2 == 1 {
                return None;
            }
            let (first, pairs) = arguments.split_at(if chained { count } else { arguments.len() });
            let values = pattern.values(first)?;
            spelling.takes(values).then_some(Call {
                meaning,
                spelling,
                values,
                pairs,
            })
        })
    })
}

/// The meaning that a name alone tells, whatever goes with it.
fn meaning(function: &Function, engine: Engine) -> Option<&'static Meaning> {
    let arguments = function.arguments.as_ref()?;
    let [name] = &function.name.parts[..] else {
        return None;
    };
    // `a.upper()` of DuckDB: the argument comes first.
    let first = arguments.list.first()?;
    if name.quoted || first.value.span.start < name.span.start {
        return None;
    }
    let count = arguments.list.len();
    tables::MEANINGS
        .iter()
        .find(|one| one.has(&name.value, Some(count), engine))
}

/// The name of the meaning of a call and the one that `target` gives it, when
/// a name is enough there.
pub(crate) fn renamed(
    function: &Function,
    source: Engine,
    target: Dialect,
    canonical: bool,
) -> Option<(&'static str, Option<&'static str>)> {
    let meaning = meaning(function, source).filter(|one| one.is_in(target))?;
    let name = meaning.name(&function.name.last().value, target, canonical);
    Some((meaning.meaning, name))
}

impl<'a> Call<'a> {
    /// The other pairs, each one as a call of the same name.
    fn steps(&self, source: Engine) -> Option<Vec<Self>> {
        let mut steps = vec![*self];
        for pair in self.pairs.chunks(2) {
            let values = Values::Places([None, Some(&pair[0].value), Some(&pair[1].value), None]);
            let step = tables::MEANINGS.iter().find_map(|meaning| {
                let mut spellings = meaning.spellings[source as usize].iter();
                let found = spellings.find(|one| {
                    one.chain && one.functions == self.spelling.functions && one.takes(values)
                })?;
                Some(Call {
                    meaning,
                    spelling: found,
                    values,
                    pairs: &[],
                })
            });
            steps.push(step?);
        }
        Some(steps)
    }

    /// Does the other call say the same?
    fn is(&self, other: &Self) -> bool {
        std::ptr::eq(self.meaning, other.meaning)
            && self.values == other.values
            && self.pairs == other.pairs
    }

    /// How it goes to `target`, by the options.
    pub(crate) fn write(
        &self,
        function: &Function,
        source: Engine,
        target: Dialect,
        options: WriteOptions,
    ) -> Writing<'a> {
        let engine = target.engine();
        let name = &function.name.last().value;
        let readable =
            read(function, engine).is_some_and(|one| one.is(self) && one.spelling.is_in(target));
        // The alias stays, when the target reads it.
        let alias = (readable && !options.canonical).then_some(name.as_str());
        let Some(steps) = self.steps(source) else {
            return Writing::Name;
        };
        let mut chosen = Vec::new();
        for step in &steps {
            let meaning = step.meaning.of(source, engine);
            let mut known = meaning.spellings[engine as usize]
                .iter()
                .filter(|one| one.is_in(target))
                .peekable();
            if known.peek().is_none() {
                return Writing::Name;
            }
            let fit = known.filter(|one| one.takes(step.values));
            let Some(one) = preferred(fit, options.verbose, alias) else {
                return Writing::Refused;
            };
            chosen.push((step, one, std::ptr::eq(meaning, step.meaning)));
        }
        let by_name = chosen.iter().all(|(step, one, same)| {
            let by_name = |one: &Spelling| one.pattern.is_some_and(|one| one.is_name());
            *same && by_name(step.spelling) && by_name(one)
        });
        if by_name {
            return Writing::Name;
        }
        let named = |one: &Spelling| one.pattern.is_some_and(|one| one.is_named(name));
        if readable && !options.verbose && named(chosen[0].1) {
            return Writing::Same;
        }
        let mut pieces = Vec::new();
        for (step, one, _) in chosen {
            pieces = one.write(step.values, pieces);
        }
        Writing::Pieces(pieces)
    }

    /// What the source and the target do not compute alike, whatever the
    /// spelling.
    pub(crate) fn differences(
        &self,
        function: &Function,
        source: Engine,
        target: Engine,
    ) -> Vec<(WarningKind, String)> {
        let mut found = Vec::new();
        let near = self.meaning.near[source as usize].as_ref();
        if let Some((kind, text)) = near.and_then(|near| near.warning)
            && !std::ptr::eq(self.meaning.of(source, target), self.meaning)
        {
            // `bytes cut`: a set without an accent is the same in characters.
            found.push((kind, text.to_string()));
        }
        match self.told(source, target) {
            Some(told) => found.extend(told),
            None => {
                let measured = difference(self.meaning.meaning, function, source, target);
                found.extend(measured.map(|text| (WarningKind::DifferentValue, text)));
            }
        }
        found
    }

    /// The differences that depend on the value of an argument; `None` for a
    /// meaning that has none: what was measured tells them.
    fn told(&self, source: Engine, target: Engine) -> Option<Vec<(WarningKind, String)>> {
        let mysql = source.is_mysql_family() != target.is_mysql_family();
        let is = |start: &str| self.meaning.meaning.starts_with(start);
        let values = match self.values {
            Values::Places(places) => places,
            Values::Each(_) => [None; 4],
        };
        let one = |kind: WarningKind, text: &str| Some(vec![(kind, text.to_string())]);
        if is("characters from") || is("bytes from") {
            return Some(self.substring(values, source, target));
        }
        if is("characters cut") || is("bytes cut") {
            let several = values[1].is_some_and(|characters| {
                string(characters).is_none_or(|text| text.chars().count() > 1)
            });
            if mysql && several {
                return one(
                    WarningKind::TrimCharacters,
                    "TRIM with several characters cuts the whole string in MySQL and MariaDB, and each of its characters elsewhere",
                );
            }
        } else if is("place of a text") {
            let letters = values[0]
                .and_then(string)
                .is_none_or(|text| text.chars().any(char::is_alphabetic));
            if mysql && letters {
                return one(
                    WarningKind::PositionCase,
                    "POSITION follows the collation in MySQL and MariaDB, often in any case, and compares exactly elsewhere",
                );
            }
        } else if is("characters of these") {
            return Some(self.characters(source, target));
        } else if is("JSON ") {
            return Some(self.json(values, source, target));
        } else {
            return None;
        }
        Some(Vec::new())
    }

    fn substring(
        &self,
        values: [Option<&Expr>; 4],
        source: Engine,
        target: Engine,
    ) -> Vec<(WarningKind, String)> {
        let mut found = Vec::new();
        let (start, length) = match values {
            [_, length, None, _] if self.meaning.meaning.contains("from the first") => {
                (None, length)
            }
            [_, start, length, _] => (start, length),
        };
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
                format!(
                    "SUBSTRING does not read a start under 1 the same way in {source} and {target}"
                ),
            ));
        } else if length && negative(source) != negative(target) {
            found.push((
                WarningKind::SubstringBounds,
                format!(
                    "SUBSTRING does not read a length under 0 the same way in {source} and {target}"
                ),
            ));
        }
        found
    }

    /// A code over 127 is a byte, or a character.
    fn characters(&self, source: Engine, target: Engine) -> Vec<(WarningKind, String)> {
        let Values::Each(codes) = self.values else {
            return Vec::new();
        };
        let in_bytes = |engine| !matches!(engine, PostgreSql | DuckDb | Sqlite);
        let sure = |code: u64| match (in_bytes(source), in_bytes(target)) {
            // The codes over 255 are several bytes in MySQL.
            (true, true) => code < 256,
            (false, false) => code > 0,
            _ => (1..128).contains(&code),
        };
        let same = source.is_mysql_family() && target.is_mysql_family();
        if same || codes.iter().all(|one| number(&one.value).is_some_and(sure)) {
            return Vec::new();
        }
        vec![(
            WarningKind::DifferentValue,
            format!(
                "CHAR of a NULL or of a code over 127 does not give the same characters in {source} and {target}"
            ),
        )]
    }

    fn json(
        &self,
        values: [Option<&Expr>; 4],
        source: Engine,
        target: Engine,
    ) -> Vec<(WarningKind, String)> {
        let mut found = Vec::new();
        let mysql = source.is_mysql_family() != target.is_mysql_family();
        let rest = self.pairs.chunks(2);
        let pairs: Vec<(&Expr, &Expr)> = values[1]
            .zip(values[2])
            .into_iter()
            .chain(rest.map(|pair| (&pair[0].value, &pair[1].value)))
            .collect();
        // `$.a.b`: `$.a` may lack; `$[9]`: after the last one.
        let one = |path: &Expr| {
            string(path).is_some_and(|path| !path.contains('[') && path.matches('.').count() < 2)
        };
        if mysql
            && !self.meaning.meaning.starts_with("JSON replaced")
            && !pairs.iter().all(|(path, _)| one(path))
        {
            found.push((
                WarningKind::DifferentValue,
                format!("JSON_SET and JSON_INSERT do not add the same in {source} and {target} where a path lacks its parent, or goes after the end of an array"),
            ));
        }
        let text = |value: &Expr| string(value).is_some();
        if source == DuckDb && target != DuckDb && !pairs.iter().all(|(_, value)| text(value)) {
            found.push((
                WarningKind::DifferentValue,
                format!("JSON_SET and its like give NULL with a NULL value in {source}, and put a null in {target}"),
            ));
        }
        found
    }
}

/// The call to write: the first one, or that of its name with commas alone
/// without `verbose`, `LTRIM` being a `TRIM`. Of the name `alias` when there is
/// one.
fn preferred(
    spellings: impl Iterator<Item = &'static Spelling>,
    verbose: bool,
    alias: Option<&str>,
) -> Option<&'static Spelling> {
    let named = |one: &&Spelling| {
        alias.is_none_or(|alias| one.pattern.is_some_and(|one| one.is_named(alias)))
    };
    let all: Vec<_> = spellings.filter(named).collect();
    let first = *all.first()?;
    let Some(name) = first.pattern.map(|one| one.name).filter(|_| !verbose) else {
        return Some(first);
    };
    let short = all.iter().find(|one| {
        one.pattern.is_some_and(|one| {
            one.name.ends_with(name) && one.arguments.iter().all(|(word, _)| word.is_empty())
        })
    });
    Some(short.unwrap_or(&first))
}

impl Meaning {
    /// The meaning to write for `target`: this one, or the nearest it has.
    fn of(&'static self, source: Engine, target: Engine) -> &'static Self {
        let near = self.near[source as usize].as_ref();
        let Some(near) = near.filter(|_| self.spellings[target as usize].is_empty()) else {
            return self;
        };
        let found = tables::MEANINGS
            .iter()
            .find(|one| one.meaning == near.meaning);
        found.expect("checked by `build.rs`")
    }

    /// The names that carry this meaning alone.
    fn names(&self, engine: Engine) -> impl Iterator<Item = Pattern> {
        let patterns = self.spellings[engine as usize].iter();
        patterns
            .filter_map(|one| one.pattern)
            .filter(Pattern::is_name)
    }

    /// With this count of arguments, or any one.
    fn has(&self, name: &str, count: Option<usize>, engine: Engine) -> bool {
        self.names(engine).any(|one| {
            let counted = matches!(one.arguments, [(_, Item::Each)])
                || count.is_none_or(|count| one.arguments.len() == count);
            counted && one.is_named(name)
        })
    }

    /// The name that `target` gives it, its own one or `name` if it has it.
    fn name(&self, name: &str, target: Dialect, canonical: bool) -> Option<&'static str> {
        let engine = target.engine();
        let mut names = self.names(engine).map(|one| one.name);
        let known = names.find(|name| is_known(name, target))?;
        (canonical || !self.has(name, None, engine)).then_some(known)
    }

    /// Does a name of an engine carry this meaning?
    fn is_in(&self, target: Dialect) -> bool {
        let mut names = self.names(target.engine());
        names.any(|one| is_known(one.name, target))
    }
}

impl Spelling {
    fn is_in(&self, target: Dialect) -> bool {
        target.has(self.bounds) && self.functions.iter().all(|name| is_known(name, target))
    }

    /// Are the arguments of the kinds that it wants?
    fn takes(&self, values: Values<'_>) -> bool {
        self.kinds.iter().all(|(place, kind, wanted)| {
            let is = |value: &Expr| kind.is(value) == *wanted;
            match values {
                Values::Places(places) => places[*place].is_none_or(is),
                Values::Each(all) => all.iter().all(|one| is(&one.value)),
            }
        })
    }

    /// The call, `{a}` being `before` when it is a call itself.
    fn write<'a>(&self, values: Values<'a>, before: Vec<Piece<'a>>) -> Vec<Piece<'a>> {
        let mut pieces = Vec::new();
        // `(CHR(65))`, of one argument, needs no parentheses.
        let parts = match (self.parts, values) {
            ([Part::Text("("), each, Part::Text(")")], Values::Each([_])) => {
                std::slice::from_ref(each)
            }
            _ => self.parts,
        };
        for part in parts {
            match (part, values) {
                (Part::Argument(0), Values::Places([None, ..])) => {
                    pieces.extend(before.iter().cloned());
                }
                _ => part.write(values, &mut pieces),
            }
        }
        pieces
    }
}

impl Kind {
    fn is(&self, value: &Expr) -> bool {
        match self {
            Self::String => string(value).is_some(),
            Self::Ascii => string(value).is_some_and(str::is_ascii),
            Self::Number => number(value).is_some(),
            Self::Boolean => is_boolean(value),
            Self::Compact => {
                number(value).is_some() || string(value).is_some_and(|text| !text.contains(':'))
            }
        }
    }
}

impl Pattern {
    fn is_named(&self, name: &str) -> bool {
        self.name == name || self.any_case && self.name.eq_ignore_ascii_case(name)
    }

    /// Does the name alone carry the meaning? The arguments are then in their
    /// order, without a word.
    fn is_name(&self) -> bool {
        let mut arguments = self.arguments.iter().enumerate();
        arguments.all(|(place, (word, item))| {
            word.is_empty() && matches!(item, Item::Argument(at) if *at == place)
                || *item == Item::Each
        })
    }

    /// The arguments of a call, when it is this one.
    fn values<'a>(&self, list: &'a [Argument]) -> Option<Values<'a>> {
        if let [(_, Item::Each)] = self.arguments {
            let plain = list.iter().all(|one| one.word.is_empty());
            return plain.then_some(Values::Each(list));
        }
        if list.len() != self.arguments.len() {
            return None;
        }
        let mut places = [None; 4];
        for (argument, (word, item)) in list.iter().zip(self.arguments) {
            let value = &argument.value;
            let same = match item {
                Item::Argument(place) => {
                    places[*place] = Some(value);
                    true
                }
                Item::Number(wanted) => number(value) == Some(*wanted),
                Item::String(wanted) => {
                    string(value).is_some_and(|text| text.eq_ignore_ascii_case(wanted))
                }
                Item::Word(wanted) => matches!(
                    &value.kind,
                    ExprKind::Column(name) if name.parts.len() == 1 && name.is(wanted)
                ),
                Item::Each => false,
            };
            if !same || argument.word != *word {
                return None;
            }
        }
        Some(Values::Places(places))
    }
}

impl Part {
    fn write<'a>(&self, values: Values<'a>, pieces: &mut Vec<Piece<'a>>) {
        match (self, values) {
            (Self::Text(text), _) => pieces.push(Piece::Text(text)),
            (Self::Exact(text), _) => pieces.push(Piece::Exact(text)),
            (Self::Argument(place), Values::Places(places)) => {
                pieces.extend(places[*place].map(Piece::Argument));
            }
            (Self::Operand(place), Values::Places(places)) => match places[*place] {
                Some(value) if !is_operand(value) => {
                    pieces.extend([Piece::Text("("), Piece::Argument(value), Piece::Text(")")]);
                }
                value => pieces.extend(value.map(Piece::Argument)),
            },
            (Self::Each { parts, separator }, Values::Each(all)) => {
                for (index, one) in all.iter().enumerate() {
                    if index > 0 {
                        pieces.push(Piece::Text(separator));
                    }
                    // A string is a text already, and is not NULL.
                    if string(&one.value).is_some() {
                        pieces.push(Piece::Argument(&one.value));
                        continue;
                    }
                    for part in *parts {
                        part.write(Values::Places([Some(&one.value), None, None, None]), pieces);
                    }
                }
            }
            (Self::Argument(_) | Self::Operand(_), Values::Each(_))
            | (Self::Each { .. }, Values::Places(_)) => {
                unreachable!("the calls of a meaning have the same arguments")
            }
        }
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

/// Is it a comparison, or `TRUE`?
fn is_boolean(expr: &Expr) -> bool {
    use crate::tree::{BinaryOperator as B, LogicalOperator, UnaryOperator};
    match &expr.kind {
        ExprKind::Nested(inner) => is_boolean(inner),
        ExprKind::Literal(Literal::Boolean(_))
        | ExprKind::Is { .. }
        | ExprKind::Between { .. }
        | ExprKind::In { .. }
        | ExprKind::Like { .. } => true,
        ExprKind::Logical { operator, .. } => *operator != LogicalOperator::Concat,
        ExprKind::Unary { operator, .. } => *operator == UnaryOperator::Not,
        ExprKind::Binary { operator, .. } => matches!(
            operator,
            B::Equal
                | B::NotEqual
                | B::Less
                | B::LessOrEqual
                | B::Greater
                | B::GreaterOrEqual
                | B::NullSafeEqual
                | B::NullSafeNotEqual
        ),
        _ => false,
    }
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

#[cfg(test)]
mod tests {
    use super::tables;

    /// `told` knows them by these words.
    #[test]
    fn finds_the_meanings_that_it_tells() {
        for start in [
            "characters from the first",
            "characters from",
            "bytes from",
            "characters cut",
            "bytes cut",
            "place of a text",
            "characters of these",
            "JSON replaced",
            "JSON ",
        ] {
            let mut meanings = tables::MEANINGS.iter();
            assert!(
                meanings.any(|one| one.meaning.starts_with(start)),
                "{start}"
            );
        }
    }
}
