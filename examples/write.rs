//! Writes each line of the standard input for another engine:
//! `echo 'SELECT a::int' | cargo run --example write -- postgresql mysql`.
//! What the target does not have goes to the standard error, and so do the
//! warnings.

use std::io::BufRead;

use solast::{Dialect, Engine, Script, WriteOptions};

fn main() {
    let engines: Vec<Engine> = std::env::args()
        .skip(1)
        .filter_map(|name| name.parse().ok())
        .collect();
    let [from, to] = engines[..] else {
        eprintln!("two engines are expected: mysql postgresql");
        std::process::exit(2);
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let script = Script::new(&line, Dialect::latest(from));
        match script.write_for(Dialect::latest(to), WriteOptions::default()) {
            Ok(written) => {
                println!("{}", written.text);
                for warning in written.warnings {
                    eprintln!("    warning: {warning}");
                }
            }
            Err(errors) => eprintln!("{line}\n    {}", errors[0]),
        }
    }
}
