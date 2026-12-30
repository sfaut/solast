/**
 * A page of the manual in Markdown, for a language model: made from the page built, so that the
 * tables and the codes that the components draw are there too.
 */

import type { Element, Nodes, Root } from 'hast'
import type { Code, Paragraph } from 'mdast'
import rehypeParse from 'rehype-parse'
import rehypeRemark, { type Options } from 'rehype-remark'
import remarkGfm from 'remark-gfm'
import remarkStringify from 'remark-stringify'
import { unified } from 'unified'

export interface MarkdownPage {
  title: string
  description: string
  text: string
}

/** What a reader of Markdown has no use for. */
const LEFT = ['button', 'link', 'script', 'style', 'svg']
const LEFT_CLASSES = ['sl-anchor-link']

/**
 * Turns a page into Markdown.
 *
 * @param html Page built by Starlight.
 * @param link Address of a link of the page, from the one it has.
 */
export function toMarkdown(html: string, link: (href: string) => string): MarkdownPage {
  const page = unified().use(rehypeParse).parse(html)
  const elements = all(page)
  const content = elements.find((one) => has(one, 'sl-markdown-content'))
  const title = elements.find(({ properties }) => properties.id === '_top')
  const description = elements.find(({ properties }) => properties.name === 'description')
  if (!content || !title || !description) throw new Error('A page without its title or its content')

  const labels = new Map(
    elements
      .filter(({ properties }) => properties.role === 'tab')
      .map((tab) => [String(tab.properties.id), textOf(tab).trim()]),
  )
  const told = {
    title: textOf(title).trim(),
    description: String(description.properties.content),
  }
  const codes = all(content).filter((one) => one.tagName === 'pre' || has(one, 'terminal')).length
  prepare(content, link)

  const processor = unified()
    .use(rehypeRemark, { handlers: handlers(labels) })
    .use(remarkGfm, { tablePipeAlign: false })
    .use(remarkStringify, { bullet: '-', fences: true, rule: '-' })
  const root: Root = { type: 'root', children: [content] }
  const body = processor.stringify(processor.runSync(root)).trim()

  const written = (body.match(/^```\w/gm) ?? []).length
  if (written !== codes) throw new Error(`${told.title}: ${written} codes written, of ${codes}`)
  // A page often opens with its description.
  const opening = body.startsWith(told.description) ? '' : `${told.description}\n\n`
  return { ...told, text: `# ${told.title}\n\n${opening}${body}\n` }
}

/**
 * Takes away what is not to be read, and gives the links their address.
 *
 * @param node Part of the page.
 * @param link Address of a link.
 */
function prepare(node: Element, link: (href: string) => string) {
  if (typeof node.properties.href === 'string') node.properties.href = link(node.properties.href)
  node.children = node.children.filter(
    (child) =>
      child.type !== 'element' ||
      !(LEFT.includes(child.tagName) || LEFT_CLASSES.some((name) => has(child, name))),
  )
  // In a cell, a line of its own becomes the end of the text.
  if (node.tagName === 'td')
    node.children = node.children.flatMap((child) =>
      child.type === 'element' && child.tagName === 'div'
        ? [{ type: 'text' as const, value: ' ' }, ...child.children]
        : [child],
    )
  for (const child of node.children) if (child.type === 'element') prepare(child, link)
}

/**
 * How the components of the manual are written.
 *
 * @param labels Names of the tabs, by their identifier.
 */
const handlers = (labels: Map<string, string>): Options['handlers'] => ({
  figure(state, node) {
    const pre = all(node).find(({ tagName }) => tagName === 'pre')
    if (!pre || !has(node, 'frame')) return state.all(node) as Paragraph[]
    const name = all(node).find((one) => has(one, 'title'))
    const lines = all(pre).filter((one) => has(one, 'ec-line'))
    const code: Code = {
      type: 'code',
      lang: String(pre.properties.dataLanguage),
      value: lines.map((line) => textOf(line).replace(/\n$/, '')).join('\n'),
    }
    if (!name) return code
    const place: Paragraph = {
      type: 'paragraph',
      children: [
        { type: 'inlineCode', value: textOf(name).trim() },
        { type: 'text', value: ':' },
      ],
    }
    return [place, code]
  },
  div(state, node) {
    if (has(node, 'terminal')) {
      const command = all(node).find(({ tagName }) => tagName === 'code')!
      return { type: 'code', lang: 'sh', value: textOf(command) }
    }
    const label = labels.get(String(node.properties.ariaLabelledBy))
    const inside = state.toFlow(state.all(node))
    if (label === undefined) return inside as Paragraph[]
    const heading: Paragraph = {
      type: 'paragraph',
      children: [{ type: 'strong', children: [{ type: 'text', value: label }] }],
    }
    return [heading, ...(inside as Paragraph[])]
  },
})

/**
 * Tells whether an element has a class.
 *
 * @param element Element.
 * @param name Class.
 */
const has = ({ properties }: Element, name: string) =>
  Array.isArray(properties.className) && properties.className.includes(name)

/**
 * Every element inside another one, itself included, in the order of the page.
 *
 * @param node Part of the page.
 */
function all(node: Nodes): Element[] {
  const inside = 'children' in node ? node.children.flatMap((child) => all(child)) : []
  return node.type === 'element' ? [node, ...inside] : inside
}

/**
 * Text of a part of the page, as it is, spaces included.
 *
 * @param node Part of the page.
 */
function textOf(node: Nodes): string {
  if (node.type === 'text') return node.value
  return 'children' in node ? node.children.map((child) => textOf(child)).join('') : ''
}
