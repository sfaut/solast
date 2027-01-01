//! Turns the files of keywords (`keywords/<engine>.yaml`) and of functions
//! (`functions/<engine>.yaml`) into Rust tables, so that the package reads no YAML when it runs, and depends on nothing.
//!
//! The files hold lists of words under a category, each one a name, or a name
//! with its bounds and its mark (`{ name: X, since: '1.2' }`, on one line or on several).
//! Those of functions hold meanings too, as docs/DEVELOPER.md tells: that is
//! all this reader knows.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

/// The engines, by the name of their file.
const ENGINES: [&str; 6] = [
    "mysql",
    "mariadb",
    "postgresql",
    "sqlite",
    "duckdb",
    "clickhouse",
];

/// A word of a file.
struct Word {
    name: String,
    category: &'static str,
    since: Option<String>,
    until: Option<String>,
    reserved: bool,
    any_case: bool,
}

fn main() {
    let folder = env::var("OUT_DIR").expect("folder of the build");
    let folder = Path::new(&folder);
    fs::write(folder.join("keywords.rs"), keywords()).expect("tables of keywords");
    fs::write(folder.join("functions.rs"), functions()).expect("tables of functions");
}

/// Code of the tables of functions.
fn functions() -> String {
    let mut code = String::new();
    for engine in ENGINES {
        let path = format!("functions/{engine}.yaml");
        println!("cargo::rerun-if-changed={path}");
        let text = fs::read_to_string(&path).expect("file of functions");
        // `calls` reads what comes before.
        let (_, list) = text.split_once("\nfunctions:\n").expect("functions");
        let mut words = read(&format!("functions:\n{list}"), &path);
        words.sort_by_key(|word| word.name.to_ascii_uppercase());
        writeln!(
            code,
            "pub(super) static {}: &[Known] = &[",
            engine.to_uppercase()
        )
        .unwrap();
        for word in words {
            writeln!(
                code,
                "    Known {{ name: {:?}, any_case: {}, bounds: Bounds {{ since: {}, until: {} }} }},",
                word.name,
                word.any_case || engine != "clickhouse",
                version(word.since.as_deref()),
                version(word.until.as_deref()),
            )
            .unwrap();
        }
        writeln!(code, "];").unwrap();
    }
    code + &meanings() + &differences()
}

/// Words of the grammar before a parenthesis: no functions.
const GRAMMAR: [&str; 2] = ["CAST", "BIT"];

/// A meaning of a file, with its calls.
struct Meaning {
    name: String,
    /// The one of the engines that do not have this one.
    near: Option<String>,
    comment: Option<String>,
    /// Kind of the warning that goes with `near`, told by the comment.
    warning: Option<String>,
    calls: Vec<String>,
}

/// A meaning of the table, as code.
struct Entry {
    name: String,
    /// The arguments that its calls take.
    arguments: [bool; 5],
    near: [String; 6],
    spellings: [Vec<String>; 6],
}

