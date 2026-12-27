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
  readonly property var card: Relay.card(core.jobs)
  readonly property var tray: Relay.tray(core.jobs)
  readonly property var asking: core.jobs.find(function (j) { return j.status === "confirm" }) || null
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

  Engine { id: core }
  // Links the program for browsers and terminals. Quiet when it is in place.
  Process { command: ["bash", Qt.resolvedUrl("bin/configure").toString().replace("file://", "")]; running: true }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰒊"
    labelText: core.busy ? core.progress.done + "/" + core.progress.all : root.tray.length > 0 ? String(root.tray.length) : ""
    active: core.needsUser
    tooltipText: root.opened ? "" : core.busy ? core.tr("tip.busy").arg(core.progress.done).arg(core.progress.all)
      : core.needsUser ? core.tr("tip.asks") : "Relay"
    onPressed: function (mouseButton) {
      if (mouseButton === Qt.RightButton) root.toggleWindow()
      else root.opened = !root.opened
    }
  }

  LazyLoader {
    id: window
    active: false
    RelayWindow { engine: core; onDismissed: window.active = false }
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
          text: root.card.job ? core.titleOf(root.card.job) : root.tray.length > 0 ? core.titleOf({ id: Relay.TRAY, items: root.tray }) : "Relay"
        }
        Label {
          anchors { left: title.right; leftMargin: Style.space(12); right: parent.right; baseline: title.baseline }
          horizontalAlignment: Text.AlignRight
          color: root.dim
          text: { var c = root.card.job ? root.card.job.channel_title || core.channelName : core.channelName; return c ? core.tr("card.to").arg(c) : "" }
        }
      }

      Tile {
        visible: root.card.now !== null
        width: parent.width
        height: Math.round(width * 10 / 16) + lineHeight
        tile: root.card.now || ({ type: "file", items: [], status: "waiting", name: "", thumb: "", kind: "photo", fraction: 0, size: 0, error: "" })
        engine: core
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
        color: core.problem !== "" ? Commons.Color.urgent : root.dim
        visible: text !== ""
        text: core.problem !== "" ? core.problem
          : root.asking ? core.tr("card.asks").arg(core.titleOf(root.asking))
          : core.needsUser ? core.tr("tip.asks")
          : root.card.job ? "" : root.tray.length > 0 ? core.tr("tray.info").arg(core.trn("files", root.tray.length)) : core.tr("card.empty")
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
          text: core.tr("card.open")
          onClicked: root.showWindow()
        }
        Act {
          id: two
          readonly property bool paused: core.jobs.some(function (j) { return j.status === "paused" })
          visible: core.busy || paused || root.tray.length > 0
          width: (parent.width - parent.spacing) / 2
          implicitHeight: Style.space(40)
          ink: root.ink
          paper: Commons.Color.popups.background
          icon: core.busy ? "󰏤" : paused ? "󰐊" : "󰒊"
          text: core.tr(core.busy ? "act.pause" : paused ? "act.resume" : "act.send")
          onClicked: core.run(core.busy ? ["pause"] : paused ? ["resume"] : ["tray", "send"])
        }
      }
    }
  }
}
