'use strict'
// What is on the page. Nothing in here changes the stage: `paint` draws `Stage`, `takes` and `S`, and hub.js changes them.

/** What this page is doing. Nobody else on the stage sees it. */
const S = {
  W: 1440, H: 900,
  view: 'live', // live, take, two or day
  cam: '', take: null, two: null, main: null, tcam: '', // the live camera; the open takes, and the camera to see them from. * is both
  t: 0, go: true, rev: false, drag: false, shift: 0, wipe: null, // seconds into the take, and how it plays
  panel: '', about: '', set: false, naming: false, sure: '', move: null, // what is open beside the picture
  picked: new Set, last: null, filter: 'all', find: '', from: '', // all takes
  secs: new Map, // the second each small picture shows while somebody moves across it
  card: null, cardEnd: 0, noting: false, // the take that was just made
  mon: false, peak: false, mode: 0, thirds: false, safe: false, asp: 0, // monitor tools. 0 is the shape of the camera
  leads: false, // the big screen follows what is played here
  full: false, fullAt: 0,
}
let dirty = true

// Every state lists all it shows. What is not in the list is not there.
const SHOWN = {
  // Nothing was ever connected: the live page as it always is, with the code over the picture. A phone joins, the code goes, nothing moves.
  first: 'see slot hub go pics side row', gone: 'gone',
  live: 'see slot hub go pics row', side: 'see slot hub go pics side under row',
  // Review is its own place. Nothing here records, and the live picture in the corner is the way back.
  take: 'see hub door pics strip line row', two: 'see hub door pics strip line row',
  day: 'see hub door day' }
const REVIEW = ['take', 'two', 'day']
const PARTS = [...new Set(Object.values(SHOWN).join(' ').split(' '))]
const state = () => Link.state !== 'on' ? 'gone' : S.view !== 'live' ? S.view : S.panel ? 'side' : Stage.devices.length ? 'live' : 'first'
const inTake = () => S.view === 'take' || S.view === 'two'

// ---------- small helpers ----------
const put = (el, html) => { if (el._h === html) return false; el._h = html; el.innerHTML = html; return true }
const at = (el, o) => { for (const k in o) el.style[k] = typeof o[k] === 'number' ? o[k] + 'px' : o[k] }
const btn = (act, label, cls = '') => `<button data-do="${act}"${cls ? ` class="${cls}"` : ''}>${label}</button>`
// An icon button says its name when you point at it, and always to a screen reader. A key at the end goes in brackets.
const tipped = words => ` data-tip="${esc(words)}" aria-label="${esc(words.replace(/ \([^()]+\)$/, ''))}"`
const ib = (act, icon, words, cls = '', more = '') => `<button data-do="${act}" class="ib ${cls}"${tipped(words)}>${I(icon)}${more}</button>`
const num = t => `<em class="n${t.star ? ' ring' : ''}">${t.n}</em>`
const slated = (shot, n) => `<span class="sl">${shot}<i></i>${n}</span>` // like the boxes on a slate: the shot, then the take
const ringed = t => `<span class="rb${t.star ? ' on' : ''}">${t.n}</span>`
const square = c => c ? `<i class="cam">${c}</i>` : ''
const glyph = d => /ipad|tablet|tab\b/i.test(d.name + d.app) ? 'tablet' : 'phone'
const dot = '<i class="dot"></i>'
/** What is wrong with a take, in a word. The frame is on the line above it, and in the name. */
const badge = (t, where) => `<span class="by bad ${t.cut ? 'lost' : 'am'}" data-tip="${esc(t.bad)}">${square(t.badCam)}${I(t.cut ? 'lost' : 'weak', 13)}${esc(t.said)}${where && t.at != null ? ` at ${t.at}` : ''}</span>`
const pairOf = (a, b) => a.shot === b.shot ? slated(a.shot, num(a) + '<s></s>' + num(b)) : `<span class="sl">${slated(a.shot, num(a))}<s></s><s></s>${slated(b.shot, num(b))}</span>`
const order = (box, els) => { if (box.children.length !== els.length || els.some((e, i) => box.children[i] !== e)) box.replaceChildren(...els) }
const free = () => !recording() && !Stage.play

// ---------- where things are ----------
const R = {}
const CODE = 300 // how wide the panel with the code is
const both = () => S.tcam === '*' && S.take.cams.length > 1 && S.two.cams.length > 1
/** The camera to see a take from: the chosen one, if it was there. */
const camFor = t => S.tcam && t.cams.includes(S.tcam) ? S.tcam : t.cams[0]
const shapeOf = (t, cam) => (Stage.cams.find(c => c.sub === subOf(t, cam)) || { asp: wide() }).asp
const shape = () => S.asp || (inTake() ? shapeOf(S.take, camFor(S.take)) : (camOf(S.cam) || { asp: 16 / 9 }).asp)
function layout() {
  const { W, H } = S, st = state(), asp = shape(), small = wide()
  const tw = Math.floor((W - 144) / 8.3), th = Math.min(Math.round(tw / small), Math.round(H * .13)), one = 30 + th + 9 + 41 + 6
  const extra = { take: 110, two: 140, side: S.panel === 'trouble' ? 186 : S.set ? 176 : 0 }[st] || 0
  const side = st === 'side' ? Math.round(clamp(W * .26, 330, 420)) : 0, aw = W - (side ? side + 34 : 0)
  const tall = H - 76 - one - 39 > W / asp, rowH = one + (tall ? 17 : 0), ah = H - 76 - rowH - extra - 22
  const w = Math.floor(Math.min(aw, ah * asp)), h = Math.round(w / asp)
  R.sh = 32
  if (st === 'two' && S.wipe == null && !both()) R.sh = Math.round(clamp(32 + (ah - (W - 32 - 12) / 2 / asp - 24) / 2, 32, 84))
  // On the wall, a shot with many takes makes all pictures smaller, down to a size that can still be read.
  const most = Math.max(0, ...Object.values(takes.reduce((a, t) => { const k = t.day + t.shot; a[k] = (a[k] || (k === '0' + Stage.shot ? 1 : 0)) + 1; return a }, {})))
  const n = clamp(most, 6, Math.max(7, Math.round((W - 208) / 180)))
  Object.assign(R, { asp, small, tw: Math.round(th * small), th, rowH, side, aw, ah: ah - 2 * (R.sh - 32), w, h, x: Math.round((aw - w) / 2),
    dw: Math.min(320, Math.floor((W - 32 - 176 - (n - 1) * 12 - 12) / n)) })
  desk.classList.toggle('tall', tall)
  desk.classList.toggle('narrow', W < 1400)
}

// ---------- the large pictures ----------
const F = [0, 1, 2, 3].map(() => {
  const el = document.createElement('figure')
  el.className = 'pic'
  el.innerHTML = '<canvas></canvas><figcaption></figcaption>'
  $('pics').prepend(el)
  const f = { el, canvas: el.firstChild, cap: el.lastChild, look: null }
  Pics.show(f.canvas, () => f.look && f.look(), { big: true, tools: () => ({ peak: S.peak, mode: S.mode }) })
  return f
})
const ahead = () => !S.go || S.drag ? 0 : S.rev ? -1 : 1
const seen = (t, cam, sec, more) => ({ take: t, sub: subOf(t, cam), sec, ...more })
const now = cam => { const c = camOf(cam); return c ? { live: c.sub } : null }

