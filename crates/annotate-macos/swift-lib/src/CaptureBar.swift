// The selector's bar and the recording's controls, drawn alike: a dark
// rounded panel with icon tiles. The bar picks what to capture (picture,
// movie, GIF), how (area, window, screen), the area's size and shape and
// what a recording takes besides the screen, and starts it. The controls
// stop, pause, start over, mute and discard. Main thread only; both show
// plain state and report what was pressed.

import AppKit

enum CaptureBarLook {
  static let height: CGFloat = 60
  static let radius: CGFloat = 16
  static let padding: CGFloat = 6
  static let tile = CGSize(width: 58, height: 48)
  static let gap: CGFloat = 2
  static let fill = NSColor(white: 0.1, alpha: 0.96)
  static let rim = NSColor(white: 1, alpha: 0.14)
  static let hover = NSColor(white: 1, alpha: 0.09)
  static let chosen = NSColor(white: 1, alpha: 0.17)
  static let dim = NSColor(white: 1, alpha: 0.62)
  static let red = NSColor(
    srgbRed: AnnotateInkLook.red.r, green: AnnotateInkLook.red.g, blue: AnnotateInkLook.red.b,
    alpha: 1)
}

/// An icon over a small label; or the icon alone, or a filled button with
/// its label beside the icon.
final class CaptureTile: NSView {
  enum Style {
    case tile
    case icon
    case filled(NSColor)
  }

  var symbol: String { didSet { if symbol != oldValue { needsDisplay = true } } }
  var label: String { didSet { if label != oldValue { needsDisplay = true } } }
  var chosen = false { didSet { if chosen != oldValue { needsDisplay = true } } }
  /// A switch that is off looks quieter than one that is on.
  var quiet = false { didSet { if quiet != oldValue { needsDisplay = true } } }
  var enabled = true { didSet { if enabled != oldValue { needsDisplay = true } } }
  /// 0 to 1 behind the icon: the microphone's loudness.
  var level: Double = 0 { didSet { if abs(level - oldValue) > 0.02 { needsDisplay = true } } }
  var onPress: (() -> Void)?
  private let style: Style
  private var hovered = false { didSet { if hovered != oldValue { needsDisplay = true } } }

  init(symbol: String, label: String, style: Style = .tile, onPress: (() -> Void)? = nil) {
    self.symbol = symbol
    self.label = label
    self.style = style
    self.onPress = onPress
    super.init(frame: .zero)
    toolTip = label
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
    setAccessibilityLabel(label)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  override var isFlipped: Bool { true }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func accessibilityPerformPress() -> Bool {
    guard enabled, let onPress else { return false }
    onPress()
    return true
  }

  /// The width its content needs.
  var fitting: CGFloat {
    switch style {
    case .tile:
      return max(CaptureBarLook.tile.width, textSize(10).width.rounded(.up) + 12)
    case .icon: return 34
    case .filled: return textSize(13).width.rounded(.up) + 50
    }
  }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    for area in trackingAreas { removeTrackingArea(area) }
    let options: NSTrackingArea.Options = [.activeAlways, .mouseEnteredAndExited, .inVisibleRect]
    addTrackingArea(NSTrackingArea(rect: bounds, options: options, owner: self, userInfo: nil))
  }

  override func mouseEntered(with event: NSEvent) { hovered = true }
  override func mouseExited(with event: NSEvent) { hovered = false }
  override func mouseDown(with event: NSEvent) {}

  override func mouseUp(with event: NSEvent) {
    if enabled, bounds.contains(convert(event.locationInWindow, from: nil)) { onPress?() }
  }

  private func attributes(_ size: CGFloat, _ color: NSColor) -> [NSAttributedString.Key: Any] {
    [
      .font: NSFont.monospacedDigitSystemFont(
        ofSize: size, weight: size > 11 ? .semibold : .medium),
      .foregroundColor: color,
    ]
  }

  private func textSize(_ size: CGFloat) -> CGSize {
    (label as NSString).size(withAttributes: attributes(size, .white))
  }

