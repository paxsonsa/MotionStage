'use strict'
// Everything a click or a key does. What others have to know about goes to the hub, and comes back as a changed document.

// ---------- telling the hub ----------
let toastEnd = Infinity
/** `undo` is what the button next to the words does. */
let undoing = null
function toast(text, undo = null, icon = 'undo', name = 'Undo') {
  const el = $('toast')
  el.hidden = !text
  toastEnd = text ? seconds() + 7 : Infinity
  undoing = text && icon === 'undo' && undo || undoing
  if (!text) return
  el.innerHTML = `<span></span>${undo ? ib('toast', icon, name) : ''}`
  el.firstChild.textContent = text
  el._do = undo
  el.style.bottom = (S.view === 'day' ? S.picked.size ? 76 : 20 : R.rowH + 14) + 'px'
}
/** Calls the hub, and says so if it did not work. Resolves to null then. */
const tell = (method, p) => Link.call(method, p).catch(e => { toast(e.message); return null })
const edit = (t, p) => tell('take.edit', { take: t.id, ...p })
const names = P => P.length === 1 ? called(P[0]) : plural(P.length, 'take')
const each = async (P, f) => { let n = 0; for (const t of P) if (await f(t)) n++; return n === P.length }

async function star(P) {
  const on = !P.every(t => t.star), was = P.map(t => t.star), back = () => each(P, t => edit(t, { rating: +was[P.indexOf(t)] }))
  if (await each(P, t => edit(t, { rating: +on })) && S.view === 'live' && !S.card) toast(`${called(P[0])} ${on ? 'is circled' : 'is not circled now'}`, back)
  else undoing = back
}
async function send(P) {
  if (!free() || !can('bake')) return
  S.picked.clear()
  if (await each(P, t => tell('host.bake', { take: t.id }))) toast(`${names(P)} ${P.length > 1 ? 'are' : 'is'} keyframes in ${Stage.file || dcc()} now`)
}
async function remove(P) {
  if ((S.view === 'take' || S.view === 'two') && (P.includes(S.take) || P.includes(S.two))) { if (S.from === 'day') { S.view = 'day'; S.from = '' } else live() }
  S.picked.clear()
  if (await each(P, t => tell('take.drop', { take: t.id }))) toast(`Removed ${names(P)}`, () => each(P, t => tell('take.restore', { take: t.id })))
}

// ---------- numbers and shots ----------
const SHOT = /^(\d{1,4})([A-Z]{1,3})$/
/** The numbers takes get in a shot: their own if free, or the next free ones. */
function numbers(P, shot, n) {
  const used = new Set(takes.filter(o => !P.includes(o) && o.shot === shot).map(o => o.n))
  return [...P].sort((a, b) => a.n - b.n).map(t => {
    let k = P.length === 1 && n ? n : shot === t.shot ? t.n : 1
    while (used.has(k)) k++
    used.add(k)
    return k
  })
}
function becomes(P, shot, n) {
  const N = numbers(P, shot, n)
  if (P.every(t => t.shot === shot && N.includes(t.n))) return ''
  return N.length === 1 ? N[0] === n ? '' : `Becomes ${shot} take ${N[0]}` : `Become ${shot} takes ${N.slice(0, -1).join(', ')} and ${N.at(-1)}`
}
async function rename(P, shot, n) {
  const N = numbers(P, shot, n), [, scene, letters] = SHOT.exec(shot), L = [...P].sort((a, b) => a.n - b.n), was = L.map(t => [t.shot, t.n]), title = Stage.titles[P[0].shot]
  S.picked.clear()
  if (!Stage.titles[shot] && title && shot !== P[0].shot) await tell('shot.title', { shot, title })
  // From the end when numbers go up, or a take would run into its neighbour.
  const back = () => each([...L.keys()], i => { const [, s, l] = SHOT.exec(was[i][0]); return edit(L[i], { scene: +s, shot: l, number: was[i][1] }) })
  if (await each([...L.keys()].reverse(), i => edit(L[i], { scene: +scene, shot: letters, number: N[i] }))) toast(P.length === 1 ? `It is ${shot} take ${N[0]} now` : `${plural(P.length, 'take')} moved to ${shot}`, back)
}
async function toShot(shot, title, n, bring) {
  const [, scene, letters] = SHOT.exec(shot), old = Stage.shot
  if (title !== (Stage.titles[shot] || '')) await tell('shot.title', { shot, title })
  if (bring) await rename(inShot(old), shot)
  await tell('slate.set', { scene: +scene, shot: letters, ...(n ? { take: n } : {}) })
}
const nextShot = s => {
  const [, n, l] = SHOT.exec(s)
  return l.at(-1) === 'Z' ? n + l + 'A' : n + l.slice(0, -1) + String.fromCharCode(l.charCodeAt(l.length - 1) + 1)
}
const nextScene = s => parseInt(s) + 1 + 'A'

