import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Relay.js" as Relay

// One file in full, with everything known about it.
Rectangle {
  id: root
  required property var engine
  property var tile: null
  property var tiles: []
  property color paper: Commons.Color.background
  readonly property color ink: Commons.Color.foreground
  readonly property color dim: Util.alpha(ink, 0.65)
  signal show(string key)
  signal leave()
  signal retry()
  signal split()
  signal focusBack()

  color: paper
  property int part: 0 // in an album
  readonly property var item: tile ? tile.items[Math.min(part, tile.items.length - 1)] : ({})
  readonly property var file: (item.files || [])[0] || ({})
  readonly property string kind: Relay.kind(item.name)
  // Sent files are gone, except the user's own.
  readonly property bool here: !!file.path && (!file.sent || item.via === "local")
  readonly property bool mine: !!tile && tile.job === Relay.TRAY
  readonly property var job: tile ? Relay.find(engine.jobs, tile.job) : null
  readonly property int at: tiles.findIndex(function (t) { return root.tile && t.key === root.tile.key })
  readonly property string shown: tile ? tile.key : ""
  onShownChanged: { part = 0; words.text = tile ? tile.item.caption || "" : "" }

  function step(by) {
    if (tile && part + by >= 0 && part + by < tile.items.length) { part += by; return }
    keep()
    var next = tiles[at + by]
    if (next) root.show(next.key)
  }
  function keep() {
    if (mine && words.text !== (tile.item.caption || "")) engine.run(["tray", "caption", tile.ids[0]], words.text)
  }
  function out() { keep(); leave() }

  MouseArea { anchors.fill: parent; onClicked: root.focusBack(); onWheel: function (w) { w.accepted = true } }

  Item {
    id: stage
    anchors { left: parent.left; top: parent.top; bottom: strip.top; right: panel.left }
    Rectangle { anchors.fill: parent; color: Util.alpha(root.ink, 0.05) }
    Shot {
      anchors { fill: parent; margins: Style.space(20) }
      // The picture itself; of a video only a frame.
      thumb: root.here && root.kind !== "video" ? root.file.path : root.item.thumb || ""
      kind: root.kind
      detail: 1920
      fill: Image.PreserveAspectFit
    }
    Act {
      anchors.centerIn: parent
      visible: root.here && root.kind !== "photo"
      kind: "main"
      icon: "󰐊"
      text: root.engine.tr("act.play") + (root.item.duration > 0 ? "  " + Relay.clock(root.item.duration) : "")
      implicitHeight: Style.space(44)
      onClicked: root.engine.open(root.file.path)
    }
    Rectangle {
      x: Style.space(20); y: x
      width: back.width; height: back.height
      color: root.paper
      Act { id: back; icon: "󰁍"; text: root.engine.tr("act.back"); onClicked: root.out() }
    }
  }

  ListView {
    id: strip
    anchors { left: parent.left; right: panel.left; bottom: parent.bottom }
    height: Style.space(90)
    orientation: ListView.Horizontal
    spacing: Style.space(8)
    leftMargin: Style.space(20)
    rightMargin: Style.space(20)
    clip: true
    model: root.visible ? root.tiles.length : 0
    currentIndex: root.at
    highlightMoveDuration: Style.duration(180)
    preferredHighlightBegin: width / 2 - Style.space(45)
    preferredHighlightEnd: width / 2 + Style.space(45)
    highlightRangeMode: ListView.ApplyRange
    delegate: Item {
      id: small
      required property int index
      readonly property var tile: root.tiles[index] || ({})
      width: Style.space(90)
      height: strip.height
      Shot { anchors { fill: parent; topMargin: Style.space(14); bottomMargin: Style.space(14) } thumb: small.tile.thumb || ""; kind: small.tile.kind || "photo"; detail: 200 }
      Rectangle { visible: small.index === root.at; anchors { fill: parent; topMargin: Style.space(14); bottomMargin: Style.space(14) } color: "transparent"; border { width: Style.space(3); color: Commons.Color.accent } }
      MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: { root.keep(); root.show(small.tile.key) } }
    }
  }

  Item {
    id: panel
    anchors { right: parent.right; top: parent.top; bottom: parent.bottom }
    width: Math.min(Style.space(360), parent.width * 0.42)
    Rectangle { width: 1; height: parent.height; color: Util.alpha(root.ink, 0.16) }

    Flickable {
      anchors { left: parent.left; right: parent.right; top: parent.top; bottom: deeds.top; margins: Style.space(24) }
      contentHeight: facts.implicitHeight
      clip: true
      boundsBehavior: Flickable.StopAtBounds
      Column {
        id: facts
        width: parent.width
        spacing: Style.space(18)
        Item {
          width: parent.width
          height: Style.space(36)
          Label {
            anchors { left: parent.left; right: arrows.left; verticalCenter: parent.verticalCenter }
            text: root.engine.tr(root.tile && root.tile.items.length > 1 ? "view.part" : "view.count")
              .arg(root.engine.number(root.tile && root.tile.items.length > 1 ? root.part + 1 : root.at + 1))
              .arg(root.engine.number(root.tile && root.tile.items.length > 1 ? root.tile.items.length : root.tiles.length))
            font.pixelSize: Style.font.heading
            font.bold: true
          }
          Row {
            id: arrows
            anchors.right: parent.right
            Act { kind: "bare"; icon: "󰅁"; hint: root.engine.tr("act.previous"); onClicked: root.step(-1) }
            Act { kind: "bare"; icon: "󰅂"; hint: root.engine.tr("act.next"); onClicked: root.step(1) }
          }
        }
        Label {
          width: parent.width
          visible: text !== ""
          wrapMode: Text.Wrap
          color: Commons.Color.urgent
          text: !root.tile ? "" : root.item.status === "unsure" ? root.engine.tr("view.unsure")
            : root.item.error ? root.engine.errorText(root.item.error) : root.tile.known ? root.engine.tr("view.known") : ""
        }
        Column {
          width: parent.width
          visible: root.mine
          spacing: Style.space(6)
          Label { text: root.engine.tr("caption"); color: root.dim }
          Rectangle {
            width: parent.width
            height: Math.max(Style.space(100), words.implicitHeight + Style.space(20))
            color: "transparent"
            border { width: words.activeFocus ? 2 : 1; color: words.activeFocus ? Commons.Color.accent : Util.alpha(root.ink, 0.25) }
            TextEdit {
              id: words
              anchors { fill: parent; margins: Style.space(10) }
              textFormat: TextEdit.PlainText
              wrapMode: TextEdit.Wrap
              color: root.ink
              selectionColor: Util.alpha(Commons.Color.accent, 0.4)
              selectedTextColor: root.ink
              font { family: Style.font.family; pixelSize: Style.font.title }
              Keys.onEscapePressed: root.focusBack()
              onActiveFocusChanged: if (!activeFocus && root.tile) root.keep()
            }
            Label { visible: words.text === "" && !words.activeFocus; x: Style.space(10); y: x; text: root.engine.tr("caption.hint"); color: root.dim }
          }
        }
        Column {
          width: parent.width
          Repeater {
            model: {
              if (!root.tile) return []
              var e = root.engine
              var size = root.item.total > 0 ? e.sizeText(root.item.total) : ""
              return [
                ["name", root.item.name || ""],
                ["channel", root.mine ? e.channelName : root.job ? root.job.channel_title || e.channelName : ""],
                ["as", e.tr(root.tile.items.length > 1 ? "as.album" : "as." + root.kind)],
                ["size", (root.item.width > 0 ? root.item.width + "×" + root.item.height + (size ? ", " : "") : "") + size],
                ["source", root.item.via === "local" ? "" : Relay.host(root.item.page || root.item.url), root.item.page || root.item.url],
                ["after", e.tr(root.item.via === "local" ? "after.keep" : "after.delete")]
              ].filter(function (r) { return r[1] !== "" })
            }
            Item {
              id: fact
              required property var modelData
              width: facts.width
              height: Math.max(Style.space(38), value.implicitHeight + Style.space(18))
              Rectangle { width: parent.width; height: 1; color: Util.alpha(root.ink, 0.16) }
              Label { id: what; anchors.verticalCenter: parent.verticalCenter; text: root.engine.tr("fact." + fact.modelData[0]); color: root.dim }
              Label {
                id: value
                anchors { left: what.right; leftMargin: Style.space(16); right: parent.right; verticalCenter: parent.verticalCenter }
                horizontalAlignment: Text.AlignRight
                text: fact.modelData[1]
                wrapMode: Text.WrapAnywhere
                maximumLineCount: 3
                color: fact.modelData[2] ? Commons.Color.accent : root.ink
                MouseArea { anchors.fill: parent; enabled: !!fact.modelData[2]; cursorShape: Qt.PointingHandCursor; onClicked: Qt.openUrlExternally(fact.modelData[2]) }
              }
            }
          }
        }
      }
    }
    Column {
      id: deeds
      anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: Style.space(24) }
      spacing: Style.space(8)
      component Deed: Act { width: deeds.width; implicitHeight: Style.space(42) }
      Deed {
        visible: root.mine && !!root.tile && root.tile.status === "ready"
        kind: "main"; icon: "󰒊"; text: root.engine.tr("act.sendNow")
        onClicked: { root.keep(); root.engine.run(["tray", "send", root.tile.ids[0]]); root.leave() }
      }
      Deed { visible: !!root.tile && root.item.status === "error"; kind: "main"; icon: "󰑐"; text: root.engine.tr("act.retry"); onClicked: root.retry() }
      Deed {
        visible: root.item.status === "unsure"
        kind: "main"; icon: "󰄬"; text: root.engine.tr("act.settle")
        onClicked: root.engine.run(["settle", root.tile.job, root.item.id])
      }
      Deed {
        visible: root.item.status === "unsure"
        icon: "󰑐"; text: root.engine.tr("act.again")
        onClicked: root.engine.run(["retry", root.tile.job, root.item.id])
      }
      Deed { visible: !!root.item.link; icon: "󰏌"; text: root.engine.tr("act.post"); onClicked: Qt.openUrlExternally(root.item.link) }
      Deed { visible: root.mine && !!root.tile && root.tile.items.length > 1; text: root.engine.tr("act.split"); onClicked: root.split() }
      Deed {
        visible: root.mine && root.item.via !== "local" && root.item.status === "ready"
        icon: "󰇚"; text: root.engine.tr("act.save")
        onClicked: { root.engine.run(["tray", "save", root.item.id], undefined, function () { root.engine.say(root.engine.tr("said.saved")) }); root.leave() }
      }
      Deed { visible: root.mine; text: root.engine.tr("act.drop"); onClicked: { root.engine.run(["tray", "drop", root.item.id]); root.leave() } }
    }
  }
}
