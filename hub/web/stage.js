'use strict'
// What the hub shares, in the words of this page: cameras have letters, takes have a shot and a number.
const $ = id => document.getElementById(id), desk = $('desk')
const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]))
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`
const pad = (n, k = 2) => String(n).padStart(k, '0')
const seconds = () => performance.now() / 1000

const Stage = { name: '', program: '', file: '', host: false, can: [], shot: '1A', n: 1, titles: {}, cams: [], devices: [], asks: null, rec: null, room: {},
  /** The take that the DCC plays now. */
  get play() { return Link.doc && kept.get(Link.doc.timeline.take) || null } }
let takes = [] // in the order they were shot

// ---------- cameras ----------
const strangers = new Map // cameras of takes that are not on the stage now
const letter = i => String.fromCharCode(65 + i % 26)
function letterOf(sub) {
  if (!sub) return ''
  const c = Stage.cams.find(c => c.sub === sub)
  if (c) return c.id
  if (!strangers.has(sub)) strangers.set(sub, strangers.size)
  return letter(Stage.cams.length + strangers.get(sub))
}
const camOf = id => Stage.cams.find(c => c.id === id)
/** Most stages have cameras of one shape. Lists of pictures follow the first. */
const wide = () => Stage.cams[0] ? Stage.cams[0].asp : 16 / 9

// ---------- time ----------
const DAY = 86400
/** Seconds since midnight, as on the clock of the stage. */
const tod = () => Link.doc ? ((Link.doc.clock + Link.now()) / 1e6 % DAY + DAY) % DAY : 0
const timecode = (s, fps = 24) => `${pad(Math.floor(s / 3600) % 24)}:${pad(Math.floor(s / 60) % 60)}:${pad(Math.floor(s) % 60)}:${pad(Math.floor(s % 1 * fps))}`
const midnight = d => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
const daysAgo = s => Math.round((midnight(new Date()) - midnight(new Date(s * 1000))) / 864e5)
const dayName = (n, t) => n <= 0 ? 'Today' : n === 1 ? 'Yesterday' : new Date(t.created * 1000).toLocaleDateString('en', { weekday: 'long', day: 'numeric', month: 'long' })
/** How long the running take is. */
const rolled = () => Stage.rec == null ? 0 : Math.max(0, (Link.now() - Stage.rec) / 1e6)
const recording = () => Stage.rec != null

// ---------- devices ----------
const holderOf = cam => Stage.devices.find(d => d.moves === cam)
const ailing = d => d.online && d.weak != null
const moving = () => Stage.devices.some(d => d.moves)
const taking = () => Stage.cams.filter(c => holderOf(c.id)).map(c => c.id).join('')
/** The time of day at a moment of the hub's clock. */
const clockAt = us => ((Link.doc.clock + us) / 1e6 % DAY + DAY) % DAY
const dcc = () => Stage.program.split(' ')[0] || 'DCC'
const can = what => Stage.host && Stage.can.includes(what)

function readStage() {
  const d = Link.doc, k = Link.desk || {}
  // Handles count up in the order the DCC lists its cameras. The app gives letters the same way.
  Stage.cams = Object.entries(d.subjects).filter(([, s]) => s.kind === 'camera').sort((a, b) => a[1].handle - b[1].handle)
    .map(([sub, s], i) => ({ id: letter(i), sub, name: s.name, asp: s.aspect > 0 ? s.aspect : 16 / 9 }))
  Stage.name = d.name
  Stage.host = !!d.host && d.host.online
  Stage.program = d.host ? d.host.app : ''
  Stage.file = d.host ? d.host.file : ''
  Stage.can = d.host ? d.host.can : []
  Stage.shot = d.slate.scene + d.slate.shot
  Stage.n = d.slate.take
  Stage.titles = d.titles
  Stage.rec = d.timeline.state === 'recording' ? d.timeline.at : null
  Stage.room = d.room
  const moves = {}
  for (const [sub, r] of Object.entries(d.rigs)) if (r.operator) moves[r.operator] = sub
  const all = { ...k.devices }
  for (const [id, c] of Object.entries(d.clients)) if (c.role === 'device') all[id] = { ...all[id], name: c.name, app: c.app, online: c.online }
  Stage.devices = Object.entries(all).map(([id, v]) => {
    const sub = moves[id], cam = Stage.cams.find(c => c.sub === sub), [rtt, loss, fps] = v.signal || []
    return { id, name: v.name, app: v.app || '', online: !!v.online && id in d.clients, moves: cam ? cam.id : '', thing: sub && !cam ? d.subjects[sub].name : '',
      watches: Stage.cams.some(c => c.sub === v.watch) ? letterOf(v.watch) : '', rtt, loss, fps, weak: v.weak ?? null, small: !!v.small, paired: !!v.paired }
  }).sort((a, b) => !a.online - !b.online || !a.moves - !b.moves || (a.moves || a.name).localeCompare(b.moves || b.name))
  const [ask] = Object.entries(k.asks || {})
  Stage.asks = ask ? { id: ask[0], name: ask[1] } : null
}

// ---------- takes ----------
const kept = new Map // one object per take for as long as the page is open, so everything can hold on to it
const WHY = { link: 'lost its link', motion: 'dropped out', tracking: 'lost its tracking' }
function readTakes() {
  takes = Object.entries(Link.doc.takes).map(([id, v]) => {
    const t = kept.get(id) || { id, note: '' }, had = t.films
    kept.set(id, t)
    const letters = Object.fromEntries(v.cameras.map(c => [c, letterOf(c)])), subs = [...v.cameras].sort((a, b) => letters[a] < letters[b] ? -1 : 1), s = v.frames / v.fps
    Object.assign(t, { shot: v.scene + v.shot, n: v.number, name: v.name, fps: v.fps, start: v.start, frames: v.frames, s, tc: v.tc, star: v.rating > 0, sent: v.sent,
      created: v.created, day: daysAgo(v.created), films: v.films, subs, cams: subs.map(letterOf).join(''), mm: v.focal, stop: v.fstop })
    if (!t.typing) t.note = v.note
    if (had && had.length !== v.films.length) Films.forget(t)
    trouble(t, v)
    return t
  }).sort((a, b) => a.created - b.created || a.tc - b.tc || a.n - b.n)
}
/** What went wrong during a take: the places, and the same in words. */
function trouble(t, v) {
  t.holes = v.holes.map(h => ({ s: h.frame / v.fps, why: h.why, who: h.who, cam: letterOf(h.subject) }))
  t.cut = false; t.bad = ''; t.said = ''
  const [h] = t.holes, m = /^(.*) at (\d+)$/.exec(v.flag)
  if (h) {
    const worst = t.holes.find(o => o.why === 'link') || h, times = t.holes.length
    t.cut = worst.why === 'link'
    t.at = v.start + Math.round(worst.s * v.fps)
    t.badCam = worst.cam
    t.said = t.cut ? 'link lost' : worst.why === 'tracking' ? 'tracking lost' : plural(times, 'gap')
    t.bad = `${worst.who}, camera ${worst.cam}, ${WHY[worst.why]}${times > 1 ? ` ${times} times, first at ${v.start + v.holes[0].frame}` : ` at ${t.at}`}`
  } else if (v.flag) { // takes from before every place was noted
    t.cut = /link/i.test(v.flag)
    t.at = m ? +m[2] : null
    t.badCam = ''
    t.said = (m ? m[1] : v.flag).toLowerCase()
    t.bad = v.flag
    if (m) t.holes = [{ s: (m[2] - v.start) / v.fps, why: t.cut ? 'link' : 'motion', who: '', cam: '' }]
  }
}
const inShot = shot => takes.filter(t => t.shot === shot).sort((a, b) => a.n - b.n)
const longest = shot => Math.max(6, ...inShot(shot).map(t => t.s))
const subOf = (t, cam) => t.subs[t.cams.indexOf(cam)] || t.subs[0]
const filmed = t => t.films.length > 0
const called = t => `${t.shot} take ${t.n}`

/** What the lens of a camera did at a second of the take. Comes from the hub the first time somebody asks. */
function lensAt(t, cam, s) {
  if (t.lens === undefined) {
    t.lens = null
    Link.call('take.get', { take: t.id }).then(f => { t.lens = Object.fromEntries(Object.entries(f.subjects).map(([k, v]) => [k, v.channels])) }, () => { t.lens = undefined })
  }
  const c = t.lens && t.lens[subOf(t, cam)] || {}, at = l => l && l[clamp(Math.floor(s * t.fps + .01), 0, l.length - 1)]
  return { at: at(c.focus), mm: at(c.focal), stop: at(c.fstop) }
}
function lensNow(cam) {
  const c = camOf(cam), s = c && Link.doc.subjects[c.sub], v = n => s && s.channels[n] ? s.channels[n].value : undefined
  return { at: s && s.focus.mode === 'off' ? Infinity : v('focus'), mm: v('focal'), stop: v('fstop') }
}
const metres = v => v === Infinity ? 'All' : v < 10 ? v.toFixed(2) : v.toFixed(1)
const fstop = v => v < 10 ? +v.toFixed(1) : Math.round(v)
