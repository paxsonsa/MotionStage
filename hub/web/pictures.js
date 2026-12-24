'use strict'
// Moving pictures: the live cameras, the movies of takes, and drawing either one on a canvas.
const clamp = (v, a, b) => Math.min(b, Math.max(a, v))
// Pictures come in a few sizes, or every pixel of a window that is dragged larger would ask for a new one.
const STEPS = [180, 270, 360, 540, 720, 1080]
const sized = h => STEPS.find(s => s >= h * .92) || 1080

const hex = b => b.toString(16).padStart(2, '0')
/** H.264 comes with the length in front of each piece. Without a description, decoders want a start code there.
 *  Both take four bytes. Returns the name of the codec if the stream says it. */
function startCodes(b) {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength)
  let codec = ''
  for (let i = 0; i + 4 < b.length;) {
    const n = v.getUint32(i)
    v.setUint32(i, 1)
    if ((b[i + 4] & 31) === 7) codec = 'avc1.' + hex(b[i + 5]) + hex(b[i + 6]) + hex(b[i + 7])
    i += 4 + n
  }
  return codec
}

// ---------- what the cameras see now ----------
const Live = (() => {
  const open = new Map // by subject: what the hub was asked for, and the newest picture
  const wants = new Map
  let next = 0

  function ask(id, s) {
    Link.call('view.open', { subject: id, height: s.height, fps: s.fps }).catch(() => open.delete(id))
  }
  function shut(s) {
    if (s.dec && s.dec.state !== 'closed') s.dec.close()
    if (s.frame) s.frame.close()
  }
  function decoder(id, s, codec) {
    if (s.dec && s.dec.state !== 'closed') s.dec.close()
    const dec = s.dec = new VideoDecoder({
      output(f) {
        if (s.dec !== dec) return f.close()
        if (s.frame) s.frame.close()
        s.frame = f
        s.n++
      },
      error() { if (s.dec === dec) { s.dec = null; Link.call('view.key', { subject: id }).catch(() => {}) } } })
    s.codec = codec
    dec.configure({ codec, optimizeForLatency: true })
  }

  Link.picture = m => {
    if (m[0] !== 3) return
    const b = m.subarray(5), v = new DataView(b.buffer, b.byteOffset), key = b[3] & 1, handle = v.getUint16(0)
    const [id, s] = [...open].find(([id]) => Link.doc.subjects[id]?.handle === handle) || []
    if (!s) return
    const data = b.subarray(16), codec = startCodes(data)
    if (key && codec && (!s.dec || s.dec.state === 'closed' || s.codec !== codec || s.late)) { decoder(id, s, codec); s.late = false }
    if (!s.dec || s.late) return
    if (!key && s.dec.decodeQueueSize > 12) { // this computer cannot keep up, so start over with the next whole picture
      s.late = true
      return Link.call('view.key', { subject: id }).catch(() => {})
    }
    s.dec.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: s.sent++ * 1000, data }))
  }

  return {
    /** The newest picture of a camera. It stays open for as long as somebody keeps asking. */
    at(id, height, fps) {
      const w = wants.get(id) || { height: 0, fps: 0 }
      wants.set(id, { height: Math.max(w.height, sized(height)), fps: Math.max(w.fps, fps) })
      const s = open.get(id)
      return s && s.frame ? { img: s.frame, key: id + s.n } : null
    },
    settle(t) {
      if (t < next || Link.state !== 'on') return
      next = t + .2
      for (const [id, w] of wants) {
        let s = open.get(id)
        if (!s) { open.set(id, s = { ...w, frame: null, n: 0, sent: 0, big: t }); ask(id, s) }
        s.seen = t
        const more = w.height > s.height || w.fps > s.fps
        if (w.height === s.height && w.fps === s.fps) s.big = t
        else if (more || t - s.big > 2) { Object.assign(s, w, { big: t }); ask(id, s) }
      }
      for (const [id, s] of open) if (t - s.seen > 1.5 || !Link.doc.subjects[id]) this.close(id)
      wants.clear()
    },
    close(id) {
      shut(open.get(id))
      open.delete(id)
      Link.call('view.close', { subject: id }).catch(() => {})
    },
    /** Nobody is looking, or the hub is a new one. */
    stop() { for (const id of [...open.keys()]) this.close(id); wants.clear() },
  }
})()

