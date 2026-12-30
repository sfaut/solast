//! Turns the files of keywords (`keywords/<engine>.yaml`) into Rust tables,
//! so that the package reads no YAML when it runs, and depends on nothing.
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
}

fn main() {
    let mut code = String::new();
    for engine in ENGINES {
        let path = format!("keywords/{engine}.yaml");
        println!("cargo::rerun-if-changed={path}");
        let text = fs::read_to_string(&path).expect("file of keywords");
        let mut words = read(&text, &path);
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
    let folder = env::var("OUT_DIR").expect("folder of the build");
    fs::write(Path::new(&folder).join("keywords.rs"), code).expect("tables of keywords");
}

/// Words of a file, in capitals.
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
                    });
                }
                let word = words.last_mut().expect("a word before its fields");
                for field in fields.split(',') {
                    let (key, value) = field.split_once(':').unwrap_or(("name", field));
                    let value = value.trim().trim_matches(['"', '\'']);
                    match key.trim() {
                        "name" => word.name = value.to_uppercase(),
                        "since" => word.since = Some(value.to_string()),
                        "until" => word.until = Some(value.to_string()),
                        "reserved" => word.reserved = value == "true",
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
