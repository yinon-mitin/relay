import QtQuick
import qs.Commons
import qs.Commons as Commons

// One of a few, side by side.
Row {
  id: root
  required property var engine
  property var values: []
  property var value
  property string words: ""
  property color ink: Commons.Color.foreground
  signal chosen(var value)

  Repeater {
    model: root.values
    Rectangle {
      id: one
      required property var modelData
      readonly property bool on: root.value === modelData
      width: oneText.implicitWidth + Style.space(20)
      height: Style.space(36)
      color: on ? Util.alpha(Commons.Color.accent, 0.16) : "transparent"
      border { width: 1; color: on ? Commons.Color.accent : Util.alpha(root.ink, 0.16) }
      z: on ? 1 : 0
      Label { id: oneText; anchors.centerIn: parent; text: root.engine.tr(root.words + one.modelData); font.bold: one.on }
      MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: root.chosen(one.modelData) }
    }
  }
}
