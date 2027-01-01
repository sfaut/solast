"""Compares on servers the functions that several engines have under one name,
and the calls of one meaning in functions/<engine>.yaml; writes
functions/differences.yaml.

    python tools/compare_functions.py mysql="docker exec -i my mysql -uroot" ...

Each argument is an engine and the command of its client, which reads SQL on
its standard input. SQLite is that of Python. The calls hold constants only:
nothing is read from a table, nor written.
"""

import collections
import re
import shlex
import sqlite3
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

FOLDER = Path(__file__).parent.parent / "functions"
ENGINES = ["mysql", "mariadb", "postgresql", "sqlite", "duckdb", "clickhouse"]
# Engines that refuse a value of another type: they tell which calls have a sense.
STRICT = {"postgresql", "duckdb", "clickhouse"}

# Added to the command of a client: raw values, one line each, going on after an error.
OPTIONS = {
    "mysql": ["-N", "--raw", "--force", "--default-character-set=utf8mb4"],
    "mariadb": ["-N", "--raw", "--force", "--default-character-set=utf8mb4"],
    "postgresql": ["-tA", "-P", "null=NULL"],
    "duckdb": ["-init", "NUL" if sys.platform == "win32" else "/dev/null", "-batch", "-list", "-noheader", "-nullvalue", "NULL"],
    "clickhouse": ["--ignore-error", "--multiquery", "--format", "TSVRaw"],
}
# Said before the calls: one time zone.
BEFORE = {
    "mysql": "SET time_zone = '+00:00';\n",
    "mariadb": "SET time_zone = '+00:00';\n",
    "postgresql": "SET timezone = 'UTC';\n",
    "duckdb": "SET timezone = 'UTC';\n",
    "clickhouse": "SET session_timezone = 'UTC';\n",
}

# Left out: what acts, waits, reads files, depends on the server or the
# moment; the words of the grammar; what `meanings` writes, or `TOLD`.
LEFT_OUT = re.compile(
    r"""^(pg_.*|lo_.*|sleep|benchmark|.*_lock|.*_locks|load_file|read_.*|file.*|url|s3.*|remote.*|kill.*|set_.*|setval
    |setseed|nextval|currval|lastval|txid.*|.*_pos_wait|rand.*|.*uuid|uuid(_short|v\d)?|now|cur.*|local.*|sysdate|utc_.*
    |today|yesterday|version|user|system_user|session_user|database|schema|connection_id|last_insert_id|row_count
    |found_rows|has_.*_privilege|inet_(client|server)_.*|name_const|values|match|json_table|cluster.*|numbers|zeros
    |merge.*|.*dictionary|hostname|transaction_timestamp|statement_timestamp|clock_timestamp|timeofday|encrypt|row|cast
    |convert|convert_tz|if|interval|unnest|glob|like|like_escape|date_add|date_sub|adddate|subdate|timestampadd
    |timestampdiff|extract|grouping|rollup|cube|range|generate_.*|typeof|get_format|highlight|query.*|concat
    |char|datediff|json_(set|insert|replace)|substring|substr|mid|trim|ltrim|rtrim|btrim|position|locate|instr|strpos)$""",
    re.VERBOSE,
)

# Written by `meanings` for these engines alone: no pair to compare.
WRITTEN = {
    "time": {"postgresql", "duckdb"},
    "timestamp": {"postgresql", "duckdb"},
    "bit_count": {"postgresql"},
    "mode": {"postgresql"},
}

# Meanings whose differences depend on the value of an argument: `told`, in
# src/functions.rs, knows when.
TOLD = re.compile("characters (from|cut|of these)|bytes (from|cut)|place of a text|JSON ")

DAY, MOMENT = "DATE '2024-02-29'", "TIMESTAMP '2026-12-31 23:59:58'"
JSON, OTHER_JSON = """'{"a": 1, "b": [1, 2]}'""", """'{"a": 2, "c": "x"}'"""
POINT, SQUARE = "ST_GeomFromText('POINT(1 2)')", "ST_GeomFromText('POLYGON((0 0, 2 0, 2 2, 0 2, 0 0))')"
LINE = "ST_GeomFromText('LINESTRING(0 0, 3 4)')"
LIST, OTHER_LIST, NESTED = "[3, 1, 2]", "[2, 4]", "[[1, 2], [3]]"
UUID = "CAST('0190163d-8694-739b-aea5-966c26f8ad91' AS UUID)"
ROWS = "(SELECT 1 AS x UNION ALL SELECT 2 UNION ALL SELECT 2 UNION ALL SELECT 5 UNION ALL SELECT NULL) AS t"
WINDOW = "OVER (ORDER BY x)"
# The engines do not put NULL on the same side.
WINDOW_ROWS = f"{ROWS} WHERE x IS NOT NULL"