function pics() {
  const { x, w, h, ah, asp } = R, st = state(), P = []
  if (st === 'live' || st === 'side' || st === 'first') P.push({ x, y: 0, w, h, look: () => now(S.cam) })
  if (st === 'take') P.push({ x, y: 0, w, h, look: () => seen(S.take, camFor(S.take), S.t, { ahead: ahead() }) })
  if (st === 'two') {
    const a = S.take, b = S.two
    const la = cam => () => seen(a, cam || camFor(a), S.t, { ahead: ahead() }), lb = cam => () => seen(b, cam || camFor(b), S.t - S.shift, { ahead: ahead() })
    if (S.wipe != null) P.push({ x, y: 0, w, h, look: la(), t: a }, { x, y: 0, w, h, look: lb(), t: b, clip: S.wipe })
    else if (both()) {
      const g = 8, u = (w - g) / 2, v = (h - g) / 2, [c, d] = [...a.cams].filter(c => b.cams.includes(c)), e = d || a.cams[1]
      P.push({ x, y: 0, w: u, h: v, look: la(c), t: a, c }, { x: x + u + g, y: 0, w: u, h: v, look: lb(c), t: b, c },
        { x, y: v + g, w: u, h: v, look: la(e), t: a, c: e }, { x: x + u + g, y: v + g, w: u, h: v, look: lb(e), t: b, c: e })
    } else {
      const g = 12, u = Math.min((S.W - 32 - g) / 2, ah * asp), v = u / asp, x0 = (S.W - 2 * u - g) / 2
      P.push({ x: x0, y: 0, w: u, h: v, look: la(), t: a }, { x: x0 + u + g, y: 0, w: u, h: v, look: lb(), t: b })
    }
  }
  R.left = P[0] ? P[0].x : 0
  F.forEach((f, i) => {
    const p = P[i]
    f.el.hidden = !p
    f.look = p && p.look
    if (!p) return
    at(f.el, { left: p.x, top: p.y, width: p.w, height: p.h, zIndex: String(i), clipPath: p.clip != null ? `inset(0 0 0 ${p.clip * 100}%)` : '' })
    f.cap.hidden = !p.t
    f.cap.style.cssText = p.clip != null ? 'left:auto;right:0' : ''
    if (p.t) put(f.cap, `${square(p.c)}${slated(p.t.shot, num(p.t))}`)
  })
  const one = P.length === 1, live = st === 'live' || st === 'side', fr = $('frame')
  fr.hidden = !one || !(st === 'take' || (recording() && live && taking().includes(S.cam)))
  fr.className = st === 'take' ? '' : 'rec'
  if (one) at(fr, { left: P[0].x, top: 0, width: w, height: h })
  const g = $('guides')
  g.hidden = !one || !(S.thirds || S.safe)
  if (one) {
    at(g, { left: P[0].x, top: 0, width: w, height: h })
    put(g, (S.thirds ? [1, 2].map(k => `<i style="left:${k * 33.333}%;top:0;bottom:0;width:1px"></i><i style="top:${k * 33.333}%;left:0;right:0;height:1px"></i>`).join('') : '') +
      (S.safe ? '<i class="safe" style="inset:5%"></i>' : ''))
  }
  for (const [id, n] of [['before', -1], ['after', 1]]) { // beside the picture if there is room, on its edge if not
    const el = $(id), t = st === 'take' ? besides(n) : null
    el.hidden = st !== 'take' || (!t && n < 0)
    if (el.hidden) continue
    const out = x >= 64, name = t ? t.shot === S.take.shot ? t.n : slated(t.shot, t.n) : I('live')
    el.classList.toggle('over', !out)
    at(el, { left: n < 0 ? out ? x - 60 : 0 : out ? x + w + 4 : x + w - 56, top: Math.round(h / 2 - 48) })
    put(el, `<svg width="16" height="30" viewBox="0 0 16 30" fill="none" stroke="#fff" stroke-width="2.5"><path d="${n < 0 ? 'M14 2L3 15l11 13' : 'M2 2l11 13L2 28'}"/></svg><span>${name}</span>`)
    el.dataset.tip = t ? `${called(t)} (${n < 0 ? '[' : ']'})` : 'Back to live (])'
    el.setAttribute('aria-label', t ? 'Open ' + called(t) : 'Back to live')
  }
  const tl = $('tools')
  tl.hidden = !one
  put(tl, ib('monitor', 'monitor', 'Monitor tools', S.mon ? 'on' : '') + ib('full', 'full', 'Full screen (F)'))
  at(tl, { left: x + w - 104 - (st === 'first' ? CODE : 0), top: h - 44 })
  const wp = $('wipe')
  wp.hidden = !(st === 'two' && S.wipe != null)
  at(wp, { left: x + w * (S.wipe || 0), top: 0, height: h, zIndex: '5' })
  at($('pics'), { height: Math.max(h, st === 'two' ? ah : 0) })

  // Why there is no picture, and what to do about it.
  const em = $('empty'), why = !one ? '' : st === 'take' ? filmed(S.take) ? '' : 'film' : !Stage.host ? 'host' : !Stage.cams.length ? 'cam' : ''
  em.hidden = !why
  if (why) {
    at(em, { left: x, top: why === 'film' ? '' : 0, bottom: why === 'film' ? '12px' : '', width: w - (st === 'first' ? CODE : 0), height: why === 'film' ? '' : h })
    em.className = why === 'film' ? why : ''
    put(em, { film: `<div class="by">${I('takes')}No video of this take${free() && Stage.host ? ib('onstage', 'playin', `Play in ${dcc()}`, 'word', dcc()) : ''}</div>`,
      host: `${I('cube', 40)}<b>Start MotionStage in your 3D software</b>`, cam: `${I('live', 40)}<b>Add a camera in ${esc(dcc())}</b>` }[why])
  }
}

// ---------- top line ----------
const tag = (what, more = '') => `<div class="tag"><div><small>Review</small><strong>${what}</strong></div>${more}</div>`
Pics.show($('door').querySelector('canvas'), () => now(S.cam))
function topLine() {
  const st = state(), rec = recording(), p = Stage.play, see = $('see')
  if (st === 'live' || st === 'side' || st === 'first') {
    const d = holderOf(S.cam), c = camOf(S.cam)
    put(see, !c ? '' : `<div class="who">${square(S.cam)}<div><b>${esc(c.name)}</b><span class="mid by"${d ? '' : ' data-tip="Nobody moves it"'}>${I(d ? glyph(d) : 'nobody', 13)}<span>${d ? esc(d.name) : 'No device'}</span></span></div></div>` +
      ['Focus', 'Lens', 'Iris'].map((n, i) => `<div class="val" data-tip="${n}"><b id="v${i}"></b></div>`).join(''))
  } else if (st === 'take') put(see, tag(slated(S.take.shot, num(S.take)), '<span id="tv"></span>'))
  else if (st === 'two') put(see, tag(pairOf(S.take, S.two)))
  else if (st === 'day') put(see, tag(`<span class="by" data-tip="All takes">${I('grid', 22)}${takes.length}</span>`))
  else put(see, '')
  see.style.left = (inTake() ? R.left : 16) + 'px'

  const away = REVIEW.includes(st), door = $('door'), next = slated(Stage.shot, Stage.n), mine = slated(p ? p.shot : '', p ? p.n : '')
  desk.classList.toggle('review', away)
  door.classList.toggle('rec', rec)
  $('halt').hidden = !rec
  put(door.querySelector('b'), rec ? next : I('back', 14) + 'Live')
  put(door.querySelector('small'), p ? I('playin', 16) : rec ? `${dot}<u data-secs></u>${[...taking()].map(square).join('')}` : '')
  door.querySelector('i>.cam').textContent = S.cam
  $('back').dataset.tip = p ? `Playing in ${dcc()}. Back to live (L)` : 'Back to live (L)'
  $('back').setAttribute('aria-label', rec ? `Recording ${Stage.shot} take ${Stage.n}. Back to live` : 'Back to live')

  put($('slate'), `<span id="slbl">${p ? I('playin', 22) : rec ? dot : I('slate', 22)}</span><b>${p ? mine : next}</b>${rec ? '<em id="secs"></em>' : ''}`)
  $('slate').disabled = rec || !!p
  $('slate').dataset.tip = p ? `Playing in ${dcc()}` : rec ? '' : 'Change the shot (T)'
  $('slate').setAttribute('aria-label', `${p ? 'Playing' : rec ? 'Recording' : 'Next is'} ${p ? called(p) : `${Stage.shot} take ${Stage.n}`}`)
  $('go').classList.toggle('empty', !rec && !p && !moving())
  $('go').dataset.tip = rec || p ? 'Stop (R)' : 'Record (R)'
  $('go').setAttribute('aria-label', rec ? 'Stop recording' : p ? 'Stop playing' : 'Record')

  const s = say(), r = Stage.room, a = kept.get(r.take), b = kept.get(r.other)
  put($('hub'), `<button data-do="stage" id="hubname" data-tip="The stage">${esc(Stage.name)}</button>` +
    (a && s.cls === 'mid' ? '' : `<button data-do="${s.act}" class="by ${s.cls}"${tipped(s.tip)}>${s.html}</button>`) +
    (a ? `<button data-do="roomlive" class="by"${tipped('This is on the big screen. Stop showing it')}>${I('screen', 15)}${b ? pairOf(a, b) : slated(a.shot, num(a))}${I('close', 12)}</button>` : ''))
  $('hub').style.right = away ? door.offsetWidth + 26 + 'px' : ''
}
const since = d => timecode(clockAt(d.weak)).slice(0, 5)
/** The one line that says how the stage is. */
function say() {
  const off = Stage.devices.find(d => d.moves && !d.online), bad = Stage.devices.find(ailing), here = Stage.devices.filter(d => d.online)
  if (off) return { html: square(off.moves) + I('lost', 15) + esc(off.name), tip: `${off.name} lost its link`, cls: 'lost', act: 'trouble:' + off.id }
  if (Stage.asks) return { html: I('pair', 16) + esc(Stage.asks.name), tip: Stage.asks.name + ' wants to join', cls: 'am', act: 'stage' }
  if (bad) return { html: square(bad.moves) + I('weak', 15) + esc(bad.name), tip: recording() && bad.moves ? `Camera ${bad.moves} is losing motion` : `${bad.name} stutters since ${since(bad)}`, cls: 'am', act: 'trouble:' + bad.id }
  return { html: here.length ? here.map(d => I(glyph(d), 16)).join('') : I('pair', 16), tip: here.length ? plural(here.length, 'device') : 'No phone or tablet here', cls: 'mid', act: 'stage' }
}