/// Code of the table of the meanings, from those of each engine.
fn meanings() -> String {
    let mut all: Vec<Entry> = Vec::new();
    let mut nears: Vec<String> = Vec::new();
    for (place, engine) in ENGINES.iter().enumerate() {
        let path = format!("functions/{engine}.yaml");
        let text = fs::read_to_string(&path).expect("file of functions");
        let (text, list) = text.split_once("\nfunctions:\n").expect("functions");
        let known = read(&format!("functions:\n{list}"), &path);
        let mut patterns: Vec<(String, Option<String>)> = Vec::new();
        for meaning in meanings_of(text, &path) {
            let name = meaning.name;
            let calls: Vec<Spelling> = meaning
                .calls
                .iter()
                .map(|call| spelling(call, &known, *engine == "clickhouse", &path))
                .collect();
            for pattern in calls.iter().filter_map(|one| one.pattern.as_ref()) {
                // The first one is read: the other is for what comes from elsewhere.
                let new = patterns
                    .iter()
                    .all(|(one, near)| one != pattern || near.as_ref() == Some(&name));
                assert!(new, "{path}: {name}: read under two meanings");
                patterns.push((pattern.clone(), meaning.near.clone()));
            }
            assert!(
                meaning.comment.is_some() || calls.iter().all(|one| one.pattern.is_some()),
                "{path}: {name}: a calculation without its comment",
            );
            let given = |call: &String| {
                ["{a", "{b", "{c", "{d", "...]"].map(|argument| call.contains(argument))
            };
            let arguments = given(meaning.calls.first().expect("a call"));
            let at = all.iter().position(|one| one.name == name);
            let at = at.unwrap_or_else(|| {
                all.push(Entry {
                    name: name.clone(),
                    arguments,
                    near: std::array::from_fn(|_| "None".to_string()),
                    spellings: Default::default(),
                });
                all.len() - 1
            });
            assert!(
                meaning
                    .calls
                    .iter()
                    .all(|call| given(call) == all[at].arguments),
                "{path}: {name}: not the same arguments in every call",
            );
            if let Some(near) = meaning.near {
                let warning = match meaning.warning {
                    Some(kind) => {
                        let comment = meaning.comment.expect("the comment of a warning");
                        format!("Some((WarningKind::{kind}, {comment:?}))")
                    }
                    None => "None".to_string(),
                };
                all[at].near[place] =
                    format!("Some(Near {{ meaning: {near:?}, warning: {warning} }})");
                nears.extend([near, name]);
            }
            all[at].spellings[place] = calls.into_iter().map(|one| one.code).collect();
        }
    }
    for near in &nears {
        let found = all.iter().any(|one| one.name == *near);
        assert!(found, "{near}: near, and in no file");
    }
    let mut code = "pub(super) static MEANINGS: &[Meaning] = &[\n".to_string();
    for entry in &all {
        let name = &entry.name;
        let count = entry.spellings.iter().filter(|calls| !calls.is_empty());
        assert!(
            count.count() > 1 || nears.contains(name),
            "{name}: one engine alone has this meaning"
        );
        let spellings = entry
            .spellings
            .each_ref()
            .map(|calls| format!("&[{}]", calls.join(", ")));
        writeln!(
            code,
            "    Meaning {{ meaning: {name:?}, near: [{}], spellings: [{}] }},",
            entry.near.join(", "),
            spellings.join(", "),
        )
        .unwrap();
    }
    code + "];\n"
}

/// The `meanings` of a file, each one with its calls.
fn meanings_of(text: &str, path: &str) -> Vec<Meaning> {
    let (_, text) = text.split_once("\nmeanings:\n").expect("meanings");
    let mut meanings: Vec<Meaning> = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let content = line.trim_start();
        let indent = line.len() - content.len();
        if indent == 2 {
            let name = content.strip_suffix(':').expect("a meaning");
            let new = meanings.iter().all(|one| one.name != name);
            assert!(new, "{path}: {name} is there twice");
            meanings.push(Meaning {
                name: name.to_string(),
                near: None,
                comment: None,
                warning: None,
                calls: Vec::new(),
            });
            continue;
        }
        let meaning = meanings.last_mut().expect("a meaning first");
        let text = content.split_once(": ").map_or("", |(_, text)| text);
        let plain = indent != 4 || !text.contains(": ") && !text.contains(" #");
        assert!(plain, "{path}: no YAML without quotes: {line}");
        let field = content.split_once(": ");
        match (indent, field) {
            (4, None) if content == "calls:" => {}
            (4, Some(("near", near))) => meaning.near = Some(near.to_string()),
            (4, Some(("comment", comment))) => meaning.comment = Some(comment.to_string()),
            (4, Some(("warning", kind))) => meaning.warning = Some(kind.to_string()),
            (6, _) => {
                let call = content.strip_prefix("- ").expect("a call");
                meaning.calls.push(call.to_string());
            }
            _ => panic!("{path}: unknown line in meanings: {line}"),
        }
    }
    meanings
}

/// A call as code: what it writes, and what it reads when it is a plain one.
struct Spelling {
    code: String,
    pattern: Option<String>,
}

/// Parts of a call, as code.
#[derive(Default)]
struct Parts {
    codes: Vec<String>,
    /// The last one, when it is a text: its case counts, or not.
    text: Option<(bool, String)>,
}

