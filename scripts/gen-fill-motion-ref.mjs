// regenerates src/ui/name_art/fill_motion_ref.json: the site's own compiler (client/utils/paint-spec.js,
// compilePaintCss) on each stepped fill below, its moving box's keyframes played in chromium with the
// compiled period and steps(n), paused just either side of every jump and mid-hold, the transform read
// back as a fraction of the box's travel (spin: of a turn). the desktop is checked against these numbers
//   HS_SITE_DIR=~/projects/heatsync node scripts/gen-fill-motion-ref.mjs
import { createRequire } from 'node:module'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
const site = (process.env.HS_SITE_DIR || path.join(os.homedir(), 'projects/heatsync')).replace(/^~/, os.homedir())
// the site's radial / conic flow in the negative sense wrote `translateX(-var(--nw))`, invalid css that never
// moved. its fix is `calc(-1 * var(--nw))`; until it lands this works from a scratch copy of the site's client
// code with that one line applied, so the numbers are what the fixed site draws (a landed fix needs no patch)
const copy = fs.mkdtempSync(path.join(os.tmpdir(), 'hs-site-'))
for (const d of ['utils', 'chat']) fs.cpSync(path.join(site, 'client', d), path.join(copy, 'client', d), { recursive: true })
const specFile = path.join(copy, 'client/utils/paint-spec.js')
const OLD = "`${axis}(${b.dir > 0 ? '' : '-'}${T})`"
const src = fs.readFileSync(specFile, 'utf8')
const patched = src.includes(OLD)
if (patched) fs.writeFileSync(specFile, src.replace(OLD, "b.dir > 0 ? `${axis}(${T})` : `${axis}(calc(-1 * ${T}))`"))
const { compilePaintCss } = await import(pathToFileURL(specFile).href)
const { chromium } = createRequire(path.join(site, '/'))('playwright-core')
const outFile = path.join(path.dirname(fileURLToPath(import.meta.url)), '../src/ui/name_art/fill_motion_ref.json')