// ---------- the movies of takes ----------
const Films = (() => {
  const u32 = (b, i) => new DataView(b.buffer, b.byteOffset).getUint32(i)
  const u64 = (b, i) => Number(new DataView(b.buffer, b.byteOffset).getBigUint64(i))
  const words = b => Array.from({ length: b.length >> 2 }, (_, i) => u32(b, i * 4))
  /** Goes down into the boxes of an MP4 by name. */
  const box = (b, ...names) => names.reduce((b, name) => {
    for (let i = 0; i + 8 <= b.length; i += u32(b, i)) {
      if (String.fromCharCode(...b.subarray(i + 4, i + 8)) === name) return b.subarray(i + 8, i + u32(b, i))
      if (u32(b, i) < 8) break
    }
    throw new Error('No ' + name + ' in this movie')
  }, b)

  /** Reads the index of a movie the hub wrote: where each picture is, and which frame of the take it belongs to. */
  async function load(url) {
    const head = await Link.bytes(url, 0, 63), ftyp = u32(head, 0)
    const moov = box(await Link.bytes(url, ftyp + u64(head, ftyp + 8)), 'moov')
    const stbl = box(moov, 'trak', 'mdia', 'minf', 'stbl'), avc1 = box(box(stbl, 'stsd').subarray(8), 'avc1')
    const avcC = box(avc1.subarray(78), 'avcC'), places = box(stbl, 'co64'), sizes = words(box(stbl, 'stsz')).slice(3)
    const keys = new Set(words(box(stbl, 'stss')).slice(2)), runs = words(box(stbl, 'stts')).slice(2)
    const m = { url, avcC, codec: 'avc1.' + hex(avcC[1]) + hex(avcC[2]) + hex(avcC[3]), pictures: [], groups: [], starts: [], frames: 0 }
    for (let i = 0, r = 0, left = runs[0]; i < sizes.length; i++) {
      while (!left) left = runs[r += 2]
      left--
      if (keys.has(i + 1)) m.groups.push([i, i])
      m.groups.at(-1)[1] = i
      m.pictures.push({ at: u64(places, 8 + i * 8), size: sizes[i], group: m.groups.length - 1 })
      m.starts.push(m.frames)
      m.frames += runs[r + 1] / 1000
    }
    return m
  }
  /** The picture that shows during a frame: the last one that started before it. */
  function during(m, frame) {
    let a = 0, b = m.starts.length - 1
    while (a < b) { const c = (a + b + 1) >> 1; m.starts[c] <= frame ? a = c : b = c - 1 }
    return a
  }

  const paper = new OffscreenCanvas(1, 1), ink = paper.getContext('2d')
  function shrink(f, height) {
    const h = Math.min(height, f.displayHeight), w = Math.round(f.displayWidth * h / f.displayHeight)
    paper.width = w; paper.height = h
    ink.imageSmoothingQuality = 'high'
    ink.drawImage(f, 0, 0, w, h)
    f.close()
    return paper.transferToImageBitmap()
  }

  const idle = [] // decoders that wait for the next group
  /** Decodes pictures that need nothing outside of the list. */
  async function decode(config, sign, list, height) {
    let d = idle.findIndex(d => d.sign === sign)
    if (d >= 0) d = idle.splice(d, 1)[0]
    else {
      d = { sign }
      d.dec = new VideoDecoder({ output: f => d.out.push(shrink(f, d.height)), error: () => {} })
      d.dec.configure(config)
    }
    d.out = []
    d.height = height
    list.forEach((data, i) => d.dec.decode(new EncodedVideoChunk({ type: i ? 'delta' : 'key', timestamp: i * 1000, data })))
    await d.dec.flush() // fails when something was wrong, and then this decoder is not used again
    idle.push(d)
    while (idle.length > 4) idle.shift().dec.close()
    return d.out
  }
  const signs = new Map
  async function group(m, g, height, quick) {
    const [first, last] = quick ? [m.groups[g][0], m.groups[g][0]] : m.groups[g]
    const a = m.pictures[first], z = m.pictures[last], b = await Link.bytes(m.url, a.at, z.at + z.size - 1)
    const sign = m.sign ||= m.codec + m.avcC.join()
    if (!signs.has(sign)) signs.set(sign, signs.size)
    return decode({ codec: m.codec, description: m.avcC }, signs.get(sign), m.pictures.slice(first, last + 1).map(p => b.subarray(p.at - a.at, p.at - a.at + p.size)), height)
  }

  // Decoded pictures, the least recently used go first.
  const kept = new Map
  const ROOM = 400e6
  let used = 0
  function keep(id, pics) {
    const bytes = pics.reduce((n, p) => n + p.width * p.height * 4, 0)
    kept.set(id, { pics, bytes })
    used += bytes
    for (const [old, o] of kept) {
      if (used < ROOM || old === id) break
      used -= o.bytes
      kept.delete(old)
      o.pics.forEach(p => p.close())
    }
  }
  function get(id) {
    const o = kept.get(id)
    if (o) { kept.delete(id); kept.set(id, o) }
    return o && o.pics
  }

  // What to decode next. Large pictures first, then what somebody asked for last. What nobody asks for any more is dropped.
  const asked = new Map
  let busy = 0
  function ask(m, g, height, quick, rank, done) {
    if (!m.groups[g]) return
    const id = [m.url, g, height, +quick].join()
    if (kept.has(id)) return done && done(get(id))
    const a = asked.get(id) || { id, m, g, height, quick, rank, done: [] }
    a.at = performance.now()
    a.rank = Math.min(a.rank, rank)
    if (done) a.done.push(done)
    asked.set(id, a)
    if (busy < 3) work()
  }
  async function work() {
    let best = null
    for (const a of asked.values()) {
      if (a.busy) continue
      if (!a.done.length && performance.now() - a.at > 400) { asked.delete(a.id); continue }
      if (!best || a.rank < best.rank || (a.rank === best.rank && a.at > best.at)) best = a
    }
    if (!best) return
    best.busy = true
    busy++
    try {
      const pics = await group(best.m, best.g, best.height, best.quick)
      if (pics.length) { keep(best.id, pics); best.done.forEach(f => f(pics)) }
    } catch (e) { best.m.broken = true }
    asked.delete(best.id)
    busy--
    work()
  }

  const movies = new Map
  function movie(t, n) {
    const url = `/film/${t.id}/${n}`
    if (!movies.has(url)) {
      movies.set(url, null)
      load(url).then(m => movies.set(url, m), () => { movies.set(url, false); setTimeout(() => movies.delete(url), 3000) })
    }
    return movies.get(url)
  }
  const stills = new Map
  /** The one picture that takes from before there were movies have. */
  function still(t) {
    if (!stills.has(t.id)) {
      stills.set(t.id, null)
      Link.bytes('/pic/' + t.id).then(async b => {
        const data = b.subarray(16), codec = startCodes(data), [img] = await decode({ codec }, codec, [data], 540)
        stills.set(t.id, { img, key: 'still' + t.id })
      }).catch(() => stills.set(t.id, false))
    }
    return stills.get(t.id)
  }

  return {
    /** The picture of a take at a second. Null means it is on its way, false that there is none.
     *  `quick` takes the nearest whole picture before that. `ahead` is where it is going: 1, -1 or 0. */
    at(t, sub, sec, height, { quick = false, ahead = 0, big = false } = {}) {
      const n = t.films.indexOf(sub), m = n < 0 ? false : movie(t, n)
      if (m === null) return null
      if (!m || m.broken) return still(t)
      const f = clamp(Math.floor(sec * t.fps + .01), 0, m.frames - 1), i = during(m, f), g = m.pictures[i].group, h = sized(height)
      const whole = get([m.url, g, h, 0].join())
      if (whole && whole[i - m.groups[g][0]]) {
        if (big) for (const k of ahead ? [ahead, 2 * ahead] : [1, -1]) ask(m, g + k, h, false, 2)
        return { img: whole[i - m.groups[g][0]], key: [m.url, i, h].join() }
      }
      ask(m, g, h, quick, big ? 0 : 1)
      const first = get([m.url, g, h, 1].join())
      return first && quick ? { img: first[0], key: [m.url, m.groups[g][0], h].join() } : null
    },
    /** One small picture from around that second, for a strip or a list. */
    async one(t, sub, sec, height) {
      const n = t.films.indexOf(sub)
      if (n >= 0) {
        while (movie(t, n) === null) await new Promise(r => setTimeout(r, 30))
        const m = movie(t, n)
        if (m && !m.broken) return new Promise(r => ask(m, m.pictures[during(m, clamp(Math.floor(sec * t.fps), 0, m.frames - 1))].group, sized(height), true, 1, p => r(p[0])))
      }
      while (still(t) === null) await new Promise(r => setTimeout(r, 30))
      return still(t) && still(t).img
    },
    forget(t) { stills.delete(t.id); for (const url of movies.keys()) if (url.startsWith(`/film/${t.id}/`)) movies.delete(url) },
  }
})()

