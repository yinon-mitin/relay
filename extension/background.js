// Relay in the browser: reads the page the user is on and hands it to the
// `relay` program. It asks for a page only when the user presses the key, the
// button, or a menu entry.
const HOST = "io.github.yinon_mitin.relay";

function badge(text, title, bad) {
  chrome.action.setBadgeText({ text });
  chrome.action.setBadgeBackgroundColor({ color: bad ? "#c0392b" : "#4a4a4a" });
  chrome.action.setTitle({ title: title || "Send this page to Telegram" });
}

function hand(request) {
  chrome.runtime.sendNativeMessage(HOST, { add: request }, (reply) => {
    if (chrome.runtime.lastError || !reply) return badge("!", "Relay does not answer. Is the plugin installed?", true);
    if (!reply.ok) return badge("!", reply.error || "Relay refused this page", true);
    badge("\u2713", "Handed to Relay", false);
    setTimeout(() => badge(""), 2500);
  });
}

const web = (u) => (typeof u === "string" && /^https?:/i.test(u) ? u : "");

// The page is read by one function that runs inside it, because only the
// browser sees what the user sees: players built by scripts, endless feeds,
// and listings behind a site check.
//
// It reports with messages instead of a return value. A long listing takes
// minutes, and the background worker may be restarted meanwhile.
function scanPage(collect, limits) {
  const pause = (ms) => new Promise((r) => setTimeout(r, ms));
  const web = (u, base) => {
    try {
      const url = new URL(u, base || document.baseURI);
      return /^https?:$/.test(url.protocol) ? url.href : "";
    } catch (e) { return ""; }
  };
  const tell = (msg) => {
    try { chrome.runtime.sendMessage(Object.assign({ relayScan: true }, msg)); } catch (e) {}
  };

  // Boards running Gelbooru: every page of the list links to its posts and to
  // the next page. Only the open page is read unless `limits.all` asks for the
  // following ones too.
  const board = () => {
    const q = new URLSearchParams(location.search);
    return q.get("page") === "post" && q.get("s") === "list";
  };
  // The picture inside a link, if it shows one.
  const small = (a, base) => {
    const img = a.querySelector("img");
    return img ? web(img.currentSrc || img.getAttribute("src") || "", base) : "";
  };
  const boardPosts = (doc, base) => Array.from(doc.querySelectorAll("a[href]"))
    .map((a) => ({ url: web(a.getAttribute("href"), base), preview: small(a, base) }))
    .filter(({ url }) => {
      if (!url) return false;
      const q = new URL(url);
      return q.host === location.host && q.searchParams.get("page") === "post" &&
        q.searchParams.get("s") === "view" && /^\d+$/.test(q.searchParams.get("id") || "");
    })
    .map(({ url, preview }) => {
      const q = new URL(url);
      return { url: q.origin + q.pathname + "?page=post&s=view&id=" + q.searchParams.get("id"), preview };
    });
  // Address to preview. The first picture found stays.
  const note = (posts, list) => {
    for (const { url, preview } of list) if (!posts.get(url)) posts.set(url, preview);
  };
  const nextPage = (doc, base) => {
    const here = Number(new URL(base).searchParams.get("pid") || 0);
    const pids = Array.from(doc.querySelectorAll("a[href*='pid=']"))
      .map((a) => web(a.getAttribute("href"), base))
      .filter((u) => u && new URL(u).host === location.host &&
        new URL(u).searchParams.get("s") === "list")
      .filter((u) => Number(new URL(u).searchParams.get("pid")) > here)
      .sort((a, b) => new URL(a).searchParams.get("pid") - new URL(b).searchParams.get("pid"));
    return pids[0] || "";
  };
  async function walkBoard() {
    const posts = new Map();
    note(posts, boardPosts(document, location.href));
    let next = limits.all ? nextPage(document, location.href) : "";
    while (next && posts.size < limits.posts) {
      tell({ found: posts.size });
      await pause(limits.pause);
      const res = await fetch(next, { credentials: "same-origin" });
      if (!res.ok) return { posts, blocked: true };
      const doc = new DOMParser().parseFromString(await res.text(), "text/html");
      const before = posts.size;
      note(posts, boardPosts(doc, next));
      if (posts.size === before) break;
      next = nextPage(doc, next);
    }
    return { posts };
  }

  // Feeds that grow while you scroll.
  const FEEDS = { "hardgif.com": /^\/gif\/\d+/ };
  const feedRule = () => {
    const rule = FEEDS[location.hostname.replace(/^www\./, "")];
    return rule && !rule.test(location.pathname) ? rule : null;
  };
  async function walkFeed(rule) {
    const posts = new Map();
    const look = () => note(posts, Array.from(document.links)
      .filter((a) => a.host === location.host && rule.test(a.pathname))
      .map((a) => ({ url: a.origin + a.pathname, preview: small(a) })));
    look();
    const top = window.scrollY;
    for (let still = 0; still < 3 && posts.size < limits.feed;) {
      const before = posts.size;
      window.scrollTo(0, document.documentElement.scrollHeight);
      await pause(limits.pause);
      look();
      still = posts.size === before ? still + 1 : 0;
      tell({ found: posts.size });
    }
    window.scrollTo(0, top);
    return { posts: new Map(Array.from(posts).slice(0, limits.feed)) };
  }

  // One post: what is largest on the screen. A player fed by a script has no
  // address of its own; then nothing is offered and yt-dlp gets its turn.
  const seen = () => {
    const area = (el) => {
      const r = el.getBoundingClientRect();
      return r.width * r.height;
    };
    const large = (list) => Array.from(list).filter((el) => area(el) > 40000)
      .sort((a, b) => area(b) - area(a));
    const players = large(document.querySelectorAll("video"));
    if (players.length > 0) {
      const v = players[0];
      // The player may be showing a small version of several.
      const lines = (el) => Math.max(0, ...["size", "res", "label", "title", "src"]
        .map((n) => /(?:^|[^\d])(\d{3,4})(?:p|$)/i.exec(el.getAttribute(n) || ""))
        .map((m) => (m ? Number(m[1]) : 0)));
      const best = Array.from(v.querySelectorAll("source")).filter((el) => lines(el) > 0)
        .sort((a, b) => lines(b) - lines(a))[0];
      const from = [best && best.src, v.currentSrc, v.src]
        .concat(Array.from(v.querySelectorAll("source"), (el) => el.src));
      return from.map((u) => (u ? web(u) : "")).filter(Boolean).slice(0, 1);
    }
    const picture = large(document.images)[0];
    if (!picture) return [];
    // The picture often links to its full-size file.
    const link = picture.closest("a[href]");
    if (link && /\.(jpe?g|png|webp|gif|avif)$/i.test(link.pathname)) return [web(link.href)];
    // The page shows a size that fits the screen; the list names larger ones.
    const sizes = (picture.srcset || "").split(/,\s+/).map((part) => part.trim().split(/\s+/))
      .filter(([u, size]) => u && /^[\d.]+[wx]$/.test(size || ""))
      .sort((a, b) => parseFloat(b[1]) - parseFloat(a[1]));
    return [web((sizes[0] && sizes[0][0]) || picture.currentSrc || picture.src)].filter(Boolean);
  };

  (async () => {
    const request = { page: location.href, title: document.title, collect, media: [], posts: [] };
    try {
      const rule = feedRule();
      const walk = board() ? await walkBoard() : rule ? await walkFeed(rule) : null;
      if (!walk) request.media = seen();
      else if (walk.blocked) return tell({ failed: "The site wants to check your browser. Reload the page, pass the check, and try again" });
      else if (walk.posts.size === 0) {
        const check = document.querySelector("script[src*='/cdn-cgi/challenge-platform/']");
        return tell({ failed: check
          ? "The site wants to check your browser. Pass the check, then try again"
          : "No posts found in this list" });
      }
      else request.posts = Array.from(walk.posts, ([url, preview]) => ({ url, preview }));
      tell({ request });
    } catch (e) {
      tell({ failed: String((e && e.message) || e) });
    }
  })();
}