// ---------- time in a take ----------
const strips = new Map
/** Small pictures along a take. */
function film(t, cam, n, h) {
  const key = [t.id, t.films.length, cam, n].join()
  let c = strips.get(key)
  if (c) return c
  c = document.createElement('canvas')
  const w = Math.round(72 * R.small)
  c.width = n * (w + 2)
  c.height = 72
  const ink = c.getContext('2d')
  for (let i = 0; i < (filmed(t) ? n : 1); i++) {
    Films.one(t, subOf(t, cam), (i + .5) / n * t.s, 180).then(p => p && ink.drawImage(p, i * (w + 2), 0, w, 72))
  }
  strips.set(key, c)
  if (strips.size > 24) strips.delete(strips.keys().next().value)
  return c
}
const PLAY = '<svg width="14" height="16" viewBox="0 0 14 16" fill="#fff"><path d="M1 0l13 8-13 8z"/></svg>'
const PAUSE = '<svg width="14" height="16" viewBox="0 0 14 16" fill="#fff"><path d="M1 0h4v16H1zM9 0h4v16H9z"/></svg>'
const T = { left: 0, per: 1, end: 1 } // seconds to pixels
const band = () => clamp(R.w, 700, S.W - 32)
function strip() {
  const st = state()
  if (st !== 'take' && st !== 'two') return
  const two = st === 'two', w = two ? S.W - 32 : band(), sh = R.sh, h = two ? 22 + 2 * sh : 56, a = S.take
  at($('strip'), { left: Math.round((S.W - w) / 2), top: 76 + (two ? R.ah : R.h) + 8, width: w, height: h })
  T.left = two ? 44 : 0
  const tw = w - 120 - T.left - (two ? 176 : 0)
  T.end = two ? Math.max(a.s, S.two.s + S.shift) : a.s
  T.per = tw / T.end
  const time = $('time'), key = [a.id, a.n, a.star, a.films.length, two && [S.two.id, S.two.n, S.two.star, S.two.films.length], S.tcam, S.shift, w, sh].join()
  if (time._k !== key) {
    time._k = key
    const end = (dir, tip, style, text) => `<span class="ends" data-end="${dir}" data-tip="${tip}" style="${style}">${text}</span>`
    time.innerHTML = two ? end(-1, 'First frame (Home)', `left:${T.left}px`, 0) + end(1, 'Last frame (End)', `left:${T.left + tw}px;transform:translateX(-100%)`, T.end.toFixed(1) + ' s')
      : end(-1, 'First frame (Home)', 'left:0', a.start) + end(1, 'Last frame (End)', 'right:0', a.start + a.frames - 1)
    for (const [t, shift, y, h] of two ? [[a, 0, 18, sh], [S.two, S.shift, 22 + sh, sh]] : [[a, 0, 20, 36]]) {
      const px = t.s * T.per, x = T.left + shift * T.per, c = film(t, camFor(t), Math.max(3, Math.round(px / (h * R.small))))
      at(c, { left: x, top: y, width: px, height: h })
      time.append(c)
      if (two) time.insertAdjacentHTML('beforeend', `<b style="left:0;top:${y + h / 2 - 9}px;width:32px;text-align:center">${num(t)}</b>`)
      for (const o of t.holes) time.insertAdjacentHTML('beforeend', `<i class="hole${o.why === 'link' ? ' cut' : ''}" data-tip="${esc(t.bad)}" style="left:${x + o.s * T.per - 1}px;top:${y}px;height:${h}px"></i>`)
    }
    time.insertAdjacentHTML('beforeend', '<div id="head"><b></b></div>')
  }
  const nums = $('nums')
  nums.hidden = !two
  if (two) put(nums, `<div style="top:${sh / 2 + 22 + sh - 16}px"><span class="mid by" data-tip="How much later the second take starts">${I('shift', 15)}</span>${btn('shift:-1', '−', 'btn')}<b>${S.shift ? (S.shift > 0 ? '+' : '−') + Math.abs(S.shift).toFixed(1) : '0'} s</b>${btn('shift:1', '+', 'btn')}</div>`)
}
const picks = (cams, all) => cams.length < 2 ? '' : `<div class="pick" role="group" aria-label="Camera">${all ? `<button data-do="tcam:*" class="wide${S.tcam === '*' ? ' on' : ''}"${tipped('Both cameras (0)')}>${cams.slice(0, 2)}</button>` : ''}${
  [...cams].map(c => `<button data-do="tcam:${c}" class="${(S.tcam === '*' && !all ? cams[0] : S.tcam) === c ? 'on' : ''}">${c}</button>`).join('')}</div>`
/** The note, and what can be done with the open take. */
function line() {
  const st = state(), el = $('line')
  if (st !== 'take' && st !== 'two') return
  const two = st === 'two', list = two ? [S.take, S.two] : [S.take], key = list.map(t => t.id).join()
  at(el, { left: two ? 16 : Math.round((S.W - band()) / 2), top: 76 + (two ? R.ah + 34 + 2 * R.sh : R.h + 68), width: two ? S.W - 32 : band(), height: 38 })
  if (el._k !== key) {
    el._k = key
    el.innerHTML = list.map((t, i) => `<div class="half"><button class="circle" data-do="circle:${i}"></button><label data-tip="Note (N)">${I('note', 16)}<input data-note="${i}" aria-label="Note" maxlength="500"></label></div>`).join('') + '<div id="acts"></div>'
  }
  el.querySelectorAll('.circle').forEach((b, i) => {
    put(b, ringed(list[i]))
    b.dataset.tip = list[i].star ? 'Take the circle off (C)' : 'Circle it (C)'
    b.setAttribute('aria-label', `Circle ${called(list[i])}`)
    b.setAttribute('aria-pressed', list[i].star)
  })
  el.querySelectorAll('input').forEach((o, i) => { if (o !== document.activeElement && o.value !== list[i].note) o.value = list[i].note })
  const r = Stage.room, shown = r.take === S.take.id && r.other === (two ? S.two.id : null)
  const show = recording() ? '' : ib('room', 'screen', shown ? 'This is on the big screen. Stop showing it (M)' : 'Show it on the big screen (M)', shown ? 'on' : '')
  const cams = picks([...S.take.cams].filter(c => !two || S.two.cams.includes(c)).join(''), two)
  put($('acts'), two ? show + (both() ? '' : ib('wipe', S.wipe == null ? 'over' : 'compare', S.wipe == null ? 'One over the other' : 'Side by side')) + cams
    : (free() && can('bake') && !S.take.sent ? ib('send', 'send', `Send to ${dcc()} (S)`, 'word', esc(dcc())) : '') + show + cams +
      (takes.length > 1 ? ib('compare', 'compare', 'Compare with the take before (V)') : '') + ib('more', 'more', 'More'))
}