// ---------- monitor tools ----------
// Peaking, false color and zebra, drawn over a picture by the graphics card.
const Glass = (() => {
  const VERT = 'attribute vec2 p;varying vec2 uv;uniform vec4 crop;void main(){uv=crop.xy+(p*vec2(.5,-.5)+.5)*crop.zw;gl_Position=vec4(p,0.,1.);}'
  const FRAG = `precision highp float;varying vec2 uv;uniform sampler2D tex;uniform vec2 px;uniform float peak,mode;
float lum(vec2 p){return dot(texture2D(tex,p).rgb,vec3(.2126,.7152,.0722));}
void main(){
  vec3 c=texture2D(tex,uv).rgb;float y=lum(uv);
  if(mode>1.5&&y>.86&&fract((gl_FragCoord.x+gl_FragCoord.y)/14.)<.4)c=vec3(0.);
  if(mode>.5&&mode<1.5){vec3 k=vec3(y);if(y<.04)k=vec3(.42,.12,.62);else if(y<.11)k=vec3(.10,.30,.75);else if(y>.38&&y<.44)k=vec3(.20,.62,.25);
    else if(y>.52&&y<.58)k=vec3(.92,.55,.62);else if(y>.94)k=vec3(.88,.14,.10);else if(y>.84)k=vec3(.94,.82,.16);c=k;}
  if(peak>.5){float e=length(vec2(lum(uv+vec2(px.x,0.))-lum(uv-vec2(px.x,0.)),lum(uv+vec2(0.,px.y))-lum(uv-vec2(0.,px.y))));
    c=mix(c,vec3(.25,1.,.35),smoothstep(.10,.22,e));}
  gl_FragColor=vec4(c,1.);}`
  const el = document.createElement('canvas')
  let gl, at
  function start() {
    gl = el.getContext('webgl', { antialias: false, alpha: false, preserveDrawingBuffer: true })
    if (!gl) return false
    const p = gl.createProgram()
    for (const [t, s] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]]) {
      const o = gl.createShader(t)
      gl.shaderSource(o, s); gl.compileShader(o); gl.attachShader(p, o)
    }
    gl.linkProgram(p); gl.useProgram(p)
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW)
    gl.enableVertexAttribArray(0); gl.bindAttribLocation(p, 0, 'p')
    gl.vertexAttribPointer(gl.getAttribLocation(p, 'p'), 2, gl.FLOAT, false, 0, 0)
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture())
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v)
    at = Object.fromEntries(['crop', 'px', 'peak', 'mode'].map(n => [n, gl.getUniformLocation(p, n)]))
    return true
  }
  /** `crop` is the part of the picture that shows, from 0 to 1. */
  return (img, iw, ih, crop, w, h, { peak, mode }) => {
    if (!gl && !start()) return null
    if (el.width !== w || el.height !== h) { el.width = w; el.height = h }
    gl.viewport(0, 0, w, h)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img)
    gl.uniform4f(at.crop, ...crop); gl.uniform2f(at.px, 1 / iw, 1 / ih); gl.uniform1f(at.peak, +!!peak); gl.uniform1f(at.mode, mode)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    return el
  }
})()