impl Parts {
    fn add(&mut self, exact: bool, text: &str) {
        if self.text.as_ref().is_some_and(|(last, _)| *last != exact) {
            self.close();
        }
        let (_, all) = self.text.get_or_insert((exact, String::new()));
        all.push_str(text);
    }

    fn close(&mut self) {
        if let Some((exact, text)) = self.text.take() {
            let kind = if exact { "Exact" } else { "Text" };
            self.codes.push(format!("Part::{kind}({text:?})"));
        }
    }

    fn code(mut self) -> String {
        self.close();
        self.codes.join(", ")
    }
}

/// Reads `CAST(DATE_FORMAT({a}, '%Y-%m-01') AS DATE)`, or
/// `{ call: "TRIM({a}, {b})", since: '26.12.4' }`.
fn spelling(line: &str, known: &[Word], case_counts: bool, path: &str) -> Spelling {
    let bounded = line
        .strip_prefix("{ call: \"")
        .and_then(|line| line.strip_suffix("' }"))
        .and_then(|line| line.split_once("\", since: '"));
    let (call, since) = bounded.map_or((line, None), |(call, since)| (call, Some(since)));
    // `JSON_SET({a}, {b}, {c}, ...)`: other pairs of the last two may follow.
    let chained = call.strip_suffix(", ...)").map(|call| format!("{call})"));
    let (call, chain) = match &chained {
        Some(call) => (call.as_str(), true),
        None => (call, false),
    };
    let mut functions: Vec<&str> = Vec::new();
    let mut kinds: Vec<String> = Vec::new();
    let mut parts = Parts::default();
    // What is before `[`.
    let mut before: Option<Parts> = None;
    let mut at = 0;
    while let Some(first) = call[at..].chars().next() {
        let rest = &call[at..];
        at += if let Some(separator) = separator(rest) {
            let inside = std::mem::take(&mut parts).code();
            parts = before.take().expect("the start of what comes again");
            parts.close();
            parts.codes.push(format!(
                "Part::Each {{ parts: &[{inside}], separator: {separator:?} }}"
            ));
            separator.len() + "...]".len()
        } else if first == '[' {
            before = Some(std::mem::take(&mut parts));
            1
        } else if first == '{' {
            let length = rest.find('}').expect("the end of an argument") + 1;
            let (place, kind) = argument(&rest[..length]);
            // `IN` is an operator too.
            let operand = call[..at].ends_with(" IN ") || rest[length..].starts_with(" IN ");
            let part = if operand { "Operand" } else { "Argument" };
            parts.close();
            parts.codes.push(format!("Part::{part}({place})"));
            kinds.extend(kind.map(|(kind, is)| format!("({place}, Kind::{kind}, {is})")));
            length
        } else if first == '\'' {
            let length = rest[1..].find('\'').expect("the end of a string") + 2;
            parts.add(true, &rest[..length]);
            length
        } else if first.is_ascii_alphabetic() {
            let end = |c: char| !c.is_ascii_alphanumeric() && c != '_';
            let (word, after) = rest.split_at(rest.find(end).unwrap_or(rest.len()));
            // `toString` keeps its letters, whatever those of the call.
            let has = |test: fn(&char) -> bool| word.chars().any(|c| test(&c));
            let mut exact = has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase);
            if after.starts_with('(') && !GRAMMAR.contains(&word) {
                let found = any_case(word, known, case_counts);
                exact |= !found.unwrap_or_else(|| panic!("{path}: {call}: no function {word}"));
                functions.push(word);
            }
            parts.add(exact, word);
            word.len()
        } else {
            parts.add(false, &rest[..first.len_utf8()]);
            first.len_utf8()
        };
    }
    let pattern = pattern(call, known, case_counts);
    let read = match &pattern {
        Some(pattern) => format!("Some({pattern})"),
        None => "None".to_string(),
    };
    let kinds = kinds.join(", ");
    Spelling {
        code: format!(
            "Spelling {{ parts: &[{}], functions: &{functions:?}, bounds: Bounds {{ since: {}, until: None }}, kinds: &[{kinds}], chain: {chain}, pattern: {read} }}",
            parts.code(),
            version(since),
        ),
        pattern: pattern.map(|pattern| format!("{pattern} {kinds}")),
    }
}

