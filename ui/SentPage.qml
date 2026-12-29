import QtQuick
import QtQuick.Controls as Controls
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Relay.js" as Relay

// What is in the channels, newest first.
Item {
  id: root
  required property var engine
  required property int cols
  required property real side
  property color paper: Commons.Color.background
  readonly property color ink: Commons.Color.foreground
  readonly property color dim: Util.alpha(ink, 0.65)
  signal leave()

  property bool sure: false // the second press clears what is shown
  property string kind: ""
  property int days: 0
  readonly property real gap: Style.space(10)
  readonly property real tileWidth: Math.floor((width - side * 2 - gap * (cols - 1)) / cols)
  readonly property var rows: Relay.sentRows(engine.history, cols, { text: needle.text, kind: kind, days: days }, Date.now())

  function search() { needle.forceActiveFocus(); needle.selectAll() }
  function forget(posts) { engine.run(["history", "forget"], posts.map(Relay.reference).join("\n")) }
  function again(post) {
    var own = post.files.map(function (f) { return f.path }).filter(function (p) { return !!p })
    if (own.length > 0) engine.put(own, post.files.length > 1)
    else engine.add(post.files[0].page)
  }

  // A question about one selection does not carry over to another.
  onKindChanged: sure = false
  onDaysChanged: sure = false
  Timer { running: root.sure; interval: 5000; onTriggered: root.sure = false }

  Row {
    id: tools
    anchors { left: parent.left; right: parent.right; top: parent.top; margins: root.side; topMargin: Style.space(16) }
    spacing: Style.space(10)
    TextField {
      id: needle
      width: parent.width - kinds.width - times.width - clear.width - parent.spacing * 3
      onTextChanged: root.sure = false
      anchors.verticalCenter: parent.verticalCenter
      placeholderText: root.engine.tr("sent.search")
      Keys.onEscapePressed: { if (text !== "") clear(); else root.leave() }
      Component.onCompleted: forceActiveFocus()
    }
    Choice { id: kinds; engine: root.engine; values: ["", "photo", "video", "gif"]; value: root.kind; words: "kind."; onChosen: function (v) { root.kind = v } }
    Choice { id: times; engine: root.engine; values: [0, 1, 7, 30]; value: root.days; words: "days."; onChosen: function (v) { root.days = v } }
    // Clears what the search and the filters show.
    Act {
      id: clear
      readonly property var posts: Relay.shownPosts(root.rows)
      enabled: posts.length > 0
      kind: root.sure ? "bad" : "line"
      paper: root.paper
      icon: "󰆴"
      text: root.sure ? root.engine.trn("sent.clearSure", posts.length) : root.engine.tr("sent.clear")
      onClicked: {
        if (root.sure) root.forget(posts)
        root.sure = !root.sure
      }
    }
  }

  ListView {
    id: list
    anchors { left: parent.left; right: parent.right; top: tools.bottom; topMargin: Style.space(8); bottom: parent.bottom }
    clip: true
    bottomMargin: Style.space(12)
    boundsBehavior: Flickable.StopAtBounds
    cacheBuffer: 400
    model: ScriptModel { values: root.rows; objectProp: "key" }
    Controls.ScrollBar.vertical: Controls.ScrollBar { }
    delegate: Item {
      id: row
      required property var modelData
      width: list.width
      height: modelData.type === "day" ? Style.space(48) : root.tileWidth + Style.space(34)
      Label {
        id: day
        visible: row.modelData.type === "day"
        x: root.side
        anchors.verticalCenter: parent.verticalCenter
        text: visible ? root.engine.dayText(row.modelData.day) : ""
        font.pixelSize: Style.font.heading
        font.bold: true
      }
      Label {
        visible: day.visible
        anchors { left: day.right; leftMargin: Style.space(14); verticalCenter: parent.verticalCenter }
        text: visible ? root.engine.trn("sent.posts", row.modelData.count) : ""
        color: root.dim
      }
      Repeater {
        model: row.modelData.posts || []
        Item {
          id: post
          required property var modelData
          required property int index
          readonly property var first: modelData.files[0]
          readonly property bool hot: hover.hovered
          x: root.side + index * (root.tileWidth + root.gap)
          width: root.tileWidth
          height: root.tileWidth + Style.space(22)
          HoverHandler { id: hover }
          Shot { id: shot; width: parent.width; height: width; thumb: post.first.thumb || ""; kind: Relay.kind(post.first.name) }
          Rectangle {
            visible: post.modelData.files.length > 1
            width: many.implicitWidth + Style.space(16)
            height: many.implicitHeight + Style.space(6)
            color: root.paper
            Label { id: many; anchors.centerIn: parent; text: root.engine.trn("sent.album", post.modelData.files.length); font.bold: true; font.pixelSize: Style.font.caption }
          }
          Rectangle {
            readonly property string words: Relay.kind(post.first.name) === "gif" ? "GIF" : Relay.clock(post.first.duration)
            visible: words !== "" && !post.hot
            anchors { right: shot.right; bottom: shot.bottom; margins: Style.space(6) }
            width: length.implicitWidth + Style.space(12)
            height: length.implicitHeight + Style.space(2)
            color: Qt.rgba(0.06, 0.06, 0.06, 0.78)
            Label { id: length; anchors.centerIn: parent; text: parent.words; color: "white"; font.pixelSize: Style.font.caption }
          }
          Rectangle {
            visible: post.hot
            anchors { left: shot.left; right: shot.right; bottom: shot.bottom }
            height: deeds.height
            color: root.paper
            border { width: 1; color: Commons.Color.accent }
            Column {
              id: deeds
              width: parent.width
              Act { width: parent.width; visible: !!post.first.link; kind: "bare"; leftAlign: true; pad: Style.space(10); icon: "󰏌"; text: root.engine.tr("act.post"); onClicked: Qt.openUrlExternally(post.first.link) }
              Act { width: parent.width; visible: !!post.first.path || !!post.first.page; kind: "bare"; leftAlign: true; pad: Style.space(10); icon: "󰑐"; text: root.engine.tr("act.again"); onClicked: root.again(post.modelData) }
              Act { width: parent.width; kind: "bare"; leftAlign: true; pad: Style.space(10); icon: "󰆴"; text: root.engine.tr("act.remove"); onClicked: root.forget([post.modelData]) }
            }
          }
          Label {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            text: root.engine.timeText(post.modelData.at) + (post.first.channel_title ? "  " + post.first.channel_title : "")
            color: root.dim
            font.pixelSize: Style.font.caption
          }
        }
      }
    }
  }
  Label {
    anchors.centerIn: list
    visible: root.rows.length === 0
    text: root.engine.tr(root.engine.history.length === 0 ? "sent.none" : "sent.nothing")
    color: root.dim
    font.pixelSize: Style.font.title
  }
}