// ---------- every canvas on the page ----------
const Pics = (() => {
  const list = new Map
  const watch = new IntersectionObserver(all => all.forEach(e => { const p = list.get(e.target); if (p) p.seen = e.isIntersecting }), { rootMargin: '120px' })

  function draw(canvas, p, t) {
    const l = p.look()
    const d = Math.min(devicePixelRatio || 1, 2), w = Math.round(canvas.clientWidth * d), h = Math.round(canvas.clientHeight * d)
    if (!w || !h) return
    // A large picture is worth more than a sharp one: 1080 lines only when there is room for them.
    const want = p.big ? Math.min(h, canvas.clientHeight > 760 ? 1080 : 720) : h
    const s = !l ? false : l.live ? Live.at(l.live, want, p.big ? 30 : 10) : Films.at(l.take, l.sub, l.sec, want, { quick: l.quick, ahead: l.ahead, big: p.big })
    const whose = l ? l.live || l.take.id + l.sub : ''
    if (!s) { // the old picture stays for a moment while the next one is on its way
      if (p.whose !== whose) { p.whose = whose; p.gone = l ? t + .3 : t }
      if (t >= p.gone && p.key !== '') { canvas.width = canvas.width; p.key = '' }
      return
    }
    p.gone = Infinity
    const tools = p.tools ? p.tools() : null, key = [s.key, w, h, tools && [tools.peak, tools.mode]].join()
    if (p.key === key) return
    p.key = key; p.whose = whose
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h }
    const iw = s.img.displayWidth || s.img.width, ih = s.img.displayHeight || s.img.height, a = iw / ih, b = w / h, c = canvas.getContext('2d')
    c.imageSmoothingQuality = 'high'
    if (p.big) { // fill it, and cut off what is too much
      const cw = a > b ? b / a : 1, ch = a > b ? 1 : a / b
      const made = tools && (tools.peak || tools.mode) && Glass(s.img, iw, ih, [(1 - cw) / 2, (1 - ch) / 2, cw, ch], w, h, tools)
      if (made) c.drawImage(made, 0, 0)
      else c.drawImage(s.img, iw * (1 - cw) / 2, ih * (1 - ch) / 2, iw * cw, ih * ch, 0, 0, w, h)
    } else {
      const k = Math.min(w / iw, h / ih), dw = iw * k, dh = ih * k
      if (Math.abs(a / b - 1) < .03) c.drawImage(s.img, 0, 0, w, h)
      else { c.fillRect(0, 0, w, h); c.drawImage(s.img, (w - dw) / 2, (h - dh) / 2, dw, dh) }
    }
  }

  return {
    /** `look` says what a canvas shows: {live: subject}, {take, sub, sec, quick, ahead} or null.
     *  Large ones may cut a picture to fit and can have monitor tools. */
    show(canvas, look, { big = false, tools = null } = {}) {
      list.set(canvas, { look, big, tools, seen: false, key: '', whose: '', gone: Infinity })
      watch.observe(canvas)
    },
    drop(canvas) { list.delete(canvas); watch.unobserve(canvas) },
    tick(t) {
      for (const [canvas, p] of list) if (p.seen && canvas.isConnected) draw(canvas, p, t)
      Live.settle(t)
    },
  }
})()
document.addEventListener('visibilitychange', () => { if (document.hidden) Live.stop() })
