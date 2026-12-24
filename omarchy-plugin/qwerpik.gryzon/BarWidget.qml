import QtQuick
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The mouse's battery in the bar. `gryzon watch` prints a line of JSON whenever something
// changes; this file only draws it. Left click opens a card, right click the app.
BarWidget {
  id: root
  moduleName: "qwerpik.gryzon"

  property bool present: false
  property bool online: false
  property bool denied: false
  property bool charging: false
  property int percent: -1
  property int polling: 0
  property int hoursLeft: 0
  property int activeStage: 0
  property var stages: []
  property string model: ""
  property bool actionFailed: false
  property bool popupOpen: false

  readonly property bool low: percent >= 0 && percent <= 20 && !charging
  readonly property bool shown: denied || present
  readonly property string gryzon: 'PATH="$HOME/.local/bin:$PATH"; exec gryzon '

  function close() { popupOpen = false }

  function whole(value, low, high, fallback) {
    return typeof value === "number" && isFinite(value) ? Math.max(low, Math.min(high, Math.round(value))) : fallback
  }

  function read(line) {
    var s
    try { s = JSON.parse(line) } catch (error) { return }
    if (!s || typeof s !== "object") return
    root.present = s.present === true
    root.online = s.online === true
    root.denied = s.denied === true
    root.charging = s.charging === true
    root.percent = whole(s.percent, 0, 100, -1)
    root.polling = whole(s.polling, 0, 100000, 0)
    root.hoursLeft = whole(s.hours_left, 0, 100000, 0)
    var next = Array.isArray(s.stages) ? s.stages.slice(0, 8).map(function(d) { return String(root.whole(d, 0, 100000, 0)) }) : []
    if (JSON.stringify(next) !== JSON.stringify(root.stages)) root.stages = next
    root.activeStage = whole(s.active_stage, 0, 7, 0)
    root.model = typeof s.model === "string" ? s.model.slice(0, 60) : ""
  }

  function estimate() {
    if (root.hoursLeft >= 48) {
      var days = Math.round(root.hoursLeft / 24)
      return strings.tn("days", days).arg(Commons.I18n.formatNumber(days))
    }
    if (root.hoursLeft > 0) return strings.tn("hours", root.hoursLeft).arg(Commons.I18n.formatNumber(root.hoursLeft))
    return strings.t("learning")
  }

  function status() {
    return root.charging ? strings.t("charging") : root.estimate()
  }

  function openApp() {
    root.close()
    root.bar.run('PATH="$HOME/.local/bin:$PATH"; if command -v uwsm-app >/dev/null; then exec uwsm-app -- gryzon; else exec gryzon; fi')
  }

  function setStage(index) {
    if (action.running || index === root.activeStage) return
    root.actionFailed = false
    action.command = ["sh", "-c", root.gryzon + "stage \"$1\"", "sh", String(index + 1)]
    action.running = true
  }

  // Without a mouse the widget takes no room. Hiding it instead would hide its slot for good.
  implicitWidth: shown ? button.implicitWidth : 0
  implicitHeight: shown ? button.implicitHeight : 0
  onPopupOpenChanged: if (!popupOpen) actionFailed = false

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Process {
    id: watcher
    running: true
    command: ["sh", "-c", root.gryzon + "watch"]
    stdout: SplitParser { onRead: function(line) { root.read(line) } }
    onExited: { root.online = false; again.restart() }
  }

  // Only after the watcher stopped: an update replaced it, or it is not installed yet.
  Timer { id: again; interval: 15000; onTriggered: watcher.running = true }

  Process {
    id: action
    onExited: function(code) { root.actionFailed = code !== 0 }
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    visible: root.shown
    bar: root.bar
    text: root.charging ? "󱐋" : "󰍽"
    labelText: root.percent >= 0 ? root.percent + "%" : ""
    active: root.low || root.denied
    tooltipText: root.popupOpen ? ""
      : root.denied ? strings.t("denied")
      : root.percent < 0 ? strings.t("unknown")
      : strings.t("level").arg(Commons.I18n.formatNumber(root.percent)) + "\n"
        + (root.online || root.charging ? root.status() : strings.t("asleep")) + "\n" + strings.t("hint")
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) root.openApp()
      else root.popupOpen = !root.popupOpen
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Style.space(320))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.space(12)

      Row {
        width: parent.width
        spacing: Style.space(12)

        Text {
          id: number
          textFormat: Text.PlainText
          text: root.percent >= 0 ? root.percent + "%" : "?"
          color: root.low ? Commons.Color.urgent : Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.displayLarge
          font.bold: true
        }

        Column {
          width: parent.width - number.width - parent.spacing
          anchors.verticalCenter: number.verticalCenter
          spacing: Style.space(2)

          Text {
            textFormat: Text.PlainText
            width: parent.width
            elide: Text.ElideRight
            text: root.model
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
            font.bold: true
          }
          Text {
            textFormat: Text.PlainText
            width: parent.width
            wrapMode: Text.WordWrap
            text: root.denied ? strings.t("denied")
              : root.percent < 0 ? strings.t("unknown")
              : root.charging ? strings.t("charging")
              : (root.online ? strings.t("awake") : strings.t("asleep.short")) + " · " + root.estimate()
            color: Commons.Color.popups.text
            opacity: 0.7
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
          }
        }
      }

      Rectangle {
        width: parent.width
        height: Style.space(6)
        radius: height / 2
        color: Qt.alpha(Commons.Color.popups.text, 0.15)

        Rectangle {
          width: Math.max(parent.height, parent.width * Math.max(0, root.percent) / 100)
          height: parent.height
          radius: parent.radius
          color: root.low ? Commons.Color.urgent : Commons.Color.accent
          Behavior on width { NumberAnimation { duration: Style.duration(180); easing.type: Easing.OutCubic } }
        }
      }

      Column {
        width: parent.width
        spacing: Style.space(6)
        visible: root.stages.length > 0

        Text {
          textFormat: Text.PlainText
          text: strings.t("dpi")
          color: Commons.Color.popups.text
          opacity: 0.7
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }

        Flow {
          width: parent.width
          spacing: Style.space(6)

          Repeater {
            model: root.stages
            Button {
              required property var modelData
              required property int index
              text: modelData
              bordered: true
              selected: index === root.activeStage
              foreground: Commons.Color.popups.text
              onClicked: root.setStage(index)
            }
          }
        }
      }

      Text {
        textFormat: Text.PlainText
        width: parent.width
        wrapMode: Text.WordWrap
        visible: root.actionFailed || root.polling > 0
        text: root.actionFailed ? strings.t("failed") : strings.t("polling").arg(root.polling)
        color: root.actionFailed ? Commons.Color.urgent : Commons.Color.popups.text
        opacity: root.actionFailed ? 1 : 0.7
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
      }

      Button {
        width: parent.width
        text: strings.t("open")
        iconText: "󰒓"
        bordered: true
        foreground: Commons.Color.popups.text
        onClicked: root.openApp()
      }
    }
  }
}