const st = [{ color: '#ff0000', pos: 0 }, { color: '#0000ff', pos: 100 }]
const L = (o) => ({ stops: st, ...o })
const cases = [
  ['linear px tile, wrap, 4 steps', 90, L({ kind: 'linear', repeat: true, tile: { unit: 'px', size: 20 }, motion: { type: 'flow', speed: 1, steps: 4 } })],
  ['linear one-name tile, wrap, 8 steps: the 3 a second cap slows 2.5s to 2.667s', 90, L({ kind: 'linear', motion: { type: 'flow', speed: 1, steps: 8 } })],
  ['linear px tile, reverse, 5 steps, speed 1.5', 90, L({ kind: 'linear', repeat: true, tile: { unit: 'px', size: 20 }, motion: { type: 'flow', speed: 1.5, reverse: true, steps: 5 } })],
  ['linear name tile 2, bounce, 3 steps, speed 3: the cap (6 jumps) holds the pass to 2s', 90, L({ kind: 'linear', repeat: true, tile: { unit: 'name', size: 2 }, motion: { type: 'flow', speed: 3, loop: 'bounce', steps: 3 } })],
  ['linear px tile at 30deg, bounce + reverse, 4 steps', 30, L({ kind: 'linear', repeat: true, tile: { unit: 'px', size: 24 }, motion: { type: 'flow', speed: 1, loop: 'bounce', reverse: true, steps: 4 } })],
  ['conic spin, 6 steps', 90, L({ kind: 'conic', motion: { type: 'spin', speed: 1, steps: 6 } })],
  ['radial spin reverse bounce, 3 steps, speed 2', 90, L({ kind: 'radial', shape: 'circle', motion: { type: 'spin', speed: 2, reverse: true, loop: 'bounce', steps: 3 } })],
  ['radial flow (axis) at 90deg, the negative sense, wrap, 4 steps', 90, L({ kind: 'radial', motion: { type: 'flow', speed: 1, steps: 4 } })],
  ['conic flow (axis) at 180deg, the negative sense, bounce, 3 steps', 180, L({ kind: 'conic', motion: { type: 'flow', speed: 1, loop: 'bounce', steps: 3 } })],
  ['radial flow (axis) at 270deg, wrap, 4 steps', 270, L({ kind: 'radial', motion: { type: 'flow', speed: 1, steps: 4 } })],
  ['conic flow (axis) at 0deg, bounce, 2 steps', 0, L({ kind: 'conic', motion: { type: 'flow', speed: 1, loop: 'bounce', steps: 2 } })],
  ['radial px dots flow, wrap, 32 steps: the cap (32 jumps) holds the pass to 10.667s', 90, L({ kind: 'radial', repeat: true, tile: { unit: 'px', size: 32 }, motion: { type: 'flow', speed: 3, steps: 32 } })],
]
const cs = []
for (const [name, angle, layer] of cases) {
  const fill = { angle, layers: [layer] }
  const css = compilePaintCss({ fill }, '.t', {})
  const kf = css.match(/@keyframes (hsq_\w+_fl0)\{/)
  const an = css.match(/animation:(hsq_\w+_fl0) ([\d.]+)s steps\((\d+)\) infinite/)
  if (!kf || !an) { console.error('no stepped box for', name, css.slice(0, 200)); process.exit(1) }
  let i = css.indexOf(kf[0]), d = 0, j = i
  for (; j < css.length; j++) { if (css[j] === '{') d++; else if (css[j] === '}' && --d === 0) break }
  cs.push({ name, fill, kind: layer.kind, spin: layer.motion.type === 'spin', bounce: layer.motion.loop === 'bounce', reverse: !!layer.motion.reverse, anim: an[1], period: +an[2], steps: +an[3], keyframes: css.slice(i, j + 1) })
}

const b = await chromium.launch({ args: ['--no-sandbox'] })
const pg = await b.newPage()
const out = []
for (const c of cs) {
  const jumps = c.bounce ? c.steps * 2 : c.steps
  // sample just either side of every jump, and the middle of every hold
  const ph = new Set()
  for (let k = 0; k <= jumps; k++) {
    const p = k / jumps
    for (const d of [-0.004, 0.004]) if (p + d > 0 && p + d < 1) ph.add(+(p + d).toFixed(5))
    if (k < jumps) ph.add(+((k + 0.5) / jumps).toFixed(5))
  }
  ph.add(0)
  const phases = [...ph].sort((x, y) => x - y)
  await pg.setContent(`<style>:root{--nw:100px;--nh:20px;--gx:0px}${c.keyframes}
    .x{position:absolute;animation:${c.anim} ${c.period}s steps(${c.steps}) infinite paused;animation-delay:0s;transform-origin:0 0}
    .p{position:absolute;animation:${c.anim} ${c.period}s linear 1 both paused;animation-delay:0s;transform-origin:0 0}</style><div class=x></div><div class=p></div>`)
  const r = await pg.evaluate(({ phases, period, bounce, spin }) => {
    const m = (el) => { const t = getComputedStyle(el).transform; const v = t === 'none' ? [1, 0, 0, 1, 0, 0] : t.slice(7, -1).split(',').map(Number); return v }
    const [ax, px] = document.getAnimations()
    const at = (an, ms) => { an.pause(); an.currentTime = ms; return m(an.effect.target) }
    const a = at(px, 0)
    const z = at(px, bounce ? period * 500 : period * 1000)
    return { a, z, rows: phases.map(p => ({ p, m: at(ax, p * period * 1000) })) }
  }, { phases, period: c.period, bounce: c.bounce, spin: c.spin })
  // from = rest, to = far end; a reverse layer plays them the other way round
  const from = c.reverse ? r.z : r.a
  const to = c.reverse ? r.a : r.z
  const rows = r.rows.map(({ p, m }) => {
    let mv
    if (c.spin) {
      const ang = (x) => ((Math.atan2(x[1], x[0]) * 180 / Math.PI) % 360 + 360) % 360
      mv = ((ang(m) - ang(from)) / 360 % 1 + 1) % 1
    } else {
      const dx = to[4] - from[4], dy = to[5] - from[5]
      mv = ((m[4] - from[4]) * dx + (m[5] - from[5]) * dy) / (dx * dx + dy * dy)
    }
    return { p, mv: Math.round(mv * 1e5) / 1e5 }
  })
  out.push({ name: c.name, fill: c.fill, spin: c.spin, period: c.period, steps: c.steps, bounce: c.bounce, rows })
}
await b.close()
fs.writeFileSync(outFile, JSON.stringify({
  made: `site compilePaintCss + chromium, see scripts/gen-fill-motion-ref.mjs; negative-sense axis flows from a scratch copy with the site's calc(-1 * var()) fix applied: ${patched}`,
  cases: out,
}))
fs.rmSync(copy, { recursive: true, force: true })
for (const o of out) console.log(o.period, o.steps, o.name, '\n ', o.rows.filter((_, i) => i % 3 == 0).slice(0, 8).map(r => `${r.p}:${r.mv}`).join(' '))
