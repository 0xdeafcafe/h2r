// Read-only localhost viewer for user-supplied Studio documents. No directory
// listing, arbitrary paths, persistent mesh cache or connection to a game process.
import { join, resolve } from 'node:path'
import { lstat } from 'node:fs/promises'
import { parts } from './layout.mjs'

const [page, ...roots] = process.argv.slice(2)
if (!page || !roots.length)
  throw Error('Usage: bun serve.mjs Incursion.html <Studio document directory> ...')
const html = Bun.file(page)
if (!(await html.exists())) throw Error('Build the page first.')
const documents = new Map()
for (const part of parts) {
  for (const root of roots) {
    for (const dir of [join(resolve(root), part.map), resolve(root)]) {
      const path = join(dir, part.target + '.json')
      const info = await lstat(path).catch(() => null)
      if (!info?.isFile() || info.size > 64e6) continue
      documents.set(part.key, Bun.file(path))
      break
    }
    if (documents.has(part.key)) break
  }
}
if (!documents.size) throw Error('No matching Studio documents found.')
const prefix = '/' + crypto.randomUUID() + '/'
const headers = {
  'Cache-Control': 'no-store',
  'Cross-Origin-Resource-Policy': 'same-origin',
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'X-Frame-Options': 'DENY',
}
const server = Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  fetch(req) {
    const u = new URL(req.url)
    if (
      req.method !== 'GET' ||
      req.headers.get('host') !== server.hostname + ':' + server.port ||
      !u.pathname.startsWith(prefix)
    )
      return new Response(null, { status: 404 })
    const key = u.pathname.slice(prefix.length)
    if (!key)
      return new Response(Bun.file(page), {
        headers: { ...headers, 'Content-Type': 'text/html; charset=utf-8' },
      })
    if (key === 'available') return Response.json([...documents.keys()], { headers })
    const doc = documents.get(key)
    if (!doc) return new Response(null, { status: 404 })
    return new Response(doc, { headers: { ...headers, 'Content-Type': 'application/json' } })
  },
})
console.log('Viewing ' + documents.size + ' Studio documents')
console.log('http://' + server.hostname + ':' + server.port + prefix)
