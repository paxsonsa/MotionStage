'use strict'
// The connection to the hub: one shared document, calls, and the hub's clock. PROTOCOL.md describes what travels on it.
const Link = (() => {
  // The key comes behind the # of the link that the 3D software opens. It is kept, so a bookmark works too.
  const KEY = 'motionstage-key'
  if (/^#[0-9a-f]{32}$/.test(location.hash)) {
    localStorage.setItem(KEY, location.hash.slice(1))
    history.replaceState(null, '', location.pathname)
  }
  const key = localStorage.getItem(KEY) || ''
  const replies = new Map
  let ws, calls = 0, offset = 0, best = Infinity

  const L = {
    state: 'wait', // wait, on, restart, stop or key
    doc: null, // what everybody on the stage shares
    desk: null, // what only this page is told, once a second
    touched: new Set, // the parts of the document that changed since somebody looked
    picture() {}, // a live picture arrived
    joined() {},

    /** The hub's clock, in microseconds. */
    now: () => performance.now() * 1000 + offset,

    call(m, p = {}) {
      return new Promise((yes, no) => {
        if (L.state !== 'on') return no(new Error('The hub is not there'))
        replies.set(++calls, [yes, no])
        ws.send(JSON.stringify({ t: 'call', id: calls, m, p }))
      })
    },

    /** Part of a file, from the first to the last byte, or to its end. */
    async bytes(path, first, last = '') {
      const headers = { Authorization: 'Bearer ' + key }
      if (first != null) headers.Range = `bytes=${first}-${last}`
      const r = await fetch(path, { headers })
      if (!r.ok) throw new Error(`${path} is not there`)
      return new Uint8Array(await r.arrayBuffer())
    },
  }

  function apply(ops) {
    for (const [path, ...value] of ops) {
      const last = path.at(-1), at = path.slice(0, -1).reduce((o, k) => o[k], L.doc)
      if (value.length) at[last] = value[0]
      else delete at[last]
      // Dials move sixty times a second. Only the numbers have to follow that.
      if (!(path[0] === 'subjects' && path[2] === 'channels' && path[4] === 'value')) L.touched.add(path[0])
    }
  }

  function told(m) {
    if (m.t === 'patch') apply(m.ops)
    else if (m.t === 'desk') { L.desk = m; L.touched.add('desk') }
    else if (m.t === 'ret') {
      const [yes, no] = replies.get(m.id) || []
      replies.delete(m.id)
      if (yes) m.ok ? yes(m.r) : no(Object.assign(new Error(m.message), { code: m.code }))
    } else if (m.t === 'pong') {
      // Quick round trips tell the time best. Old records age, so a drifting clock is followed.
      const now = performance.now() * 1000, rtt = now - m.at
      if (rtt <= best * 1.2 + 50) { offset = m.now - (m.at + now) / 2; best = rtt } else best *= 1.05
    } else if (m.t === 'welcome') {
      L.doc = m.stage
      offset = m.now - performance.now() * 1000
      best = Infinity
      L.state = 'on'
      L.touched.add('all')
      ping()
      L.joined()
    } else if (m.t === 'bye') {
      L.state = m.again ? 'restart' : 'stop'
      L.touched.add('all')
      if (m.again) setTimeout(() => { if (L.state === 'restart') { L.state = 'stop'; L.touched.add('all') } }, 15000) // nobody started it again
    }
    else if (m.t === 'denied') { L.state = 'key'; L.touched.add('all') }
  }

  const ping = () => L.state === 'on' && ws.readyState === 1 && ws.send(JSON.stringify({ t: 'ping', at: Math.round(performance.now() * 1000) }))
  setInterval(ping, 1000)

  function connect() {
    ws = new WebSocket(`ws://${location.host}/link`)
    ws.binaryType = 'arraybuffer'
    ws.onopen = () => ws.send(JSON.stringify({ t: 'hello', msp: 3, role: 'desk', key }))
    ws.onmessage = e => typeof e.data === 'string' ? told(JSON.parse(e.data)) : e.data.byteLength > 5 && L.picture(new Uint8Array(e.data))
    ws.onclose = () => {
      for (const [, no] of replies.values()) no(new Error('The hub is not there'))
      replies.clear()
      if (L.state === 'on') { L.state = 'stop'; L.touched.add('all') }
      if (L.state !== 'key') setTimeout(connect, 700)
    }
  }
  if (key) setTimeout(connect)
  else L.state = 'key'
  return L
})()
