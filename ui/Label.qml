import QtQuick
import qs.Commons
import qs.Commons as Commons

// Names, titles, and errors come from outside, so text is never markup.
Text {
  textFormat: Text.PlainText
  color: Commons.Color.foreground
  font.family: Style.font.family
  font.pixelSize: Style.font.body
  elide: Text.ElideRight
}
