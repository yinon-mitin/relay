import QtQuick
import qs.Commons
import qs.Commons as Commons

// One post: a picture, or the mosaic of an album, and a line under it.
Item {
  id: root
  required property var tile
  required property var engine
  property int number: 0 // place in the selection
  property bool choosing: false // can be selected
  property bool current: false
  property bool caption: true
  property color ink: Commons.Color.foreground
  property color paper: Commons.Color.background
  signal pressed(int modifiers)
  signal opened()
  signal act(string name)

  readonly property bool album: tile.type === "album"
  readonly property string status: tile.status || "ready"
  readonly property bool bad: status === "error" || status === "unsure"
  readonly property bool pale: status === "waiting" && !choosing || status === "downloading" || status === "duplicate" || bad
  readonly property real lineHeight: caption ? Style.space(23) : 0

  function word() {
    if (tile.known) return engine.tr("tile.known")
    if (status === "error") return engine.errorText(tile.error)
    if (status === "unsure") return engine.tr("tile.unsure")
    if (album && status !== "sending") return engine.trn("tile.album", tile.items.length)
    if (status === "downloading" || status === "sending")
      return engine.tr("tile." + status).arg(engine.number(Math.round(tile.fraction * 100)))
    if (status === "ready" || (status === "waiting" && choosing)) return tile.name
    return engine.tr("tile." + status)
  }

  Accessible.role: Accessible.Button
  Accessible.name: tile.name + ", " + word()

  Item {
    id: frame
    width: parent.width
    height: parent.height - root.lineHeight

    Shot {
      visible: !root.album
      anchors.fill: parent
      thumb: root.tile.thumb
      kind: root.tile.kind
      pale: root.pale
      arriving: root.status === "downloading"
      arrived: root.tile.fraction
      ink: root.ink
    }

    // The first file large, up to three more under it.
    Item {
      id: mosaic
      visible: root.album
      anchors.fill: parent
      anchors.margins: Style.space(4)
      readonly property real gap: Style.space(3)
      readonly property var rest: root.album ? root.tile.items.slice(1, 4) : []
      Shot {
        width: parent.width
        height: Math.round((parent.height - mosaic.gap) * 2 / 3)
        thumb: root.tile.thumb
        kind: root.tile.kind
        pale: root.pale
        ink: root.ink
      }
      Repeater {
        model: mosaic.rest.length
        Item {
          id: part
          required property int index
          readonly property var item: mosaic.rest[index] || ({})
          readonly property int more: index === 2 ? root.tile.items.length - 4 : 0
          width: (mosaic.width - mosaic.gap * (mosaic.rest.length - 1)) / mosaic.rest.length
          height: Math.floor((mosaic.height - mosaic.gap) / 3)
          x: index * (width + mosaic.gap)
          y: mosaic.height - height
          Shot { anchors.fill: parent; thumb: part.item.thumb || ""; pale: root.pale; ink: root.ink }
          Rectangle { anchors.fill: parent; visible: part.more > 0; color: Util.alpha(root.paper, 0.75) }
          Label { anchors.centerIn: parent; visible: part.more > 0; text: "+" + part.more; color: root.ink; font.bold: true; font.pixelSize: Style.font.subtitle }
        }
      }
    }
    Rectangle {
      visible: root.album
      anchors.fill: parent
      color: "transparent"
      border { width: 1; color: Util.alpha(root.ink, 0.6) }
    }

    // How much of it is in the channel.
    Rectangle {
      visible: root.status === "sending"
      anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
      height: Style.space(8)
      color: root.paper
      Rectangle {
        height: parent.height
        width: parent.width * root.tile.fraction
        color: Commons.Color.accent
        Behavior on width { NumberAnimation { duration: Style.duration(250); easing.type: Easing.OutCubic } }
      }
    }
    Rectangle {
      visible: root.status === "sent"
      anchors { top: parent.top; right: parent.right }
      width: Style.space(26)
      height: width
      color: root.paper
      Label { anchors.centerIn: parent; text: "󰄬"; color: Commons.Color.accent; font.pixelSize: Style.font.icon }
    }
    Rectangle {
      readonly property string words: root.tile.kind === "gif" ? "GIF" : root.engine.clockText(root.tile.duration)
      visible: words !== "" && !root.album && root.status !== "sending" && !root.bad
      anchors { right: parent.right; bottom: parent.bottom; margins: Style.space(6) }
      width: length.implicitWidth + Style.space(12)
      height: length.implicitHeight + Style.space(2)
      color: Qt.rgba(0.06, 0.06, 0.06, 0.78)
      Label { id: length; anchors.centerIn: parent; text: parent.words; color: "white"; font.pixelSize: Style.font.caption }
    }

    Rectangle { // chosen, or under the keyboard cursor
      visible: root.number > 0 || root.current
      anchors.fill: parent
      color: "transparent"
      border { width: root.number > 0 ? Style.space(4) : Style.space(2); color: root.number > 0 ? Commons.Color.accent : root.ink }
    }
    MouseArea {
      id: area
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: function (mouse) { root.pressed(mouse.modifiers) }
      onDoubleClicked: root.opened()
    }
    Rectangle {
      visible: root.choosing && (root.number > 0 || area.containsMouse || root.current)
      width: Style.space(28)
      height: width
      color: root.number > 0 ? Commons.Color.accent : Util.alpha(root.paper, 0.85)
      border { width: 1; color: root.number > 0 ? Commons.Color.accent : Util.alpha(root.ink, 0.6) }
      Label { anchors.centerIn: parent; text: root.number || ""; color: root.paper; font.bold: true }
    }
    Act {
      visible: root.bad && frame.width > Style.space(110)
      anchors.centerIn: parent
      kind: "bad"
      paper: root.paper
      icon: root.status === "error" ? "󰑐" : "󰋗"
      text: root.engine.tr(root.status === "error" ? "act.retry" : "act.look")
      onClicked: root.status === "error" ? root.act("retry") : root.opened()
    }
  }

  Item {
    visible: root.caption
    anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
    height: Style.space(18)
    Label {
      anchors { left: parent.left; right: side.left; rightMargin: Style.space(8); verticalCenter: parent.verticalCenter }
      text: root.word()
      elide: root.status === "ready" && !root.tile.known && !root.album ? Text.ElideMiddle : Text.ElideRight
      font.pixelSize: Style.font.caption
      font.bold: root.bad || root.tile.known || root.status === "sending" || root.album
      color: root.bad || root.tile.known ? Commons.Color.urgent : root.status === "sending" ? Commons.Color.accent
        : root.status === "downloading" || root.album ? root.ink : Util.alpha(root.ink, 0.65)
    }
    Label {
      id: side
      readonly property bool split: root.album && root.choosing
      anchors { right: parent.right; verticalCenter: parent.verticalCenter }
      text: split ? root.engine.tr("act.split") : root.tile.size > 0 && !root.bad ? root.engine.sizeText(root.tile.size) : ""
      font.pixelSize: Style.font.caption
      font.underline: split
      color: split ? Commons.Color.accent : Util.alpha(root.ink, 0.65)
      MouseArea { anchors.fill: parent; enabled: side.split; cursorShape: Qt.PointingHandCursor; onClicked: root.act("split") }
    }
  }
}
