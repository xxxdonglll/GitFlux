// DSH uses native realpath to normalize module paths. Some AppContainer
// profiles cannot query volume names. Resolve only the private staged tree
// in that case, requiring every component to exist and rejecting links.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
const root = path.dirname(fileURLToPath(import.meta.url))
const real = fs.realpathSync.native
fs.realpathSync.native = function (value, options) {
  try {
    return real(value, options)
  } catch (error) {
    if (error.code !== 'EPERM' || typeof value !== 'string' || options) throw error
    const relative = path.relative(root, path.resolve(value))
    if (path.isAbsolute(relative) || relative.startsWith('..') || relative.includes(':')) throw error
    let current = root
    for (const name of relative.split(path.sep)) {
      current = path.join(current, name)
      if (fs.lstatSync(current).isSymbolicLink()) throw error
    }
    return current
  }
}
const { runCli } = await import('./dsh/lib/bin.js')
await runCli()