// ---------- pictures of takes ----------
const made = { row: new Map, day: new Map }
/** The second a small picture shows: where somebody points, or a bit into the take, when it has begun. */
const secOf = t => S.secs.has(t) ? Math.min(S.secs.get(t), t.s - 1 / t.fps) : Math.min(5.4, t.s * .6)
function tile(t, where) {
  let el = made[where].get(t)
  if (!el) {
    el = document.createElement('div')
    el.className = 'tile'
    el.tabIndex = 0
    el.setAttribute('role', 'button')
    el._t = t
    el.innerHTML = '<span class="p"><canvas></canvas><button class="box" data-do="pickone" aria-label="Select"></button><button class="put" data-do="star" aria-label="Circle"></button><span class="in"></span></span><span class="len"></span><span class="t"></span><span class="o"></span>'
    Pics.show(el.querySelector('canvas'), () => seen(t, where === 'row' ? camFor(t) : t.cams[0], secOf(t), { quick: !S.secs.has(t) }))
    made[where].set(t, el)
  }
  const flow = where === 'day' && flat(), w = where === 'row' ? R.tw : flow ? R.fw : R.dw, [p, len, cap, o] = el.children
  el.style.width = w + 'px'
  p.style.height = Math.round(w / R.small) + 'px'
  el.classList.toggle('on', where === 'row' && inTake() && (t === S.take || (S.view === 'two' && t === S.two)))
  el.classList.toggle('sel', S.picked.has(t))
  el.querySelector('.put').classList.toggle('on', t.star)
  const L = longest(t.shot), pc = s => clamp(s, 0, t.s) / L * 100
  put(len, `<i style="width:${pc(t.s)}%"></i>${t.holes.map(h => `<u class="${h.why === 'link' ? 'cut' : ''}" style="left:${pc(h.s)}%"></u>`).join('')}${S.secs.has(t) ? `<s style="left:${pc(S.secs.get(t))}%"></s>` : ''}`)
  put(cap, `<b>${flow ? slated(t.shot, num(t)) : num(t)}</b><span class="s">${t.s.toFixed(1)} s</span>`)
  const inn = p.querySelector('.in')
  put(inn, t.sent ? I('cube', 14) : '')
  inn.dataset.tip = t.sent ? 'In ' + dcc() : ''
  // While somebody searches, it says what was found.
  const q = where === 'day' ? S.find.trim() : '', has = x => q && String(x || '').toLowerCase().includes(q.toLowerCase())
  const found = [t.note, flow && Stage.titles[t.shot], t.bad].find(has)
  put(o, found ? esc(found).replace(new RegExp(esc(q).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'i'), m => `<mark>${m}</mark>`) : (t.bad ? badge(t) : '') + esc(t.note))
  o.dataset.tip = t.note.length > 24 ? t.note : ''
  el.setAttribute('aria-label', `${called(t)}, ${t.s.toFixed(1)} seconds${t.star ? ', circled' : ''}. ${[t.bad, t.note].filter(Boolean).join('. ')}`)
  return el
}
/** The place the next take goes to. While recording it is the take. */
const nextEl = {}
function nextTile(where) {
  let el = nextEl[where]
  if (!el) {
    el = nextEl[where] = document.createElement('div')
    el.className = 'tile next'
    el.innerHTML = '<span class="p"><canvas></canvas></span><span class="len"></span><span class="t"></span>'
    Pics.show(el.querySelector('canvas'), () => now(S.cam))
  }
  const w = where === 'row' ? R.tw : R.dw
  el.style.width = w + 'px'
  el.children[0].style.height = Math.round(w / R.small) + 'px'
  el.classList.add('hot')
  put(el.children[2], `<b class="by">${dot}${Stage.n}</b><span class="s" data-secs></span>`)
  return el
}
const camEls = {}
function camTile(c) {
  let el = camEls[c.id]
  if (!el) {
    el = camEls[c.id] = document.createElement('div')
    el.className = 'tile'
    el.tabIndex = 0
    el.setAttribute('role', 'button')
    el.dataset.do = 'cam:' + c.id
    el.innerHTML = '<span class="p"><canvas></canvas></span><span class="len"></span><span class="t"></span><span class="o"></span>'
    Pics.show(el.querySelector('canvas'), () => now(c.id))
  }
  const d = holderOf(c.id), hot = recording() && !!d, wrong = d && (!d.online ? 'lost' : ailing(d) ? 'weak' : ''), o = el.children[3]
  el.style.width = R.tw + 'px'
  el.children[0].style.height = R.th + 'px'
  el.classList.toggle('on', S.view === 'live' && S.cam === c.id)
  el.classList.toggle('hot', hot)
  put(el.children[2], `${square(c.id)}<b>${esc(c.name)}</b>`)
  put(o, `<span class="by" data-tip="${esc(!d ? 'Nobody moves it' : wrong ? `${d.name} ${d.online ? 'stutters' : 'lost its link'}` : '')}">${hot ? dot : ''}${I(!d ? 'nobody' : wrong || glyph(d), 13)}<span>${d ? esc(d.name) : Stage.devices.length ? 'No device' : ''}</span></span>`)
  o.className = 'o' + (wrong === 'lost' ? ' lost' : wrong ? ' am' : '')
  el.setAttribute('aria-label', `Camera ${c.id}, ${c.name}`)
  return el
}
$('every').innerHTML = I('grid', 26)
let shownIn = ''
function row() {
  const st = state(), old = st === 'take' || st === 'two', shot = old ? S.take.shot : Stage.shot, list = inShot(shot), room = clamp(Stage.cams.length, 1, 3)
  const cw = room * R.tw + (room - 1) * 12, door = R.th + 18, running = shot === Stage.shot && recording()
  const wide = S.W - 32 - door - (old ? 0 : cw + 26), many = (list.length + running) * (R.tw + 12) - 12 > wide
  $('row').style.height = R.rowH - 10 + 'px'
  $('cams').hidden = $('camhead').hidden = old || !Stage.cams.length
  at($('every'), { top: 30, width: R.th, height: R.th })
  at($('shots'), { left: door, width: many ? Math.floor((wide + 12) / (R.tw + 12)) * (R.tw + 12) - 12 : wide })
  at($('cams'), { top: 30, maxWidth: cw })
  at($('camhead'), { width: cw })
  // Circled takes that scrolled out of the row are one click away.
  const stars = many ? list.filter(t => t.star).slice(-3) : [], hop = n => {
    const k = shotBeside(n), a = `<svg width="7" height="12" viewBox="0 0 7 12" fill="none" stroke="currentColor" stroke-width="2"><path d="${n < 0 ? 'M6 1L1 6l5 5' : 'M1 1l5 5-5 5'}"/></svg>`
    return k ? `<button data-do="shot:${n}" class="hop" data-tip="The shot ${n < 0 ? 'before ({)' : 'after (})'}">${n < 0 ? a + k.shot : k.shot + a}</button>` : ''
  }
  put($('shothead'), `<b>${shot}</b><span class="mid">${esc(Stage.titles[shot] || '')}</span>${old ? hop(-1) + hop(1) : ''}${
    stars.map(t => `<button data-do="see:${t.id}" class="ringed" data-tip="${called(t)}" aria-label="Open take ${t.n}">${num(t)}</button>`).join('')}`)
  put($('camhead'), `<b class="by">${I('live', 15)}Live</b>`)
  const els = list.map(t => tile(t, 'row')), box = $('tiles')
  if (running) els.push(nextTile('row'))
  order(box, els)
  const key = [shot, list.length, st, S.take && S.take.id, S.two && S.two.id, running].join()
  if (key !== shownIn) {
    shownIn = key
    const on = [...box.querySelectorAll('.tile.on')]
    if (on.length) {
      const a = on[0].offsetLeft - 3, b = on.at(-1).offsetLeft + R.tw + 3 - box.clientWidth
      box.scrollLeft = clamp(box.scrollLeft, b, Math.max(a, b))
    } else box.scrollLeft = 1e5
  }
  order($('cams'), Stage.cams.map(camTile))
}

