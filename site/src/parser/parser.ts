/**
 * Solast in JavaScript: the module of `wasm/`, asked in JSON. The page and the build of the site
 * use the same one, so that what the site shows is what the parser gives.
 */

/** Engines, by the name that the parser gives them. */
export const ENGINES = {
  mysql: 'MySQL',
  mariadb: 'MariaDB',
  postgresql: 'PostgreSQL',
  sqlite: 'SQLite',
  duckdb: 'DuckDB',
  clickhouse: 'ClickHouse',
} as const

export type Engine = keyof typeof ENGINES

/** Part of a text, from a position to another one. */
export interface Span {
  start: number
  end: number
}

/** A node of the tree. */
export interface Shown {
  depth: number
  name: string
  span: Span
}

export interface Read {
  nodes: Shown[]
  tables_read: string[]
  tables_written: string[]
  errors: { code: string; expected: string; span: Span }[]
  issues: { feature: string; span: Span }[]
}

/** A place of the text, and what is to be said about it. */
export interface Told {
  what: string
  message: string
  span: Span
}

export interface Answer {
  version: string
  unsupported: boolean
  statements: Read[]
  written: { engine: Engine; text: string | null; refused: Told[]; warnings: Told[] }[]
  limited: string
}

/** An engine, in its latest version when none is given. */
export interface Target {
  engine: Engine
  version?: string
}

/** Reads a text of an engine, and writes it for others. */
export type Parser = (text: string, from: Target, targets?: Target[]) => Answer

interface Module extends Record<string, WebAssembly.ExportValue> {
  memory: WebAssembly.Memory
  reserve(length: number): number
  answer(): number
  address(): number
}

/**
 * Makes the parser.
 *
 * @param bytes Content of `solast.wasm`.
 */
export async function createParser(bytes: BufferSource): Promise<Parser> {
  const { instance } = await WebAssembly.instantiate(bytes)
  const { memory, reserve, answer, address } = instance.exports as Module
  return (text, from, targets = []) => {
    const whole = (target: Target) => ({ version: '', ...target })
    const question = new TextEncoder().encode(
      JSON.stringify({ ...whole(from), text, targets: targets.map(whole) }),
    )
    // The memory may grow, and move, while the room is made.
    const place = reserve(question.length)
    new Uint8Array(memory.buffer, place, question.length).set(question)
    const length = answer()
    const told = new TextDecoder().decode(new Uint8Array(memory.buffer, address(), length))
    return JSON.parse(told) as Answer
  }
}

const ERRORS: Record<string, string> = {
  unclosed_string: 'This string is not closed.',
  unclosed_name: 'This name is not closed.',
  unclosed_comment: 'This comment is not closed.',
  unknown_character: 'This character does not belong to SQL.',
  expected_expression: 'A value is missing here.',
  expected_name: 'A name is missing here.',
  expected_table: 'A table is missing here.',
  expected_query: 'A query is missing here.',
  expected_type: 'A type is missing here.',
  expected_command: 'A command is missing here.',
  expected_end: 'The statement was over before this.',
  unknown_statement: 'No statement of this engine starts so.',
  too_deep: 'This is nested too deep.',
}

/** An error in words: the parser gives a code, and each application its own words. */
export const errorText = ({ code, expected }: Read['errors'][number]) =>
  ERRORS[code] ?? `${expected} is missing here.`
