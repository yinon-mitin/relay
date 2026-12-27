import QtQuick
import QtQuick.Effects
import qs.Commons
import qs.Commons as Commons

// A picture that is pale until it is here, and takes on color as it arrives.
Item {
  id: root
  property string thumb: ""
  property string kind: "photo"
  property bool pale: false
  property real arrived: 0 // 0..1, only while it is downloaded
  property bool arriving: false
  property int fill: Image.PreserveAspectCrop
  property int detail: 640
  property color ink: Commons.Color.foreground
  clip: true

  Rectangle { anchors.fill: parent; color: Util.alpha(root.ink, 0.07) }
  Label {
    anchors.centerIn: parent
    visible: picture.status !== Image.Ready
    text: root.kind === "photo" ? "󰋩" : root.kind === "gif" ? "󰵸" : "󰕧"
    color: Util.alpha(root.ink, 0.35)
    font.pixelSize: Math.min(Style.space(40), root.height * 0.3)
  }
  Image {
    id: picture
    anchors.fill: parent
    source: root.thumb !== "" ? Util.fileUrl(root.thumb) : ""
    sourceSize: Qt.size(root.detail, root.detail)
    fillMode: root.fill
    asynchronous: true
    autoTransform: true
    visible: !root.pale
  }
  MultiEffect {
    anchors.fill: parent
    source: picture
    visible: root.pale && picture.status === Image.Ready
    saturation: -1
    opacity: 0.38
  }
  Item {
    visible: root.arriving && root.pale && picture.status === Image.Ready
    height: parent.height
    width: parent.width * root.arrived
    clip: true
    Behavior on width { NumberAnimation { duration: Style.duration(250); easing.type: Easing.OutCubic } }
    Image {
      width: root.width
      height: root.height
      source: picture.source
      sourceSize: picture.sourceSize
      fillMode: root.fill
      asynchronous: true
      autoTransform: true
    }
  }
  Rectangle {
    visible: root.arriving && root.arrived > 0
    x: parent.width * root.arrived - 1
    width: 2
    height: parent.height
    color: Commons.Color.accent
    Behavior on x { NumberAnimation { duration: Style.duration(250); easing.type: Easing.OutCubic } }
  }
}