// ---------- all takes ----------
$('look').insertAdjacentHTML('afterbegin', I('find', 17))
const FILTERS = { all: ['All takes', () => true, 'grid'], star: ['Circled', t => t.star, 'ring'], note: ['With a note', t => t.note, 'note'], bad: ['With a problem', t => t.bad, 'weak'], out: ['Not in ', t => !t.sent, 'unsent'] }
const lensOf = t => t.mm ? `${Math.round(t.mm)} mm` : ''
function matches(t) {
  const q = S.find.trim().toLowerCase()
  return !q || [t.shot, called(t), t.name, Stage.titles[t.shot], t.note, t.bad, lensOf(t)].some(x => String(x || '').toLowerCase().includes(q))
}
const flat = () => S.filter !== 'all' || !!S.find.trim()
/** Newest day first, in it the newest shot, in that the takes by number. */
const byDay = (a, b) => a.day - b.day || (a.shot === b.shot ? a.n - b.n : byShot(a.shot, b.shot))
const byShot = (a, b) => parseInt(b) - parseInt(a) || b.length - a.length || (b > a ? 1 : -1)
const listed = () => takes.filter(t => matches(t) && FILTERS[S.filter][1](t)).sort(byDay)
function day() {
  if (state() !== 'day') return
  desk.classList.toggle('picking', S.picked.size > 0)
  $('dayhead').hidden = !takes.length
  const found = takes.filter(matches), list = listed(), days = [...new Set(list.map(t => t.day))], run = recording() && !flat()
  if (run && !days.includes(0)) days.unshift(0)
  put($('filters'), Object.entries(FILTERS).map(([k, [name, f, icon]]) => {
    const n = found.filter(f).length
    return (n || k === S.filter) && (k !== 'out' || can('bake')) ? ib('filter:' + k, icon, name + (k === 'out' ? dcc() : ''), k === S.filter ? 'on' : '', n) : ''
  }).join(''))
  if (flat()) { // as large as they fit without scrolling
    const counts = days.map(d => list.filter(t => t.day === d).length), room = S.H - 76 - 58 - 30, most = clamp(Math.round((S.W - 32) / 180), 6, 14)
    for (let c = 3; c <= most; c++) {
      R.fw = Math.floor((S.W - 44 - (c - 1) * 12) / c)
      if (counts.reduce((a, n) => a + 66 + Math.ceil(n / c) * (R.fw / R.small + 78), 0) <= room) break
    }
  }
  const wall = $('wall'), key = [list.map(t => t.id + t.shot + t.n + t.day).join(), JSON.stringify(Stage.titles), S.filter, S.find, S.W, S.H, R.dw, run, Stage.shot].join('|')
  if (wall._k !== key) {
    wall._k = key
    const y = wall.scrollTop, out = [], add = (cls, html) => { const el = document.createElement('div'); el.className = cls; el.innerHTML = html; out.push(el); return el }
    for (const d of days) {
      const of = list.filter(t => t.day === d), shots = [...new Set(of.map(t => t.shot))], h = document.createElement('h2')
      if (run && !d && !shots.includes(Stage.shot)) shots.push(Stage.shot)
      h.innerHTML = `${dayName(d, of[0])}<span>${of.length}</span><em data-day="${d}"></em>`
      out.push(h)
      if (flat()) { add('run flow', '').append(...of.map(t => tile(t, 'day'))); continue }
      for (const s of shots.sort(byShot)) {
        const here = of.filter(t => t.shot === s), t = here[0], facts = t ? [lensOf(t), t.stop ? `f/${fstop(t.stop)}` : '', timecode(t.tc).slice(0, 5)].filter(Boolean).join('&ensp;') : ''
        const run_ = add('shot', `<div><b>${s}</b><span class="title">${esc(Stage.titles[s] || '')}</span><span class="mid">${facts}</span></div><div class="run"></div>`).lastChild
        run_.append(...here.map(t => tile(t, 'day')))
        if (run && !d && s === Stage.shot) run_.append(nextTile('day'))
      }
    }
    if (!list.length && !run) add('none', takes.length ? S.find ? `Nothing for "${esc(S.find)}"` : 'Nothing here' : 'No takes yet')
    wall.replaceChildren(...out)
    wall.scrollTop = y
  } else {
    list.forEach(t => tile(t, 'day'))
    if (run) nextTile('day')
  }
  wall.querySelectorAll('[data-day]').forEach(e => {
    const n = S.filter === 'star' && free() && can('bake') && !S.picked.size ? list.filter(t => t.day === +e.dataset.day && !t.sent).length : 0
    put(e, n ? ib('sendall:' + e.dataset.day, 'send', `Send ${n} to ${dcc()}`, 'btn', n) : '')
  })
}
/** What can be done with the takes that are picked. */
function bar() {
  const el = $('bar'), P = [...S.picked], n = P.length, all = P.every(t => t.star)
  el.hidden = state() !== 'day' || !n
  if (el.hidden) return
  put(el, `<span class="by">${I('takes')}<b>${n}</b><u class="mid">${P.reduce((a, t) => a + t.s, 0).toFixed(1)} s</u></span>${ib('clear', 'close', 'Clear (Esc)', 'plain')}<span class="gap"></span>` +
    (n === 2 ? ib('comparepicked', 'compare', 'Compare (V)') : '') + ib('starpicked', 'ring', all ? 'Take the circle off (C)' : 'Circle (C)') + ib('rename', 'rename', n > 1 ? 'Move to a shot' : 'Rename') +
    ib('export', 'export', 'Export') + ib('remove', 'trash', 'Remove (Del)') + (free() && can('bake') ? ib('sendpicked', 'send', `Send to ${dcc()} (S)`, 'main', esc(dcc())) : ''))
}

