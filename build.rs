//! Turns the files of keywords (`keywords/<engine>.yaml`) and of functions
//! (`functions/<engine>.yaml`) into Rust tables, so that the package reads no YAML when it runs, and depends on nothing.
//!
//! The files hold lists of words under a category, each one a name, or a name
//! with its bounds and its mark (`{ name: X, since: '1.2' }`, on one line or on several):
//! that is all this reader knows.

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
        let mut words = read(&text, &path);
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

/// Code of the table of the names of one meaning.
fn meanings() -> String {
    let path = "functions/meanings.yaml";
    println!("cargo::rerun-if-changed={path}");
    let text = fs::read_to_string(path).expect("file of meanings");
    let mut code = "pub(super) static MEANINGS: &[Meaning] = &[\n".to_string();
    for entry in text.split("\n  - ").skip(1) {
        let fields: Vec<(&str, &str)> = entry
            .lines()
            .filter_map(|line| line.trim().split_once(": "))
            .collect();
        let field = |name: &str| fields.iter().find(|(key, _)| *key == name).map(|one| one.1);
        let names = ENGINES.map(|engine| match field(engine) {
            Some(names) => names.split(", ").collect(),
            None => Vec::new(),
        });
        writeln!(
            code,
            "    Meaning {{ meaning: {:?}, arguments: {}, names: [{}] }},",
            field("meaning").expect("a meaning"),
            field("arguments").expect("a count of arguments"),
            names.map(|names| format!("&{names:?}")).join(", "),
        )
        .unwrap();
    }
    code + "];\n"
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
