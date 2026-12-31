//! The Rust examples of the site, each one a whole program.

/// What a `main` gives back: nothing, or a result.
fn finished(end: impl std::process::Termination) {
    let code = end.report();
    assert_eq!(code, std::process::ExitCode::SUCCESS);
}

/// Runs each example, and refuses one that is forgotten here.
macro_rules! examples {
    ($($name:ident $file:literal),* $(,)?) => {
        $(mod $name {
            include!(concat!("../site/src/examples/", $file));

            #[test]
            fn runs() {
                super::finished(main());
            }
        })*

        #[test]
        fn names_every_example() {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/site/src/examples");
            let mut written: Vec<String> = std::fs::read_dir(folder)
                .unwrap()
                .map(|file| file.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.ends_with(".rs"))
                .collect();
            written.sort();
            assert_eq!(written, [$($file),*]);
        }
    };
}

examples! {
    condition "condition.rs",
    cte "cte.rs",
    errors "errors.rs",
    functions "functions.rs",
    limit "limit.rs",
    matched "match.rs",
    origin "origin.rs",
    pipes "pipes.rs",
    quick_start "quick-start.rs",
    refused "refused.rs",
    routine "routine.rs",
    settings "settings.rs",
    statements "statements.rs",
    tables "tables.rs",
    unsupported "unsupported.rs",
    versions "versions.rs",
    walk "walk.rs",
    write "write.rs",
}
