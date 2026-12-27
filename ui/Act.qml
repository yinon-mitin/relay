import QtQuick
import qs.Commons
import qs.Commons as Commons

// A flat button: "line", "main", "bare", or "bad".
Rectangle {
  id: root
  property string text: ""
  property string icon: ""
  property string kind: "line"
  property string hint: ""
  property color ink: Commons.Color.foreground
  property color paper: Commons.Color.background
  property bool leftAlign: false
  property real pad: Style.space(14)
  signal clicked()

  readonly property color tone: kind === "main" ? paper : kind === "bad" ? Commons.Color.urgent : ink

  implicitWidth: text === "" ? implicitHeight : row.implicitWidth + pad * 2
  implicitHeight: Style.space(36)
  radius: Style.cornerRadius
  color: kind === "main" ? (area.containsMouse ? Util.mix(Commons.Color.accent, ink, 0.15) : Commons.Color.accent)
    : kind === "bad" ? paper : Util.alpha(ink, area.containsMouse ? 0.1 : 0)
  border.width: kind === "bare" ? 0 : 1
  border.color: kind === "main" ? color : kind === "bad" ? Commons.Color.urgent : Util.alpha(ink, 0.2)
  opacity: enabled ? 1 : 0.4
  activeFocusOnTab: false
  Accessible.role: Accessible.Button
  Accessible.name: text || hint
  Accessible.onPressAction: root.clicked()

  Row {
    id: row
    x: root.leftAlign ? root.pad : (parent.width - width) / 2
    anchors.verticalCenter: parent.verticalCenter
    spacing: Style.space(8)
    Label {
      visible: root.icon !== ""
      anchors.verticalCenter: parent.verticalCenter
      text: root.icon
      color: root.tone
      font.pixelSize: Style.font.icon
    }
    Label {
      visible: root.text !== ""
      anchors.verticalCenter: parent.verticalCenter
      width: Math.min(implicitWidth, Math.max(0, root.width - (root.icon !== "" ? Style.space(28) : 0) - Style.space(8)))
      text: root.text
      color: root.tone
      font.bold: root.kind === "main"
    }
  }
  MouseArea {
    id: area
    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor
    onClicked: root.clicked()
  }
  Rectangle {
    visible: root.hint !== "" && area.containsMouse
    z: 10
    anchors { top: parent.bottom; topMargin: Style.space(4); right: parent.right }
    width: hintText.implicitWidth + Style.space(16)
    height: hintText.implicitHeight + Style.space(8)
    color: Commons.Color.tooltip.background
    border { width: 1; color: Commons.Color.tooltip.border }
    Label { id: hintText; anchors.centerIn: parent; text: root.hint; color: Commons.Color.tooltip.text; font.pixelSize: Style.font.caption }
  }
}