// ---------- going places ----------
function leave() { Object.assign(S, { panel: '', set: false, mon: false, naming: false, sure: '', move: null }); dirty = true }
function live(cam) {
  leave()
  S.view = 'live'
  if (cam) look(cam)
  S.picked.clear()
  S.from = ''
  if (S.tcam === '*') S.tcam = ''
}
/** Choose the live camera. The big screen shows the same one. */
function look(cam) {
  S.cam = cam
  const c = camOf(cam)
  if (c && Stage.room.subject !== c.sub) tell('room.show', { subject: c.sub })
}
function openTake(t, o = {}) {
  leave()
  if (S.view === 'day') S.from = 'day'
  S.picked.clear()
  Object.assign(S, { card: null, noting: false, view: 'take', take: t, two: null, t: o.t || 0, go: o.go !== false, rev: false })
  if (o.cam) S.tcam = o.cam
  S.tcam = camFor(t) || ''
}
function compare(a, b) {
  leave()
  if (S.view === 'day') S.from = 'day'
  S.picked.clear()
  S.main = a
  if (a.shot === b.shot && a.n > b.n) [a, b] = [b, a]
  const shared = [...a.cams].filter(c => b.cams.includes(c))
  Object.assign(S, { view: 'two', take: a, two: b, t: 0, go: true, rev: false, shift: 0, wipe: null, tcam: shared.length > 1 ? '*' : shared[0] || a.cams[0] || '' })
}
function back() {
  dirty = true
  if (!$('pop').hidden) return closePop()
  if (S.full) return S.full = false
  if (S.noting) return S.noting = false
  if (S.mon) return S.mon = false
  if (S.view === 'day' && S.picked.size) return S.picked.clear()
  if (S.view === 'day' && S.find) return S.find = $('find').value = ''
  if (S.view === 'two') return openTake(S.main, { t: S.t, go: false })
  if (S.view === 'take' && S.from === 'day') { S.view = 'day'; S.from = ''; return }
  live()
}
const besides = n => takes[takes.indexOf(S.view === 'two' ? S.main : S.take) + n]
/** The shot before or after, in the order they were shot. */
function shotBeside(n) {
  const L = [...new Map(takes.map(t => [t.shot, t])).values()], cur = S.view === 'two' ? S.main : S.view === 'take' ? S.take : null
  return L[cur ? L.findIndex(t => t.shot === cur.shot) + n : n < 0 ? L.length - 1 : -1]
}
/** Opens the circled take of it, or the last one. */
function stepShot(n) {
  const k = shotBeside(n), L = k ? inShot(k.shot) : []
  if (k) openTake(L.filter(t => t.star).at(-1) || L.at(-1))
}
/** The take before or after, across shots. After the last one it is live. */
function step(n) {
  if (!inTake()) return n < 0 && takes.length && openTake(takes.at(-1))
  const t = besides(n)
  if (t) openTake(t)
  else if (n > 0) live()
}

// ---------- playing ----------
let held = false // a frame button that stays down keeps going
function march(n) {
  const fps = S.take.fps, last = Math.round(T.end * fps) - 1
  S.go = false
  S.t = clamp(Math.min(Math.floor(S.t * fps + .01), last) + n, 0, last) / fps
}
/** Keeps the big screen on what is played here. When this page goes on to something else, it plays round and round. */
let told = 0
function follow(t) {
  const r = Stage.room
  if (!S.leads || !r.take || t - told < .06) return
  const mine = inTake() && S.take.id === r.take && (S.view === 'two' ? S.two.id : null) === r.other
  const speed = !mine ? 1 : S.drag || !S.go ? 0 : S.rev ? -1 : 1, p = {}
  if (speed !== r.speed) p.speed = speed
  if (mine && S.shift !== r.shift) p.shift = S.shift
  if (mine && (p.speed != null || Math.abs(roomTime() - S.t) > (speed ? .15 : .01))) p.t = S.t
  const cam = mine && S.tcam !== '*' ? subOf(S.take, camFor(S.take)) : r.angle
  if (cam !== r.angle) p.angle = cam
  if (Object.keys(p).length) { told = t; Link.call('room.show', p).catch(() => {}) }
}

async function record() {
  if (recording()) return cut()
  if (Stage.play) { await tell('take.close'); return toast('The stage is live again') }
  if (state() === 'gone') return
  if (!moving()) {
    if (S.view !== 'live') live()
    const some = Stage.devices.some(d => d.online)
    if (some || Stage.devices.length) S.panel = 'stage'
    dirty = true
    return toast(some ? 'Give a device a camera first' : 'Nothing moves a camera yet. Connect a phone or tablet first.')
  }
  const shown = Stage.room.take
  if (await tell('take.record') && shown) toast('The recording is on the big screen now')
}
const cut = () => tell('take.cut')
/** Somebody pressed record, here or on a device. */
function began() {
  if (!S.noting) S.card = null
  Object.assign(S, { naming: false, sure: '', move: null })
  if (['slate', 'name'].includes($('pop')._kind)) closePop()
  if (over) unscrub()
}
function ended(t) {
  if (S.view !== 'live') toast(`${called(t)} is done, ${t.s.toFixed(1)} s`)
  else if (!S.noting) { S.card = t; S.cardEnd = seconds() + 14 }
}