# Arguments given to every function, the plainest first: the first one that
# shows a difference is the one kept.
ARGUMENTS = [
    (), ("'abc'",), ("3",), ("2.5",), ("0.5",), ("-2",), ("0",), ("'Été'",), (DAY,), (MOMENT,), ("1 = 1",), ("'a,b'",), ("'12.5'",),
    ("255",), ("''",), ("-2.5",), (JSON,), ("'[1, 2]'",), ("'1.2.3.4'",), ("'::1'",), (POINT,), (SQUARE,), (LINE,),
    ("'abc'", "2"), ("'abc'", "'b'"), ("'a,b'", "','"), ("'Été'", "2"), ("7", "3"), ("8", "2"), ("100", "10"), ("2.567", "1"), ("2.5", "0"),
    ("'abc'", "'B'"), ("'abc'", "'abd'"), ("'abc'", "-1"), ("-7", "3"), ("7", "-3"), ("1", "NULL"), ("'a'", "NULL"), ("NULL", "'a'"),
    (DAY, "DATE '2026-12-31'"), ("DATE '2026-12-31'", DAY), (MOMENT, "'%Y-%m-%d'"), (DAY, "'YYYY'"), ("'month'", MOMENT),
    ("'2024-02-29'", "'%Y-%m-%d'"), (JSON, "'$.b'"), (JSON, "'$.a'"), (JSON, OTHER_JSON), ("'a'", "1"), ("'abc'", "'hex'"), (SQUARE, POINT), (SQUARE, SQUARE),
    ("'abc'", "'b'", "'x'"), ("'abc'", "5", "'*'"), ("'Été'", "5", "'é'"), ("'a,b,c'", "','", "2"), ("'a,b,c'", "','", "-1"), ("'abc'", "2", "1"), ("'-'", "'a'", "'b'"),
    ("'-'", "'a'", "NULL"), ("1", "2", "3"), ("1", "NULL", "3"), ("'day'", DAY, "DATE '2026-12-31'"), ("2024", "2", "29"),
    (JSON, "'$.a'", "9"), (JSON, "'$.b[0]'", "9"), (JSON, "'$.z'", "9"), (JSON, "'one'", "'$.a'"),
    ("'abc'", "1", "2", "'x'"), ("5", "0", "10", "5"), (LIST,), (NESTED,), (LIST, OTHER_LIST), (LIST, "1"), (LIST, "','"), (LIST, "3"), (UUID,),
    ("'u09t'", "0"), ("'u09t'",), ("INET6_ATON('::1')",), ("2024", "2", "29", "1", "2", "3"),
]
# Arguments kept for the functions of these names.
ONLY = {
    (POINT, SQUARE, LINE): "^(st_|mbr)",
    (JSON, "'[1, 2]'"): "json",
    (UUID,): "uuid",
    ("'u09t'",): "geohash",
    ("INET6_ATON('::1')",): "inet6",
}
# On five rows: 1, 2, 2, 5 and NULL.
ON_ROWS = ["x", "DISTINCT x", "x = 1", "x, 0.5"]
ON_WINDOW = ["", "x", "x, 2", "2"]


def read_functions(engine):
    """Names in the last version tried, in small letters, as they are written."""
    names = {}
    for line in (FOLDER / f"{engine}.yaml").read_text("utf-8").splitlines():
        found = re.match(r"  - (?:\{ name: )?'?(\w+)'?(.*)", line)
        if found and "until" not in found[2]:
            names[found[1].lower()] = found[1]
    return names


def read_meanings():
    """Meaning, count of arguments (None for any one), and calls of each engine."""
    meanings = {}
    for engine in ENGINES:
        text = (FOLDER / f"{engine}.yaml").read_text("utf-8")
        for line in text.split("\nmeanings:\n")[1].split("\nfunctions:\n")[0].splitlines():
            if found := re.fullmatch(r"  (\S.*):", line):
                one = meanings.setdefault(found[1], {"meaning": found[1]})
            elif found := re.fullmatch(r"      - (?:\{ call: \")?(.+?)(?:\", since: .*)?", line):
                one["arguments"] = None if "...]" in found[1] else len(set(re.findall(r"\{(\w)", found[1])))
                one.setdefault(engine, []).append(found[1])
    return list(meanings.values())


