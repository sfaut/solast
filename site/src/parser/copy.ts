/** Puts the module compiled by `npm run wasm` where the site serves it. */

import { copyFileSync } from 'node:fs'

copyFileSync('wasm/target/wasm32-unknown-unknown/release/solast_page.wasm', 'public/solast.wasm')