/** The takes a key or button is about. */
const doing = () => S.view === 'day' ? [...S.picked] : inTake() ? [S.take] : S.card ? [S.card] : inShot(Stage.shot).slice(-1)
async function exportAs(P, what, name) {
  const r = await tell('take.export', { takes: P.map(t => t.id), what }), many = what !== 'list' && r && r.files.length > 1
  if (r) toast(`${name}${many ? 's' : ''} of ${names(P)} ${many ? 'are' : 'is'} in the exports folder`, () => tell('hub.reveal'), 'folder', 'Open the takes folder')
}
async function give(cam, id) {
  S.move = null
  const d = Stage.devices.find(d => d.id === id), c = camOf(cam)
  if (d && c && await tell('rig.give', { subject: c.sub, device: id })) toast(`${d.name} moves camera ${cam} now`)
}

const ACT = {
  live: () => { if (REVIEW.includes(S.view)) S.cameAt = performance.now(); live() },
  halt: () => { if (recording()) cut() },
  day: () => { leave(); S.view = 'day'; S.from = '' },
  stage: () => { if (S.view !== 'live') live(); S.panel = S.panel === 'stage' ? '' : 'stage'; S.mon = false },
  trouble: id => {
    if (S.view !== 'live') live()
    const d = Stage.devices.find(d => d.id === id)
    Object.assign(S, { panel: 'trouble', about: id, mon: false })
    if (d && d.moves) look(d.moves)
    fetchSignals()
  },
  cam: c => S.view === 'live' ? look(c) : live(c),

  // a take
  play: () => { if (!S.go) { S.rev = false; if (S.t >= T.end - 1.5 / S.take.fps) S.t = 0 } S.go = !S.go },
  march: n => { if (!held) march(+n) },
  take: n => step(+n),
  shot: n => stepShot(+n),
  see: id => openTake(kept.get(id)),
  tcam: c => { S.tcam = c; if (c === '*') S.wipe = null },
  circle: i => star([+i ? S.two : S.take]),
  compare: () => { const L = inShot(S.take.shot), i = L.indexOf(S.take), o = L[i - 1] || L[i + 1] || takes.find(t => t !== S.take); if (o) compare(S.take, o) },
  wipe: () => { S.wipe = S.wipe == null ? .5 : null },
  shift: k => { S.shift = clamp(+(S.shift + k * .1).toFixed(1), -5, 5) },
  send: () => send(doing()),
  more: (a, e) => menu(e, [S.take], true),
  onstage: () => { const [t] = doing(); if (free() && t) playIn(t) },

  // the big screen
  room: () => {
    const two = S.view === 'two' ? S.two.id : null, r = Stage.room
    if (r.take === S.take.id && r.other === two) return ACT.roomlive()
    S.leads = true
    tell('room.show', { take: S.take.id, other: two, shift: S.shift, t: S.t, speed: S.go ? 1 : 0, angle: S.tcam === '*' ? null : subOf(S.take, camFor(S.take)) })
  },
  roomlive: () => tell('room.show', { take: null, other: null }),
  full: () => { S.full = true; S.fullAt = performance.now() },
  bigscreen: () => window.open('/room', 'motionstage-room', 'popup,width=1280,height=720'),

  // all takes
  star: (a, e) => star([e.target.closest('.tile')._t]),
  pickone: (a, e) => pick(e.target.closest('.tile')._t, e),
  filter: k => { S.filter = k; S.picked.clear() },
  clear: () => S.picked.clear(),
  comparepicked: () => compare(...S.picked),
  starpicked: () => star(doing()),
  sendpicked: () => send(doing()),
  sendall: d => send(listed().filter(t => !t.sent && t.day === +d)),
  remove: () => remove(doing()),
  rename: (a, e) => namePop(e, doing()),
  export: (a, e) => exportPop(e, doing()),
  hurt: id => { const t = kept.get(id), h = t.holes[0]; openTake(t, { t: Math.max(0, h.s - 1), cam: h.cam }) },

  // devices
  smaller: async id => { const d = Stage.devices.find(d => d.id === id); if (d && await tell('hub.small', { device: id, on: !d.small })) toast(`${d.name} gets ${d.small ? 'full' : 'smaller'} pictures`) },
  give: a => give(...a.split(':')),
  giveno: () => { S.move = null },
  letter: async a => {
    const [cam, id] = a.split(':'), h = holderOf(cam)
    if (h && h.id === id) { if (await tell('rig.give', { subject: camOf(cam).sub, device: null })) toast(`${h.name} let go of camera ${cam}`) }
    else if (h) S.move = { id, cam }
    else give(cam, id)
  },
  copylink: () => navigator.clipboard.writeText(Link.desk.pairing.url).then(() => toast('Link copied'), () => toast('The browser did not let me copy it')),
  forget: async id => { const d = Stage.devices.find(d => d.id === id); if (d && await tell('hub.forget', { device: id })) toast(`${d.name} needs the code next time`) },
  letin: async c => {
    const a = Stage.asks
    if (!a || !await tell('join.answer', { device: a.id, yes: c !== 'no', subject: c && c !== 'no' ? camOf(c).sub : null })) return
    if (c !== 'no') toast(c ? `${a.name} moves camera ${c}` : `${a.name} is in`)
  },

  // settings
  settings: () => { S.set = !S.set; S.sure = ''; S.naming = false },
  name: () => { S.naming = true; paint(); const i = $('stagename'); if (i) { i.focus(); i.select() } },
  folder: () => tell('hub.reveal'),
  quality: (a, e) => choose(e, QUALITY, Link.desk.picture, i => tell('hub.set', { picture: i })),
  join: (a, e) => choose(e, JOIN, +Link.desk.open, i => tell('hub.set', { open: !!i })),
  restart: () => { S.sure = 'restart' }, stop: () => { S.sure = 'stop' }, unsure: () => { S.sure = '' },
  sure: () => { const m = 'hub.' + S.sure; leave(); tell(m) },

  // monitor tools
  monitor: () => { S.mon = !S.mon; if (S.mon) S.panel = '' },
  peak: () => { S.peak = !S.peak }, mode: m => { S.mode = S.mode === +m ? 0 : +m },
  thirds: () => { S.thirds = !S.thirds }, safe: () => { S.safe = !S.safe }, asp: a => { S.asp = +a },

  card: k => { if (k === 'play') openTake(S.card); else if (k === 'star') { star([S.card]); S.cardEnd = seconds() + 8 } else S.noting = true },
  toast: () => { const f = $('toast')._do; if (f === undoing) undoing = null; toast(''); f() },
}
const playIn = async t => { S.card = null; live(); if (await tell('take.play', { take: t.id })) toast('Playing on every device') }
function undo() { const f = undoing; undoing = null; toast(''); if (f) f() }
function pick(t, e) {
  const L = listed()
  if (e && e.shiftKey && S.last && S.picked.size) { const [a, b] = [L.indexOf(S.last), L.indexOf(t)].sort((x, y) => x - y); L.slice(Math.max(0, a), b + 1).forEach(o => S.picked.add(o)) }
  else if (!S.picked.delete(t)) S.picked.add(t)
  S.last = t
  dirty = true
}

