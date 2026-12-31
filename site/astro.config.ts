import starlight from '@astrojs/starlight'
import { defineConfig } from 'astro/config'

import { code } from './src/code.ts'
import { markdown, type Part } from './src/markdown/integration.ts'

const SITE = 'https://sfaut.github.io'
const BASE = '/solast'

/** The menu of the manual, in its order. */
const PARTS: Part[] = [
  { label: 'Start', items: ['introduction', 'quick-start', 'playground'] },
  { label: 'Read', items: ['statements', 'tree', 'tables', 'errors', 'versions'] },
  { label: 'Write', items: ['edit', 'translate', 'functions'] },
  { label: 'Go further', items: ['webassembly', 'limits'] },
]

// The site of Solast, static, served by GitHub Pages under the name of the repository. What it
// shows of a tree is given by the sources of the package, compiled to WebAssembly.
export default defineConfig({
  site: SITE,
  base: BASE,
  integrations: [
    starlight({
      title: 'Solast',
      description: 'A SQL parser for six engines, version by version, in Rust.',
      favicon: '/favicon.svg',
      customCss: [
        '@fontsource-variable/mona-sans/standard.css',
        '@fontsource-variable/geist-mono/index.css',
        './src/styles/theme.css',
        './src/styles/manual.css',
      ],
      components: {
        Pagination: './src/components/Pagination.astro',
        SiteTitle: './src/components/SiteTitle.astro',
        ThemeSelect: './src/components/ThemeSelect.astro',
      },
      expressiveCode: code,
      social: [{ icon: 'github', label: 'Source code', href: 'https://github.com/sfaut/solast' }],
      sidebar: PARTS,
      routeMiddleware: './src/markdown/head.ts',
    }),
    markdown(PARTS, `${SITE}${BASE}/`),
  ],
})