/// Is a function of the file read in any case? `None` when it is not there.
fn any_case(name: &str, known: &[Word], case_counts: bool) -> Option<bool> {
    let alike = |one: &&Word| one.name.eq_ignore_ascii_case(name);
    let any_case = !case_counts || known.iter().filter(alike).any(|one| one.any_case);
    let has = known
        .iter()
        .filter(alike)
        .any(|one| any_case || one.name == name);
    has.then_some(any_case)
}

/// Place of `{a}`, and the kind of `{a:string}` or `{a:!string}`.
fn argument(text: &str) -> (usize, Option<(&'static str, bool)>) {
    let text = text.trim_matches(['{', '}']);
    let (name, kind) = match text.split_once(':') {
        Some((name, kind)) => (name, Some(kind)),
        None => (text, None),
    };
    let place = ["a", "b", "c", "d"].iter().position(|one| *one == name);
    let kind = kind.map(|kind| {
        let name = match kind.trim_start_matches('!') {
            "string" => "String",
            "ascii" => "Ascii",
            "number" => "Number",
            "boolean" => "Boolean",
            "compact" => "Compact",
            _ => panic!("{text}: unknown kind"),
        };
        (name, !kind.starts_with('!'))
    });
    (place.expect("an argument from a to d"), kind)
}

/// `, ` at the start of `, ...]`.
fn separator(text: &str) -> Option<&str> {
    let (separator, _) = text.split_once("...]")?;
    let blank = |c: char| c == ' ' || c == ',' || c == '|';
    (!separator.is_empty() && separator.chars().all(blank)).then_some(separator)
}

/// What a plain call reads: its name, and for each argument the words before
/// it, then its place or its value. `None` for a calculation.
fn pattern(call: &str, known: &[Word], case_counts: bool) -> Option<String> {
    let (name, inside) = call.strip_suffix(')')?.split_once('(')?;
    let any_case = any_case(name, known, case_counts)?;
    let mut items = Vec::new();
    if inside.starts_with("[{a") && inside.ends_with("}, ...]") {
        items.push("(\"\", Item::Each)".to_string());
    } else {
        for piece in inside.split(", ") {
            let mut words: Vec<&str> = Vec::new();
            let mut ended = false;
            for value in piece.split(' ') {
                let quoted = value
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''));
                let all = |test: fn(&char) -> bool| value.chars().all(|c| test(&c));
                ended = true;
                let item = if value.starts_with('{') && value.find('}') == Some(value.len() - 1) {
                    format!("Item::Argument({})", argument(value).0)
                } else if let Some(text) = quoted {
                    format!("Item::String({text:?})")
                } else if value.parse::<u64>().is_ok() {
                    format!("Item::Number({value})")
                } else if all(char::is_ascii_lowercase) {
                    format!("Item::Word({value:?})")
                } else if all(char::is_ascii_uppercase) {
                    words.push(value);
                    ended = false;
                    continue;
                } else {
                    return None;
                };
                items.push(format!("({:?}, {item})", words.join(" ")));
                words.clear();
            }
            if !ended {
                return None;
            }
        }
    }
    Some(format!(
        "Pattern {{ name: {name:?}, any_case: {any_case}, arguments: &[{}] }}",
        items.join(", ")
    ))
}

