-- Forms met in the queries of DuckDB beside those of commands.sql: clauses,
-- expressions and options, one statement per line. Solast reads each one.

SET VARIABLE x = 1
set variable x to [1, 2]
RESET GLOBAL Threads
RESET SESSION TimeZone
COMMENT ON COLUMN t.a IS 'x'
COMMENT ON MACRO TABLE m IS NULL
CREATE OR REPLACE TEMP TRIGGER g AFTER INSERT ON t FOR EACH ROW INSERT INTO log VALUES (NEW.a)
DROP MACRO TABLE IF EXISTS m
ATTACH 'ducklake:x.ducklake' AS l (DATA_PATH 'd')
ATTACH OR REPLACE 'a.duckdb' AS a
ATTACH DATABASE IF NOT EXISTS 'a.db' AS a (TYPE sqlite, READ_ONLY)
CONNECT 'quack:host' AS r
INSTALL h3 FROM community
FORCE INSTALL httpfs
INSTALL spatial VERSION 'v1'
INSTALL json
UPDATE EXTENSIONS (httpfs, spatial)
COPY FROM DATABASE a TO b
EXPORT DATABASE 'dir' (FORMAT parquet)
EXPORT DATABASE shop TO 'dir'
FORCE CHECKPOINT shop
VACUUM ANALYZE t (a, b)
PRAGMA create_fts_index('t', 'id', 'body')
PIVOT t ON a USING sum(b)
PIVOT (SELECT * FROM t) ON a IN (1, 2) USING sum(b) GROUP BY c LIMIT 3
UNPIVOT t ON a, b INTO NAME n VALUE v
SUMMARIZE SELECT * FROM t LIMIT 1
SUMMARIZE FROM 'a.csv'
SET threads = 4
COPY t TO 'a.csv'
UPDATE extensions SET a = 1
CREATE TABLE trigger_log (a INTEGER)
DETACH a
USE a
SELECT * FROM t AS x ASOF JOIN u AS y ON x.a >= y.a
SELECT * FROM t AS x JOIN u AS y ON x.a >= y.a
FROM t ASOF LEFT JOIN u USING (a)
FROM t LEFT JOIN u USING (a)
FROM t AS x POSITIONAL JOIN u AS y
FROM t AS x CROSS JOIN u AS y
SELECT 2 ** 3, 2 * 3
SELECT 2 ^ 3, 2 * 3
SELECT * FROM t WHERE a > 0 USING SAMPLE 50% (bernoulli, 3) LIMIT 1
SELECT * FROM t WHERE a > 0 LIMIT 1
SELECT * FROM t USING SAMPLE reservoir(2 ROWS) REPEATABLE (1) ORDER BY a
SELECT * FROM t ORDER BY a
SELECT * FROM t TABLESAMPLE 10 PERCENT JOIN u USING (a)
SELECT * FROM t JOIN u USING (a)
SELECT * FROM t LIMIT 10%
SELECT * FROM t LIMIT 10
SELECT #1, #2 FROM t
SELECT 1, 2 FROM t
SELECT 'a' GLOB 'a*', glob('*.csv')
SELECT 'a' LIKE 'a*', glob('*.csv')
SELECT [x * 2 FOR x IN [1, 2] IF x > 1]
SELECT [x * 2 , x , [1, 2] , x > 1]
SELECT * FROM t AT (VERSION => 3) WHERE a IN (1)
SELECT * FROM t WHERE a IN (1)
SELECT ts AT TIME ZONE 'UTC', [1, 2], a IN (1) FROM t
SELECT 2 ** 3
SELECT * FROM t TABLESAMPLE reservoir(2 ROWS)
SELECT #1 FROM t
SELECT 1 WHERE 'a' GLOB 'a*'
SELECT * FROM t AT (VERSION => 3)
FROM t SELECT a WHERE b > 1
SELECT {'a': 1}, [1, 2][1], MAP {'a': 1}, list_transform([1], lambda x: x + 1)
SELECT /* a /* nested */ b */ $$it's$$, $tag$a $$ b$tag$
SELECT "a", `b` FROM 'data.parquet'
CREATE OR REPLACE TABLE t AS FROM read_csv('a.csv')
SELECT * FROM t1 ASOF JOIN t2 USING (k, ts)
CREATE TRIGGER g AFTER INSERT ON t FOR EACH ROW INSERT INTO log VALUES (NEW.a)
SUMMARIZE SELECT 1
CHECKPOINT x
RESET GLOBAL threads
DROP MACRO TABLE m
SELECT * FROM t AS x ASOF LEFT JOIN t AS y ON x.a >= y.a
SELECT * FROM t AS x POSITIONAL JOIN t AS y
SELECT * FROM t TABLESAMPLE 50%
SELECT [x * 2 FOR x IN [1, 2]]
SELECT * FROM t AT (VERSION => 1)
