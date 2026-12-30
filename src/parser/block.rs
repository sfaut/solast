//! Code of the routines, triggers and events of MySQL and MariaDB: blocks,
//! conditions, loops, declarations. MariaDB also runs it outside of a
//! routine.
//!
//! Each structure is a `Command` whose `body` holds its statements, and whose
//! `extras` hold its conditions.

use super::Parser;
use crate::dialect::Engine;
use crate::effect::Effect;
use crate::token::TokenKind;
use crate::tree::{Command, Extra, Statement, StatementKind};

impl Parser<'_> {
    /// A block that MariaDB runs alone, `None` for another statement.
    pub(super) fn block(&mut self) -> Option<StatementKind> {
        if self.engine != Engine::MariaDb {
            return None;
        }
        // `label: BEGIN`.
        let first = if self.is_symbol(1, ":") { 2 } else { 0 };
        let alone = self.are_words(first, "BEGIN NOT ATOMIC")
            || self.is_any(first, &["CASE", "LOOP", "WHILE", "REPEAT", "FOR", "IF"]);
        alone.then(|| self.structure()).flatten()
    }

    /// Body of a routine: a block or one statement.
    pub(super) fn routine_body(&mut self) -> Statement {
        let start = self.at;
        let kind = self.nested(Self::structure).flatten();
        match kind {
            Some(kind) => Statement {
                span: self.span_from(start),
                kind,
            },
            None => self.statement(),
        }
    }

    /// Statements up to one of these words, each one ended by a `;`.
    fn statements_until(&mut self, command: &mut Command, words: &[&str]) {
        while !self.is_any(0, words) && !self.at_end() {
            let at = self.at;
            command.body.push(self.routine_body());
            if !self.expect_symbol(";") {
                self.skip_rest();
                self.accept_symbol(";");
            }
            if self.at == at {
                break;
            }
        }
    }

    /// A structure of the language of the routines, `None` (nothing read) for
    /// a plain statement.
    fn structure(&mut self) -> Option<StatementKind> {
        if self.kind(0) == Some(TokenKind::Word) && self.is_symbol(1, ":") {
            self.at += 2;
        }
        let name = self.accept_any(&[
            "BEGIN NOT ATOMIC",
            "BEGIN",
            "IF",
            "CASE",
            "LOOP",
            "WHILE",
            "REPEAT",
            "FOR",
            "DECLARE",
            "RETURN",
            "ITERATE",
            "LEAVE",
            "OPEN",
            "FETCH",
            "CLOSE",
            "SIGNAL",
            "RESIGNAL",
            "GET",
        ])?;
        let mut command = Command {
            name,
            effect: Effect::Read,
            names: Vec::new(),
            settings: Vec::new(),
            extras: Vec::new(),
            body: Vec::new(),
        };
        let command_ref = &mut command;
        match name {
            "BEGIN NOT ATOMIC" | "BEGIN" => {
                self.statements_until(command_ref, &["END"]);
                self.expect("END");
                self.label();
            }
            "IF" => {
                self.condition(command_ref, "IF");
                self.expect("THEN");
                self.branches(command_ref, "ELSEIF");
                self.expect("END IF");
            }
            "CASE" => {
                if !self.is_word(0, "WHEN") {
                    self.condition(command_ref, "CASE");
                }
                while self.accept("WHEN") {
                    self.condition(command_ref, "WHEN");
                    self.expect("THEN");
                    self.statements_until(command_ref, &["WHEN", "ELSE", "END"]);
                }
                if self.accept("ELSE") {
                    self.statements_until(command_ref, &["END"]);
                }
                self.expect("END CASE");
            }
            "LOOP" => {
                self.statements_until(command_ref, &["END"]);
                self.expect("END LOOP");
                self.label();
            }
            "WHILE" => {
                self.condition(command_ref, "WHILE");
                self.expect("DO");
                self.statements_until(command_ref, &["END"]);
                self.expect("END WHILE");
                self.label();
            }
            "REPEAT" => {
                self.statements_until(command_ref, &["UNTIL"]);
                if self.expect("UNTIL") {
                    self.condition(command_ref, "UNTIL");
                }
                self.expect("END REPEAT");
                self.label();
            }
            "FOR" => {
                self.expect_ident();
                self.expect("IN");
                // `(SELECT ...)`, `1 .. 3`, the name of a cursor.
                if self.parenthesis_opens_query(0) {
                    let statement = self.statement();
                    command_ref.body.push(statement);
                } else {
                    self.skip_until(|parser| parser.is_word(0, "DO"));
                }
                self.expect("DO");
                self.statements_until(command_ref, &["END"]);
                self.expect("END FOR");
                self.label();
            }
            "DECLARE" => self.declaration(command_ref),
            "RETURN" => {
                if !self.is_symbol(0, ";") && !self.at_end() {
                    self.condition(command_ref, "RETURN");
                }
            }
            _ => self.skip_rest(),
        }
        Some(StatementKind::Command(Box::new(command)))
    }

    /// Label after the end of a block.
    fn label(&mut self) {
        if self.kind(0) == Some(TokenKind::Word) {
            self.at += 1;
        }
    }

    fn condition(&mut self, command: &mut Command, name: &'static str) {
        let start = self.at;
        let extra: Extra = self.extra(start, name, |parser| vec![parser.expression()]);
        command.extras.push(extra);
    }

    /// Statements of a `THEN`, then those of each `word ... THEN`, then of
    /// the `ELSE`.
    fn branches(&mut self, command: &mut Command, word: &'static str) {
        loop {
            self.statements_until(command, &[word, "ELSE", "END"]);
            if !self.accept(word) {
                break;
            }
            self.condition(command, word);
            self.expect("THEN");
        }
        if self.accept("ELSE") {
            self.statements_until(command, &["END"]);
        }
    }

    /// `DECLARE a INT DEFAULT 1`, `DECLARE c CURSOR FOR SELECT 1`,
    /// `DECLARE EXIT HANDLER FOR NOT FOUND SET done = 1`.
    fn declaration(&mut self, command: &mut Command) {
        if self
            .accept_any(&[
                "CONTINUE HANDLER FOR",
                "EXIT HANDLER FOR",
                "UNDO HANDLER FOR",
            ])
            .is_some()
        {
            loop {
                if self.accept_any(&["SQLSTATE VALUE", "SQLSTATE"]).is_some() {
                    self.at = (self.at + 1).min(self.tokens.len());
                } else if self.accept("NOT FOUND") {
                    // The end of a cursor.
                } else if self.kind(0).is_some() {
                    self.at += 1;
                }
                if !self.accept_symbol(",") {
                    break;
                }
            }
            command.body.push(self.routine_body());
            return;
        }
        self.expect_ident();
        if self.accept("CURSOR") {
            self.skip_parentheses();
            self.expect("FOR");
            command.body.push(self.statement());
        } else {
            self.skip_rest();
        }
    }
}