// ---------- beside the picture: devices, or what is wrong ----------
/** The pairing code as a picture. One path, so there are no seams between the squares. */
function qr() {
  const rows = Link.desk && Link.desk.pairing.qr || []
  const d = rows.map((r, y) => [...r.matchAll(/1+/g)].map(m => `M${m.index + 2} ${y + 2}h${m[0].length}v1h-${m[0].length}z`).join('')).join('')
  return `<svg class="qrcode" role="img" aria-label="Pairing code to scan" viewBox="0 0 ${rows.length + 4} ${rows.length + 4}" shape-rendering="crispEdges"><path d="M0 0h999v999H0z" fill="#fff"/><path d="${d}"/></svg>`
}
const code = () => (Link.desk ? Link.desk.pairing.code : '').replace(/^(\d{3})(\d{3})$/, '$1 $2')
const copyLink = () => ib('copylink', 'copy', 'Copy the link, for a Raspberry Pi or a script')
const address = () => Link.desk ? Link.desk.pairing.address : ''
const hurt = d => takes.filter(t => !t.day && t.holes.some(h => h.who === d.name)).reverse()
function side() {
  const el = $('side'), st = state()
  if (st !== 'side' && st !== 'first') return
  el.className = st === 'first' ? 'code' : ''
  at(el, st === 'first' ? { width: CODE, right: S.W - R.x - R.w, height: R.h } : { width: R.side, right: '', height: '' })
  if (st === 'first') return put(el, `<h2>Scan with the MotionStage app</h2>${qr()}<div class="by" data-tip="Or type this in the app">${I('keyboard', 22)}<div><span class="mid">${address()}</span><b>${code()}</b></div>${copyLink()}</div>`)
  const d = Stage.devices.find(o => o.id === S.about)
  if (S.panel === 'trouble' && !d) S.panel = 'stage'
  if (put(el, S.panel === 'trouble' ? troublePanel(d) : stagePanel())) {
    el.querySelectorAll('canvas[data-th]').forEach(c => {
      const t = kept.get(c.dataset.th), h = t.holes[0]
      Films.one(t, h.cam ? subOf(t, h.cam) : t.subs[0], h.s, 180).then(p => p && c.getContext('2d').drawImage(p, 0, 0, c.width, c.height))
    })
  }
}
function troublePanel(d) {
  const H = hurt(d), spare = Stage.devices.find(o => o.online && !o.moves && o !== d), c = d.moves, ill = !d.online ? 'lost' : ailing(d) ? 'weak' : ''
  let h = `<div class="xs">${ib('live', 'close', 'Close (Esc)')}</div><h2 class="by">${square(c)}<span class="${ill === 'weak' ? 'am' : ill}">${I(ill || 'good', 20)}</span>${esc(d.name)}</h2>`
  if (!d.online) h += `<p class="lost">Link lost</p><p><b>Wake it, or check its Wi-Fi.</b></p>${c ? `<p>Camera ${c} holds still until it is back.</p>` : ''}`
  else if (ill) h += `<p class="am">Weak Wi-Fi since ${since(d)}</p><p><b>Bring it closer to the router.</b></p>`
  const smaller = d.online && (d.small ? btn('smaller:' + d.id, I('full') + 'Full pictures again', 'btn by') : ill ? btn('smaller:' + d.id, I('smaller') + 'Smaller pictures', 'btn by') : '')
  const pass = ill && spare && c && !recording() ? `<button data-do="give:${c}:${spare.id}" class="btn by"${tipped(`Give camera ${c} to ${spare.name}`)}>${square(c)}${I('give', 14)}${I(glyph(spare))}${esc(spare.name)}</button>` : ''
  if (smaller || pass) h += `<div class="btns">${smaller || ''}${pass}</div>`
  if (H.length) {
    h += `<div class="list" style="margin-top:20px">${H.slice(0, S.H > 860 ? 5 : 3).map(t => `<button data-do="hurt:${t.id}" aria-label="Open ${called(t)}, ${esc(t.bad)}"><canvas data-th="${t.id}" width="${Math.round(72 * R.small)}" height="72" style="width:${Math.round(36 * R.small)}px"></canvas><span class="grow"><b>${slated(t.shot, num(t))}</b>${badge(t, true)}</span></button>`).join('')}</div>`
  }
  return h
}
function stagePanel() {
  const spare = Stage.cams.find(c => !holderOf(c.id)), rec = recording(), asks = Stage.asks
  let h = `<div class="xs">${ib('settings', 'sliders', 'Hub settings', S.set ? 'on' : '')}${ib('live', 'close', 'Close (Esc)')}</div><h2>${esc(Stage.name)}</h2><div class="list">`
  if (asks) h += `<div class="asks"><span class="grow by am">${I('pair', 20)}<span><b>${esc(asks.name)}</b>wants to join</span></span>${spare && !rec ? `<button data-do="letin:${spare.id}" class="sq on"${tipped(`Let it move camera ${spare.id}`)}>${spare.id}</button>` : ''}${ib('letin:', 'eye', 'Let it watch', 'sq')}${ib('letin:no', 'close', 'Not now', 'sq')}</div>`
  h += Stage.devices.map(d => {
    const m = S.move && S.move.id === d.id ? holderOf(S.move.cam) : null, c = m && S.move.cam
    if (m) return `<div><span class="grow"><b>Give ${c} to ${esc(d.name)}?</b><span class="mid">${esc(m.name)} lets go of it</span></span>${ib(`give:${c}:${d.id}`, 'yes', `Give camera ${c} to ${d.name}`, 'sq on')}${ib('giveno', 'close', 'No', 'sq')}</div>`
    const ill = d.online ? ailing(d) ? 'weak' : '' : d.moves ? 'lost' : '', what = d.moves ? `Moves ${d.moves}` : d.thing ? `Moves ${d.thing}` : d.watches ? `Watches ${d.watches}` : 'Connected'
    const facts = !d.online ? '' : (d.moves ? '' : d.thing ? I('cube', 13) + esc(d.thing) : d.watches ? I('eye', 13) + d.watches : '') + (d.rtt != null ? ` ${d.rtt} ms` : '')
    return `<div class="${d.online || d.moves ? '' : 'away'}"><button class="grow by" data-do="trouble:${d.id}">${I(glyph(d), 20)}<span><b>${esc(d.name)}</b><span class="by ${ill === 'weak' ? 'am' : ill || 'mid'}" data-tip="${esc(d.online ? what : d.moves ? 'Link lost' : 'Not here')}">${ill ? I(ill, 13) : ''}${facts}</span></span></button>${
      rec ? '' : d.online ? `<span class="pick">${Stage.cams.slice(0, 4).map(c => `<button data-do="letter:${c.id}:${d.id}" class="${d.moves === c.id ? 'on' : ''}"${tipped(d.moves === c.id ? `Take camera ${c.id} away` : `Give it camera ${c.id}`)}>${c.id}</button>`).join('')}</span>` : btn('forget:' + d.id, 'Forget', 'btn small')}</div>`
  }).join('') + '</div>'
  return asks ? h : h + `<div class="qr" data-tip="Scan with the app, or type the code">${qr()}<div>${I('pair', 26)}<span class="by"><b>${code()}</b>${copyLink()}</span></div></div>`
}

// ---------- under the picture: settings, or how the connections have been ----------
const JOIN = ['Code, or ask me', 'Anyone on this network'], QUALITY = ['Full, as they ask', 'Smaller, 30 fps', 'Smallest, 24 fps']
const space = b => b == null ? '' : b > 1e12 ? (b / 1e12).toFixed(1) + ' TB' : Math.round(b / 1e9) + ' GB'
const signalOn = () => S.panel === 'trouble' || (S.panel === 'stage' && !S.set && S.H - R.rowH - 76 - R.h > 184)
function under() {
  const el = $('under')
  if (state() !== 'side') return
  const lines = signalOn(), k = Link.desk
  at(el, { left: 0, top: 76 + R.h + (lines ? 10 : 2), width: R.aw, height: 180 })
  $('chart').toggleAttribute('hidden', !lines)
  $('set').hidden = S.panel !== 'stage' || !S.set
  if (lines) return chart()
  if (!S.set || !k) return
  const rec = recording(), change = (act, v) => rec ? `<b>${esc(v)}</b>` : btn(act, `<b>${esc(v)}</b>`)
  const power = S.sure ? `<span>${S.sure === 'restart' ? 'Devices drop off briefly.' : 'Everybody is cut off.'}</span> ${btn('sure', S.sure === 'restart' ? '<b>Restart</b>' : '<b>Stop</b>')} ${ib('unsure', 'close', 'No')}`
    : (can('restart') ? btn('restart', '<b>Restart hub</b>') + '<span style="width:12px"></span>' : '') + btn('stop', '<b>Stop hub</b>')
  put($('set'), [
    ['rename', 'Stage name', S.naming && !rec ? `<input id="stagename" maxlength="60" aria-label="Stage name" value="${esc(Stage.name)}">` : change('name', Stage.name)],
    ['folder', 'Takes are kept here', `<button data-do="folder" data-tip="${esc(k.folder)}"><b>${esc(k.folder.split(/[/\\]/).slice(-2).join('/'))}</b></button><span class="mid" data-tip="Room left">${space(k.free)}</span>`],
    ['picture', 'Pictures to devices', change('quality', QUALITY[k.picture])],
    ['cube', 'DCC', `<b>${esc(Stage.program || 'Nothing is connected')}</b>`],
    ['file', 'Open file', `<b>${esc(Stage.file)}</b>`],
    ['lock', 'Who may join', change('join', JOIN[+k.open])],
    ['net', 'Address and port', `<b>${esc(k.pairing.address)}:${k.pairing.port}</b>`],
    ['screen', 'A window for the big screen', btn('bigscreen', '<b>Open the big screen</b>')],
    rec ? null : ['power', 'The hub', power],
  ].map(r => r ? `<div data-tip="${esc(r[1])}">${I(r[0], 16)}${r[2]}</div>` : '<div></div>').join(''))
}

