import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "ui"
import "ui/Relay.js" as Relay

// The icon on the bar. A left click opens the card, a right click the window.
BarWidget {
  id: root
  moduleName: "io.github.yinon-mitin.relay"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  property bool opened: false
  property alias windowOpen: window.active
  readonly property var card: Relay.card(engine.jobs)
  readonly property var tray: Relay.tray(engine.jobs)
  readonly property var asking: engine.jobs.find(function (j) { return j.status === "confirm" }) || null
  readonly property color ink: Commons.Color.popups.text
  readonly property color dim: Util.alpha(ink, 0.65)

  function close() { opened = false }
  function showWindow() { close(); window.active = true }
  function toggleWindow() { if (window.active) window.active = false; else showWindow() }

  // omarchy-shell io.github.yinon-mitin.relay window
  ShellIpc {
    target: root.moduleName
    function toggle(): void { root.opened = !root.opened }
    function window(): void { root.toggleWindow() }
  }

  Engine { id: engine }
  // Links the program for browsers and terminals. Quiet when it is in place.
  Process { command: ["bash", Qt.resolvedUrl("bin/configure").toString().replace("file://", "")]; running: true }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰒊"
    labelText: engine.busy ? engine.progress.done + "/" + engine.progress.all : root.tray.length > 0 ? String(root.tray.length) : ""
    active: engine.needsUser
    tooltipText: root.opened ? "" : engine.busy ? engine.tr("tip.busy").arg(engine.progress.done).arg(engine.progress.all)
      : engine.needsUser ? engine.tr("tip.asks") : "Relay"
    onPressed: function (mouseButton) {
      if (mouseButton === Qt.RightButton) root.toggleWindow()
      else root.opened = !root.opened
    }
  }

  LazyLoader {
    id: window
    active: false
    RelayWindow { engine: engine; onDismissed: window.active = false }
  }

  PopupCard {
    id: popup
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    contentWidth: popup.fittedContentWidth(Style.space(380))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.space(14)

      Item {
        width: parent.width
        height: title.implicitHeight
        Label {
          id: title
          anchors.left: parent.left
          width: Math.min(implicitWidth, parent.width * 0.6)
          color: root.ink
          font.pixelSize: Style.font.heading
          font.bold: true
          text: root.card.job ? engine.titleOf(root.card.job) : root.tray.length > 0 ? engine.titleOf({ id: Relay.TRAY, items: root.tray }) : "Relay"
        }
        Label {
          anchors { left: title.right; leftMargin: Style.space(12); right: parent.right; baseline: title.baseline }
          horizontalAlignment: Text.AlignRight
          color: root.dim
          text: { var c = root.card.job ? root.card.job.channel_title || engine.channelName : engine.channelName; return c ? engine.tr("card.to").arg(c) : "" }
        }
      }

      Tile {
        visible: root.card.now !== null
        width: parent.width
        height: Math.round(width * 10 / 16) + lineHeight
        tile: root.card.now || ({ type: "file", items: [], status: "waiting", name: "", thumb: "", kind: "photo", fraction: 0, size: 0, error: "" })
        engine: engine
        ink: root.ink
        paper: Commons.Color.popups.background
        onPressed: root.showWindow()
      }
      Row {
        id: nexts
        readonly property var shots: root.card.job ? root.card.next : root.tray.slice(0, 4)
        readonly property int more: root.card.job ? root.card.more : Math.max(0, root.tray.length - 4)
        readonly property int places: shots.length + (more > 0 ? 1 : 0)
        visible: places > 0
        width: parent.width
        spacing: Style.space(8)
        Repeater {
          model: nexts.shots.length
          Shot {
            required property int index
            readonly property var one: nexts.shots[index] || ({})
            width: (nexts.width - nexts.spacing * 4) / 5
            height: Style.space(58)
            thumb: one.thumb || ""
            kind: one.kind || Relay.kind(one.name)
            pale: !!root.card.job && one.status !== "ready"
            detail: 200
            ink: root.ink
          }
        }
        Rectangle {
          visible: nexts.more > 0
          width: (nexts.width - nexts.spacing * 4) / 5
          height: Style.space(58)
          color: Util.alpha(root.ink, 0.06)
          Label { anchors.centerIn: parent; text: "+" + nexts.more; color: root.ink; font.bold: true }
        }
      }
      Label {
        width: parent.width
        wrapMode: Text.Wrap
        color: engine.problem !== "" ? Commons.Color.urgent : root.dim
        visible: text !== ""
        text: engine.problem !== "" ? engine.problem
          : root.asking ? engine.tr("card.asks").arg(engine.titleOf(root.asking))
          : engine.needsUser ? engine.tr("tip.asks")
          : root.card.job ? "" : root.tray.length > 0 ? engine.tr("tray.info").arg(engine.trn("files", root.tray.length)) : engine.tr("card.empty")
      }
      Row {
        width: parent.width
        spacing: Style.space(8)
        Act {
          width: two.visible ? (parent.width - parent.spacing) / 2 : parent.width
          implicitHeight: Style.space(40)
          kind: "main"
          ink: root.ink
          paper: Commons.Color.popups.background
          text: engine.tr("card.open")
          onClicked: root.showWindow()
        }
        Act {
          id: two
          readonly property bool paused: engine.jobs.some(function (j) { return j.status === "paused" })
          visible: engine.busy || paused || root.tray.length > 0
          width: (parent.width - parent.spacing) / 2
          implicitHeight: Style.space(40)
          ink: root.ink
          paper: Commons.Color.popups.background
          icon: engine.busy ? "󰏤" : paused ? "󰐊" : "󰒊"
          text: engine.tr(engine.busy ? "act.pause" : paused ? "act.resume" : "act.send")
          onClicked: engine.run(engine.busy ? ["pause"] : paused ? ["resume"] : ["tray", "send"])
        }
      }
    }
  }
}
