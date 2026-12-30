import { readFile } from 'node:fs/promises'

const file = 'target/wasm32-unknown-unknown/release/examples/wasm.wasm'
const { instance } = await WebAssembly.instantiate(await readFile(file))
const { memory, reserve, translate, address } = instance.exports

function toPostgresql(query) {
  const bytes = new TextEncoder().encode(query)
  const start = reserve(bytes.length)
  new Uint8Array(memory.buffer, start, bytes.length).set(bytes)
  const length = translate()
  return new TextDecoder().decode(new Uint8Array(memory.buffer, address(), length))
}

console.log(toPostgresql('SELECT `title` FROM book LIMIT 5, 10'))
