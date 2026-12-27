// node svg-compare.cjs <addon A> <addon B> <folder>: renders every SVG with both, each folder part in its own process
const fs = require('fs'), path = require('path')
const [, , a, b, dir, mode, from, to] = process.argv
const files = fs.readdirSync(dir, { recursive: true }).filter((f) => f.endsWith('.svg')).sort()
if (mode === 'worker') {
  const { Transformer } = require(path.resolve(a))
  const hash = (x) => require('crypto').createHash('sha1').update(x).digest('hex').slice(0, 12)
  for (const f of files.slice(+from, +to)) {
    fs.writeSync(1, f + '\t')
    let r
    try {
      const t = Transformer.fromSvg(fs.readFileSync(path.join(dir, f)))
      const m = t.metadataSync()
      if (m.width * m.height > 4e6) r = `skip ${m.width}x${m.height}`
      else r = `${m.width}x${m.height} ${hash(t.rawPixelsSync())}`
    } catch (e) { r = 'ERR ' + e.message.split('\n')[0].slice(0, 80) }
    fs.writeSync(1, r + '\n')
  }
} else {
  const { spawn } = require('child_process')
  const PART = 60, jobs = []
  const results = [a, b].map(() => ({ out: new Map(), crashes: [] }))
  for (let i = 0; i < files.length; i += PART) [a, b].forEach((addon, n) => jobs.push([addon, n, i, Math.min(i + PART, files.length)]))
  const part = ([addon, n, i, end]) => new Promise((done) => {
    const p = spawn(process.execPath, [__filename, addon, '-', dir, 'worker', i, end])
    let out = '', err = ''
    const timer = setTimeout(() => p.kill('SIGKILL'), 180000)
    p.stdout.on('data', (d) => (out += d)); p.stderr.on('data', (d) => (err += d))
    p.on('close', (code, signal) => {
      clearTimeout(timer)
      const lines = out.split('\n').filter(Boolean)
      for (const l of lines) { const [f, r] = l.split('\t'); results[n].out.set(f, r || `CRASH ${signal || code}`) }
      if (code !== 0) { results[n].crashes.push(`${lines.at(-1)} ${signal || code} ${err.trim().split('\n').pop() || ''}`); const next = i + Math.max(lines.length, 1); if (next < end) jobs.push([addon, n, next, end]) }
      done()
    })
  })
  ;(async () => {
  await Promise.all(Array.from({ length: +(process.env.JOBS || 3) }, async () => { while (jobs.length) await part(jobs.shift()) }))
  const [A, B] = results
  let same = 0, diff = [], err = 0
  for (const f of files) { const x = A.out.get(f), y = B.out.get(f); if (x === y) { same++; if (/^ERR/.test(x)) err++ } else diff.push(`${f}\n    A ${x}\n    B ${y}`) }
  console.log(`${process.platform}-${process.arch} node ${process.version}: ${files.length} SVGs, same ${same} (of these ${err} rejected by both), different ${diff.length}, crashes A ${A.crashes.length} B ${B.crashes.length}`)
  for (const c of A.crashes) console.log('CRASH A', c)
  for (const c of B.crashes) console.log('CRASH B', c)
  console.log(diff.slice(0, 40).join('\n'))
  process.exit(diff.length || A.crashes.length || B.crashes.length ? 1 : 0)
  })()
}
