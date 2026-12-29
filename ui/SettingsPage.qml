import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Relay.js" as Relay

Flickable {
  id: root
  required property var engine
  required property real side
  property color paper: Commons.Color.background
  readonly property color dim: Util.alpha(Commons.Color.foreground, 0.65)
  signal leave()

  property string asked: "" // what the login waits for
  property string note: ""
  property bool wrong: false
  property bool ending: false // the second press ends the login
  property bool forgetting: false // and this one forgets what was sent

  contentHeight: column.implicitHeight + side * 2
  clip: true
  boundsBehavior: Flickable.StopAtBounds

  // The answers go to the program's stdin and are not kept here.
  Process {
    id: login
    command: [root.engine.program, "login", "--json"]
    stdinEnabled: true
    stdout: SplitParser {
      onRead: function (text) {
        var m
        try { m = JSON.parse(text) } catch (e) { return }
        if (m.ask) {
          root.wrong = m.note === "wrong"
          root.note = root.wrong ? "" : m.note || ""
          root.asked = m.ask
          answer.clear()
          answer.forceActiveFocus()
        }
      }
    }
    stderr: StdioCollector { id: loginErrors }
    onExited: function (code) {
      root.asked = ""
      answer.clear()
      if (code !== 0 && loginErrors.text.trim() !== "") root.engine.complain(root.engine.firstError(loginErrors.text))
      root.engine.askLogin()
      if (code === 0) root.engine.askChannels()
    }
  }
  Process {
    id: logout
    command: [root.engine.program, "logout"]
    onExited: root.engine.askLogin()
  }
  Component.onDestruction: login.running = false

  Column {
    id: column
    x: root.side
    y: root.side
    width: Math.min(root.width - root.side * 2, Style.space(620))
    spacing: Style.space(28)

    component Part: Column {
      property string head: ""
      width: column.width
      spacing: Style.space(10)
      Label { text: parent.head; font.pixelSize: Style.font.heading; font.bold: true }
    }
    component Note: Label { width: column.width; wrapMode: Text.Wrap; color: root.dim }

    Part {
      head: "Telegram"
      Note { text: root.engine.tr(root.engine.loggedIn ? "login.on" : "login.off") }
      Note {
        visible: root.asked !== ""
        text: root.engine.tr("login." + (root.asked || "code")) + (root.note !== "" ? " (" + root.note + ")" : "")
        color: Commons.Color.foreground
      }
      Row {
        visible: root.asked !== ""
        spacing: Style.space(8)
        TextField {
          id: answer
          width: Style.space(320)
          anchors.verticalCenter: parent.verticalCenter
          password: root.asked === "password" || root.asked === "api_hash"
          onAccepted: if (text.trim() !== "") { login.write(text.trim() + "\n"); root.asked = ""; clear() }
          Keys.onEscapePressed: login.running = false
        }
        Act { kind: "main"; text: root.engine.tr("login.next"); onClicked: answer.accepted() }
        Act { kind: "bare"; text: root.engine.tr("login.cancel"); onClicked: login.running = false }
      }
      Note { visible: root.wrong && root.asked !== ""; text: root.engine.tr("login.wrong"); color: Commons.Color.urgent }
      Note { visible: login.running && root.asked === ""; text: root.engine.tr("login.wait") }
      Act { visible: !root.engine.loggedIn && !login.running; kind: "main"; icon: "󰍂"; text: root.engine.tr("login.start"); onClicked: { root.wrong = false; login.running = true } }
      Act {
        visible: root.engine.loggedIn && !login.running
        enabled: !logout.running
        kind: root.ending ? "bad" : "line"
        paper: root.paper
        text: root.engine.tr(root.ending ? "login.endSure" : "login.end")
        onClicked: {
          if (root.ending) logout.running = true
          root.ending = !root.ending
        }
      }
    }
    Part {
      head: root.engine.tr("fact.channel")
      ChannelPick { width: Style.space(320); engine: root.engine }
      Note { text: root.engine.tr("channel.note") }
    }
    Part {
      head: root.engine.tr("set.web")
      Toggle {
        width: column.width
        label: root.engine.tr("set.collect")
        checked: root.engine.config.collect === true
        onClicked: root.engine.run(["config", "--collect", root.engine.config.collect ? "off" : "on"])
      }
      Toggle {
        width: column.width
        label: root.engine.tr("set.caption")
        checked: root.engine.config.caption_source === true
        onClicked: root.engine.run(["config", "--caption-source", root.engine.config.caption_source ? "off" : "on"])
      }
      Note { visible: root.engine.config.caption_source === true; text: root.engine.tr("set.captionText") }
    }
    Part {
      head: root.engine.tr("set.photos")
      Toggle {
        width: column.width
        label: root.engine.tr("set.photoFiles")
        checked: root.engine.config.photo_files === true
        onClicked: root.engine.run(["config", "--photo-files", root.engine.config.photo_files ? "off" : "on"])
      }
      Note { text: root.engine.tr("set.photoFilesText") }
    }
    Part {
      head: root.engine.tr("set.history")
      Choice {
        engine: root.engine
        values: [7, 30, 90, 0]
        value: Relay.keepDays(root.engine.config)
        words: "keep."
        onChosen: function (days) { root.engine.run(["config", "--keep-days", String(days)]) }
      }
      Note { text: root.engine.tr("set.historyText") }
      Act {
        kind: root.forgetting ? "bad" : "line"
        paper: root.paper
        text: root.engine.tr(root.forgetting ? "set.forgetSure" : "set.forget")
        onClicked: {
          if (root.forgetting) root.engine.run(["history", "clear", "--everything"])
          root.forgetting = !root.forgetting
        }
      }
      Note { text: root.engine.tr("set.forgetText") }
    }
    Part {
      head: root.engine.tr("set.extension")
      Note { text: root.engine.tr("set.extensionText") }
      Label { width: column.width; text: root.engine.extensionDir; elide: Text.ElideMiddle }
      Act {
        icon: "󰆏"
        text: root.engine.tr("set.copy")
        onClicked: { Quickshell.clipboardText = root.engine.extensionDir; root.engine.say(root.engine.tr("said.copied")) }
      }
    }
    Part {
      head: root.engine.tr("set.keys")
      Repeater {
        model: [["Ctrl+,", "settings"], ["Ctrl+1, Ctrl+2", "keys.pages"], ["Ctrl+F", "keys.search"], ["Ctrl+K", "keys.channel"],
          ["Ctrl+O", "keys.files"], ["Ctrl+V", "keys.paste"], ["Ctrl+A", "keys.all"], ["A", "keys.album"], ["Ctrl+Enter", "keys.send"],
          ["Delete", "keys.drop"], ["Space", "keys.open"], ["Ctrl+P", "keys.pause"], ["+, -", "zoom"], ["Esc", "keys.back"], ["Ctrl+W", "keys.close"]]
        Row {
          id: hotkey
          required property var modelData
          Label { width: Style.space(170); text: hotkey.modelData[0]; font.bold: true }
          Label { width: column.width - Style.space(170); text: root.engine.tr(hotkey.modelData[1]); color: root.dim; wrapMode: Text.Wrap }
        }
      }
    }
  }
}
