// The window's logic. Run with: node tests/ui.test.js
const fs = require("fs")
const vm = require("vm")
const path = require("path")
const assert = require("assert")
const root = path.join(__dirname, "..")
const R = {}
vm.createContext(R)
vm.runInContext(fs.readFileSync(path.join(root, "ui/Relay.js"), "utf8").replace(".pragma library", ""), R)
const same = (a, b, why) => assert.deepStrictEqual(JSON.parse(JSON.stringify(a)), b, why)

const file = (id, more) => Object.assign({ id, name: id + ".jpg", status: "ready", files: [{ path: "/p/" + id, sha256: "s" + id }] }, more)
const tray = (...items) => ({ id: "tray", status: "active", items })

// Damaged files are an empty queue, not a crash.
same(R.parse("{oops"), { jobs: [], config: {} })
same(R.parseHistory('{"at":1}\n{broken\n{"at":2}\n').map((e) => e.at), [2, 1])

// Items with one mark are one tile.
const album = tray(file("a", { album: "1" }), file("b", { album: "1" }), file("c"), file("d", { album: "2" }), file("e", { album: "3" }))
same(R.tiles(album, {}, "").map((t) => t.ids.join("")), ["ab", "c", "d", "e"])

// An album takes two by two, the rest flows around it in order.
const list = R.tiles(tray(file("x"), file("a", { album: "1" }), file("b", { album: "1" }), ...["c", "d", "e", "f"].map((i) => file(i))), {}, "")
const bands = R.bands(list, 4)
same(bands.map((b) => [b.height, b.cells.map((c) => [c.x, c.y, c.span])]),
  [[2, [[0, 0, 1], [1, 0, 2], [3, 0, 1], [0, 1, 1], [3, 1, 1]]], [1, [[0, 0, 1]]]])
// An album that does not fit at the end of a row leaves a hole, nothing overlaps.
for (let cols = 2; cols <= 12; cols++) {
  const many = R.tiles(tray(...Array.from({ length: 60 }, (_, i) => file("i" + i, { album: i % 7 < 3 ? "m" + Math.floor(i / 7) : "" }))), {}, "")
  const used = new Set()
  let y = 0
  const cells = R.bands(many, cols).flatMap((b) => { const top = y; y += b.height; return b.cells.map((c) => ({ ...c, y: c.y + top })) })
  assert.strictEqual(cells.length, many.length)
  for (const c of cells) for (let dx = 0; dx < c.span; dx++) for (let dy = 0; dy < c.span; dy++) {
    const at = c.x + dx + ":" + (c.y + dy)
    assert(c.x + dx < cols && !used.has(at), `${cols} columns, ${at}`)
    used.add(at)
  }
}

// Known in this channel, not in another one.
const known = R.knownFiles([{ sha256: "sa", channel: "-1" }])
assert.strictEqual(R.tiles(tray(file("a")), known, "-1")[0].known, true)
assert.strictEqual(R.tiles(tray(file("a")), known, "-2")[0].known, false)

// Questions come first, finished jobs are gone, the tray is last.
const jobs = [{ id: "1", status: "done", items: [file("a")] }, { id: "2", status: "active", items: [file("a")] }, album, { id: "3", status: "confirm", items: [file("a")] }]
const rows = R.queueRows(jobs, 6, {}, "")
same(rows.filter((r) => r.type === "head").map((r) => r.job.id), ["3", "2", "tray"])
same(rows[rows.length - 1].cells.map((c) => c.tile.type).slice(-1), ["add"])

// Arrow keys.
const grid = R.queueRows([tray(...["a", "b", "c", "d", "e"].map((i) => file(i)))], 3, {}, "")
assert.strictEqual(R.neighbour(grid, "", 0, 1).key, "tray/a")
assert.strictEqual(R.neighbour(grid, "tray/b", 0, 1).key, "tray/e")
assert.strictEqual(R.neighbour(grid, "tray/e", 0, -1).key, "tray/b")
assert.strictEqual(R.neighbour(grid, "tray/a", -1, 0).key, "tray/a")

