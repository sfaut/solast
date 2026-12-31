-- Forms met in the queries of SQLite beside those of commands.sql: clauses,
-- expressions and options, one statement per line. Solast reads each one.

PRAGMA journal_mode
pragma Main.Journal_Mode = WAL
PRAGMA optimize(-0x10002)
PRAGMA cache_size = -2000
PRAGMA foreign_keys = ON
DETACH aux
DETACH DATABASE 'aux'
VACUUM INTO 'copy.db'
vacuum aux into 'c:/copy.db'
REINDEX main.orders
DETACH
ATTACH 'a.db' AS a
PRAGMA main.journal_mode = WAL
ATTACH DATABASE 'a.db' AS a
INSERT OR REPLACE INTO t VALUES (1) RETURNING *
INSERT INTO t VALUES (1) ON CONFLICT (a) DO UPDATE SET b = 2
UPDATE OR IGNORE t SET a = 1 FROM u WHERE t.id = u.id
CREATE TABLE temp.x (a INTEGER PRIMARY KEY) STRICT, WITHOUT ROWID
CREATE VIRTUAL TABLE f USING fts5(a)
CREATE VIRTUAL TABLE f USING fts5(a, b UNINDEXED, tokenize = 'porter ascii')
SELECT [a b], `c`, "d" FROM t INDEXED BY i LIMIT -1
SELECT a ->> '$.b' FROM t WHERE a GLOB 'x*'
SELECT a BETWEEN b LIKE 'x' AND c FROM t
SELECT a BETWEEN b = 1 AND c FROM t
SELECT count(ORDER BY a) FROM t
SELECT a FROM t 'y'
SELECT a FROM t 'y' WHERE a = 1
SELECT a FROM t WHERE a IN ((SELECT b FROM u), 1)
SELECT SUBSTRING(a, 3, 5), TRIM(a, 'x'), LTRIM(a, 'x'), INSTR(a, 'x') FROM t
