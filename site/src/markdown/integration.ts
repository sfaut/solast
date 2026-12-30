/**
 * What the site gives to a language model, written at the end of the build: each page of the manual
 * in Markdown, beside its address (`tree.md` for `tree/`), the guide, and `llms.txt`, which lists them
 * (https://llmstxt.org).
 */

import { copyFileSync, readFileSync, writeFileSync } from 'node:fs'

import type { AstroIntegration } from 'astro'

import { toMarkdown } from './page.ts'

/** A part of the menu: its name, and its pages. */
export interface Part {
  label: string
  items: string[]
}

/** The playground is used, not read: it stays a page. */
export const NOT_READ = ['playground']

/**
 * Writes the pages in Markdown and `llms.txt`.
 *
 * @param parts Menu of the manual.
 * @param home Address of the site, with its last slash.
 */
export const markdown = (parts: Part[], home: string): AstroIntegration => ({
  name: 'markdown',
  hooks: {
    'astro:build:done': ({ dir, logger, pages }) => {
      const names = parts.flatMap(({ items }) => items).filter((name) => !NOT_READ.includes(name))
      const built = pages.map(({ pathname }) => pathname.replace(/\/$/, ''))
      const forgotten = built.filter(
        (name) =>
          name !== '' && name !== '404' && !names.includes(name) && !NOT_READ.includes(name),
      )
      if (forgotten.length > 0) throw new Error(`Pages out of the menu: ${forgotten.join(', ')}`)

      const base = new URL(home).pathname
      const link = (href: string) => {
        if (!href.startsWith(base)) return href
        const [path = '', hash] = href.slice(base.length).split('#')
        const name = path.replace(/\/$/, '')
        const isWritten = names.includes(name)
        if (!isWritten && name !== '' && !NOT_READ.includes(name))
          throw new Error(`A link to a page that does not exist: ${href}`)
        return `${home}${isWritten ? `${name}.md` : path}${hash === undefined ? '' : `#${hash}`}`
      }
      copyFileSync('../docs/GUIDE.md', new URL('guide.md', dir))
      const told = new Map<string, string>()
      for (const name of names) {
        const page = toMarkdown(readFileSync(new URL(`${name}/index.html`, dir), 'utf8'), link)
        writeFileSync(new URL(`${name}.md`, dir), page.text)
        told.set(name, `- [${page.title}](${home}${name}.md): ${page.description}`)
      }
      writeFileSync(new URL('llms.txt', dir), index(parts, told, home))
      logger.info(`${names.length} pages in Markdown, and llms.txt`)
    },
  },
})

/**
 * The text of `llms.txt`.
 *
 * @param parts Menu of the manual.
 * @param told Line of each page.
 * @param home Address of the site.
 */
const index = (parts: Part[], told: Map<string, string>, home: string) =>
  `# Solast

> A SQL parser in Rust for MySQL, MariaDB, PostgreSQL, SQLite, DuckDB and ClickHouse, version by version. It gives the tree of every statement, the tables read and written, the errors with their positions, changes a query without touching the rest of its text, and writes it for another engine.

\`\`\`rust
use solast::{Dialect, Engine, Script};

let script = Script::new("SELECT title FROM book", Dialect::latest(Engine::Postgresql));
for statement in script.statements() {
    println!("{:#?}", statement.tree);
}
\`\`\`

Start with the [guide](${home}guide.md): which call for which need, and what goes wrong easily.

${parts
  .map(({ label, items }) => {
    const lines = items.flatMap((name) => told.get(name) ?? [])
    return `## ${label}\n\n${lines.join('\n')}\n`
  })
  .join('\n')}
## Optional

- [Playground](${home}playground/): to read a text in a browser.
- [Source code](https://github.com/sfaut/solast)
- [Changes of each version](https://github.com/sfaut/solast/blob/master/docs/CHANGELOG.md)
`
