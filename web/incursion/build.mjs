// Bundle a local, offline file. No Studio socket, web server or remote fonts required.
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
const dir = import.meta.dir
const result = await Bun.build({
  entrypoints: [join(dir, 'app.mjs')],
  format: 'iife',
  target: 'browser',
  minify: true,
})
if (!result.success) throw new AggregateError(result.logs, 'Facility lab bundle failed')
const bundle = await result.outputs[0].text()
const font = await readFile(join(dir, '../src/halo2/fonts/ChakraPetch-Bold.woff2'))
const css = (await readFile(join(dir, 'style.css'), 'utf8')).replace('FONT', font.toString('base64'))
const html = await readFile(join(dir, 'index.html'), 'utf8')
const licenses = await Promise.all([
  readFile(join(dir, '../public/halo2/licenses/chakra-petch.txt'), 'utf8'),
  readFile(new URL('../LICENSE', import.meta.resolve('three')), 'utf8'),
])
const file = process.argv[2] || join(process.env.TMPDIR || dir, 'Incursion.html')
await writeFile(
  file,
  html
    .replace('</body>', () => '<!--\n' + licenses.join('\n') + '\n-->\n</body>')
    .replace('/*STYLE*/', () => css)
    .replace('/*BUNDLE*/', () => bundle.replaceAll('</script', '<\\/script')),
)
console.log(file)