let signals = null // the last half hour, one value a second, newest last
async function fetchSignals() {
  try { signals = await Link.call('hub.signals') } catch (e) { return }
  if (state() === 'side' && signalOn()) chart()
}
/** How the connections have been, on one line of time with the takes. */
function chart() {
  const svg = $('chart'), W = R.aw, X0 = 118, X1 = W - 238, span = 27 * 60, t1 = tod(), t0 = t1 - span, X = t => X0 + (t - t0) / span * (X1 - X0)
  const first = S.panel === 'trouble' ? Stage.devices.find(o => o.id === S.about) : null, rest = Stage.devices.filter(d => d !== first && d.online)
  svg.setAttribute('width', W)
  svg.setAttribute('height', 180)
  let y = 22, last = ''
  let o = [['trip', 24, 'Time there and back'], ['gap', 104, 'Motion lost'], ['picture', 164, 'Pictures a second']]
    .map(([n, x, w]) => `<g data-tip="${w}" color="#D0D2D5"><rect x="${X1 + x}" y="0" width="24" height="16" fill="transparent"/>${I(n, 13, `x="${X1 + x}" y="1"`)}</g>`).join('')
  let right = -1e3
  for (const t of takes.filter(t => !t.day && t.tc > t0 && t.tc < t1)) {
    const a = X(t.tc), w = Math.max(4, t.s / span * (X1 - X0)), name = (last !== t.shot ? t.shot + ' ' : '') + t.n
    o += `<rect x="${a}" y="18" width="${w}" height="TALL" fill="#3a3c40"/>`
    const half = 3.5 * name.length, x = Math.min(a + w / 2, X1 + 14 - half) // not over the icons on the right
    if (x - half - right > 6) { o += `<text x="${x}" y="12" text-anchor="middle">${name}</text>`; right = x + half; last = t.shot }
  }
  // The worst value of each stretch, so that short trouble does not disappear between two points.
  const curve = (list = [], h, max, k) => {
    const n = 220, per = span / n
    let p = '', gap = true
    for (let i = 0; i < n; i++) {
      const part = list.slice(Math.max(0, Math.round(list.length - span + i * per)), Math.max(0, Math.round(list.length - span + (i + 1) * per))), v = Math.max(-1, ...part)
      if (v < 0) { gap = true; continue }
      p += `${gap ? 'M' : 'L'}${(X0 + (i + 1) / n * (X1 - X0)).toFixed(1)} ${(k - Math.min(1, v / max) * h).toFixed(1)}`
      gap = false
    }
    return p
  }
  const lane = (name, h, list, bad, ...values) => {
    const k = y + h - 5, col = bad ? '#FFB02E' : '#fff', mid = y + h / 2 + 4
    o += `<text x="16" y="${mid}" style="fill:#fff;font-weight:600">${esc(name.length > 14 ? name.slice(0, 13) + '…' : name)}</text><path d="${curve(list, h - 9, bad || h > 40 ? 170 : 90, k)}" fill="none" stroke="${col}" stroke-width="1.5"/><path d="M16 ${y + h}H${W - 12}" stroke="rgba(255,255,255,.14)"/>` +
      [24, 104, 164].map((dx, i) => values[i] == null ? '' : `<text x="${X1 + dx}" y="${mid}" style="fill:${col}${bad ? ';font-weight:600;font-size:15px' : ''}">${values[i]}</text>`).join('')
    y += h
  }
  const of = d => signals && signals.devices[d.id] ? signals.devices[d.id].rtt : [], nowOf = d => d.online && d.rtt != null ? [`${d.rtt} ms`, `${d.loss} %`, d.fps ? `${d.fps} fps` : null] : []
  if (first) lane(first.name, 58, of(first), ailing(first), ...nowOf(first))
  for (const d of rest.slice(0, first ? 2 : 4)) lane(d.name, first ? 24 : 28, of(d), ailing(d), ...nowOf(d))
  const ms = Link.desk && Link.desk.host_ms
  if (Stage.host) lane(dcc(), 24, signals ? signals.host : [], false, ms == null ? null : `${ms} ms`)
  const weak = first && first.weak != null ? clockAt(first.weak) : null
  for (let m = Math.ceil(t0 / 300) * 300; m < t1 - 60; m += 300) if (weak == null || Math.abs(X(m) - X(weak)) > 44) o += `<text x="${X(m)}" y="${y + 16}" text-anchor="middle">${timecode((m + DAY) % DAY).slice(0, 5)}</text>`
  if (weak > t0) o += `<text x="${X(weak)}" y="${y + 16}" text-anchor="middle" style="fill:#FFB02E;font-weight:600">${since(first)}</text>`
  svg.innerHTML = o.replaceAll('TALL', Math.max(0, y - 16))
}

function mon() {
  const el = $('mon'), on = S.mon && (S.view === 'live' || S.view === 'take'), c = (a, i, l, v) => ib(a, i, l, v ? 'on' : '')
  el.hidden = !on
  if (!on) return
  el.style.right = Math.max(0, S.W - R.x - R.w) + (state() === 'first' ? CODE : 0) + 'px'
  const own = S.view === 'take' ? shapeOf(S.take, camFor(S.take)) : (camOf(S.cam) || { asp: 16 / 9 }).asp
  const shapes = [[0, 'Full'], ...[2.39, 1.85, 16 / 9].filter(a => Math.abs(a - own) > .02).slice(0, 2).map(a => [a, a === 16 / 9 ? '16:9' : a])]
  put(el, `<div class="grid five">${c('peak', 'peak', 'Peaking', S.peak)}${c('mode:1', 'falsec', 'False color', S.mode === 1)}${c('mode:2', 'zebra', 'Zebra', S.mode === 2)}${c('thirds', 'thirds', 'Thirds', S.thirds)}${c('safe', 'safe', 'Safe area', S.safe)}</div>
    <div class="grid">${shapes.map(([a, name]) => btn('asp:' + a, name, S.asp === a ? 'on' : '')).join('')}</div>`)
}

// ---------- the moment after a take ----------
function card() {
  const el = $('card'), t = S.card
  el.hidden = !(t && state() === 'live' && takes.includes(t))
  if (el.hidden) { el._k = ''; return }
  at(el, { left: S.W / 2, top: 76 + R.h - 60 - 14 })
  const key = t.id + S.noting + t.films.length
  if (el._k !== key) {
    el._k = key
    const w = Math.round(48 * R.small)
    el.innerHTML = `<canvas width="${2 * w}" height="96" style="width:${w}px"></canvas><div><b></b><span></span></div>` + (S.noting ? '<input id="cardnote" aria-label="Note" maxlength="500">' : ib('card:play', 'play', 'Play it') + btn('card:star', '') + ib('card:note', 'note', 'Note (N)'))
    const c = el.firstChild
    Films.one(t, t.subs[0], t.s * .6, 180).then(p => p && c.getContext('2d').drawImage(p, 0, 0, c.width, c.height))
    if (S.noting) { $('cardnote').value = t.note; $('cardnote').focus() }
  }
  const [secs, more] = el.children[1].children
  put(secs, `${S.noting ? slated(t.shot, num(t)) + '&ensp;' : ''}${t.s.toFixed(1)} s`)
  put(more, t.bad ? badge(t) : esc(t.note.slice(0, 46)))
  const b = el.querySelector('[data-do="card:star"]')
  if (b) {
    put(b, ringed(t))
    b.dataset.tip = t.star ? 'Take the circle off (C)' : 'Circle it (C)'
    b.setAttribute('aria-label', `Circle ${called(t)}`)
  }
}

