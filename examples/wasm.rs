//! Solast in a page: a module that writes a query of MySQL for PostgreSQL.
//! `wasm.mjs`, beside it, loads it and calls it.

use std::cell::RefCell;

use solast::{Dialect, Engine, Script, WriteOptions};

thread_local! {
    /// Text exchanged with JavaScript, in UTF-8.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Makes room for a text of `length` bytes, and gives its address.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(length: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        *text = vec![0; length];
        text.as_mut_ptr()
    })
}

/// Puts the query for PostgreSQL in place of that for MySQL, and gives its
/// length; 0 when PostgreSQL has no equal spelling.
#[unsafe(no_mangle)]
pub extern "C" fn translate() -> usize {
    TEXT.with_borrow_mut(|text| {
        let query = String::from_utf8_lossy(text);
        let written = Script::new(&query, Dialect::latest(Engine::MySql))
            .write_for(Dialect::latest(Engine::PostgreSql), WriteOptions::default())
            .map_or_else(|_| String::new(), |written| written.text);
        *text = written.into_bytes();
        text.len()
    })
}

/// Address of the text.
#[unsafe(no_mangle)]
pub extern "C" fn address() -> *const u8 {
    TEXT.with_borrow(|text| text.as_ptr())
}