  override func draw(_ dirtyRect: NSRect) {
    let ink = NSColor.white.withAlphaComponent(!enabled ? 0.35 : quiet ? 0.5 : 1)
    switch style {
    case .tile, .icon:
      if chosen || hovered && enabled {
        (chosen ? CaptureBarLook.chosen : CaptureBarLook.hover).setFill()
        NSBezierPath(roundedRect: bounds, xRadius: 10, yRadius: 10).fill()
      }
      if level > 0 {
        CaptureBarLook.red.withAlphaComponent(0.55).setFill()
        let height = bounds.height * CGFloat(min(level, 1))
        let bar = NSRect(x: 0, y: bounds.height - height, width: bounds.width, height: height)
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(roundedRect: bounds, xRadius: 10, yRadius: 10).addClip()
        bar.fill()
        NSGraphicsContext.restoreGraphicsState()
      }
      guard case .tile = style else {
        icon(at: CGPoint(x: bounds.midX, y: bounds.midY), size: 14, ink)
        return
      }
      icon(at: CGPoint(x: bounds.midX, y: 17), size: 15, ink)
      let size = textSize(10)
      (label as NSString).draw(
        at: NSPoint(x: bounds.midX - size.width / 2, y: 31),
        withAttributes: attributes(10, ink))
    case .filled(let color):
      color.withAlphaComponent(!enabled ? 0.35 : hovered ? 0.88 : 1).setFill()
      NSBezierPath(roundedRect: bounds, xRadius: 10, yRadius: 10).fill()
      icon(at: CGPoint(x: 21, y: bounds.midY), size: 14, ink)
      let size = textSize(13)
      (label as NSString).draw(
        at: NSPoint(x: 36, y: bounds.midY - size.height / 2), withAttributes: attributes(13, ink))
    }
  }

  private func icon(at center: CGPoint, size: CGFloat, _ color: NSColor) {
    let configuration = NSImage.SymbolConfiguration(pointSize: size, weight: .medium)
      .applying(NSImage.SymbolConfiguration(paletteColors: [color]))
    guard
      let image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
        .withSymbolConfiguration(configuration)
    else { return }
    let frame = NSRect(
      x: center.x - image.size.width / 2, y: center.y - image.size.height / 2,
      width: image.size.width, height: image.size.height)
    image.draw(
      in: frame, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
  }
}

/// The dark rounded panel both sit on, its parts in a row.
class CaptureStrip: NSView {
  override var isFlipped: Bool { true }

  override func draw(_ dirtyRect: NSRect) {
    let radius = CaptureBarLook.radius
    CaptureBarLook.fill.setFill()
    NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius).fill()
    CaptureBarLook.rim.setStroke()
    let rim = NSBezierPath(
      roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: radius - 0.5, yRadius: radius - 0.5)
    rim.stroke()
    CaptureBarLook.rim.setFill()
    for x in dividers { NSRect(x: x, y: 14, width: 1, height: bounds.height - 28).fill() }
  }

  private var dividers: [CGFloat] = []

  /// Lays `groups` out from the left, a divider between them, and takes
  /// their size.
  func arrange(_ groups: [[(view: NSView, width: CGFloat)]], height: CGFloat, inner: CGFloat) {
    var x = CaptureBarLook.padding
    dividers = []
    for group in groups where !group.isEmpty {
      if x > CaptureBarLook.padding {
        dividers.append((x + 3).rounded())
        x += 9
      }
      for item in group {
        let tall = item.view is CaptureTile ? inner : min(inner, 24)
        item.view.frame = NSRect(
          x: x, y: ((height - tall) / 2).rounded(), width: item.width, height: tall)
        x += item.width + CaptureBarLook.gap
      }
    }
    setFrameSize(NSSize(width: x - CaptureBarLook.gap + CaptureBarLook.padding, height: height))
    needsDisplay = true
  }
}

/// A number the user can type.
final class CaptureSizeField: NSTextField, NSTextFieldDelegate {
  var onValue: ((Double) -> Void)?
  private var shown = 0

  init(label: String) {
    super.init(frame: .zero)
    isBordered = false
    drawsBackground = true
    backgroundColor = NSColor(white: 1, alpha: 0.1)
    textColor = .white
    font = NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .medium)
    alignment = .center
    focusRingType = .none
    usesSingleLineMode = true
    wantsLayer = true
    layer?.cornerRadius = 6
    delegate = self
    setAccessibilityLabel(label)
    toolTip = label
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  var editing: Bool { currentEditor() != nil }

  func show(_ value: CGFloat) {
    guard !editing else { return }
    shown = Int(value.rounded())
    stringValue = "\(shown)"
  }

