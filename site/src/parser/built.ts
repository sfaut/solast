/** The parser, for the pages that are written when the site is built. */

import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

import { createParser, type Engine, ENGINES } from './parser.ts'

export const read = await createParser(readFileSync(resolve('public/solast.wasm')))

/** The text for the five other engines. */
export const writtenElsewhere = (text: string, engine: Engine) =>
  read(
    text,
    { engine },
    (Object.keys(ENGINES) as Engine[])
      .filter((other) => other !== engine)
      .map((other) => ({ engine: other })),
  ).written