// ---------- small menus ----------
/** Opens next to the button that was clicked, or where the mouse is. */
function pop(e, html, kind) {
  const el = $('pop'), k = desk.getBoundingClientRect().width / S.W, from = e && e.type === 'click' && (e.box || (e.target.closest('button') || e.target).getBoundingClientRect())
  el._kind = kind
  el.innerHTML = html
  el.hidden = false
  el.onclick = el.onkeydown = null
  el.className = kind === 'slate' || kind === 'name' ? 'edit' : ''
  let x = S.W / 2 - 186, y = 90
  if (from) { x = from.left / k; y = from.bottom / k + 6; if (y + el.offsetHeight > S.H - 8) y = from.top / k - el.offsetHeight - 6 }
  else if (e && e.clientX != null) { x = e.clientX / k; y = e.clientY / k }
  at(el, { left: clamp(x, 8, S.W - el.offsetWidth - 8), top: clamp(y, 8, S.H - el.offsetHeight - 8) })
}
function closePop() { $('pop').hidden = true; $('pop')._kind = '' }
let popped = []
/** Lines are [text, what it does, key or note, icon]. '-' is a rule. */
function list(e, items) {
  popped = items.filter(Boolean)
  pop(e, popped.map((it, i) => it === '-' ? '<hr>' : `<button data-pop="${i}">${it[3] ? I(it[3]) : ''}<span>${esc(it[0])}</span><kbd>${it[2] || ''}</kbd></button>`).join(''), 'list')
}
const choose = (e, all, cur, fn) => list(e, all.map((a, i) => [a, () => fn(i), i === cur ? I('yes', 13) : '']))
/** The button may be gone by the time the next menu opens, so remember where it was. */
const fixed = e => e && e.type === 'click' && !e.box ? { type: 'click', target: e.target, box: (e.target.closest('button') || e.target).getBoundingClientRect() } : e
function menu(e, P, rest) {
  const f = free() && Stage.host, one = P.length === 1, t = P[0], other = one && inTake() && S.take !== t, at = fixed(e)
  const end = [[P.length > 1 ? 'Move to a shot' : 'Rename', () => namePop(at, P), '', 'rename'], ['Export', () => exportPop(at, P), '', 'export'], ['Remove', () => remove(P), 'Del', 'trash']]
  const playin = f && one && ['Play in ' + dcc(), () => playIn(t), '', 'playin'], bake = f && can('bake')
  if (rest) return list(e, [playin, playin && '-', ...end])
  list(e, [one && !inTake() && ['Play', () => openTake(t), '', 'play'], other && ['Compare', () => compare(S.take, t), '', 'compare'], P.length === 2 && ['Compare', () => compare(...P), 'V', 'compare'],
    [P.every(t => t.star) ? 'Take the circle off' : 'Circle', () => star(P), 'C', 'ring'],
    one && !recording() && ['Show on the big screen', () => { S.leads = true; tell('room.show', { take: t.id, other: null, shift: 0, t: 0, speed: 1, angle: null }) }, 'M', 'screen'],
    '-', playin, bake && ['Send to ' + dcc(), () => send(P), 'S', 'send'], (playin || bake) && '-', ...end])
}
function exportPop(e, P) {
  list(fixed(e), [P.some(filmed) && ['Movie', () => exportAs(P, 'movie', 'The movie'), 'MP4', 'takes'], ['Camera path', () => exportAs(P, 'path', 'The camera path'), 'USD', 'path'], ['Shot list', () => exportAs(P, 'list', 'The shot list'), 'CSV', 'rows']])
}
const field = (id, name, value, more = '') => `<label><input id="${id}" aria-label="${name}" data-tip="${name}" value="${esc(value)}" autocomplete="off" ${more}></label>`
const enter = (el, ok) => { el.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); ok() } } }
const shotIn = id => $(id).value.trim().toUpperCase()
function namePop(e, P) {
  const t = P[0], one = P.length === 1
  pop(e, `<div class="nums">${I('rename', 20)}${field('nshot', 'Scene and shot', t.shot, 'maxlength="7"')}${one ? field('nnum', 'Take', t.n, 'inputmode="numeric" maxlength="4"') : ''}</div><p id="nsay"></p><div class="btns"><button class="btn main" data-ok>${one ? 'Rename' : 'Move'}</button></div>`, 'name')
  const n = () => one ? parseInt($('nnum').value) || 0 : 0
  const say = () => { const s = shotIn('nshot'); $('nsay').textContent = SHOT.test(s) ? becomes(P, s, n()) : 'A scene number, then a letter for the shot' }
  const ok = () => { const s = shotIn('nshot'), k = n(); if (!SHOT.test(s)) return $('nshot').focus(); closePop(); rename(P, s, k) }
  $('pop').querySelector('[data-ok]').onclick = ok
  enter($('pop'), ok)
  $('nshot').oninput = () => { if (one) $('nnum').value = numbers(P, shotIn('nshot'), 0)[0]; say() }
  if (one) $('nnum').oninput = say
  say()
  $('nshot').focus()
  $('nshot').select()
}
function slatePop(e) {
  const cur = Stage.shot, n = inShot(cur).length, el = $('pop')
  pop(e, `<div class="btns quick">${[[nextShot(cur), 'Next shot'], [nextScene(cur), 'Next scene']].map(([s, w]) => `<button class="btn by" data-to="${s}"${tipped(w + ', ' + s)}>${I('give', 14)}${s}</button>`).join('')}</div>
    <div class="nums">${I('slate', 20)}${field('sshot', 'Scene and shot', cur, 'maxlength="7"')}${field('stake', 'Take', Stage.n, 'inputmode="numeric" maxlength="4"')}</div>
    <div class="long">${I('note', 16)}${field('stitle', 'What happens in it', Stage.titles[cur] || '', 'maxlength="80"')}</div><div class="btns" id="sgo"></div>`, 'slate')
  let titled = false, numbered = false
  const draw = () => {
    const s = shotIn('sshot'), other = s !== cur
    if (!titled) $('stitle').value = Stage.titles[s] || ''
    if (!numbered) $('stake').value = other ? Math.max(0, ...inShot(s).map(t => t.n)) + 1 : Stage.n
    $('sgo').innerHTML = `<button class="btn main" data-ok>${other ? `Start ${esc(s)}` : 'Done'}</button>${other && n && SHOT.test(s) && !inShot(s).length ? `<button class="btn by" data-bring${tipped(`${cur} and its ${plural(n, 'take')} become ${s}`)}>${I('rename', 15)}Rename ${cur}</button>` : ''}`
  }
  const done = bring => {
    const s = shotIn('sshot'), title = $('stitle').value.trim(), k = numbered || s === cur ? parseInt($('stake').value) || 0 : 0
    if (!SHOT.test(s)) return $('sshot').focus()
    closePop()
    toShot(s, title, bring ? 0 : k, bring)
    if (S.view !== 'live') live()
  }
  $('stitle').oninput = () => { titled = true }
  $('stake').oninput = () => { numbered = true }
  $('sshot').oninput = draw
  el.onclick = ev => {
    const b = ev.target.closest('button')
    if (!b) return
    if (b.dataset.to) { $('sshot').value = b.dataset.to; draw(); done() } else if ('ok' in b.dataset) done()
    else if ('bring' in b.dataset) done(true)
  }
  enter(el, () => done())
  draw()
  $('sshot').focus()
  $('sshot').select()
}

