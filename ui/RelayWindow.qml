import QtQuick
import QtQuick.Controls as Controls
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Relay.js" as Relay

// The grid: an ordinary window the compositor can tile. It exists only while
// it is open; the work goes on without it.
FloatingWindow {
  id: root

  required property var engine
  signal dismissed()

  property string page: "queue" // or "sent"
  property bool settings: false
  property string viewed: "" // the tile that is open
  property string cursor: ""
  property var picked: [] // keys of tiles of one job, in the order of the clicks
  property int columns: 0 // while the slider moves
  property string dropZone: ""

  readonly property color ink: Commons.Color.foreground
  readonly property color dim: Util.alpha(ink, 0.65)
  readonly property color line: Util.alpha(ink, 0.16)
  readonly property color raised: Util.alpha(ink, 0.06)
  readonly property real side: Style.space(24)

  // The setting is meant for a window of ordinary width.
  readonly property int wanted: columns || engine.config.columns || 6
  readonly property real gridWidth: surface.width - side * 2
  readonly property int cols: Math.max(2, Math.min(14, Math.round(wanted * gridWidth / Style.space(1150))))
  readonly property real gap: Style.space(10)
  readonly property real tileWidth: Math.floor((gridWidth - gap * (cols - 1)) / cols)
  readonly property real tileHeight: Math.round(tileWidth * 3 / 4) + Style.space(23)

  readonly property var rows: Relay.queueRows(engine.jobs, cols, engine.known, engine.config.channel || "")
  readonly property var tiles: Relay.allTiles(rows)
  readonly property var chosen: picked.map(function (k) { return root.tiles.find(function (t) { return t.key === k }) }).filter(function (t) { return !!t })
  readonly property string scope: chosen.length > 0 ? chosen[0].job : ""
  readonly property var chosenIds: [].concat.apply([], chosen.map(function (t) { return t.ids }))
  readonly property var viewedTile: tiles.find(function (t) { return t.key === root.viewed }) || null
  readonly property bool empty: rows.length === 0

  title: "Relay"
  color: Commons.Color.background
  implicitWidth: Style.space(1200)
  implicitHeight: Style.space(800)
  minimumSize: Qt.size(Style.space(640), Style.space(420))
  onClosed: root.dismissed()
  onChosenChanged: if (chosen.length < picked.length) picked = chosen.map(function (t) { return t.key })
  onScopeChanged: words.text = chosen.length > 0 ? chosen[0].item.caption || "" : ""

  // ---- Choosing -----------------------------------------------------------------

  function jobOf(id) { return Relay.find(engine.jobs, id) }
  function choosable(tile) {
    if (tile.job === Relay.TRAY) return true
    var job = jobOf(tile.job)
    return !!job && job.status === "confirm" && job.question !== "repeat"
  }
  function press(tile, modifiers) {
    cursor = tile.key
    keys.forceActiveFocus()
    if (!choosable(tile)) { viewed = tile.key; return }
    var next = scope === tile.job ? picked.slice() : []
    var at = next.indexOf(tile.key)
    if ((modifiers & Qt.ShiftModifier) && next.length > 0) {
      // From the last chosen one to this one.
      var all = tiles.map(function (t) { return t.key })
      var a = all.indexOf(next[next.length - 1]), b = all.indexOf(tile.key)
      for (var i = a; i !== b; ) { i += a < b ? 1 : -1; if (next.indexOf(all[i]) < 0) next.push(all[i]) }
    } else if (at >= 0) next.splice(at, 1)
    else next.push(tile.key)
    picked = next
    if (next.length === 1) words.text = tile.item.caption || ""
  }
  function chooseAll() {
    // The list something is chosen in, or under the cursor, else the first one.
    var here = atCursor()
    var first = here && choosable(here) ? here : tiles.find(choosable)
    var job = scope || (first ? first.job : "")
    if (job !== "") picked = tiles.filter(function (t) { return t.job === job }).map(function (t) { return t.key })
  }

  // ---- Doing ----------------------------------------------------------------------

  // The caption that was typed belongs to the first of the chosen files.
  function keepWords() {
    if (scope === Relay.TRAY && words.text !== (chosen[0].item.caption || ""))
      engine.run(["tray", "caption", chosenIds[0]], words.text)
  }
  function join() {
    if (scope !== Relay.TRAY) return
    var albums = Relay.albumsOf(chosen)
    if (albums.length === 0) return engine.complain("An album holds 2 to 10 files")
    var text = words.text
    albums.forEach(function (ids, n) {
      engine.run(["tray", "album"].concat(ids))
      if (n === 0 && text !== "") engine.run(["tray", "caption", ids[0]], text)
    })
    picked = []
  }
  function send() {
    if (chosen.length === 0) {
      if (Relay.tray(engine.jobs).length > 0) engine.run(["tray", "send"])
      return
    }
    if (scope === Relay.TRAY) {
      keepWords()
      engine.run(["tray", "send"].concat(chosenIds))
    } else engine.run(["confirm", scope].concat(chosenIds))
    picked = []
  }
  function collect() { engine.run(["collect", scope].concat(chosenIds)); picked = [] }
  function drop() {
    if (scope === Relay.TRAY) engine.run(["tray", "drop"].concat(chosenIds))
    picked = []
  }
  function act(name, tile) {
    if (name === "split") engine.run(["tray", "split", tile.ids[0]])
    else if (name === "retry") {
      var failed = tile.items.filter(function (i) { return i.status === "error" })
      if (failed.length > 0) engine.run(["retry", tile.job, failed[0].id])
    }
  }
  function toggleAll() {
    var paused = engine.jobs.some(function (j) { return j.status === "paused" })
    engine.run([!engine.busy && paused ? "resume" : "pause"])
  }
  function zoom(step) {
    columns = Math.max(2, Math.min(12, wanted + step))
    saveZoom.restart()
  }
  function show(name) { page = name; settings = false; viewed = ""; keys.forceActiveFocus() }
  function toggleSettings() { viewed = ""; settings = !settings; keys.forceActiveFocus() }
  function move(dx, dy) {
    var to = Relay.neighbour(rows, cursor, dx, dy)
    if (!to) return
    cursor = to.key
    list.positionViewAtIndex(to.row, ListView.Contain)
  }
  function atCursor() { return tiles.find(function (t) { return t.key === root.cursor }) || null }
  function back() {
    if (viewed !== "") viewed = ""
    else if (settings) settings = false
    else if (picked.length > 0) picked = []
    else dismissed()
    keys.forceActiveFocus()
  }

  Timer { id: saveZoom; interval: 500; onTriggered: root.engine.run(["config", "--columns", String(root.columns)]) }

  // Ctrl+V: files copied in a file manager, or a link.
  Process {
    id: paste
    command: ["sh", "-c", "wl-paste -n -t text/uri-list 2>/dev/null || wl-paste -n -t text 2>/dev/null | head -c 16384"]
    stdout: StdioCollector { id: pasted }
    onExited: root.take(pasted.text.split(/\r?\n/), false)
  }
  function take(urls, album) {
    var paths = [], links = []
    urls.forEach(function (u) {
      u = String(u).trim()
      if (/^file:\/\//.test(u)) paths.push(decodeURIComponent(u.replace(/^file:\/\/[^\/]*/, "")))
      else if (/^\//.test(u)) paths.push(u)
      else if (Relay.isLink(u)) links.push(u)
    })
    if (paths.length > 0) engine.put(paths, album)
    else if (links.length > 0) links.slice(0, 20).forEach(function (l) { engine.add(l) })
    else engine.complain("There are no photos or videos here")
  }

  // ---- What a section says -----------------------------------------------------------

  function about(job) {
    var items = job.items || []
    var e = engine
    if (job.error) return e.errorText(job.error)
    if (job.id === Relay.TRAY) {
      var late = items.filter(function (i) { return i.status === "downloading" || (i.status === "waiting" && i.via !== "local") }).length
      return late > 0 ? e.tr("tray.late").arg(e.trn("files", items.length)).arg(e.number(late)) : e.tr("tray.info").arg(e.trn("files", items.length))
    }
    if (job.status === "resolving") return e.tr("job.resolving")
    if (job.status === "confirm") {
      if (job.question === "repeat") return e.tr("question.repeat")
      return e.tr("question." + job.question).arg(e.number(job.found || 0)).arg(e.number((job.found || 0) - (job.known || 0)))
    }
    var wait = Math.round((job.wait_until || 0) - Date.now() / 1000)
    if (wait > 0) return e.tr("job.wait").arg(e.number(wait))
    var from = Relay.host(job.source)
    var text = e.tr("job.progress").arg(e.number(Relay.sentIn(job))).arg(e.number(items.length)).arg(job.channel_title || e.channelName)
    if (job.status === "paused" || job.status === "stopped") text = e.tr("job." + job.status) + ". " + text
    return from !== "" && from !== e.titleOf(job) ? from + ". " + text : text
  }
  // [name, icon, kind]
  function offers(job) {
    switch (job.status) {
      case "confirm":
        if (job.question === "partial") return [["retry", "󰑐", "main"], ["confirm", "", "line"], ["collect", "", "line"], ["remove", "", "bare"]]
        if (job.question === "repeat") return [["again", "󰒊", "main"], ["remove", "", "line"]]
        return job.collect ? [["collect", "󰐕", "main"], ["remove", "", "bare"]]
          : [["confirm", "󰒊", "main"], ["collect", "", "line"], ["remove", "", "bare"]]
      case "resolving": return [["remove", "󰅖", "line"]]
      case "active": return [["pause", "󰏤", "line"], ["stop", "󰅖", "line"]]
      case "paused": return [["resume", "󰐊", "main"], ["stop", "󰅖", "line"]]
      case "stopped": return [["resume", "󰐊", "line"], ["remove", "", "line"]]
      case "error": return [["retry", "󰑐", "line"], ["remove", "", "line"]]
    }
    return []
  }
  function offer(name, job) { engine.run([name === "again" ? "confirm" : name, job.id]) }

  Component.onCompleted: { engine.withHistory = true; engine.askLogin(); engine.run(["history", "tidy"]); keys.forceActiveFocus() }
  Component.onDestruction: if (engine) engine.withHistory = false

  Rectangle {
    id: surface
    objectName: "surface"
    anchors.fill: parent
    color: root.color

    Item {
      id: keys
      anchors.fill: parent
      focus: true
      Keys.onPressed: function (event) {
        var ctrl = event.modifiers & Qt.ControlModifier
        var tile = root.atCursor()
        event.accepted = true
        if (event.key === Qt.Key_Escape) root.back()
        else if (ctrl && event.key === Qt.Key_V) paste.running = true
        else if (ctrl && event.key === Qt.Key_O) root.engine.pick()
        else if (event.text === "+" || event.text === "=" || (ctrl && event.key === Qt.Key_Plus)) root.zoom(-1)
        else if (event.text === "-" || (ctrl && event.key === Qt.Key_Minus)) root.zoom(1)
        else if (root.viewed !== "" && (event.key === Qt.Key_Left || event.key === Qt.Key_Right)) viewer.step(event.key === Qt.Key_Left ? -1 : 1)
        else if (root.viewed !== "" && event.key === Qt.Key_Space) root.back()
        else if (root.page !== "queue" || root.settings || root.viewed !== "") event.accepted = false
        else if (event.key === Qt.Key_Left) root.move(-1, 0)
        else if (event.key === Qt.Key_Right) root.move(1, 0)
        else if (event.key === Qt.Key_Up) root.move(0, -1)
        else if (event.key === Qt.Key_Down) root.move(0, 1)
        else if (event.key === Qt.Key_Space && tile) root.viewed = tile.key
        else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && ctrl) root.send()
        else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && tile) root.press(tile, event.modifiers)
        else if (event.key === Qt.Key_Delete && root.scope === Relay.TRAY) root.drop()
        // By its place too: another layout has another letter on it.
        else if ((event.key === Qt.Key_A || event.nativeScanCode === 38) && root.picked.length > 1) root.join()
        else event.accepted = false
      }
    }

    // These work wherever the cursor is, a text field included, and with any
    // keyboard layout that has a Latin one next to it.
    component Hotkey: Shortcut { enabled: root.dropZone === "" }
    Hotkey { sequence: "Ctrl+,"; onActivated: root.toggleSettings() }
    Hotkey { sequence: "Ctrl+1"; onActivated: root.show("queue") }
    Hotkey { sequence: "Ctrl+2"; onActivated: root.show("sent") }
    Hotkey {
      sequence: "Ctrl+F"
      onActivated: {
        if (root.page !== "sent" || root.settings || root.viewed !== "") root.show("sent")
        if (sent.item) sent.item.search()
      }
    }
    Hotkey { sequence: "Ctrl+A"; enabled: root.page === "queue" && !root.settings && root.viewed === ""; onActivated: root.chooseAll() }
    Hotkey { sequence: "Ctrl+K"; onActivated: { root.viewed = ""; channels.open() } }
    Hotkey { sequence: "Ctrl+P"; onActivated: root.toggleAll() }
    Hotkey { sequence: "Ctrl+W"; onActivated: root.dismissed() }

    // ---- Header ---------------------------------------------------------------------

    Item {
      id: header
      anchors { left: parent.left; right: parent.right; top: parent.top }
      height: Style.space(56)
      z: 3
      Rectangle { anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 1; color: root.line }

      Row {
        anchors { left: parent.left; leftMargin: root.side; top: parent.top; bottom: parent.bottom }
        spacing: Style.space(20)
        Label { visible: surface.width > Style.space(900); anchors.verticalCenter: parent.verticalCenter; text: "Relay"; font.pixelSize: Style.font.heading; font.bold: true }
        Repeater {
          model: ["queue", "sent"]
          Item {
            id: tab
            required property string modelData
            readonly property bool on: root.page === modelData && !root.settings
            readonly property int count: modelData === "queue" ? Relay.queued(root.engine.jobs) : 0
            width: tabText.implicitWidth
            height: header.height
            Label {
              id: tabText
              anchors.centerIn: parent
              text: root.engine.tr("tab." + tab.modelData) + (tab.count > 0 ? " " + root.engine.number(tab.count) : "")
              font.pixelSize: Style.font.subtitle
              font.bold: tab.on
              color: tab.on ? root.ink : root.dim
            }
            Rectangle { visible: tab.on; anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: Style.space(3); color: Commons.Color.accent }
            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: root.show(tab.modelData) }
          }
        }
      }
      Row {
        anchors { right: parent.right; rightMargin: root.side; verticalCenter: parent.verticalCenter }
        spacing: Style.space(8)
        // Where pages from the browser go.
        Row {
          anchors.verticalCenter: parent.verticalCenter
          Repeater {
            model: [false, true]
            Rectangle {
              id: way
              required property bool modelData
              readonly property bool on: (root.engine.config.collect === true) === modelData
              width: wayText.implicitWidth + Style.space(22)
              height: Style.space(36)
              color: on ? Util.alpha(Commons.Color.accent, 0.16) : wayArea.containsMouse ? root.raised : "transparent"
              border { width: 1; color: on ? Commons.Color.accent : root.line }
              z: on ? 1 : 0
              Label { id: wayText; anchors.centerIn: parent; text: root.engine.tr(way.modelData ? "way.collect" : "way.now"); font.bold: way.on }
              MouseArea {
                id: wayArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: if (!way.on) root.engine.run(["config", "--collect", way.modelData ? "on" : "off"])
              }
            }
          }
        }
        ChannelPick {
          id: channels
          engine: root.engine
          width: Math.min(Style.space(230), surface.width * 0.2)
          anchors.verticalCenter: parent.verticalCenter
          onDone: keys.forceActiveFocus()
        }
        Act { icon: "󰐕"; text: surface.width > Style.space(820) ? root.engine.tr("act.files") : ""; hint: "Ctrl+O"; onClicked: root.engine.pick() }
        Act {
          readonly property bool paused: !root.engine.busy && root.engine.jobs.some(function (j) { return j.status === "paused" })
          kind: "bare"
          icon: paused ? "󰐊" : "󰏤"
          hint: root.engine.tr(paused ? "act.resumeAll" : "act.pauseAll") + " (Ctrl+P)"
          enabled: paused || root.engine.busy
          onClicked: root.toggleAll()
        }
        Act { kind: "bare"; icon: "󰒓"; hint: root.engine.tr("settings") + " (Ctrl+,)"; onClicked: root.toggleSettings() }
      }
    }

    // ---- The queue --------------------------------------------------------------------

    ListView {
      id: list
      anchors { left: parent.left; right: parent.right; top: header.bottom; bottom: bar.visible ? bar.top : footer.top }
      visible: root.page === "queue" && !root.settings && !root.empty
      clip: true
      topMargin: Style.space(10)
      bottomMargin: Style.space(10)
      boundsBehavior: Flickable.StopAtBounds
      cacheBuffer: 600
      reuseItems: false
      model: ScriptModel { values: root.rows; objectProp: "key" }
      Controls.ScrollBar.vertical: Controls.ScrollBar { }
      delegate: Item {
        id: row
        required property var modelData
        width: list.width
        height: modelData.type === "head" ? Style.space(56) : modelData.height * (root.tileHeight + Style.space(12))

        Loader {
          active: row.modelData.type === "head"
          anchors { fill: parent; leftMargin: root.side; rightMargin: root.side }
          sourceComponent: Item {
            readonly property var job: row.modelData.job
            readonly property bool own: job.id === Relay.TRAY
            Label {
              id: name
              anchors.verticalCenter: parent.verticalCenter
              width: Math.min(implicitWidth, parent.width * 0.35)
              text: root.engine.titleOf(parent.job)
              font.pixelSize: Style.font.heading
              font.bold: true
            }
            Label {
              anchors { left: name.right; leftMargin: Style.space(14); right: tools.left; rightMargin: Style.space(14); verticalCenter: parent.verticalCenter }
              text: root.about(parent.job)
              color: parent.job.error ? Commons.Color.urgent : root.dim
            }
            Row {
              id: tools
              anchors { right: parent.right; verticalCenter: parent.verticalCenter }
              spacing: Style.space(8)
              Repeater {
                model: root.offers(row.modelData.job).filter(function () { return row.modelData.job.id !== Relay.TRAY })
                Act {
                  required property var modelData
                  text: root.engine.tr("act." + modelData[0])
                  icon: modelData[1]
                  kind: modelData[2]
                  onClicked: root.offer(modelData[0], row.modelData.job)
                }
              }
              Act {
                visible: parent.parent.own && root.scope !== Relay.TRAY
                enabled: row.modelData.tiles.some(function (t) { return t.status === "ready" })
                kind: "main"
                icon: "󰒊"
                text: root.engine.trn("act.sendPosts", row.modelData.tiles.length)
                onClicked: root.engine.run(["tray", "send"])
              }
            }
          }
        }

        Repeater {
          model: ScriptModel { values: row.modelData.cells || []; objectProp: "key" }
          Item {
            id: cell
            required property var modelData
            readonly property var tile: modelData.tile
            x: root.side + modelData.x * (root.tileWidth + root.gap)
            y: modelData.y * (root.tileHeight + Style.space(12))
            width: modelData.span * root.tileWidth + (modelData.span - 1) * root.gap
            height: modelData.span * root.tileHeight + (modelData.span - 1) * Style.space(12)
            Loader {
              anchors.fill: parent
              active: cell.tile.type !== "add"
              sourceComponent: Tile {
                tile: cell.tile
                engine: root.engine
                paper: root.color
                number: root.picked.indexOf(cell.tile.key) + 1
                choosing: root.choosable(cell.tile)
                current: root.cursor === cell.tile.key && keys.activeFocus
                onPressed: function (modifiers) { root.press(cell.tile, modifiers) }
                onOpened: root.viewed = cell.tile.key
                onAct: function (name) { root.act(name, cell.tile) }
              }
            }
            Loader {
              width: parent.width
              height: parent.height - Style.space(23)
              active: cell.tile.type === "add"
              sourceComponent: Rectangle {
                color: more.containsMouse ? root.raised : "transparent"
                border { width: 1; color: Util.alpha(root.ink, 0.35) }
                Column {
                  anchors.centerIn: parent
                  spacing: Style.space(4)
                  Label { anchors.horizontalCenter: parent.horizontalCenter; text: "󰐕"; font.pixelSize: Style.font.iconLarge }
                  Label { visible: root.tileWidth > Style.space(90); text: root.engine.tr("act.more") }
                }
                MouseArea { id: more; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.engine.pick() }
              }
            }
          }
        }
      }
    }
    WheelHandler {
      acceptedModifiers: Qt.ControlModifier
      property real turned: 0
      onWheel: function (event) {
        turned += event.angleDelta.y
        if (Math.abs(turned) < 120) return
        root.zoom(turned > 0 ? -1 : 1)
        turned = 0
      }
    }

    // ---- Nothing yet --------------------------------------------------------------------

    Item {
      anchors { left: parent.left; right: parent.right; top: header.bottom; bottom: footer.top; margins: root.side }
      visible: root.page === "queue" && !root.settings && root.empty
      Rectangle {
        id: invite
        width: Math.round((parent.width - root.gap) * 2 / 3)
        height: parent.height
        color: root.raised
        Column {
          anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: Style.space(36) }
          spacing: Style.space(16)
          Label { width: parent.width; text: root.engine.tr("empty.title"); font.pixelSize: Math.max(Style.font.display, Math.min(Style.space(40), invite.width / 16)); font.bold: true; wrapMode: Text.Wrap; lineHeight: 1.1 }
          Label {
            width: Math.min(parent.width, Style.space(520))
            wrapMode: Text.Wrap
            color: root.dim
            font.pixelSize: Style.font.title
            text: !root.engine.loggedIn ? root.engine.tr("empty.login")
              : root.engine.channelName === "" ? root.engine.tr("empty.channel") : root.engine.tr("empty.text").arg(root.engine.channelName)
          }
          Act {
            kind: "main"
            icon: root.engine.loggedIn ? "󰐕" : "󰍂"
            text: root.engine.tr(root.engine.loggedIn ? "act.pick" : "login.start")
            implicitHeight: Style.space(44)
            onClicked: root.engine.loggedIn ? root.engine.pick() : root.settings = true
          }
        }
      }
      Rectangle {
        anchors { left: invite.right; leftMargin: root.gap; right: parent.right }
        height: parent.height
        color: "transparent"
        border { width: 1; color: root.line }
        Column {
          anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: Style.space(28) }
          spacing: Style.space(14)
          Label { width: parent.width; text: root.engine.tr("empty.web"); font.pixelSize: Style.font.display * 0.85; font.bold: true; wrapMode: Text.Wrap }
          Label { width: parent.width; text: root.engine.tr("empty.webText"); color: root.dim; font.pixelSize: Style.font.title; wrapMode: Text.Wrap }
          Rectangle {
            width: combo.implicitWidth + Style.space(20)
            height: combo.implicitHeight + Style.space(12)
            color: root.raised
            Label { id: combo; anchors.centerIn: parent; text: "Alt+Shift+R"; font.bold: true; font.pixelSize: Style.font.title }
          }
          Label { width: parent.width; text: root.engine.tr("empty.paste"); color: root.dim; wrapMode: Text.Wrap }
        }
      }
    }

    Loader {
      id: sent
      anchors { left: parent.left; right: parent.right; top: header.bottom; bottom: footer.top }
      active: root.page === "sent" && !root.settings
      sourceComponent: SentPage { engine: root.engine; cols: root.cols + 1; side: root.side; paper: root.color; onLeave: keys.forceActiveFocus() }
    }
    Loader {
      anchors { left: parent.left; right: parent.right; top: header.bottom; bottom: footer.top }
      active: root.settings
      sourceComponent: SettingsPage { engine: root.engine; side: root.side; paper: root.color; onLeave: root.back() }
    }

    // ---- With the chosen ones -------------------------------------------------------------

    Rectangle {
      id: bar
      anchors { left: parent.left; right: parent.right; bottom: footer.top }
      height: Style.space(68)
      visible: root.page === "queue" && !root.settings && root.chosen.length > 0
      color: Util.mix(root.color, root.ink, 0.06)
      MouseArea { anchors.fill: parent }
      Rectangle { width: parent.width; height: 1; color: root.line }
      Label {
        id: amount
        anchors { left: parent.left; leftMargin: root.side; verticalCenter: parent.verticalCenter }
        text: root.engine.trn("chosen", root.chosenIds.length)
        font.pixelSize: Style.font.heading
        font.bold: true
      }
      TextField {
        id: words
        visible: root.scope === Relay.TRAY
        anchors { left: amount.right; leftMargin: Style.space(20); right: deeds.left; rightMargin: Style.space(14); verticalCenter: parent.verticalCenter }
        placeholderText: root.engine.tr("caption.hint")
        onAccepted: { root.keepWords(); root.picked = []; keys.forceActiveFocus() }
        Keys.onEscapePressed: keys.forceActiveFocus()
      }
      Row {
        id: deeds
        anchors { right: parent.right; rightMargin: root.side; verticalCenter: parent.verticalCenter }
        spacing: Style.space(8)
        Act { kind: "bare"; text: root.engine.tr("act.clear"); onClicked: root.picked = [] }
        Act { visible: root.scope === Relay.TRAY; text: root.engine.tr("act.drop"); onClicked: root.drop() }
        Act { visible: root.scope !== Relay.TRAY; text: root.engine.tr("act.collect"); onClicked: root.collect() }
        Act { icon: "󰒊"; kind: joiner.visible ? "line" : "main"; text: root.engine.tr("act.send"); onClicked: root.send() }
        Act { id: joiner; visible: root.scope === Relay.TRAY && Relay.albumsOf(root.chosen).length > 0; kind: "main"; text: root.engine.tr("act.join"); onClicked: root.join() }
      }
    }

    // ---- Footer ---------------------------------------------------------------------------

    Item {
      id: footer
      anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
      height: Style.space(44)
      Rectangle { width: parent.width; height: 1; color: root.line }
      Label {
        anchors { left: parent.left; leftMargin: root.side; right: lens.left; rightMargin: Style.space(20); verticalCenter: parent.verticalCenter }
        readonly property int remaining: root.engine.progress.all - root.engine.progress.done
        text: root.engine.problem || root.engine.notice
          || (root.engine.busy ? root.engine.trn("foot.left", remaining) + (root.engine.speed > 0 ? ", " + root.engine.tr("foot.speed").arg(root.engine.sizeText(root.engine.speed)) : "")
            : root.empty ? "" : root.engine.tr("foot.hint"))
        color: root.engine.problem !== "" ? Commons.Color.urgent : root.dim
      }
      Row {
        id: lens
        anchors { right: parent.right; rightMargin: root.side; verticalCenter: parent.verticalCenter }
        spacing: Style.space(10)
        Label { anchors.verticalCenter: parent.verticalCenter; text: "󰋁"; color: root.dim; font.pixelSize: Style.font.icon }
        PanelSlider {
          width: Style.space(140)
          anchors.verticalCenter: parent.verticalCenter
          minimum: 2
          maximum: 12
          step: 1
          integer: true
          value: 14 - root.wanted // to the right is larger
          trackColor: root.line
          fillColor: Commons.Color.accent
          knobColor: Commons.Color.accent
          onMoved: function (v) { if (14 - v !== root.wanted) { root.columns = 14 - v; saveZoom.restart() } }
          Accessible.role: Accessible.Slider
          Accessible.name: root.engine.tr("zoom")
        }
        Label { anchors.verticalCenter: parent.verticalCenter; text: "󰝘"; color: root.dim; font.pixelSize: Style.font.iconLarge }
      }
    }

    Viewer {
      id: viewer
      anchors.fill: parent
      visible: root.viewedTile !== null
      tile: root.viewedTile
      tiles: root.tiles
      engine: root.engine
      paper: root.color
      z: 5
      onShow: function (key) { root.viewed = key; root.cursor = key }
      onLeave: root.back()
      onRetry: root.act("retry", root.viewedTile)
      onSplit: root.act("split", root.viewedTile)
      onFocusBack: keys.forceActiveFocus()
    }

    // ---- Files over the window ----------------------------------------------------------------

    DropArea {
      id: dropping
      anchors.fill: parent
      z: 10
      keys: ["text/uri-list"]
      property int count: 0
      onEntered: function (drag) { count = drag.urls.length; root.dropZone = drag.x > width / 2 ? "album" : "posts" }
      onPositionChanged: function (drag) { root.dropZone = drag.x > width / 2 ? "album" : "posts" }
      onExited: root.dropZone = ""
      onDropped: function (drop) {
        var album = root.dropZone === "album"
        root.dropZone = ""
        root.show("queue")
        root.take(drop.urls, album)
        drop.accept(Qt.CopyAction)
      }
    }
    Rectangle {
      anchors { left: parent.left; right: parent.right; top: header.bottom; bottom: parent.bottom }
      visible: root.dropZone !== ""
      z: 9
      color: root.color
      Row {
        anchors { fill: parent; margins: root.side }
        spacing: Style.space(12)
        Repeater {
          model: ["posts", "album"]
          Rectangle {
            id: zone
            required property string modelData
            readonly property bool on: root.dropZone === modelData
            readonly property color text: on ? root.color : root.ink
            // The row may be gone first when the shell reloads the plugin.
            width: parent ? (parent.width - parent.spacing) / 2 : 0
            height: parent ? parent.height : 0
            color: on ? Commons.Color.accent : root.raised
            Column {
              anchors { left: parent.left; right: parent.right; top: parent.top; margins: Style.space(32) }
              spacing: Style.space(8)
              Label { width: parent.width; text: root.engine.tr("drop." + zone.modelData); color: zone.text; font.pixelSize: Style.font.displayLarge; font.bold: true; wrapMode: Text.Wrap }
              Label { width: parent.width; text: root.engine.tr("drop." + zone.modelData + "Text"); color: zone.text; font.pixelSize: Style.font.title; wrapMode: Text.Wrap }
            }
            // The shape of what comes out.
            Grid {
              anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: Style.space(48) }
              readonly property bool apart: zone.modelData === "posts"
              columns: apart ? 4 : 3
              spacing: apart ? Style.space(16) : Style.space(3)
              Repeater {
                model: Math.min(parent.apart ? 8 : 9, Math.max(2, dropping.count))
                Rectangle { width: Style.space(64); height: width; color: Util.alpha(zone.text, 0.22) }
              }
            }
          }
        }
      }
    }
  }
}
