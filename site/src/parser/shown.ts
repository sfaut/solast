/**
 * What a page shows of a text that is read: the same HTML when the site is built and when the
 * reader types.
 */

import { type Answer, errorText, type Span, type Told } from './parser.ts'

const ENTITIES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }

const escape = (text: string) => text.replace(/[&<>"]/g, (sign) => ENTITIES[sign]!)

/** Signs of a line of the tree. */
const ROOM = 40

/** Text of a node on one line, cut where its room ends. */
function excerpt(text: string, { start, end }: Span, room: number): string {
  const line = text.slice(start, end).replace(/\s+/g, ' ')
  return line.length > room ? `${line.slice(0, room - 1).trimEnd()}…` : line
}

/** The tree: a line per node, which knows its place in the text. */
export const treeHtml = ({ statements }: Answer, text: string) =>
  statements
    .flatMap(({ nodes }) => nodes)
    .map(({ depth, name, span }) => {
      const [family = '', kind = ''] = name.split('::')
      const room = ROOM - kind.length - 2 * depth
      const place = `data-start="${span.start}" data-end="${span.end}"`
      return `<li style="--depth:${depth}"><button type="button" class="${family.toLowerCase()}" ${place}><b>${kind}</b> <code>${escape(excerpt(text, span, Math.max(room, 12)))}</code></button></li>`
    })
    .join('')

/** Tables read and written, errors, and what the version does not have. */
export function findingsHtml({ statements, version, unsupported }: Answer, text: string): string {
  const lines: string[] = []
  const tables = (title: string, names: string[]) => {
    const each = [...new Set(names)].map((name) => `<code>${escape(name)}</code>`).join(', ')
    lines.push(`<dt>${title}</dt><dd>${each || 'None'}</dd>`)
  }
  tables(
    'Tables read',
    statements.flatMap(({ tables_read }) => tables_read),
  )
  tables(
    'Tables written',
    statements.flatMap(({ tables_written }) => tables_written),
  )
  const told = (title: string, all: string[]) => {
    const each = all.map((one) => `<span>${one}</span>`).join('')
    lines.push(`<dt>${title}</dt><dd class="${each && 'wrong'}">${each || 'None'}</dd>`)
  }
  told(
    'Errors',
    statements.flatMap(({ errors }) =>
      errors.map((error) => {
        const line = text.slice(0, error.span.start).split('\n').length
        return `Line ${line}: ${escape(errorText(error))}`
      }),
    ),
  )
  const issues = statements.flatMap(({ issues }) =>
    issues.map(({ feature }) => `${version} does not have <code>${escape(feature)}</code>.`),
  )
  if (unsupported)
    issues.unshift(`It is out of those supported: the rules of ${version} are applied.`)
  if (issues.length > 0) told('Version', issues)
  return lines.join('')
}

/** The text for the engine chosen, or the forms that it does not have: each one knows its place. */
export function writtenHtml({ written, statements }: Answer): string {
  if (statements.some(({ errors }) => errors.length > 0))
    return '<p>The text has errors: they are to be corrected first.</p>'
  const [{ text, refused, warnings }] = written as [Answer['written'][number]]
  const list = (all: Told[], shown: (one: Told) => string) => {
    const each = all.map(
      (one) =>
        `<li><button type="button" data-start="${one.span.start}" data-end="${one.span.end}">${shown(one)}</button></li>`,
    )
    return `<ul>${each.join('')}</ul>`
  }
  if (text === null) {
    const forms = list(refused, ({ what }) => `<code>${escape(what)}</code>`)
    return `<p>This engine has no equal for:</p>${forms}`
  }
  const told = list(warnings, ({ message }) => escape(message))
  return `<pre>${escape(text)}</pre>${warnings.length > 0 ? `<p>To be checked:</p>${told}` : ''}`
}