# The kinds of `{a:string}`, as src/functions.rs knows them.
KINDS = {"string": "'.*'", "ascii": "'[\\x00-\\x7f]*'", "number": r"\d+", "boolean": ".* = .*|TRUE|FALSE", "compact": r"\d+|'[^:]*'"}


def filled(call, arguments):
    """A name or a call of `meanings`, with its arguments; None when it does not take them."""
    if "{" not in call:
        return f"{call}({arguments})"
    values = re.findall(r"(?:'[^']*'|\([^()]*\)|\[(?:[^\[\]]|\[[^\]]*\])*\]|[^,'(\[])+", arguments)
    values = [value.strip() for value in values]
    for place, no, kind in re.findall(r"\{(\w):(!?)(\w+)\}", call):
        some = values if "...]" in call else values["abcd".index(place):][:1]
        if any(bool(re.fullmatch(KINDS[kind], value)) == bool(no) for value in some):
            return None
    call = re.sub(r"\{(\w):!?\w+\}", r"{\1}", call).replace(", ...)", ")")
    if each := re.search(r"\[(.*?)([ ,|]+)\.\.\.\]", call):
        written = each[2].join(each[1].replace("{a}", value) for value in values)
        return call.replace(each[0], written) if values else None
    places = sorted(set(re.findall(r"\{\w\}", call)))
    if len(places) != len(values) or values and values[0].startswith("DISTINCT") and not call.endswith("({a})"):
        return None
    for place, value in zip(places, values):
        call = call.replace(place, value)
    return call


def calls_of(name):
    """Arguments and what follows the call, for a function."""
    for arguments in ARGUMENTS:
        # What has a sense for some functions alone.
        first = "".join(arguments[:1])
        if any(first in some and not re.search(names, name.lower()) for some, names in ONLY.items()):
            continue
        # Of lists, CONCAT joins the items: another function.
        if name.startswith("concatenation") and arguments[:1] == (LIST,):
            continue
        yield len(arguments), ", ".join(arguments), ""
    for arguments in ON_ROWS:
        if arguments == "x = 1" and not re.search("bool|every|if$", name.lower()):
            continue
        yield arguments.count(",") + 1, arguments, f" FROM {ROWS}"
    for arguments in ON_WINDOW:
        yield (arguments.count(",") + 1 if arguments else 0), arguments, f" {WINDOW} FROM {WINDOW_ROWS}"


def spelled(engine, query):
    """A query with the constants that the engine writes its own way."""
    if engine == "postgresql":
        for one in (LIST, OTHER_LIST, NESTED):
            query = query.replace(one, f"ARRAY{one}")
    if engine == "sqlite":
        query = re.sub(r"\b(DATE|TIMESTAMP) '", "'", query)
    if engine == "duckdb":
        query = re.sub(r"ST_GeomFromText\(('[^']*')\)", r"CAST(\1 AS GEOMETRY)", query)
    if engine == "clickhouse":
        for word, name in (("POINT", "Point"), ("POLYGON", "Polygon"), ("LINESTRING", "LineString")):
            query = query.replace(f"ST_GeomFromText('{word}", f"readWKT{name}('{word}")
    return query


