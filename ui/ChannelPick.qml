import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The list is asked from Telegram when it is opened for the first time.
SearchableDropdown {
  id: root
  required property var engine
  property bool asked: false
  signal done()

  showLabel: false
  foreground: Commons.Color.foreground
  background: Commons.Color.background
  placeholderText: engine.tr("channel.search")
  triggerLabel: engine.tr("channel.choose")
  options: engine.channelOptions
  value: engine.config.channel || ""
  onPopupOpenChanged: {
    if (popupOpen && !asked) { asked = true; engine.askChannels() }
    if (!popupOpen) done()
  }
  onChanged: function (id) {
    engine.pickChannel(id)
    // The control has overwritten its value; show what was saved.
    value = Qt.binding(function () { return root.engine.config.channel || "" })
  }
}