// Albums of ten; no GIFs; the last file alone is not an album.
const picked = R.tiles(tray(...Array.from({ length: 21 }, (_, i) => file("i" + i)), file("g", { name: "g.gif" })), {}, "")
same(R.albumsOf(picked).map((a) => a.length), [10, 10])
same(R.albumsOf(picked.slice(0, 1)), [])

// The channel page: files of one post are one tile, in their order.
const at = (d, h) => new Date(2026, 11, d, h).getTime() / 1000
const lines = [{ at: at(26, 9), name: "old.mp4" }, { at: at(27, 9), name: "1.jpg", post: "p" }, { at: at(27, 9), name: "2.jpg", post: "p" }, { at: at(27, 10), name: "x.gif", page: "https://example.com/x", post: "q" }]
const history = R.parseHistory(lines.map((l) => JSON.stringify(l)).join("\n"))
const now = at(27, 12) * 1000
const all = { text: "", kind: "", days: 0 }
same(R.sentRows(history, 7, all, now).map((r) => r.type + (r.count || r.posts.length)), ["day2", "strip2", "day1", "strip1"])
same(R.sentRows(history, 7, all, now)[1].posts[1].files.map((f) => f.name), ["1.jpg", "2.jpg"])
same(R.sentRows(history, 7, { ...all, days: 1 }, now).filter((r) => r.type === "day").length, 1)
same(R.sentRows(history, 7, { ...all, text: "EXAMPLE" }, now)[0].count, 1)
same(R.sentRows(history, 7, { ...all, kind: "video" }, now)[0].count, 1)

// What is shown, and what the program knows each post by.
same(R.shownPosts(R.sentRows(history, 7, all, now)).map(R.reference), ["q", "p", at(26, 9) + "-"])
same(R.shownPosts(R.sentRows(history, 7, { ...all, text: "example" }, now)).map(R.reference), ["q"])
assert.strictEqual(R.reference(R.posts([{ at: 5, sha256: "ab" }])[0]), "5-ab")
assert.strictEqual(R.keepDays({}), 30)
assert.strictEqual(R.keepDays({ keep_days: 0 }), 0)

// Numbers.
assert.strictEqual(R.clock(75.2), "1:15")
assert.strictEqual(R.clock(0), "")
assert.strictEqual(R.clock(3725), "1:02:05")
same(R.progress([{ id: "1", status: "active", items: [file("a", { status: "sent" }), file("b")] }, album]), { done: 1, all: 2 })
assert.strictEqual(R.speed({ a: 10 }, { a: 30, b: 80 }, 500), 200)
assert.strictEqual(R.card([{ id: "1", status: "active", items: [file("a"), file("b", { status: "sending" })] }]).now.item.id, "b")
assert.strictEqual(R.kind("clip.MP4?x=1"), "video")

// Both languages have the same strings, and every string used exists.
const load = (l) => JSON.parse(fs.readFileSync(path.join(root, `i18n/${l}.json`), "utf8"))
const en = load("en"), ru = load("ru")
same(Object.keys(ru).sort(), Object.keys(en).sort(), "languages differ")
const code = ["BarWidget.qml", ...fs.readdirSync(path.join(root, "ui")).filter((f) => f.endsWith(".qml")).map((f) => "ui/" + f)]
  .map((f) => fs.readFileSync(path.join(root, f), "utf8")).join("\n")
for (const [, key, more] of code.matchAll(/\btrn?\("([^"]+)"( \+)?/g))
  assert(more ? Object.keys(en).some((k) => k.startsWith(key)) : key in en, "no string " + key)
for (const [key, text] of Object.entries(en)) {
  const holes = (t) => [...new Set(JSON.stringify(t).match(/%\d/g) || [])].sort()
  same(holes(ru[key]), holes(text), key)
}
console.log("ui: ok")