// ---------- names of icons ----------
// Point at anything with an icon and it says what it is, and its key. On a touch screen, hold it.
{
  const box = $('tip')
  let on = null, wait, seenAt = 0, heldTip = false
  const hide = () => { clearTimeout(wait); if (!box.hidden) seenAt = performance.now(); box.hidden = true; on = null }
  const show = el => {
    const m = /^(.*?)(?: \(([^()]+)\))?$/.exec(el.dataset.tip || '')
    if (!el.isConnected || !m || !m[1]) return
    box.innerHTML = `<span>${esc(m[1])}</span>${m[2] ? `<kbd>${esc(m[2])}</kbd>` : ''}`
    box.hidden = false
    const k = desk.getBoundingClientRect().width / S.W, r = el.getBoundingClientRect(), x = (r.left + r.right) / 2 / k - box.offsetWidth / 2, y = r.bottom / k + 8
    at(box, { left: clamp(x, 6, S.W - box.offsetWidth - 6), top: y + box.offsetHeight > S.H - 6 ? r.top / k - box.offsetHeight - 8 : y })
  }
  desk.addEventListener('pointerover', e => {
    if (e.pointerType === 'touch') return
    const el = e.target.closest && e.target.closest('[data-tip]')
    if (el === on) return
    hide()
    on = el
    if (el && !S.drag) wait = setTimeout(() => show(el), performance.now() - seenAt < 500 ? 0 : 200)
  })
  desk.addEventListener('pointerleave', hide)
  desk.addEventListener('focusin', e => { if (e.target.matches(':focus-visible') && !e.target.matches('input') && e.target.dataset.tip) { hide(); on = e.target; show(on) } })
  desk.addEventListener('focusout', hide)
  desk.addEventListener('pointerdown', e => {
    hide()
    heldTip = false
    const el = e.pointerType === 'touch' && e.target.closest('button[data-tip]')
    if (el) wait = setTimeout(() => { heldTip = true; show(el) }, 450)
  }, true)
  for (const k of ['pointerup', 'pointercancel']) addEventListener(k, e => { if (e.pointerType === 'touch') hide() })
  addEventListener('keydown', hide, true)
  desk.addEventListener('click', e => { if (heldTip) { heldTip = false; e.stopPropagation(); e.preventDefault() } }, true)
}

