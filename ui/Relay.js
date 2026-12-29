.pragma library

// The window's logic without the window: queue file in, tiles and rows out.

var TRAY = "tray"

function parse(text) {
  try {
    var s = JSON.parse(text)
    if (s && Array.isArray(s.jobs)) return { jobs: s.jobs, config: s.config || {} }
  } catch (e) {}
  return { jobs: [], config: {} }
}

// One sent file per line, newest last in the file and first here.
function parseHistory(text) {
  var out = []
  var lines = String(text || "").split("\n")
  for (var i = lines.length - 1; i >= 0; i--) {
    if (lines[i] === "") continue
    try { out.push(JSON.parse(lines[i])) } catch (e) {}
  }
  return out
}

function parseList(text) {
  try {
    var list = JSON.parse(text)
    return Array.isArray(list) ? list.filter(function (c) { return c && c.id }) : []
  } catch (e) {
    return []
  }
}

// The chosen channel is there before the list is.
function channelOptions(channels, config) {
  var out = channels.map(function (c) { return { value: String(c.id), label: String(c.title || c.id) } })
  var chosen = config.channel || ""
  if (chosen !== "" && !out.some(function (o) { return o.value === chosen }))
    out.unshift({ value: chosen, label: config.channel_title || chosen })
  return out
}

function isLink(text) {
  return /^https?:\/\/\S+$/i.test(String(text || "").trim())
}

