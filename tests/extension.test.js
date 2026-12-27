#!/usr/bin/env node
// The browser extension in a real, headless Chromium: the unpacked extension,
// the real program, a throwaway home, and local pages. Skipped when Chromium
// is missing. Build first: cargo build
// Usage: node tests/extension.test.js
"use strict"

const assert = require("node:assert")
const { spawn, spawnSync } = require("node:child_process")
const fs = require("node:fs")
const http = require("node:http")
const os = require("node:os")
const path = require("node:path")

const root = path.join(__dirname, "..")
const chromium = ["chromium", "chromium-browser"].find(
  (name) => spawnSync("which", [name]).status === 0)
if (!chromium || typeof WebSocket === "undefined") {
  console.log("extension test: skipped (needs chromium and node 22+)")
  process.exit(0)
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const home = fs.mkdtempSync(path.join(os.tmpdir(), "relay-ext-"))
const profile = path.join(home, "profile")
const stateFile = path.join(home, "state/relay/queue.json")

const svg = "<svg xmlns='http://www.w3.org/2000/svg' width='600' height='600'><rect width='600' height='600'/></svg>"
let blocked = false
const server = http.createServer((req, res) => {
  const url = new URL(req.url, "http://x")
  const q = url.searchParams
  const html = (body) => { res.setHeader("Content-Type", "text/html"); res.end(`<title>Test page</title>${body}`) }
  if (q.get("s") === "list") {
    const pid = Number(q.get("pid") || 0)
    if (blocked && pid > 0) { res.statusCode = 403; return res.end("check") }
    const posts = [1, 2].map((n) =>
      `<a href="index.php?page=post&amp;s=view&amp;id=${pid + n}&amp;tags=x"><img src="/t${pid + n}.svg" width="9" height="9"></a>`).join("")
    const pages = [0, 2, 4].map((n) =>
      `<a href="?page=post&amp;s=list&amp;tags=x&amp;pid=${n}">${n}</a>`).join("")
    return html(posts + pages + `<a href="index.php?page=post&amp;s=random">r</a>`)
  }
  // A feed: more posts appear when the reader reaches the end.
  if (url.pathname === "/r/feed") return html(`<div id="f"></div><a href="/r/other">o</a><script>
    let n = 0
    const more = () => { for (let i = 0; i < 3 && n < 9; i++) f.insertAdjacentHTML("beforeend",
      '<p style="height:900px"><a href="/gif/' + (++n) + '">g</a></p>') }
    more(); addEventListener("scroll", () => { if (innerHeight + scrollY > document.body.scrollHeight - 50) more() })
  </script>`)
  if (url.pathname === "/photo") return html(`<img src="/small.svg" width="50" height="50"><img src="/large.svg" width="600" height="600">`)
  if (url.pathname === "/sizes") return html(`<img src="/s.svg" srcset="/s.svg 400w, /full.svg 2000w, /m.svg 900w" sizes="400px" width="600" height="600">`)
  if (url.pathname === "/player") return html(`<video width="600" height="400"><source src="/a.mp4" label="360p"><source src="/b.mp4" label="1080p"><source src="/c.mp4" label="720p"></video>`)
  if (url.pathname.endsWith(".svg")) { res.setHeader("Content-Type", "image/svg+xml"); return res.end(svg) }
  html("")
})

// A DevTools connection to one target.
async function connect(url) {
  const ws = new WebSocket(url)
  await new Promise((ok, bad) => { ws.onopen = ok; ws.onerror = bad })
  let next = 1
  const waiting = new Map()
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data)
    if (waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id) }
  }
  return {
    close: () => ws.close(),
    async run(expression) {
      const reply = await new Promise((ok) => {
        waiting.set(next, ok)
        ws.send(JSON.stringify({ id: next++, method: "Runtime.evaluate",
          params: { expression, awaitPromise: true, returnByValue: true } }))
      })
      assert.ok(!reply.result.exceptionDetails, JSON.stringify(reply.result.exceptionDetails))
      return reply.result.result.value
    }
  }
}

async function until(what, f, ms = 15000) {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = await f()
    if (v) return v
    await sleep(100)
  }
  throw new Error(`timed out: ${what}`)
}

const jobs = () => fs.existsSync(stateFile) ? JSON.parse(fs.readFileSync(stateFile, "utf8")).jobs : []

