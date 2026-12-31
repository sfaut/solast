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
    code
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