/// Code of the table of the calls whose values differ.
fn differences() -> String {
    let path = "functions/differences.yaml";
    println!("cargo::rerun-if-changed={path}");
    let text = fs::read_to_string(path).expect("file of differences");
    let text = text.split("\nnever_compared:").next().unwrap_or_default();
    let mut code = "pub(super) static DIFFERENCES: &[Difference] = &[\n".to_string();
    let mut label = "";
    for entry in text.split("\n      - call: ") {
        let mut lines = entry.lines();
        if !label.is_empty() {
            let call = unquoted(lines.next().expect("a call"));
            // Places of the arguments under 0; no text of a call with one has `, `.
            let negative: Vec<usize> = call
                .trim_matches(['(', ')'])
                .split(", ")
                .enumerate()
                .filter(|(_, one)| one.starts_with('-'))
                .map(|(place, _)| place)
                .collect();
            let (null, accent) = (call.contains("NULL"), !call.is_ascii());
            let mut arguments = "";
            let mut values = Vec::new();
            for line in lines
                .by_ref()
                .take_while(|line| line.starts_with("        "))
            {
                match line.trim().split_once(": ").expect("a field") {
                    ("arguments", count) => arguments = count,
                    (engines, value) => {
                        let engines = engines.split(", ").map(|name| {
                            let place = ENGINES.iter().position(|engine| *engine == name);
                            place.expect("an engine")
                        });
                        values.push((engines.collect::<Vec<_>>(), unquoted(value)));
                    }
                }
            }
            let values: Vec<String> = values
                .iter()
                .map(|(engines, value)| format!("(&{engines:?}, {value:?})"))
                .collect();
            writeln!(
                code,
                "    Difference {{ label: {label:?}, call: {call:?}, arguments: {arguments}, negative: &{negative:?}, null: {null}, accent: {accent}, values: &[{}] }},",
                values.join(", "),
            )
            .unwrap();
        }
        // The function of the next call.
        let next = entry
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("  - "));
        if let Some((_, name)) = next.and_then(|line| line.split_once(": ")) {
            label = name;
        }
    }
    code + "];\n"
}

/// A text between quotes, as YAML writes it.
fn unquoted(text: &str) -> String {
    let inside = text
        .strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''));
    inside.expect("a text between quotes").replace("''", "'")
}

/// Code of the tables of keywords, in capitals.
fn keywords() -> String {
    let mut code = String::new();
    for engine in ENGINES {
        let path = format!("keywords/{engine}.yaml");
        println!("cargo::rerun-if-changed={path}");
        let text = fs::read_to_string(&path).expect("file of keywords");
        let mut words = read(&text, &path);
        for word in &mut words {
            word.name = word.name.to_uppercase();
        }
        words.sort_by(|a, b| a.name.cmp(&b.name));
        writeln!(
            code,
            "pub(super) static {}: &[Keyword] = &[",
            engine.to_uppercase()
        )
        .unwrap();
        for word in words {
            writeln!(
                code,
                "    Keyword {{ name: {:?}, category: Category::{}, reserved: {}, bounds: Bounds {{ since: {}, until: {} }} }},",
                word.name,
                word.category,
                word.reserved || word.category == "Reserved",
                version(word.since.as_deref()),
                version(word.until.as_deref()),
            )
            .unwrap();
        }
        writeln!(code, "];").unwrap();
    }
    code
}

/// Words of a file.
fn read(text: &str, path: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut category = "";
    for (number, line) in text.lines().enumerate() {
        let content = line.split(" #").next().unwrap_or_default().trim();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        category = match content {
            "reserved:" => "Reserved",
            "keywords:" => "Keyword",
            "types:" => "Type",
            "literals:" => "Literal",
            "functions:" => "Function",
            _ => {
                let entry = content.strip_prefix("- ");
                let fields = entry
                    .unwrap_or(content)
                    .trim_start_matches('{')
                    .trim_end_matches('}');
                if entry.is_some() {
                    words.push(Word {
                        name: String::new(),
                        category,
                        since: None,
                        until: None,
                        reserved: false,
                        any_case: false,
                    });
                }
                let word = words.last_mut().expect("a word before its fields");
                for field in fields.split(',') {
                    let (key, value) = field.split_once(':').unwrap_or(("name", field));
                    let value = value.trim().trim_matches(['"', '\'']);
                    match key.trim() {
                        "name" => word.name = value.to_string(),
                        "since" => word.since = Some(value.to_string()),
                        "until" => word.until = Some(value.to_string()),
                        "reserved" => word.reserved = value == "true",
                        "any_case" => word.any_case = value == "true",
                        key => panic!("{path}:{}: unknown field {key}", number + 1),
                    }
                }
                category
            }
        };
        assert!(!category.is_empty(), "{path}: a word without a category");
    }
    words
}

/// Code of a version, `None` without one.
fn version(text: Option<&str>) -> String {
    let Some(text) = text else {
        return "None".to_string();
    };
    let mut parts = [0; 4];
    for (part, number) in parts.iter_mut().zip(text.split('.')) {
        *part = number.parse::<u32>().expect("a version made of numbers");
    }
    format!("Some(Version({parts:?}))")
}
