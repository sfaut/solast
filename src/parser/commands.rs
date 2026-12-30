//! Commands of each engine by their first words, with what they do and how
//! the rest is read. A command of a later version of an engine is one line
//! here.
//!
//! The commands of MySQL, MariaDB, PostgreSQL and ClickHouse are those of
//! their reference files (`tests/integration/`), run on the servers; those of
//! SQLite and DuckDB come from their documentation.

use super::Parser;
use crate::dialect::Engine;
use crate::effect::Effect;
use crate::tree::Command;

use Effect as E;
use Engine::{Clickhouse, Duckdb, MariaDb, MySql, Postgresql, Sqlite};
use Reader as R;

/// How what follows the first words of a command is read.
#[derive(Debug, Clone, Copy)]
pub(super) enum Reader {
    /// Goes past the rest.
    Rest,
    /// Clauses on the output (ClickHouse).
    Shown,
    /// Options, then a statement or a table.
    Explained,
    /// Tables, then the rest.
    Named,
    /// Options, tables, then the rest.
    Maintained,
    /// Tables of `VACUUM`, or its file.
    Vacuumed,
    /// Expressions.
    Expressions,
    /// Settings with their values.
    Set,
    /// One setting, or all.
    Reset,
    /// `HANDLER t OPEN`.
    Handler,
    /// Name, then a statement or its text.
    Prepared,
    /// Query of a cursor.
    Cursor,
    /// Account, then a statement.
    ExecutedAs,
    /// Modes of a transaction.
    Transaction,
    /// Routine and its arguments.
    Called,
    /// Pragma and its value.
    Pragma,
    /// File, then table.
    Loaded,
    /// Table or query, then file.
    Copied,
    /// File, name, options.
    Attached,
    /// `ALL`, which forgets the source.
    ReplicaReset,
    /// Command of `SYSTEM`.
    System,
}

impl Parser<'_> {
    /// Reads the rest of `command`.
    pub(super) fn read_rest(&mut self, reader: Reader, command: &mut Command) {
        match reader {
            R::Rest => self.rest(command),
            R::Shown => self.shown(command),
            R::Explained => self.explained(command),
            R::Named => self.named(command),
            R::Maintained => self.maintained(command),
            R::Vacuumed => self.vacuumed(command),
            R::Expressions => self.expressions(command),
            R::Set => self.set(command),
            R::Reset => self.reset(command),
            R::Handler => self.handler(command),
            R::Prepared => self.prepared(command),
            R::Cursor => self.cursor(command),
            R::ExecutedAs => self.executed_as(command),
            R::Transaction => self.transaction(command),
            R::Called => self.called(command),
            R::Pragma => self.pragma(command),
            R::Loaded => self.loaded(command),
            R::Copied => self.copied(command),
            R::Attached => self.attached(command),
            R::ReplicaReset => self.replica_reset(command),
            R::System => self.system(command),
        }
    }
}

const MYSQL: &[Engine] = &[MySql, MariaDb];
const POSTGRESQL: &[Engine] = &[Postgresql];
const DUCKDB: &[Engine] = &[Duckdb];
const SQLITE: &[Engine] = &[Sqlite];
const CLICKHOUSE: &[Engine] = &[Clickhouse];
const SERVERS: &[Engine] = &[MySql, MariaDb, Postgresql];
const ANY: &[Engine] = &[MySql, MariaDb, Postgresql, Sqlite, Duckdb, Clickhouse];