def ask(engine, command, queries):
    """Rows of each query, or None for an error."""
    if engine == "sqlite":
        return ask_sqlite(queries)
    mark = {"postgresql": "\\echo @@{}\n", "duckdb": ".print @@{}\n"}.get(engine, "SELECT '@@{}';\n")
    numbered = list(enumerate(queries))
    answers = {}

    def part(some):
        text = BEFORE[engine] + "".join(mark.format(i) + query + ";\n" for i, query in some)
        done = subprocess.run(command + OPTIONS[engine], input=text.encode(), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        found = {}
        for piece in re.split(r"(?m)^@@(?=\d+\r?$)", done.stdout.decode("utf-8", "backslashreplace"))[1:]:
            number, _, rest = piece.partition("\n")
            rows = re.split(r"(?:^|\r?\n)=[\t|]", rest.rstrip("\r\n"))
            found[int(number)] = rows[1:] or None
        return found

    sessions = 8 if engine == "clickhouse" else 4
    with ThreadPoolExecutor(sessions) as pool:
        for found in pool.map(part, [numbered[i::sessions] for i in range(sessions)]):
            answers.update(found)
    # A query that ends the session (a client that crashes) hides the next ones.
    for _ in range(40):
        left = [one for one in numbered if one[0] not in answers]
        if not left:
            return [answers[i] for i in range(len(queries))]
        print(f"{engine}: session ended by {left[0][1]}")
        answers[left[0][0]] = None
        answers.update(part(left[1:]))
    sys.exit(f"{engine}: {len(left)} queries without an answer")


def ask_sqlite(queries):
    base = sqlite3.connect(":memory:")
    answers = []
    for query in queries:
        try:
            rows = [row[1] for row in base.execute(query)]
            answers.append(["NULL" if one is None else one.decode("utf-8", "backslashreplace") if isinstance(one, bytes) else str(one) for one in rows])
        except sqlite3.Error:
            answers.append(None)
    return answers


def plain(value):
    """A value without what only its display changes."""
    # Out of the domain of a function, the engines give NULL, NaN or an infinite.
    if value.lower() in ("null", "\\n", "nan", "-nan", "inf", "-inf", "infinity", "-infinity"):
        return "NULL"
    value = {"t": "1", "true": "1", "f": "0", "false": "0"}.get(value, value)
    # `03` is a text: the digits of a number.
    if not re.match(r"0\d", value):
        try:
            return float(value)
        except ValueError:
            pass
    if re.fullmatch(r"\{[^:]*\}", value):  # An array of PostgreSQL.
        value = f"[{value[1:-1]}]"
    # The bytes, that DuckDB writes `\\xF0`, and NUL `\\x00`.
    value = re.sub(r"[\x00-\x1f\x7f]", lambda one: f"\\x{ord(one[0]):02x}", value)
    value = re.sub(r"\\x[0-9A-F]{2}", lambda one: one[0].lower(), value)
    if value[:1] in "[{":
        value = re.sub(r"[\s'\"]", "", value)
    return re.sub(r"(\.0+)?(\+00)?$", "", re.sub(r" 00:00:00(\.0+)?(\+00)?$", "", value))


def alike(one, other):
    one, other = plain(one), plain(other)
    if isinstance(one, float) and isinstance(other, float):
        return abs(one - other) <= 2e-4 * max(abs(one), abs(other), 1)
    return one == other


def same(rows, others):
    if len(rows) != len(others):
        return False
    order = lambda all: sorted(all, key=lambda one: str(plain(one)))
    return all(alike(a, b) for a, b in zip(order(rows), order(others)))


def differences(label, names, values, pairs):
    """Calls that show every pair that differs, and the pairs never compared."""
    cases, shown, compared = [], set(), set()
    # What a strict engine refuses is kept for the pairs that no other call compares.
    for strict in (True, False):
        left = [pair for pair in pairs if pair not in compared]
        for count, arguments, after in calls_of(label):
            rows = {engine: values[engine].get((names[engine], arguments, after)) for engine in names}
            # As many rows as given: no aggregate, already tried on constants.
            if after == f" FROM {ROWS}" and all(row is None or len(row) == 5 for row in rows.values()):
                continue
            refused = any(rows[engine] is None for engine in names if engine in STRICT)
            found, known = set(), {}
            for a, b in left:
                if rows[a] is None or rows[b] is None or strict and refused and not {a, b} <= STRICT:
                    continue
                compared.add((a, b))
                known |= {a: rows[a], b: rows[b]}
                if not same(rows[a], rows[b]):
                    found.add((count, a, b))
            if not found <= shown:
                shown |= found
                cases.append((count, arguments, after, known))
    return cases, [pair for pair in pairs if pair not in compared]


def own(name):
    """Engines for which Solast does not keep the name."""
    if name == "octet_length":  # Of bytes alone in DuckDB: see its meanings.
        return {"duckdb"}
    return WRITTEN.get(name, set())


def grouped(rows):
    """Engines that give the same value, with this value."""
    groups = []
    for engine in [engine for engine in ENGINES if engine in rows]:
        group = next((group for group in groups if same(group[1], rows[engine])), None)
        if group:
            group[0].append(engine)
        else:
            groups.append(([engine], rows[engine]))
    return groups


def quoted(text):
    return "'" + text.replace("'", "''") + "'"


def readable(rows):
    """Rows on one line, without what a file of text does not hold."""
    text = ", ".join(sorted(rows, key=str) if len(rows) > 1 else rows)
    text = re.sub(r"[\x00-\x1f\x7f]", lambda one: f"\\x{ord(one[0]):02x}", text)
    return text if len(text) <= 60 else text[:60] + "…"


def main():
    commands = {"sqlite": None}
    for argument in sys.argv[1:]:
        engine, _, command = argument.partition("=")
        commands[engine] = shlex.split(command)
    if set(commands) != set(ENGINES):
        sys.exit(__doc__)
    known = {engine: read_functions(engine) for engine in ENGINES}
    shared = sorted(
        name for name in set().union(*known.values())
        if sum(name in known[engine] for engine in ENGINES) > 1 and not LEFT_OUT.match(name)
    )
    meanings = read_meanings()
    entries = [("name", name, None, {e: known[e][name] for e in ENGINES if name in known[e]}) for name in shared]
    entries += [("meaning", one["meaning"], one["arguments"], {e: one[e][0] for e in ENGINES if e in one}) for one in meanings if not TOLD.match(one["meaning"])]

    def values_of(engine):
        wanted = {names[engine] for _, _, _, names in entries if engine in names}
        wanted |= {name for one in meanings for name in one.get(engine, [])}
        keys = [(name, arguments, after) for name in sorted(wanted) for _, arguments, after in calls_of(name)]
        keys = [key for key in keys if filled(*key[:2])]
        queries = [spelled(engine, f"SELECT '=', {filled(name, arguments)}{after}") for name, arguments, after in keys]
        answers = dict(zip(keys, ask(engine, commands[engine], queries)))
        # DISTINCT gives a list in no order, another one at each call.
        for key, rows in answers.items():
            if rows and key[1].startswith("DISTINCT"):
                answers[key] = [re.sub(r"[^\[\]{}]+", lambda one: ",".join(sorted(re.split(", ?", one[0]))), row) for row in rows]
        return engine, answers

    with ThreadPoolExecutor(len(ENGINES)) as pool:
        values = dict(pool.map(values_of, ENGINES))

    # The names that one engine gives to one meaning are the same function.
    wrong = 0
    for one in meanings:
        for engine in ENGINES:
            for other in one.get(engine, [])[1:]:
                for count, arguments, after in calls_of(other):
                    a, b = (values[engine].get((name, arguments, after)) for name in (one[engine][0], other))
                    if one["arguments"] in (None, count) and a is not None and b is not None and not same(a, b):
                        wrong += 1
                        print(f"{engine}: {filled(other, arguments)} gives {b}, {filled(one[engine][0], arguments)} {a}")

    versions = {"sqlite": sqlite3.sqlite_version}
    for engine in ENGINES[:3] + ENGINES[4:]:
        versions[engine] = ask(engine, commands[engine], ["SELECT '=', version()"])[0][0].split("-")[0].split(" ")[-1 if engine != "postgresql" else 1].lstrip("v")
    lines, missing, count = [], [], collections.Counter()
    for kind, name, arguments, names in entries:
        pairs = [(a, b) for i, a in enumerate(names) for b in list(names)[i + 1:] if not {a, b} & own(name)]
        cases, never = differences(name, names, values, pairs)
        if arguments is not None:
            cases = [case for case in cases if case[0] == arguments]
        count[f"{kind}s"] += 1
        count["pairs"] += len(pairs)
        count["pairs never compared"] += len(never)
        if never and kind == "name":
            missing.append(f"  - {name}: {', '.join(' / '.join(pair) for pair in never)}")
        if cases:
            count[f"{kind}s that differ"] += 1
            lines.append(f"  - {kind}: {name}")
            lines.append("    calls:")
        for number, given, after, rows in cases:
            on = " OVER (ORDER BY x)" if WINDOW in after else ""
            lines.append(f"      - call: {quoted(f'({given}){on}')}")
            lines.append(f"        arguments: {number}")
            lines += [f"        {', '.join(engines)}: {quoted(readable(row))}" for engines, row in grouped(rows)]
    head = f"""\
# Functions that give another value in another engine, under one name or
# under the names of one meaning.
#
# Written by tools/compare_functions.py, which asks the servers: do not
# change it by hand. Versions: {', '.join(f'{engine} {versions[engine]}' for engine in ENGINES)}.
# `x` holds five rows: 1, 2, 2, 5 and NULL; with OVER, the first four.
#
# An engine without a value refuses the call. NULL, NaN and the infinites,
# given out of the domain of a function (`SQRT(-2)`), count as the same.
"""
    text = head + "\ndifferences:\n" + "\n".join(lines) + "\n\n# No call was taken by both engines: nothing is known of them.\nnever_compared:\n" + "\n".join(missing) + "\n"
    (FOLDER / "differences.yaml").write_text(text, "utf-8", newline="\n")
    print(dict(count), "names of one meaning that differ:", wrong)


if __name__ == "__main__":
    main()
