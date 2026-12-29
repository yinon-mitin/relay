import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import "Relay.js" as Relay

// What the bar and the window know and can do. The queue belongs to the
// `relay` program: this reads its files and asks it to act, and never writes
// them itself.
Item {
  id: root
  visible: false

  property string program: Qt.resolvedUrl("../bin/dist/relay").toString().replace("file://", "")
  property string stateDir: (Quickshell.env("XDG_STATE_HOME") || Quickshell.env("HOME") + "/.local/state") + "/relay"
  readonly property string extensionDir: Qt.resolvedUrl("../extension").toString().replace("file://", "")

  property var jobs: []
  property var config: ({})
  property var history: []
  property var seen: [] // what stayed of records that are gone
  property var channels: []
  // The history is long and only the window needs it.
  property bool withHistory: false
  property bool loggedIn: true
  property string problem: ""
  property string notice: ""
  property real speed: 0

  readonly property var known: Relay.knownFiles(history.concat(seen))
  readonly property var channelOptions: Relay.channelOptions(channels, config)
  readonly property string channelName: config.channel_title || config.channel || ""
  readonly property var progress: Relay.progress(jobs)
  readonly property bool needsUser: Relay.needsUser(jobs)
  readonly property bool busy: progress.all > 0

  // ---- Words ------------------------------------------------------------------

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("../i18n") }
  function tr(key) { return strings.t(key) }
  function trn(key, n) { return strings.tn(key, n).arg(Commons.I18n.formatNumber(n)) }
  function number(n) { return Commons.I18n.formatNumber(n) }
  function sizeText(bytes) {
    var s = Relay.size(bytes)
    return Commons.I18n.formatNumber(s.value, s.decimals) + " " + tr("unit." + s.unit)
  }
  function errorText(message) {
    var key = "error:" + message
    var text = strings.t(key)
    return text === key ? message : text
  }
  function clockText(seconds) { return Relay.clock(seconds) }
  function timeText(at) { return new Date(at * 1000).toLocaleTimeString(Qt.locale(Commons.I18n.formatLocale), Locale.ShortFormat) }
  function dayText(ms) {
    var days = Math.round((Relay.day(Date.now() / 1000) - ms) / 86400000)
    if (days === 0) return tr("day.today")
    if (days === 1) return tr("day.yesterday")
    return new Date(ms).toLocaleDateString(Qt.locale(Commons.I18n.formatLocale), "d MMMM yyyy")
  }
  function titleOf(job) {
    if (job.id === Relay.TRAY) return tr((job.items || []).every(function (i) { return i.via === "local" }) ? "tray.own" : "tray.mixed")
    return job.title || (job.source ? Relay.host(job.source) : tr("job.composed"))
  }

  // ---- Actions ------------------------------------------------------------------

  property var pending: []

  // `line` goes to stdin: addresses and captions do not belong among the
  // arguments, which every program can read.
  function run(args, line, then) {
    pending = pending.concat([{ args: args, line: line, then: then || null }])
    next()
  }
  function next() {
    if (runner.running || pending.length === 0) return
    var one = pending[0]
    pending = pending.slice(1)
    runner.line = one.line === undefined ? null : one.line
    runner.then = one.then
    runner.command = [program].concat(one.args)
    runner.running = true
  }
  function say(text) { problem = ""; notice = text; forget.restart() }
  function complain(text) { notice = ""; problem = errorText(text); forget.restart() }
  function firstError(text) { return text.trim().split("\n")[0].replace(/^(relay|Error): /, "") || tr("failed") }

  function add(url) { run(["add", "-"], url.trim(), function () { root.say(root.tr("said.added")) }) }
  function put(paths, album) {
    if (paths.length === 0) return
    run(["put"].concat(album ? ["--album"] : [], ["--"], paths), undefined, function (out) {
      var r = JSON.parse(out)
      root.say(r.skipped > 0 ? root.tr("said.skipped").arg(root.trn("files", r.added)).arg(root.number(r.skipped))
        : r.added === 0 ? root.tr("said.nothing") : root.trn("said.put", r.added))
    })
  }
  function pick() { if (!picker.running) picker.running = true }
  function pickChannel(id) { if (id !== "" && id !== config.channel) run(["config", "--channel", id]) }
  function open(path) { Quickshell.execDetached(["xdg-open", path]) }
  function askChannels() { if (loggedIn && !lister.running) lister.running = true }
  function askLogin() { looker.running = true }

  Timer { id: forget; interval: 8000; onTriggered: { root.problem = ""; root.notice = "" } }

  Process {
    id: runner
    property var line: null
    property var then: null
    stdinEnabled: true
    stdout: StdioCollector { id: said }
    stderr: StdioCollector { id: wrong }
    onStarted: {
      if (line !== null) write(line)
      stdinEnabled = false // the program waits for the end of the text
    }
    onExited: function (code) {
      stdinEnabled = true
      if (code !== 0) root.complain(root.firstError(wrong.text))
      else if (then) then(said.text)
      queueFile.reload()
      // Also a file that was not there when the window opened.
      if (root.withHistory) { historyFile.reload(); seenFile.reload() }
      root.next()
    }
  }
  Process {
    id: picker
    command: ["omarchy-file-select", "--multiple", "--title", root.tr("pick"), "--extensions",
      "jpg jpeg png webp bmp tif tiff heic heif avif gif mp4 m4v mov webm mkv avi"]
    stdout: StdioCollector { id: picked }
    onExited: function (code) {
      if (code === 0) root.put(picked.text.split("\n").filter(function (p) { return p !== "" }), false)
    }
  }
  Process {
    id: lister
    command: [root.program, "channels", "--json"]
    stdout: StdioCollector { id: listed }
    stderr: StdioCollector { id: unlisted }
    onExited: function (code) {
      if (code === 0) root.channels = Relay.parseList(listed.text)
      else root.complain(root.firstError(unlisted.text))
    }
  }
  // Only whether it is there: the file holds the login itself.
  Process {
    id: looker
    command: ["test", "-s", root.stateDir + "/account.json"]
    running: true
    onExited: function (code) { root.loggedIn = code === 0 }
  }

  // ---- Files --------------------------------------------------------------------

  property var marks: ({})
  property real marked: 0

  FileView {
    id: queueFile
    path: root.stateDir + "/queue.json"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: {
      var s = Relay.parse(text())
      root.jobs = s.jobs
      root.config = s.config
    }
  }
  FileView {
    id: historyFile
    path: root.withHistory ? root.stateDir + "/history.jsonl" : ""
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.history = Relay.parseHistory(text())
  }
  FileView {
    id: seenFile
    path: root.withHistory ? root.stateDir + "/seen.jsonl" : ""
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.seen = Relay.parseHistory(text())
  }
  FileView {
    path: root.stateDir + "/channels.json"
    printErrors: false
    onLoaded: if (root.channels.length === 0) root.channels = Relay.parseList(text())
  }
  Timer {
    interval: 2000
    repeat: true
    running: root.withHistory && root.busy
    onRunningChanged: { root.speed = 0; root.marked = 0 }
    onTriggered: {
      var now = Date.now()
      var marks = Relay.moved(root.jobs)
      if (root.marked > 0) root.speed = root.speed * 0.4 + Relay.speed(root.marks, marks, now - root.marked) * 0.6
      root.marks = marks
      root.marked = now
    }
  }
}