  func controlTextDidEndEditing(_ notification: Notification) {
    let typed = stringValue.trimmingCharacters(in: .whitespaces)
    if let value = Double(typed), value > 0, Int(value) != shown {
      onValue?(value)
    } else {
      stringValue = "\(shown)"
    }
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    guard selector == #selector(NSResponder.cancelOperation(_:)) else { return false }
    stringValue = "\(shown)"
    window?.makeFirstResponder(nil)
    return true
  }
}

final class CaptureBar: CaptureStrip {
  var onAction: ((CaptureBarAction) -> Void)?
  private let labels: CaptureBarLabels
  private var state: CaptureBarState?
  private let kinds: [(CaptureWhat, CaptureTile)]
  private let modes: [(CaptureSelectMode, CaptureTile)]
  private let width: CaptureSizeField
  private let height: CaptureSizeField
  private let times = NSTextField(labelWithString: "×")
  private let ratio: CaptureTile
  private let microphone: CaptureTile
  private let systemAudio: CaptureTile
  private let camera: CaptureTile
  private let countdown: CaptureTile
  private let shoot: CaptureTile
  private let record: CaptureTile
  private let close: CaptureTile

  init(labels: CaptureBarLabels) {
    self.labels = labels
    kinds = [
      (.screenshot, CaptureTile(symbol: "camera.viewfinder", label: labels.screenshot)),
      (.video, CaptureTile(symbol: "video", label: labels.video)),
      (.gif, CaptureTile(symbol: "photo.stack", label: labels.gif)),
    ]
    modes = [
      (.area, CaptureTile(symbol: "rectangle.dashed", label: labels.area)),
      (.window, CaptureTile(symbol: "macwindow", label: labels.window)),
      (.display, CaptureTile(symbol: "display", label: labels.screen)),
    ]
    width = CaptureSizeField(label: labels.width)
    height = CaptureSizeField(label: labels.height)
    ratio = CaptureTile(symbol: "aspectratio", label: labels.free)
    microphone = CaptureTile(symbol: "mic", label: labels.microphone)
    systemAudio = CaptureTile(symbol: "speaker.wave.2", label: labels.systemAudio)
    camera = CaptureTile(symbol: "web.camera", label: labels.camera)
    countdown = CaptureTile(symbol: "timer", label: labels.countdown)
    shoot = CaptureTile(
      symbol: "camera.fill", label: labels.capture, style: .filled(.controlAccentColor))
    record = CaptureTile(
      symbol: "record.circle", label: labels.record, style: .filled(CaptureBarLook.red))
    close = CaptureTile(symbol: "xmark", label: labels.close, style: .icon)
    super.init(frame: .zero)
    times.textColor = CaptureBarLook.dim
    times.alignment = .center
    for (what, tile) in kinds { tile.onPress = { [weak self] in self?.onAction?(.what(what)) } }
    for (mode, tile) in modes { tile.onPress = { [weak self] in self?.onAction?(.mode(mode)) } }
    width.onValue = { [weak self] in self?.onAction?(.width($0)) }
    height.onValue = { [weak self] in self?.onAction?(.height($0)) }
    ratio.onPress = { [weak self] in self?.showRatios() }
    let switches: [(CaptureTile, CaptureBarAction)] = [
      (microphone, .microphone), (systemAudio, .systemAudio), (camera, .camera),
      (countdown, .countdown), (shoot, .go), (record, .go), (close, .close),
    ]
    for (tile, action) in switches {
      tile.onPress = { [weak self] in self?.onAction?(action) }
    }
    let parts: [NSView] =
      kinds.map { $0.1 } + modes.map { $0.1 }
      + [
        width, times, height, ratio, microphone, systemAudio, camera, countdown, shoot, record,
        close,
      ]
    for part in parts { addSubview(part) }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  var editing: Bool { width.editing || height.editing }

  // The bar takes its own presses; the selector under it sees none.
  override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(nil) }
  override func mouseDragged(with event: NSEvent) {}
  override func mouseUp(with event: NSEvent) {}