const LIMITS = { posts: 5000, feed: 200, pause: 1200 };

// `collect` true or false overrides the setting in Relay. `all` goes on through
// the following pages of a list.
function sendPage(tab, collect, all) {
  if (!tab || tab.id === undefined || !web(tab.url)) return;
  badge("\u2026", "Reading the page", false);
  chrome.scripting
    .executeScript({ target: { tabId: tab.id }, func: scanPage, args: [collect ?? null, { ...LIMITS, all: !!all }] })
    // A page the browser protects from scripts: its address can still be tried.
    .catch(() => hand({ page: tab.url, title: tab.title || "", collect }));
}

chrome.runtime.onMessage.addListener((msg, sender) => {
  if (!msg || !msg.relayScan || sender.id !== chrome.runtime.id) return;
  if (msg.failed) badge("!", msg.failed, true);
  else if (msg.request) hand(msg.request);
  else badge(String(msg.found), "Reading the list", false);
});

// A link leads to a post. A picture or video without a link is taken as it is.
function sendItem(info, tab, collect) {
  const link = web(info.linkUrl);
  const src = web(info.srcUrl);
  const page = web(tab && tab.url);
  if (link) hand({ page: link, collect });
  else if (src) hand({ page: page || src, title: (tab && tab.title) || "", media: [src], exact: true, collect });
  else sendPage(tab, collect);
}

const ITEM = ["link", "image", "video"];
const MENU = [
  ["item-now", "Send to Telegram", ITEM],
  ["item-collect", "Collect in Relay", ITEM],
  ["page-now", "Send this page to Telegram", ["page"]],
  ["page-collect", "Collect this page in Relay", ["page", "action"]],
  ["pages-now", "Send this and all following pages", ["page", "action"]],
  ["pages-collect", "Collect this and all following pages", ["page", "action"]],
];
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    for (const [id, title, contexts] of MENU) chrome.contextMenus.create({ id, title, contexts });
  });
});
chrome.contextMenus.onClicked.addListener((info, tab) => {
  const [what, way] = String(info.menuItemId).split("-");
  if (what === "item") sendItem(info, tab, way === "collect");
  else sendPage(tab, way === "collect", what === "pages");
});
chrome.commands.onCommand.addListener((command, tab) => { if (command === "send") sendPage(tab); });
chrome.action.onClicked.addListener((tab) => sendPage(tab));