// ---------- mouse ----------
let touched = performance.now()
for (const k of ['pointermove', 'pointerdown', 'keydown', 'wheel']) {
  addEventListener(k, () => {
    touched = performance.now()
    if (S.full && k !== 'keydown' && touched - S.fullAt > 900) { S.full = false; dirty = true }
  }, { passive: true })
}
desk.addEventListener('click', e => {
  const p = e.target.closest('[data-pop]')
  dirty = true
  if (e.detail && !e.target.closest('input,label')) document.activeElement.blur() // or the next key would draw a ring round what was clicked
  if (p) { const it = popped[p.dataset.pop]; closePop(); it[1](); return }
  if (e.target.closest('#pop')) return
  if (!$('pop').hidden) { closePop(); if (!e.target.closest('[data-do],#slate,.tile')) return }
  // It comes up where the way back was, so a double click must not record.
  if (e.target.closest('#go')) { if (performance.now() - (S.cameAt || -1e4) > 500) record(); return }
  if (e.target.closest('#slate')) { if (free()) slatePop(e); return }
  const d = e.target.closest('[data-do]'), el = e.target.closest('.tile'), t = el && el._t
  if (d && (!t || d !== el)) { const [name, ...a] = d.dataset.do.split(':'); return ACT[name](a.join(':'), e) }
  if (el && el.classList.contains('next')) return live()
  if (!t) return
  if (el.closest('#day') && (e.metaKey || e.ctrlKey || e.shiftKey || S.picked.size)) return pick(t, e)
  if (el.closest('#row') && (e.metaKey || e.ctrlKey) && inTake() && t !== S.take) return compare(S.take, t)
  if (S.view === 'two' && el.closest('#row')) {
    if (t === S.take || t === S.two) return
    const keep = S.tcam
    compare(S.main, t)
    if (keep && t.cams.includes(keep)) S.tcam = keep
    return
  }
  openTake(t)
})
desk.addEventListener('contextmenu', e => {
  const el = e.target.closest('.tile')
  if (e.target.closest('input')) return
  e.preventDefault()
  if (!el || !el._t) return
  if (S.view === 'day' && S.picked.size && !S.picked.has(el._t)) S.picked.clear()
  menu(e, S.view === 'day' && S.picked.size ? [...S.picked] : [el._t])
  dirty = true
})
desk.addEventListener('dblclick', e => { if (e.target.closest('.pic')) { ACT.full(); dirty = true } })
{
  let wait
  $('play3').addEventListener('pointerdown', e => {
    const b = e.target.closest('[data-do^=march]')
    if (!b || e.button) return
    const n = +b.dataset.do.split(':')[1]
    clearTimeout(wait)
    wait = setTimeout(() => { held = true; wait = setInterval(() => inTake() && march(n), 70) }, 380)
  })
  for (const k of ['pointerup', 'pointercancel', 'blur']) addEventListener(k, () => { clearTimeout(wait); clearInterval(wait); setTimeout(() => { held = false }) })
}

// Moving across a picture plays that take. With shift, every take of the shot goes to the same second.
let over = null
const draws = P => { for (const t of P) for (const where of ['row', 'day']) if (made[where].get(t)?.isConnected) tile(t, where) }
function unscrub() { const P = [...S.secs.keys()]; S.secs.clear(); over = null; draws(P) }
desk.addEventListener('pointermove', e => {
  const el = e.pointerType !== 'touch' && e.target.closest && e.target.closest('.tile'), t = el && el._t
  if (over && (over !== t || !e.shiftKey && S.secs.size > 1)) unscrub()
  if (!t) return
  const r = el.children[0].getBoundingClientRect(), k = clamp((e.clientX - r.left) / r.width, 0, 1), all = e.shiftKey ? inShot(t.shot) : [t]
  over = t
  for (const o of all) S.secs.set(o, k * (e.shiftKey ? longest(t.shot) : t.s))
  draws(all)
})
desk.addEventListener('pointerleave', () => { if (over) unscrub() })

