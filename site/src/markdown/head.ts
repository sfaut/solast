/**
 * Tells, in the head of each page of the manual, where it stands in Markdown.
 */

import { defineRouteMiddleware } from '@astrojs/starlight/route-data'

import { NOT_READ } from './integration.ts'

export const onRequest = defineRouteMiddleware(({ locals }) => {
  const { head, id } = locals.starlightRoute
  if (id === '404' || NOT_READ.includes(id)) return
  const href = `${import.meta.env.BASE_URL.replace(/\/$/, '')}/${id}.md`
  head.push({ tag: 'link', attrs: { rel: 'alternate', type: 'text/markdown', href }, content: '' })
})