async function main() {
  await new Promise((r) => server.listen(0, "127.0.0.1", r))
  const site = `http://127.0.0.1:${server.address().port}`
  const hosts = path.join(profile, "NativeMessagingHosts")
  fs.mkdirSync(hosts, { recursive: true })
  // A key press lets the extension read the tab. A test cannot press keys
  // there, so its copy may read all pages.
  const copy = path.join(home, "extension")
  fs.cpSync(path.join(root, "extension"), copy, { recursive: true })
  const manifest = JSON.parse(fs.readFileSync(path.join(copy, "manifest.json")))
  fs.writeFileSync(path.join(copy, "manifest.json"), JSON.stringify({ ...manifest, host_permissions: ["http://*/*"] }))
  const program = path.join(home, "relay-host")
  fs.symlinkSync(path.join(root, "target/debug/relay"), program)
  const key = manifest.key
  const id = require("node:crypto").createHash("sha256").update(Buffer.from(key, "base64")).digest("hex")
    .slice(0, 32).replace(/./g, (c) => String.fromCharCode(97 + parseInt(c, 16)))
  assert.ok(fs.readFileSync(path.join(root, "bin/configure"), "utf8").includes(id), "bin/configure names another extension")
  fs.writeFileSync(path.join(hosts, "io.github.yinon_mitin.relay.json"), JSON.stringify({
    name: "io.github.yinon_mitin.relay", description: "test", type: "stdio",
    path: program, allowed_origins: [`chrome-extension://${id}/`] }))

  const browser = spawn(chromium, ["--headless=new", "--no-first-run", "--disable-gpu",
    "--remote-debugging-port=0", "--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable",
    `--host-resolver-rules=MAP hardgif.com:80 127.0.0.1:${server.address().port}`, `--user-data-dir=${profile}`,
    `--load-extension=${copy}`, "about:blank"], {
    stdio: "ignore",
    env: { ...process.env, HOME: home, XDG_STATE_HOME: path.join(home, "state"),
      XDG_CONFIG_HOME: path.join(home, "config"), XDG_DOWNLOAD_DIR: path.join(home, "downloads"),
      RELAY_NO_WORKER: "1" }
  })
  try {
    const portFile = path.join(profile, "DevToolsActivePort")
    const port = await until("browser", () =>
      fs.existsSync(portFile) && fs.readFileSync(portFile, "utf8").split("\n")[0])
    const targets = async () => (await fetch(`http://127.0.0.1:${port}/json`)).json()
    const worker = await until("extension", async () =>
      (await targets()).find((t) => t.type === "service_worker" && t.url.includes(id)))
    const ext = await connect(worker.webSocketDebuggerUrl)
    await ext.run("LIMITS.pause = 20")

    const press = (address, collect, all) => ext.run(`(async () => {
      const tab = await chrome.tabs.create({ url: ${JSON.stringify(address)} })
      while ((await chrome.tabs.get(tab.id)).status !== "complete") await new Promise((r) => setTimeout(r, 50))
      sendPage(await chrome.tabs.get(tab.id), ${collect}, ${all})
    })()`)

    await press(`${site}/photo`)
    const photo = await until("photo job", () => jobs().find((j) => j.source.endsWith("/photo")))
    assert.deepStrictEqual(photo.media, [`${site}/large.svg`])
    assert.strictEqual(photo.title, "Test page")
    assert.strictEqual(photo.collect, false)

    await press(`${site}/photo`, true)
    await until("collected photo", () => jobs().find((j) => j.source.endsWith("/photo") && j.collect))

    for (const [page, file] of [["/sizes", "/full.svg"], ["/player", "/b.mp4"]]) {
      await press(site + page)
      const job = await until(page, () => jobs().find((j) => j.source.endsWith(page)))
      assert.deepStrictEqual(job.media, [site + file], "the largest version")
    }

    const list = `${site}/index.php?page=post&s=list&tags=x`
    const second = `${list}&pid=2`
    await press(second)
    const one = await until("one page", () => jobs().find((j) => j.source === second))
    assert.deepStrictEqual(one.items.map((i) => new URL(i.url).searchParams.get("id")).sort(),
      ["3", "4"], "only the open page of the list")

    await press(list, undefined, true)
    const board = await until("list job", () => jobs().find((j) => j.source === list))
    assert.deepStrictEqual(board.items.map((i) => new URL(i.url).searchParams.get("id")).sort(),
      ["1", "2", "3", "4", "5", "6"], "every page, each post once")
    assert.strictEqual(board.status, "confirm")
    assert.ok(board.items.every((i) => i.preview === `${site}/t${new URL(i.url).searchParams.get("id")}.svg`), "with their thumbnails")

    await press("http://hardgif.com/r/feed")
    const feed = await until("feed job", () => jobs().find((j) => j.source.endsWith("/r/feed")))
    assert.strictEqual(feed.items.length, 9, "scrolls to the end of the feed")
    assert.ok(feed.items.every((i) => /\/gif\/\d$/.test(i.url)))

    blocked = true
    const count = jobs().length
    await press(`${list}2`, undefined, true)
    const title = await until("blocked notice", async () => {
      const t = await ext.run("chrome.action.getTitle({})")
      return t.includes("check your browser") && t
    })
    assert.ok(title)
    assert.strictEqual(jobs().length, count, "a blocked list queues nothing")
    ext.close()
    console.log("extension test: ok")
  } finally {
    browser.kill()
    await new Promise((r) => browser.exitCode === null ? browser.once("exit", r) : r())
    server.close()
    server.closeAllConnections()
    fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  }
}

main().catch((e) => { console.error(e); process.exitCode = 1 })