function host(url) {
  var m = /^https?:\/\/(?:www\.)?([^\/?#:]+)/i.exec(String(url || ""))
  return m ? m[1] : ""
}

function kind(name) {
  var ext = String(name || "").split(/[?#]/)[0].split(".").pop().toLowerCase()
  if (ext === "gif") return "gif"
  return ["mp4", "m4v", "mov", "webm", "mkv", "avi", "ts", "mpg", "mpeg", "3gp", "flv", "wmv"].indexOf(ext) >= 0 ? "video" : "photo"
}

function clock(seconds) {
  var s = Math.round(Number(seconds) || 0)
  if (s <= 0) return ""
  var two = function (n) { return (n < 10 ? "0" : "") + n }
  return s >= 3600 ? Math.floor(s / 3600) + ":" + two(Math.floor(s / 60) % 60) + ":" + two(s % 60)
    : Math.floor(s / 60) + ":" + two(s % 60)
}

function size(bytes) {
  var n = Number(bytes) || 0
  var units = ["B", "KB", "MB", "GB", "TB"]
  var u = 0
  while (n >= 1000 && u < units.length - 1) { n /= 1000; u++ }
  return { value: n, decimals: u > 0 && n < 100 ? 1 : 0, unit: units[u] }
}

function fraction(item) {
  return item.total > 0 ? Math.max(0, Math.min(1, item.bytes / item.total)) : 0
}

function find(list, id) {
  for (var i = 0; i < list.length; i++) if (list[i].id === id) return list[i]
  return null
}

function tray(jobs) {
  var job = find(jobs, TRAY)
  return job ? job.items || [] : []
}

// ---- Tiles -----------------------------------------------------------------

// What is in which channel, by content.
function knownFiles(history) {
  var out = {}
  for (var i = 0; i < history.length; i++) if (history[i].sha256) out[history[i].sha256 + "@" + (history[i].channel || "")] = true
  return out
}

function tile(job, items, known, channel) {
  var item = items[0]
  var file = (item.files || [])[0] || {}
  return {
    key: job.id + "/" + item.id, type: items.length > 1 ? "album" : "file", job: job.id,
    ids: items.map(function (i) { return i.id }), items: items, item: item,
    status: items.length > 1 ? together(items) : item.status, name: item.name || item.url || "",
    thumb: item.thumb || "", kind: kind(item.name), duration: item.duration || 0,
    fraction: fraction(item), size: item.total || 0, error: item.error || "", link: item.link || "",
    // The user's own files and what was downloaded can be shown in full.
    path: file.path && !file.sent ? file.path : "", own: item.via === "local",
    known: job.id === TRAY && !!file.sha256 && known[file.sha256 + "@" + channel] === true
  }
}

function together(items) {
  var order = ["error", "unsure", "sending", "downloading", "waiting", "ready"]
  for (var i = 0; i < order.length; i++)
    if (items.some(function (it) { return it.status === order[i] })) return order[i]
  return items[0].status
}

// One tile for each post that the user has made, else for each file.
function tiles(job, known, channel) {
  var out = []
  var items = job.items || []
  for (var i = 0; i < items.length;) {
    var n = 1
    if (items[i].album) while (i + n < items.length && items[i + n].album === items[i].album) n++
    out.push(tile(job, items.slice(i, i + n), known, channel))
    i += n
  }
  return out
}

// Place tiles in a grid: albums take two by two, everything keeps its order.
// The result is cut into bands that no album crosses, so a list can load only
// the bands on the screen.
function bands(tiles, cols) {
  var taken = {}
  var cells = []
  var x = 0, y = 0
  var free = function (cx, cy, span) {
    if (cx + span > cols) return false
    for (var dx = 0; dx < span; dx++) for (var dy = 0; dy < span; dy++) if (taken[(cx + dx) + ":" + (cy + dy)]) return false
    return true
  }
  for (var i = 0; i < tiles.length; i++) {
    var span = tiles[i].type === "album" ? 2 : 1
    while (!free(x, y, span)) { x++; if (x >= cols) { x = 0; y++ } }
    for (var dx = 0; dx < span; dx++) for (var dy = 0; dy < span; dy++) taken[(x + dx) + ":" + (y + dy)] = true
    cells.push({ key: tiles[i].key, x: x, y: y, span: span, tile: tiles[i] })
  }
  var out = []
  var end = -1
  for (var c = 0; c < cells.length; c++) {
    var cell = cells[c]
    if (cell.y > end) out.push({ top: cell.y, height: 0, cells: [] })
    var band = out[out.length - 1]
    end = Math.max(end, cell.y + cell.span - 1)
    band.height = end - band.top + 1
    band.cells.push({ key: cell.key, x: cell.x, y: cell.y - band.top, span: cell.span, tile: cell.tile })
  }
  return out
}

function finished(job) {
  return (job.items || []).filter(function (i) { return ["sent", "duplicate", "error", "unsure"].indexOf(i.status) >= 0 }).length
}

function sentIn(job) {
  return (job.items || []).filter(function (i) { return i.status === "sent" }).length
}

// Jobs in the order of the window: what the user has to answer, then the rest.
// Finished ones are on the other page.
function shownJobs(jobs) {
  var web = jobs.filter(function (j) { return j.id !== TRAY && j.status !== "done" })
  var asks = function (j) { return j.status === "confirm" ? 0 : 1 }
  return web.sort(function (a, b) { return asks(a) - asks(b) })
}

function queueRows(jobs, cols, known, channel) {
  var out = []
  var add = function (job) {
    var list = tiles(job, known, channel)
    out.push({ key: job.id, type: "head", job: job, tiles: list })
    if (job.id === TRAY) list = list.concat([{ key: "add", type: "add", job: TRAY, ids: [], items: [] }])
    bands(list, cols).forEach(function (band, n) {
      out.push({ key: job.id + "#" + n, type: "band", height: band.height, cells: band.cells })
    })
  }
  shownJobs(jobs).forEach(add)
  var own = find(jobs, TRAY)
  if (own && (own.items || []).length > 0) add(own)
  return out
}

function allTiles(rows) {
  var out = []
  rows.forEach(function (r) { (r.cells || []).forEach(function (c) { if (c.tile.type !== "add") out.push(c.tile) }) })
  return out
}

// The tile that arrow keys lead to.
function neighbour(rows, key, dx, dy) {
  var flat = []
  var y = 0
  rows.forEach(function (r, row) {
    if (r.type !== "band") return
    r.cells.forEach(function (c) { flat.push({ key: c.key, row: row, x: c.x, y: y + c.y, span: c.span }) })
    y += r.height
  })
  if (flat.length === 0) return null
  var at = flat.findIndex(function (c) { return c.key === key })
  if (at < 0) return flat[0]
  if (dx !== 0) return flat[Math.max(0, Math.min(flat.length - 1, at + dx))]
  var from = flat[at]
  var best = null
  flat.forEach(function (c) {
    var gap = dy > 0 ? c.y - (from.y + from.span - 1) : from.y - (c.y + c.span - 1)
    if (gap <= 0) return
    var score = gap * 100 + Math.max(0, c.x - from.x, from.x - (c.x + c.span - 1))
    if (!best || score < best.score) best = { score: score, cell: c }
  })
  return best ? best.cell : from
}

// Albums of ten are the most Telegram takes; GIFs stand alone there.
function albumsOf(tiles) {
  var ids = []
  tiles.forEach(function (t) { t.items.forEach(function (i) { if (kind(i.name) !== "gif") ids.push(i.id) }) })
  var out = []
  for (var i = 0; i < ids.length; i += 10) if (ids.length - i > 1) out.push(ids.slice(i, i + 10))
  return out
}

// ---- The channel page --------------------------------------------------------

function day(at) {
  var d = new Date(at * 1000)
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
}

// Files of one post are one tile.
function posts(history) {
  var out = []
  history.forEach(function (e, n) {
    var last = out[out.length - 1]
    if (e.post && last && last.post === e.post) {
      last.files.push(e)
      return
    }
    out.push({ key: (e.post || "p") + "-" + (history.length - n), post: e.post || "", at: e.at || 0, files: [e] })
  })
  // The history is read from its end, and an album from its beginning.
  out.forEach(function (p) { p.files.reverse() })
  return out
}

function shownPosts(rows) {
  var out = []
  rows.forEach(function (r) { (r.posts || []).forEach(function (p) { out.push(p) }) })
  return out
}

// What `relay history forget` knows a post by.
function reference(post) {
  var first = post.files[0]
  return post.post || (first.at || 0) + "-" + (first.sha256 || "")
}

// How many days a record stays; 0 keeps it for good.
function keepDays(config) {
  return config.keep_days === undefined ? 30 : config.keep_days
}

function matches(needle, post) {
  var n = String(needle || "").trim().toLowerCase()
  if (n === "") return true
  return post.files.some(function (f) {
    return [f.name, f.page, f.channel_title].some(function (t) { return String(t || "").toLowerCase().indexOf(n) >= 0 })
  })
}

// filter: { text, kind: ""|"photo"|"video"|"gif", days: 0|1|7|30 }, now in ms
function sentRows(history, cols, filter, now) {
  var since = filter.days > 0 ? day(now / 1000) - (filter.days - 1) * 86400000 : 0
  var list = posts(history).filter(function (p) {
    return p.at * 1000 >= since && matches(filter.text, p)
      && (!filter.kind || p.files.some(function (f) { return kind(f.name) === filter.kind }))
  })
  var out = []
  for (var i = 0; i < list.length;) {
    var d = day(list[i].at)
    var n = 0
    while (i + n < list.length && day(list[i + n].at) === d) n++
    out.push({ key: "day" + d, type: "day", day: d, count: n })
    for (var k = 0; k < n; k += cols)
      out.push({ key: "s" + list[i + k].key, type: "strip", posts: list.slice(i + k, i + Math.min(n, k + cols)) })
    i += n
  }
  return out
}

// ---- Numbers -----------------------------------------------------------------

function running(jobs) {
  return jobs.filter(function (j) { return j.id !== TRAY && j.status === "active" })
}

// For the bar: how far all that is under way has come.
function progress(jobs) {
  var done = 0, all = 0
  running(jobs).forEach(function (j) { done += finished(j); all += (j.items || []).length })
  return { done: done, all: all }
}

function needsUser(jobs) {
  return jobs.some(function (j) { return j.status === "confirm" || j.status === "error" || (j.status === "paused" && !!j.error) })
}

function queued(jobs) {
  var n = 0
  jobs.forEach(function (j) { if (j.status !== "done") n += Math.max(j.id === TRAY ? 0 : 1, (j.items || []).length) - (j.id === TRAY ? 0 : sentIn(j)) })
  return n
}

// Bytes that have moved, to tell the speed from two moments.
function moved(jobs) {
  var out = {}
  jobs.forEach(function (j) {
    (j.items || []).forEach(function (i) {
      if (i.status === "sending" || i.status === "downloading") out[j.id + "/" + i.id + "/" + i.status] = i.bytes || 0
    })
  })
  return out
}

function speed(before, after, ms) {
  var n = 0
  for (var k in after) n += Math.max(0, after[k] - (before[k] || 0))
  return ms > 0 ? n * 1000 / ms : 0
}

// What the card under the bar shows: what is moving first, then what comes next.
function card(jobs) {
  var job = running(jobs)[0] || null
  if (!job) return { job: null, now: null, next: [], more: 0 }
  var list = tiles(job, {}, "")
  var rank = { sending: 0, downloading: 1, ready: 2, waiting: 3 }
  var left = list.filter(function (t) { return t.status in rank })
  left.sort(function (a, b) { return rank[a.status] - rank[b.status] })
  return { job: job, now: left[0] || null, next: left.slice(1, 5), more: Math.max(0, left.length - 5) }
}