{
  const time = $('time'), wipe = $('wipe')
  const go = e => { const r = time.getBoundingClientRect(), k = r.width / time.offsetWidth; S.t = clamp(((e.clientX - r.left) / k - T.left) / T.per, 0, T.end) }
  time.addEventListener('pointerdown', e => {
    const end = e.target.closest('[data-end]')
    if (end) return march(end.dataset.end * 1e6)
    time.setPointerCapture(e.pointerId)
    S.drag = true
    go(e)
  })
  time.addEventListener('pointermove', e => { if (S.drag) go(e) })
  const edge = e => { const r = $('pics').getBoundingClientRect(), k = r.width / $('pics').offsetWidth; S.wipe = clamp(((e.clientX - r.left) / k - R.x) / R.w, .02, .98); dirty = true }
  wipe.addEventListener('pointerdown', e => { wipe.setPointerCapture(e.pointerId); wipe._on = true })
  wipe.addEventListener('pointermove', e => { if (wipe._on) edge(e) })
  for (const k of ['pointerup', 'pointercancel']) { time.addEventListener(k, () => { S.drag = false }); wipe.addEventListener(k, () => { wipe._on = false }) }
}

// ---------- writing ----------
const writing = new Map // notes on their way to the hub
function note(t, text) {
  t.note = text
  t.typing = true
  clearTimeout(writing.get(t))
  writing.set(t, setTimeout(() => noted(t), 500))
}
function noted(t) {
  if (!writing.has(t)) return
  clearTimeout(writing.get(t))
  writing.delete(t)
  edit(t, { note: t.note }).then(() => { t.typing = writing.has(t) })
}
desk.addEventListener('input', e => {
  if (e.target.id === 'find') { if (over) unscrub(); S.find = e.target.value; S.picked.clear() }
  if (e.target.dataset.note) note(+e.target.dataset.note ? S.two : S.take, e.target.value)
  dirty = true
})
desk.addEventListener('focusout', e => {
  if (e.target.dataset.note) [S.take, S.two].forEach(t => t && noted(t))
  if (e.target.id === 'stagename' && S.naming) { S.naming = false; if (e.target.value.trim() !== Stage.name) tell('hub.set', { name: e.target.value.trim() }) }
  if (e.target.id === 'cardnote' && S.noting && S.card) { note(S.card, e.target.value.trim()); noted(S.card); S.noting = false; S.cardEnd = seconds() + 4 }
  dirty = true
})
function noteOn() {
  if (inTake()) { const i = $('line').querySelector('input'); i.focus(); i.setSelectionRange(999, 999) }
  else if (S.view === 'live') { const [t] = doing(); if (t) { leave(); S.card = t; S.noting = true } }
}

// ---------- keys ----------
const slateKey = () => { if (free() && $('slate').offsetParent) slatePop({ type: 'click', target: $('slate') }) }
const KEY = {
  Escape: back, ' ': () => { if (inTake()) ACT.play() }, r: () => { if (!recording() && REVIEW.includes(S.view)) live(); record() },
  c: () => { const P = doing(); if (P.length) star(P) }, n: noteOn, d: () => S.view === 'day' ? live() : ACT.day(), l: () => live(), t: slateKey,
  v: () => { if (S.view === 'day' && S.picked.size === 2) compare(...S.picked); else if (S.view === 'take' && takes.length > 1) ACT.compare(); else if (S.view === 'two') back() },
  m: () => { if (inTake() && !recording()) ACT.room() }, s: () => { const P = S.view === 'live' ? [] : doing(); if (P.length) send(P) },
  f: () => { S.full = !S.full; S.fullAt = performance.now() }, '/': () => { ACT.day(); paint(); $('find').focus() },
  // Like RV: arrows go frame by frame, down is play too, up plays backwards. The brackets are the take before and after.
  ArrowLeft: () => march(-1), ArrowRight: () => march(1), ArrowDown: () => ACT.play(), Home: () => march(-1e6), End: () => march(1e6),
  ArrowUp: () => { S.rev = S.go ? !S.rev : true; if (S.rev && S.t <= 0) S.t = T.end; S.go = true },
  '[': () => step(-1), ']': () => { if (S.view !== 'live') step(1) }, '{': () => stepShot(-1), '}': () => stepShot(1),
  0: () => { if (S.view === 'two' && [...S.take.cams].filter(c => S.two.cams.includes(c)).length > 1) ACT.tcam('*') },
  Backspace: () => { const P = S.view === 'live' ? [] : doing(); if (P.length) remove(P) },
}
KEY.Delete = KEY.Backspace
for (let i = 1; i < 10; i++) KEY[i] = () => { const c = letter(i - 1); if (S.view === 'live') camOf(c) && look(c); else if (inTake() && S.take.cams.includes(c)) ACT.tcam(c) }
addEventListener('keydown', e => {
  const el = e.target, typing = el.matches && el.matches('input'), cmd = e.metaKey || e.ctrlKey
  if (state() === 'gone') return
  dirty = true
  if (S.full && e.key !== 'r') { if (cmd || e.key === 'Shift') return; S.full = false; e.preventDefault(); return }
  if (typing) {
    if (e.key === 'Escape') {
      if (!$('pop').hidden) closePop()
      if (el.id === 'find' && el.value) el.value = S.find = ''
      if (el.id === 'stagename') S.naming = false
      if (el.id === 'cardnote') { S.noting = false; S.cardEnd = seconds() + 4 }
      el.blur()
    } else if (e.key === 'Enter' && !el.closest('#pop')) el.blur()
    return
  }
  if (cmd && e.key === 'z') { e.preventDefault(); return undo() }
  if (cmd && e.key === 'a' && S.view === 'day') { e.preventDefault(); listed().forEach(t => S.picked.add(t)); return }
  if ((cmd || e.altKey) && !/^[[\]{}]$/.test(e.key)) return
  const old = inTake(), plays = old && e.key === ' ' // space always plays, whatever was clicked last
  if (/^(Arrow|Home|End)/.test(e.key) && !old) return
  if (!plays && (e.key === 'Enter' || e.key === ' ') && el.classList && el.classList.contains('tile')) { e.preventDefault(); return el.click() }
  if (!plays && e.key === ' ' && el.matches && el.matches('button')) return
  const f = KEY[e.key.length === 1 ? e.key.toLowerCase() : e.key]
  if (!f || (!$('pop').hidden && e.key !== 'Escape')) return
  e.preventDefault()
  if (e.repeat && !/^(ArrowLeft|ArrowRight|[[\]{}])$/.test(e.key)) return
  f()
})
// Firefox presses a button when space comes up, so stop that too.
addEventListener('keyup', e => { if (e.key === ' ' && inTake() && e.target.matches && e.target.matches('button')) e.preventDefault() })