// ---------- the big screen ----------
/** How far into its take the big screen is. Without anybody at the controls it goes round. */
function roomTime() {
  const r = Stage.room, a = kept.get(r.take), b = kept.get(r.other), end = Math.max(a ? a.s : 1, b ? b.s + r.shift : 0), t = r.t + r.speed * (Link.now() - r.at) / 1e6
  return r.speed ? ((t % end) + end) % end : clamp(t, 0, end)
}
const roomCam = () => { const c = Stage.cams.find(c => c.sub === Stage.room.subject); return c ? c.id : S.cam }
/** Draws it into an element: a window of its own on the big screen, or this page when nobody uses it. `cam` is the live camera. */
function room(el, cam) {
  const r = Stage.room, a = kept.get(r.take) || null, b = a && kept.get(r.other) || null, rec = recording(), on = Link.state === 'on' && !!Link.doc
  const c = camOf(cam), other = Stage.cams.find(c => c.id !== cam && holderOf(c.id)), ang = t => t.subs.includes(r.angle) ? letterOf(r.angle) : t.cams[0]
  const key = [on, a && [a.id, a.star, a.films.length], b && [b.id, b.star, b.films.length], r.angle, rec, cam, other && other.id, Stage.shot, Stage.n].join()
  if (el._k !== key) {
    el._k = key
    const shape = a ? shapeOf(a, ang(a)) : c ? c.asp : 16 / 9
    el.className = 'room' + (rec ? ' rec' : b ? ' pair' : a ? ' old' : ' live') + (shape < 2.1 ? ' high' : '')
    el.style.setProperty('--a', shape)
    el.querySelectorAll('canvas').forEach(c => Pics.drop(c))
    if (!on || (!a && !c)) { el.innerHTML = ''; return }
    el.innerHTML = `<div class="in">${b ? [a, b].map((t, i) => `<div class="two" style="${i ? 'right' : 'left'}:0"><canvas></canvas><b>${square(ang(t))}${slated(t.shot, num(t))}</b></div>`).join('') : `<div class="main ${rec && holderOf(cam) ? 'rec' : a ? 'take' : ''}"><canvas></canvas></div>`}
      <div class="band"><b>${b ? '' : a ? square(ang(a)) + slated(a.shot, num(a)) : square(cam) + slated(Stage.shot, Stage.n)}</b><b class="x1"></b></div>
      <div class="under"><b class="x2"></b><span class="x3"></span></div>${!a && other ? `<div class="b ${rec ? 'rec' : ''}"><canvas></canvas><em></em></div>` : ''}</div>`
    const cv = [...el.querySelectorAll('canvas')]
    if (a) {
      Pics.show(cv[0], () => seen(a, ang(a), roomTime(), { ahead: r.speed }), { big: true })
      if (b) Pics.show(cv[1], () => seen(b, ang(b), roomTime() - r.shift, { ahead: r.speed }), { big: true })
    } else {
      Pics.show(cv[0], () => now(cam), { big: true })
      if (cv[1]) Pics.show(cv[1], () => now(other.id))
    }
  }
  const $1 = q => el.querySelector(q)
  if (!$1('.band')) return
  const v = a ? lensAt(a, ang(a), roomTime()) : lensNow(cam), em = $1('.b em')
  $1('.x1').textContent = rec ? rolled().toFixed(1) + ' s' : a ? clamp(roomTime(), 0, a.s).toFixed(1) + ' s' : ''
  $1('.x2').textContent = a ? 'Review' : timecode(tod(), Link.doc.timeline.fps)
  put($1('.x3'), lensWords(v).map(w => `<i>${w}</i>`).join(''))
  if (em && other) {
    const d = holderOf(other.id), bad = d && (ailing(d) || !d.online)
    put(em, square(other.id) + (bad ? I(d.online ? 'weak' : 'lost') : esc(other.name)))
    em.className = bad ? d.online ? 'am' : 'lost' : ''
  }
}
const lensWords = v => [v.at != null && (v.at === Infinity ? 'All sharp' : metres(v.at) + ' m'), v.mm != null && Math.round(v.mm) + ' mm', v.stop != null && 'f/' + fstop(v.stop)].filter(Boolean)

// ---------- draw everything that changed ----------
function gone() {
  const why = Link.state === 'restart' ? [I('restart', 44), 'The hub is restarting', ''] : Link.state === 'key' ? [I('lock', 44), 'Open this page from your 3D software', 'The Hub page button is in its MotionStage panel.']
    : Link.state === 'stop' ? [I('power', 44), 'The hub has stopped', `Start it again from ${esc(Stage.program ? dcc() : 'your 3D software')}.`] : null
  put($('gone'), why ? `${why[0]}<b>${why[1]}</b><span class="mid">${why[2]}</span>` : '')
  $('bar').hidden = $('card').hidden = $('mon').hidden = $('full').hidden = true
}
function paint() {
  dirty = false
  const st = state(), has = SHOWN[st].split(' ')
  desk.dataset.rec = +recording()
  desk.dataset.play = +!!Stage.play
  desk.dataset.state = st
  for (const p of PARTS) $(p).hidden = !has.includes(p)
  if (st === 'gone') return gone()
  layout()
  if (has.includes('pics')) pics()
  topLine(); strip(); line()
  if (has.includes('row')) row()
  day(); bar(); side(); under(); mon(); card()
  if (st !== 'day') desk.classList.remove('picking')
  $('full').hidden = !S.full
}

/** What moves without anybody touching it. */
const say3 = [['v0', v => v.at === Infinity ? 'All' : `${metres(v.at)}<small>m</small>`, 'at'], ['v1', v => `${Math.round(v.mm)}<small>mm</small>`, 'mm'], ['v2', v => `<small>f/</small>${fstop(v.stop)}`, 'stop']]
function tick() {
  const st = state(), live = st === 'live' || st === 'side' || st === 'first', tc = $('tc'), p = Stage.play
  const x = p ? timecode(p.tc + playedIn(p), p.fps) : timecode(tod(), Link.doc.timeline.fps)
  if (tc.textContent !== x) tc.textContent = x
  if (recording()) {
    const s = rolled().toFixed(1) + ' s'
    if ($('secs')) $('secs').textContent = s
    $('door').querySelector('em').textContent = x
    desk.querySelectorAll('[data-secs]').forEach(e => { e.textContent = s })
  }
  if (live && $('v0')) { const v = lensNow(S.cam); for (const [id, f, k] of say3) put($(id), v[k] == null ? '' : f(v)) }
  if (st === 'take' && $('tv')) put($('tv'), `${timecode(S.take.tc + S.t, S.take.fps)}<br>${lensWords(lensAt(S.take, camFor(S.take), S.t)).join('&ensp;')}`)
  if (inTake() && $('head')) {
    const head = $('head'), t = S.take, play = $('play')
    head.style.left = T.left + S.t * T.per + 'px'
    head.firstChild.textContent = st === 'two' ? S.t.toFixed(S.go ? 1 : 2) + ' s' : t.start + clamp(Math.floor(S.t * t.fps + .01), 0, t.frames - 1)
    if (put(play, S.go ? PAUSE : PLAY)) { play.dataset.tip = S.go ? 'Pause (space)' : 'Play (space)'; play.setAttribute('aria-label', S.go ? 'Pause' : 'Play') }
  }
}
/** Seconds into the take that the DCC is playing. */
function playedIn(t) {
  const l = Link.doc.timeline, f = l.state === 'stopped' ? l.frame : l.frame + Math.max(0, Link.now() - l.at) / 1e6 * l.fps
  return clamp((f - t.start) / t.fps, 0, t.s)
}
