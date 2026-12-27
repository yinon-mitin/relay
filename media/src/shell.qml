import QtQuick
import Quickshell
import "relay/ui" as R

// The real window with the real program behind it; only Telegram is pretended.
// render.py says where everything is and records what happens here.
ShellRoot {
  id: demo
  readonly property string own: Quickshell.env("DEMO_FILES")
  readonly property string words: Quickshell.env("DEMO_CAPTION")
  property int typed: 0

  R.Engine { id: engine; program: Quickshell.env("DEMO_PROGRAM") }
  R.RelayWindow { id: win; engine: engine }

  function press(name) { win.press(win.tiles.find(function (t) { return t.name === name }), 0) }
  function field(item) {
    if (item.placeholderText === engine.tr("caption.hint")) return item
    for (var i = 0; i < item.children.length; i++) {
      var found = field(item.children[i])
      if (found) return found
    }
    return null
  }

  // [what happens, how long it is looked at, ms]
  property var steps: [
    [function () { console.log("DEMO start") }, 1500],
    [function () { win.take(["file://" + demo.own], false) }, 3000],
    [function () { demo.press("fjord.jpg") }, 450],
    [function () { demo.press("dunes.jpg") }, 450],
    [function () { demo.press("dawn.jpg") }, 450],
    [function () { demo.press("night.jpg") }, 900],
    [function () { typing.start() }, 60 * words.length + 700],
    [function () { win.join() }, 2200],
    [function () { win.send() }, 7600],
    [function () { win.show("sent") }, 3000],
    [function () { console.log("DEMO end"); Qt.quit() }, 0]
  ]
  Timer {
    id: typing
    interval: 60
    repeat: true
    onTriggered: {
      demo.typed++
      demo.field(win.contentItem).text = demo.words.slice(0, demo.typed)
      if (demo.typed >= demo.words.length) stop()
    }
  }
  Timer {
    property int at: 0
    interval: 1500
    running: true
    onTriggered: {
      var step = demo.steps[at++]
      step[0]()
      interval = Math.max(1, step[1])
      if (at < demo.steps.length) restart()
    }
  }
}
