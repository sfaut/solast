use solast::{Dialect, Edit, Engine, Script};

fn main() {
    let text = "SELECT title FROM book WHERE yaer > 1950";
    let script = Script::new(text, Dialect::latest(Engine::MySql));
    let statements = script.statements();
    let mut edit = Edit::new(&script);
    edit.replace(statements[0].tree.tables().read[0].span, "archive.book");
    let edited = edit.finish();

    // The server does not know `yaer`, at the byte 37 of what it received.
    assert_eq!(&edited.text[37..41], "yaer");
    assert_eq!(&text[edited.origin(37)..][..4], "yaer");
}