  func show(_ state: CaptureBarState) {
    guard state != self.state else { return }
    self.state = state
    for (what, tile) in kinds { tile.chosen = what == state.what }
    for (mode, tile) in modes { tile.chosen = mode == state.mode }
    if let size = state.size {
      width.show(size.width)
      height.show(size.height)
    }
    ratio.label = state.ratio?.label ?? labels.free
    ratio.chosen = state.ratio != nil
    toggle(microphone, state.options.microphone, "mic", "mic.slash")
    toggle(systemAudio, state.options.systemAudio, "speaker.wave.2", "speaker.slash")
    toggle(camera, state.options.camera, "web.camera", "web.camera")
    let seconds = state.options.countdown
    toggle(countdown, seconds > 0, "timer", "timer")
    countdown.label = seconds > 0 ? "\(seconds) s" : labels.countdown
    shoot.enabled = state.ready
    record.enabled = state.ready

    let sized = state.mode == .area && state.size != nil
    let main = state.records ? record : shoot
    let devices = state.records ? [microphone, systemAudio, camera, countdown] : []
    // A GIF has no sound.
    let shownDevices = state.what == .gif ? [camera, countdown] : devices
    // A click takes a window, so there the main button has nothing to do.
    let shownMain = state.mode == .window || (state.mode == .area && !sized) ? [] : [main]
    let groups: [[(view: NSView, width: CGFloat)]] = [
      kinds.map { ($0.1, $0.1.fitting) },
      modes.map { ($0.1, $0.1.fitting) },
      sized
        ? [(width, 52), (times, 14), (height, 52), (ratio, ratio.fitting)]
        : state.mode == .area && state.records ? [(ratio, ratio.fitting)] : [],
      shownDevices.map { ($0, $0.fitting) },
      shownMain.map { ($0, $0.fitting) } + [(close, close.fitting)],
    ]
    let up = Set(groups.joined().map { ObjectIdentifier($0.view) })
    for part in subviews { part.isHidden = !up.contains(ObjectIdentifier(part)) }
    arrange(groups, height: CaptureBarLook.height, inner: CaptureBarLook.tile.height)
  }

  private func toggle(_ tile: CaptureTile, _ on: Bool, _ symbol: String, _ off: String) {
    tile.chosen = on
    tile.quiet = !on
    tile.symbol = on ? symbol : off
  }

  private func showRatios() {
    let menu = NSMenu()
    menu.autoenablesItems = false
    for option in [CaptureRatio?.none] + CaptureRatio.all.map({ Optional($0) }) {
      let item = NSMenuItem(
        title: option?.label ?? labels.free, action: #selector(pickRatio(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = option.map { [$0.width, $0.height] }
      item.state = option == state?.ratio ? .on : .off
      menu.addItem(item)
    }
    _ = menu.popUp(positioning: nil, at: NSPoint(x: ratio.frame.minX, y: bounds.maxY + 6), in: self)
  }

  @objc private func pickRatio(_ item: NSMenuItem) {
    let sides = item.representedObject as? [Int]
    onAction?(.ratio(sides.map { CaptureRatio(width: $0[0], height: $0[1]) }))
  }
}

// MARK: Recording

/// The recording's controls: `■ 0:07 | ⏸ ↺ 🎙 | 🗑`, or a question before
/// something is thrown away.
final class CaptureControls: CaptureStrip {
  static let size = CGSize(width: 10, height: 46)

  var onAction: ((CaptureControl) -> Void)?
  private let labels: CaptureBarLabels
  private let stop: CaptureTile
  private let pause: CaptureTile
  private let restart: CaptureTile
  private let microphone: CaptureTile
  private let discard: CaptureTile
  private let question = NSTextField(labelWithString: "")
  private let confirm: CaptureTile
  private let keep: CaptureTile
  private let hasMicrophone: Bool
  private var state: CaptureControlsState?
  private var grabbed: (mouse: NSPoint, origin: NSPoint)?

