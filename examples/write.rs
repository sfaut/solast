//! Writes each line of the standard input for another engine:
//! `echo 'SELECT a::int' | cargo run --example write -- postgresql mysql`.
//! What the target does not have goes to the standard error.

use std::io::BufRead;

use solast::{Dialect, Engine, Script};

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
        match Script::new(&line, Dialect::latest(from)).write_for(Dialect::latest(to)) {
            Ok(edited) => println!("{}", edited.text),
            Err(forms) => eprintln!("{line}\n    no equal spelling: {}", forms[0].what),
        }
    }
}
