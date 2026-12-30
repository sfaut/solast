//! What a statement does, beyond the rows it gives: nothing, a setting of
//! the session, a write, an action on the server.
//!
//! A statement that no rule recognises is `Unknown`, never a read.

/// What a command does to the data and to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    /// It reads.
    Read,
    /// It changes the session alone: a variable, a lock, a prepared
    /// statement.
    Session,
    /// It controls the transaction.
    Transaction,
    /// It controls a transaction that outlives its session (`XA`, `PREPARE
    /// TRANSACTION`).
    DistributedTransaction,
    /// It inserts rows from outside the text (`LOAD DATA`, `COPY ... FROM`).
    Load,
    /// It writes a file (`COPY ... TO`, `BACKUP`, `EXPORT DATABASE`).
    FileWrite,
    /// It changes the current database, or attaches one to the session.
    Attach,
    /// It keeps the tables in order (`VACUUM`, `ANALYZE`, `OPTIMIZE`).
    Maintenance,
    /// It runs a procedure or a block of code.
    Call,
    /// It gives or takes back privileges.
    Privileges,
    /// It installs or removes an extension, a plugin, a library.
    Extension,
    /// It changes the replication.
    Replication,
    /// It deletes what the replication keeps (`RESET MASTER`).
    ReplicationReset,
    /// It changes the settings of the server for every session.
    ServerSettings,
    /// It ends queries or sessions (`KILL`).
    Sessions,
    /// It stops, restarts, locks or clones the server.
    ServerControl,
    /// Nothing proves what it does.
    Unknown,
}

impl Effect {
    /// Does it leave the data and the server as they are?
    pub fn reads(self) -> bool {
        matches!(
            self,
            Self::Read | Self::Session | Self::Transaction | Self::FileWrite
        )
    }
}