  init(labels: CaptureBarLabels, words: AnnotateLabels, microphone hasMicrophone: Bool) {
    self.labels = labels
    self.hasMicrophone = hasMicrophone
    stop = CaptureTile(
      symbol: "stop.fill", label: "0:00:00", style: .filled(CaptureBarLook.red))
    pause = CaptureTile(symbol: "pause.fill", label: labels.pause, style: .icon)
    restart = CaptureTile(
      symbol: "arrow.counterclockwise", label: labels.restart, style: .icon)
    microphone = CaptureTile(symbol: "mic.fill", label: labels.mute, style: .icon)
    discard = CaptureTile(symbol: "trash", label: words.discard, style: .icon)
    confirm = CaptureTile(
      symbol: "trash", label: words.discard, style: .filled(CaptureBarLook.red))
    keep = CaptureTile(
      symbol: "arrow.uturn.backward", label: words.keep,
      style: .filled(NSColor(white: 1, alpha: 0.18)))
    super.init(frame: .zero)
    stop.toolTip = labels.stop
    stop.setAccessibilityLabel(labels.stop)
    question.textColor = .white
    question.font = NSFont.systemFont(ofSize: 13, weight: .medium)
    let actions: [(CaptureTile, CaptureControl)] = [
      (stop, .stop), (pause, .pause), (restart, .restart), (microphone, .mute),
      (discard, .discard), (confirm, .confirm), (keep, .keep),
    ]
    for (tile, action) in actions {
      tile.onPress = { [weak self] in self?.onAction?(action) }
      addSubview(tile)
    }
    addSubview(question)
    show(CaptureControlsState())
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  var level: Double = 0 { didSet { microphone.level = level } }

  func show(_ state: CaptureControlsState) {
    guard state != self.state else { return }
    let layout = self.state?.asking != state.asking || self.state == nil
    self.state = state
    stop.label = state.clock
    pause.symbol = state.paused ? "play.fill" : "pause.fill"
    pause.toolTip = state.paused ? labels.resume : labels.pause
    pause.setAccessibilityLabel(state.paused ? labels.resume : labels.pause)
    pause.chosen = state.paused
    microphone.symbol = state.muted ? "mic.slash.fill" : "mic.fill"
    microphone.toolTip = state.muted ? labels.unmute : labels.mute
    microphone.setAccessibilityLabel(state.muted ? labels.unmute : labels.mute)
    microphone.quiet = state.muted
    guard layout else { return }
    let groups: [[(view: NSView, width: CGFloat)]]
    switch state.asking {
    case .none:
      // Wide enough for an hour, so the bar never jumps as it counts.
      let devices = [pause, restart] + (hasMicrophone ? [microphone] : [])
      groups = [
        [(stop, 96)], devices.map { ($0, $0.fitting) }, [(discard, discard.fitting)],
      ]
    case .some(let what):
      question.stringValue = what == .restart ? labels.restartQuestion : labels.discardQuestion
      confirm.symbol = what == .restart ? "arrow.counterclockwise" : "trash"
      confirm.label = what == .restart ? labels.restart : discard.label
      groups = [
        [(question, question.fittingSize.width.rounded(.up) + 12)],
        [(confirm, confirm.fitting), (keep, keep.fitting)],
      ]
    }
    let up = Set(groups.joined().map { ObjectIdentifier($0.view) })
    for part in subviews { part.isHidden = !up.contains(ObjectIdentifier(part)) }
    arrange(groups, height: Self.size.height, inner: 34)
    if let window {
      let old = window.frame
      window.setFrame(
        NSRect(
          x: (old.midX - frame.width / 2).rounded(), y: old.minY, width: frame.width,
          height: frame.height), display: true)
    }
  }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  // Anywhere between the buttons drags the panel.
  override func mouseDown(with event: NSEvent) {
    grabbed = window.map { (NSEvent.mouseLocation, $0.frame.origin) }
  }

  override func mouseDragged(with event: NSEvent) {
    guard let grabbed, let window else { return }
    let mouse = NSEvent.mouseLocation
    window.setFrameOrigin(
      NSPoint(
        x: grabbed.origin.x + mouse.x - grabbed.mouse.x,
        y: grabbed.origin.y + mouse.y - grabbed.mouse.y))
  }

  override func mouseUp(with event: NSEvent) { grabbed = nil }
}

/// The controls' window, at the foot of the recorded display.
final class CaptureControlsPanel: AnnotatePanel {
  let controls: CaptureControls

  init(
    screen: AnnotateScreen, labels: CaptureBarLabels, words: AnnotateLabels, microphone: Bool
  ) {
    controls = CaptureControls(labels: labels, words: words, microphone: microphone)
    let size = controls.frame.size
    let area = screen.visibleFrame
    super.init(
      frame: NSRect(
        x: (area.midX - size.width / 2).rounded(), y: area.minY + 24, width: size.width,
        height: size.height), level: AnnotateLevels.capsule)
    ignoresMouseEvents = false
    hasShadow = true
    contentView = controls
  }
}