// ---------- every picture of the browser ----------
/** Takes in what the hub said since the last time. */
function news() {
  if (!Link.touched.size) return
  const what = new Set(Link.touched), all = what.has('all'), was = new Set(takes), rec = recording()
  Link.touched.clear()
  if (!Link.doc) return dirty = true
  readStage()
  if (all || what.has('takes') || what.has('subjects')) readTakes()
  if (!camOf(S.cam)) S.cam = letterIn(Stage.room.subject) || (Stage.cams.find(c => holderOf(c.id)) || Stage.cams[0] || { id: '' }).id
  // Somebody else may have removed what this page is looking at.
  for (const t of S.picked) if (!takes.includes(t)) S.picked.delete(t)
  if (inTake() && (!takes.includes(S.take) || (S.two && !takes.includes(S.two)))) live()
  if (!all) {
    const made = takes.filter(t => !was.has(t))
    if (!rec && recording()) began()
    if (rec && !recording() && made.length === 1) ended(made[0])
  }
  if ([...what].some(w => w !== 'views')) dirty = true
}
const letterIn = sub => (Stage.cams.find(c => c.sub === sub) || { id: '' }).id

const inRoom = location.pathname === '/room'
/** The page has the size of the window. A small window shows a smaller page. */
function fit() {
  const w = innerWidth, h = innerHeight, k = Math.min(1, w / 1200, h / 700)
  S.W = Math.round(w / k)
  S.H = Math.round(h / k)
  desk.style.cssText = `width:${S.W}px;height:${S.H}px;transform:scale(${k})`
  dirty = true
}
addEventListener('resize', fit)
fit()

let last = seconds(), slow = 0
function loop() {
  const t = seconds(), dt = Math.min(.1, t - last)
  last = t
  requestAnimationFrame(loop)
  news()
  if (inRoom) {
    if (Link.doc) room($('full'), roomCam())
    return Pics.tick(t)
  }
  if (inTake() && S.go && !S.drag) {
    S.t = clamp(S.t + (S.rev ? -dt : dt), 0, T.end)
    if (S.t === (S.rev ? 0 : T.end)) { S.go = false; dirty = true }
  }
  if (S.card && !S.noting && t > S.cardEnd) { S.card = null; dirty = true }
  if (t > toastEnd) toast('')
  if (dirty) paint()
  if (state() !== 'gone') {
    tick()
    follow(t)
    if (S.full) room($('full'), S.cam)
  }
  if (t - slow > 1) {
    slow = t
    if (state() === 'side' && signalOn()) fetchSignals()
    // A page that nobody touches is a monitor.
    if (state() === 'live' && Stage.cams.length && !S.full && !S.mon && !S.card && $('pop').hidden && performance.now() - touched > 45000) { S.full = true; S.fullAt = 0; dirty = true }
  }
  Pics.tick(t)
}
if (inRoom) {
  document.title = 'MotionStage, big screen'
  document.body.className = 'big'
  $('full').hidden = false
  const fill = () => document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()
  addEventListener('dblclick', fill)
  addEventListener('keydown', e => { if (e.key === 'f') { e.stopImmediatePropagation(); fill() } }, true)
}
if (!('VideoDecoder' in window)) toast('This browser cannot play the pictures. Use a newer Chrome, Edge, Safari or Firefox.')
Link.joined = () => Live.stop()
requestAnimationFrame(loop)