/// First words, engines, effect, reader of the rest; the longest first where
/// they share words.
#[rustfmt::skip]
pub(super) const COMMANDS: &[(&str, &[Engine], Effect, Reader)] = &[
    // Reads.
    ("SHOW", &[MySql, MariaDb, Postgresql, Duckdb, Clickhouse], E::Read, R::Shown),
    ("EXPLAIN QUERY PLAN", SQLITE, E::Read, R::Explained),
    ("EXPLAIN", ANY, E::Read, R::Explained),
    ("DESCRIBE", &[MySql, MariaDb, Duckdb, Clickhouse], E::Read, R::Explained),
    ("DESC", &[MySql, MariaDb, Duckdb, Clickhouse], E::Read, R::Explained),
    ("SUMMARIZE", DUCKDB, E::Read, R::Explained),
    ("HELP", MYSQL, E::Read, R::Rest),
    ("CHECKSUM TABLES", MYSQL, E::Read, R::Named),
    ("CHECKSUM TABLE", MYSQL, E::Read, R::Named),
    ("CHECK VIEW", &[MariaDb], E::Read, R::Named),
    ("CHECK", CLICKHOUSE, E::Read, R::Shown),
    ("EXISTS", CLICKHOUSE, E::Read, R::Shown),
    ("WATCH", CLICKHOUSE, E::Read, R::Named),
    ("FETCH", POSTGRESQL, E::Read, R::Rest),
    ("MOVE", POSTGRESQL, E::Read, R::Rest),
    ("WAIT FOR", POSTGRESQL, E::Read, R::Rest),
    ("USE", &[MySql, MariaDb, Clickhouse], E::Attach, R::Rest),

    // The session.
    ("SET", &[MySql, MariaDb, Postgresql, Duckdb, Clickhouse], E::Session, R::Set),
    ("RESET SESSION AUTHORIZATION", POSTGRESQL, E::Session, R::Rest),
    ("RESET TIME ZONE", POSTGRESQL, E::Session, R::Rest),
    ("RESET PERSIST", MYSQL, E::ServerSettings, R::Rest),
    ("RESET QUERY CACHE", MYSQL, E::Maintenance, R::Rest),
    ("RESET", &[Postgresql, Duckdb], E::Session, R::Reset),
    ("DO", MYSQL, E::Session, R::Expressions),
    ("LOCK INSTANCE FOR BACKUP", MYSQL, E::ServerControl, R::Rest),
    ("UNLOCK INSTANCE", MYSQL, E::ServerControl, R::Rest),
    ("LOCK TABLES", MYSQL, E::Session, R::Named),
    ("LOCK TABLE", SERVERS, E::Session, R::Named),
    ("LOCK", POSTGRESQL, E::Session, R::Named),
    ("UNLOCK TABLES", MYSQL, E::Session, R::Rest),
    ("UNLOCK TABLE", MYSQL, E::Session, R::Rest),
    ("HANDLER", MYSQL, E::Session, R::Handler),
    ("PREPARE TRANSACTION", POSTGRESQL, E::DistributedTransaction, R::Rest),
    ("PREPARE", &[MySql, MariaDb, Postgresql, Duckdb], E::Session, R::Prepared),
    ("DEALLOCATE", &[MySql, MariaDb, Postgresql, Duckdb], E::Session, R::Rest),
    ("DROP PREPARE", MYSQL, E::Session, R::Rest),
    ("DECLARE", POSTGRESQL, E::Session, R::Cursor),
    ("CLOSE", POSTGRESQL, E::Session, R::Rest),
    ("LISTEN", POSTGRESQL, E::Session, R::Rest),
    ("UNLISTEN", POSTGRESQL, E::Session, R::Rest),
    ("NOTIFY", POSTGRESQL, E::Session, R::Rest),
    ("DISCARD ALL", POSTGRESQL, E::Session, R::Rest),
    ("DISCARD", POSTGRESQL, E::Session, R::Rest),
    ("LOAD", DUCKDB, E::Session, R::Rest),
    ("EXECUTE AS", CLICKHOUSE, E::Session, R::ExecutedAs),

    // Transactions.
    ("START TRANSACTION", SERVERS, E::Transaction, R::Transaction),
    ("START TRANSACTION", &[Clickhouse, Duckdb], E::Transaction, R::Transaction),
    ("BEGIN", ANY, E::Transaction, R::Transaction),
    ("COMMIT PREPARED", POSTGRESQL, E::DistributedTransaction, R::Rest),
    ("COMMIT", ANY, E::Transaction, R::Transaction),
    ("END", &[Postgresql, Sqlite, Duckdb], E::Transaction, R::Transaction),
    ("ABORT", &[Postgresql, Duckdb], E::Transaction, R::Transaction),
    ("ROLLBACK PREPARED", POSTGRESQL, E::DistributedTransaction, R::Rest),
    ("ROLLBACK", ANY, E::Transaction, R::Transaction),
    ("SAVEPOINT", &[MySql, MariaDb, Postgresql, Sqlite], E::Transaction, R::Rest),
    ("RELEASE", &[MySql, MariaDb, Postgresql, Sqlite], E::Transaction, R::Rest),
    ("XA", MYSQL, E::DistributedTransaction, R::Rest),

    // Code that the text does not show.
    ("CALL", &[MySql, MariaDb, Postgresql, Duckdb], E::Call, R::Called),
    ("EXECUTE IMMEDIATE", &[MariaDb], E::Call, R::Expressions),
    ("EXECUTE", &[MySql, MariaDb, Postgresql, Duckdb], E::Call, R::Rest),
    ("DO", POSTGRESQL, E::Call, R::Rest),
    ("BINLOG", MYSQL, E::Unknown, R::Rest),
    ("PRAGMA", &[Sqlite, Duckdb], E::Unknown, R::Pragma),

    // Rows and files.
    ("LOAD INDEX INTO CACHE", MYSQL, E::Maintenance, R::Named),
    ("LOAD DATA", MYSQL, E::Load, R::Loaded),
    ("LOAD XML", MYSQL, E::Load, R::Loaded),
    ("IMPORT TABLE", MYSQL, E::Load, R::Rest),
    ("COPY FROM DATABASE", DUCKDB, E::Load, R::Rest),
    ("COPY", &[Postgresql, Duckdb], E::Load, R::Copied),
    ("IMPORT DATABASE", DUCKDB, E::Load, R::Rest),
    ("EXPORT DATABASE", DUCKDB, E::FileWrite, R::Rest),
    ("IMPORT FOREIGN SCHEMA", POSTGRESQL, E::Load, R::Rest),
    ("CLONE LOCAL", MYSQL, E::FileWrite, R::Rest),
    ("BACKUP", CLICKHOUSE, E::FileWrite, R::Rest),
    ("SNAPSHOT", CLICKHOUSE, E::FileWrite, R::Rest),
    ("RESTORE DATABASE", CLICKHOUSE, E::Load, R::Rest),
    ("RESTORE ALL", CLICKHOUSE, E::Load, R::Rest),
    ("RESTORE", CLICKHOUSE, E::Load, R::Rest),
    ("ATTACH", &[Sqlite, Duckdb], E::Attach, R::Attached),
    ("DETACH", &[Sqlite, Duckdb], E::Attach, R::Rest),
    ("CONNECT", DUCKDB, E::Attach, R::Rest),
    ("USE", DUCKDB, E::Attach, R::Rest),

    // Maintenance.
    ("ANALYZE NO_WRITE_TO_BINLOG", MYSQL, E::Maintenance, R::Maintained),
    ("ANALYZE LOCAL", MYSQL, E::Maintenance, R::Maintained),
    ("ANALYZE TABLES", MYSQL, E::Maintenance, R::Named),
    ("ANALYZE TABLE", MYSQL, E::Maintenance, R::Named),
    ("ANALYZE", &[MariaDb], E::Read, R::Explained),
    ("ANALYZE", &[Postgresql, Sqlite, Duckdb], E::Maintenance, R::Maintained),
    ("ANALYSE", POSTGRESQL, E::Maintenance, R::Maintained),
    ("OPTIMIZE", &[MySql, MariaDb, Clickhouse], E::Maintenance, R::Maintained),
    ("REPAIR", MYSQL, E::Maintenance, R::Maintained),
    ("CHECK TABLES", MYSQL, E::Maintenance, R::Named),
    ("CHECK TABLE", MYSQL, E::Maintenance, R::Named),
    ("FLUSH", MYSQL, E::Maintenance, R::Rest),
    ("CACHE INDEX", MYSQL, E::Maintenance, R::Named),
    ("VACUUM", &[Postgresql, Sqlite, Duckdb], E::Maintenance, R::Vacuumed),
    ("REINDEX", &[Postgresql, Sqlite], E::Maintenance, R::Rest),
    ("CLUSTER", POSTGRESQL, E::Maintenance, R::Maintained),
    ("REPACK", POSTGRESQL, E::Maintenance, R::Maintained),
    ("CHECKPOINT", &[Postgresql, Duckdb], E::Maintenance, R::Rest),
    ("FORCE CHECKPOINT", DUCKDB, E::Maintenance, R::Rest),
    ("REFRESH MATERIALIZED VIEW", &[Postgresql, Duckdb], E::Maintenance, R::Maintained),

    // Privileges.
    ("GRANT", &[MySql, MariaDb, Postgresql, Clickhouse], E::Privileges, R::Rest),
    ("REVOKE", &[MySql, MariaDb, Postgresql, Clickhouse], E::Privileges, R::Rest),
    ("REASSIGN OWNED", POSTGRESQL, E::Privileges, R::Rest),
    ("DROP OWNED", POSTGRESQL, E::Privileges, R::Rest),
    ("MOVE", CLICKHOUSE, E::Privileges, R::Rest),

    // Extensions.
    ("INSTALL", &[MySql, MariaDb, Duckdb], E::Extension, R::Rest),
    ("FORCE INSTALL", DUCKDB, E::Extension, R::Rest),
    ("UPDATE EXTENSIONS", DUCKDB, E::Extension, R::Rest),
    ("UNINSTALL", MYSQL, E::Extension, R::Rest),
    ("LOAD", POSTGRESQL, E::Extension, R::Rest),

    // Replication.
    ("CHANGE REPLICATION", MYSQL, E::Replication, R::Rest),
    ("CHANGE MASTER", MYSQL, E::Replication, R::Rest),
    ("START REPLICA", MYSQL, E::Replication, R::Rest),
    ("START SLAVE", MYSQL, E::Replication, R::Rest),
    ("START ALL", MYSQL, E::Replication, R::Rest),
    ("START GROUP_REPLICATION", MYSQL, E::Replication, R::Rest),
    ("STOP REPLICA", MYSQL, E::Replication, R::Rest),
    ("STOP SLAVE", MYSQL, E::Replication, R::Rest),
    ("STOP ALL", MYSQL, E::Replication, R::Rest),
    ("STOP GROUP_REPLICATION", MYSQL, E::Replication, R::Rest),
    ("RESET REPLICA", MYSQL, E::Replication, R::ReplicaReset),
    ("RESET SLAVE", MYSQL, E::Replication, R::ReplicaReset),
    ("RESET MASTER", MYSQL, E::ReplicationReset, R::Rest),
    ("RESET BINARY LOGS AND GTIDS", MYSQL, E::ReplicationReset, R::Rest),
    ("PURGE", MYSQL, E::ReplicationReset, R::Rest),

    // The server.
    ("KILL", &[MySql, MariaDb, Clickhouse], E::Sessions, R::Rest),
    ("SHUTDOWN", MYSQL, E::ServerControl, R::Rest),
    ("RESTART", MYSQL, E::ServerControl, R::Rest),
    ("ALTER INSTANCE", MYSQL, E::ServerControl, R::Rest),
    ("CLONE INSTANCE", MYSQL, E::ServerControl, R::Rest),
    ("BACKUP", &[MariaDb], E::ServerControl, R::Rest),
    ("SYSTEM FLUSH", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM RELOAD", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM LOAD", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM UNLOAD", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM PREWARM", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM SYNC", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM CLEAR", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM REFRESH", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM RESTART REPLICAS", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM RESTART REPLICA", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM SCHEDULE MERGE", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM WAIT LOADING", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM WAIT VIEW", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM CANCEL VIEW", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM PAUSE VIEWS", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM PAUSE VIEW", CLICKHOUSE, E::Maintenance, R::Rest),
    ("SYSTEM", CLICKHOUSE, E::ServerControl, R::System),
];
