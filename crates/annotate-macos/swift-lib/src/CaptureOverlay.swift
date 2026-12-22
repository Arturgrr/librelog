// Capture's windows over the screen: the selector on every display (over
// a frozen picture for a screenshot, over the live screen for a
// recording), the countdown, and the outline around what records. The
// selector's look follows Hex (MIT, © 2026 Christopher Langton),
// `src/rune_ui/capture_capsule/picker.rs`: the dim, the window's tint and
// ring, the area's ring with its dark hairline, and the W × H badge. Main
// thread only; `CaptureSession` owns them and feeds them plain state.

import AVFoundation
import AppKit

enum CaptureLevels {
  /// Over other apps' windows and the menu bar, as Annotate's ink.
  static let selector = AnnotateLevels.ink
  static let outline = AnnotateLevels.ink
  static let countdown = AnnotateLevels.capsule
  /// The camera's bubble is moved around while the selector is up.
  static let camera = AnnotateLevels.capsule
  /// Above normal windows, under menus.
  static let card = NSWindow.Level.floating
}

enum CaptureKeys {
  static let escape: UInt16 = 53
  static let space: UInt16 = 49
  static let returnKey: UInt16 = 36
  static let enter: UInt16 = 76
  /// The arrow keys, as the way each moves an area.
  static let arrows: [UInt16: CGPoint] = [
    123: CGPoint(x: -1, y: 0), 124: CGPoint(x: 1, y: 0), 125: CGPoint(x: 0, y: 1),
    126: CGPoint(x: 0, y: -1),
  ]
}

/// A panel that takes the keyboard without activating the app, so the
/// selector and the countdown hear Escape, Space and Return.
final class CaptureKeyPanel: AnnotatePanel {
  /// Every key down; the panel swallows them all.
  var onKey: ((UInt16) -> Void)?

  override var canBecomeKey: Bool { true }

  override func keyDown(with event: NSEvent) {
    onKey?(event.keyCode)
  }
}

/// Draws one display's part of the selector, in its top-left points.
final class CaptureSelectorView: NSView {
  var scene = CaptureScene.empty {
    didSet { if scene != oldValue { needsDisplay = true } }
  }
  var mode = CaptureSelectMode.area {
    didSet { if mode != oldValue { needsDisplay = true } }
  }
  var hints = CaptureHints(area: "", window: "")
  var onMouse: ((AnnotateMouse, CGPoint) -> Void)?
  var onMove: ((CGPoint) -> Void)?
  /// The pointer's shape at a point.
  var cursor: ((CGPoint) -> NSCursor)?
  /// A bar shows in the hint's place.
  var showsHint = true {
    didSet { if showsHint != oldValue { needsDisplay = true } }
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  private func point(_ event: NSEvent) -> CGPoint {
    let point = convert(event.locationInWindow, from: nil)
    (cursor?(point) ?? .crosshair).set()
    return point
  }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    for area in trackingAreas { removeTrackingArea(area) }
    let options: NSTrackingArea.Options = [
      .activeAlways, .mouseEnteredAndExited, .mouseMoved, .inVisibleRect,
    ]
    addTrackingArea(NSTrackingArea(rect: bounds, options: options, owner: self, userInfo: nil))
  }

  override func mouseEntered(with event: NSEvent) {
    onMove?(point(event))
  }

  override func mouseMoved(with event: NSEvent) {
    takeKeys()
    onMove?(point(event))
  }

  override func mouseDown(with event: NSEvent) {
    takeKeys()
    onMouse?(.down, convert(event.locationInWindow, from: nil))
  }

  /// Takes the keyboard back after the user switched apps, so Escape,
  /// Space and Return keep arriving. Activates nothing.
  private func takeKeys() {
    guard let window, !window.isKeyWindow else { return }
    window.makeKey()
  }

  override func mouseDragged(with event: NSEvent) {
    onMouse?(.dragged, convert(event.locationInWindow, from: nil))
  }

  override func mouseUp(with event: NSEvent) {
    onMouse?(.up, convert(event.locationInWindow, from: nil))
  }

  override func draw(_ dirtyRect: NSRect) {
    guard let context = NSGraphicsContext.current?.cgContext else { return }
    let target = scene.target
    let hole: CGRect?
    switch scene.kind {
    case .nothing: hole = nil
    case .area, .window, .display: hole = target
    }

    context.saveGState()
    context.setFillColor(CGColor(gray: 0, alpha: CaptureLook.dim))
    context.addRect(bounds)
    if let hole { context.addPath(holePath(hole)) }
    context.fillPath(using: .evenOdd)
    if let hole {
      // Nearly clear, so the hole still takes the pointer.
      context.setFillColor(CGColor(gray: 0, alpha: 0.004))
      context.addPath(holePath(hole))
      context.fillPath()
    }
    context.restoreGState()

    let accent = NSColor.controlAccentColor
    switch scene.kind {
    case .nothing:
      break
    case .window, .display:
      let path = holePath(target)
      context.saveGState()
      context.setFillColor(accent.withAlphaComponent(CaptureLook.windowTint).cgColor)
      context.addPath(path)
      context.fillPath()
      context.setStrokeColor(accent.cgColor)
      context.setLineWidth(CaptureLook.windowRing)
      let inset = CaptureLook.windowRing / 2
      context.addPath(holePath(target.insetBy(dx: inset, dy: inset)))
      context.strokePath()
      context.restoreGState()
    case .area:
      let edge = CaptureLook.areaEdge
      let ring = CaptureLook.areaRing
      context.saveGState()
      context.setStrokeColor(CGColor(gray: 0, alpha: 0.6))
      context.setLineWidth(edge)
      context.stroke(target.insetBy(dx: -ring - edge / 2, dy: -ring - edge / 2))
      context.setStrokeColor(CGColor(gray: 1, alpha: 1))
      context.setLineWidth(ring)
      context.stroke(target.insetBy(dx: -ring / 2, dy: -ring / 2))
      if scene.adjustable { drawHandles(target, context) }
      context.restoreGState()
    }

    if let badge = scene.badge { drawBadge(badge) }
    if scene.kind != .area, showsHint {
      drawHint(mode == .area ? hints.area : hints.window)
    }
  }

  /// White bars on the area's corners and edges, and the thirds inside.
  private func drawHandles(_ rect: CGRect, _ context: CGContext) {
    context.setFillColor(CGColor(gray: 1, alpha: 0.22))
    for third in [1, 2] {
      let (x, y) = (
        rect.minX + rect.width * CGFloat(third) / 3, rect.minY + rect.height * CGFloat(third) / 3
      )
      context.fill(CGRect(x: x, y: rect.minY, width: 0.5, height: rect.height))
      context.fill(CGRect(x: rect.minX, y: y, width: rect.width, height: 0.5))
    }
    context.setShadow(offset: .zero, blur: 3, color: CGColor(gray: 0, alpha: 0.5))
    context.setFillColor(CGColor(gray: 1, alpha: 1))
    let thick: CGFloat = 4
    let arm = min(20, rect.width / 4, rect.height / 4)
    func bar(_ rect: CGRect) {
      context.addPath(
        CGPath(roundedRect: rect, cornerWidth: thick / 2, cornerHeight: thick / 2, transform: nil))
      context.fillPath()
    }
    for handle in CaptureHandle.all {
      let at = handle.point(on: rect)
      if handle.x != 0 {
        let y =
          handle.y == 0 ? at.y - arm / 2 : handle.y < 0 ? at.y - thick / 2 : at.y + thick / 2 - arm
        bar(CGRect(x: at.x - thick / 2, y: y, width: thick, height: arm))
      }
      if handle.y != 0 {
        let x =
          handle.x == 0 ? at.x - arm / 2 : handle.x < 0 ? at.x - thick / 2 : at.x + thick / 2 - arm
        bar(CGRect(x: x, y: at.y - thick / 2, width: arm, height: thick))
      }
    }
  }

  /// A window's rounded corners; an area's and a display's square ones.
  private func holePath(_ rect: CGRect) -> CGPath {
    guard !rect.isNull, !rect.isEmpty else { return CGPath(rect: .zero, transform: nil) }
    guard scene.kind == .window else { return CGPath(rect: rect, transform: nil) }
    let radius = max(min(CaptureLook.windowRadius, rect.width / 2, rect.height / 2), 0)
    return CGPath(
      roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
  }

  private func textAttributes(size: CGFloat) -> [NSAttributedString.Key: Any] {
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineBreakMode = .byTruncatingTail
    return [
      .font: NSFont.monospacedDigitSystemFont(ofSize: size, weight: .medium),
      .foregroundColor: NSColor.white, .paragraphStyle: paragraph,
    ]
  }

  private func drawBadge(_ text: String) {
    let attributes = textAttributes(size: 12)
    let padding = CaptureLook.badgePadding
    let textSize = (text as NSString).size(withAttributes: attributes)
    let width = min(textSize.width.rounded(.up) + 2 * padding, CaptureLook.badgeMaxWidth)
    let size = CGSize(width: width, height: CaptureLook.badgeHeight)
    let pointer = scene.kind == .area ? scene.pointer : nil
    let origin = CaptureGeometry.placeBadge(
      target: scene.target, badge: size, display: bounds.size, pointer: pointer)
    let rect = CGRect(origin: origin, size: size)
    NSColor(white: 0.08, alpha: 0.82).setFill()
    NSBezierPath(roundedRect: rect, xRadius: 6, yRadius: 6).fill()
    let textRect = rect.insetBy(dx: padding, dy: (rect.height - textSize.height) / 2)
    (text as NSString).draw(in: textRect, withAttributes: attributes)
  }

  /// The hint, centred a quarter up from the display's bottom.
  private func drawHint(_ text: String) {
    guard !text.isEmpty else { return }
    let attributes = textAttributes(size: 13)
    let textSize = (text as NSString).size(withAttributes: attributes)
    let width = min(textSize.width.rounded(.up) + 28, bounds.width - 32)
    let height: CGFloat = 32
    let rect = CGRect(
      x: ((bounds.width - width) / 2).rounded(), y: (bounds.height * 0.75).rounded(),
      width: width, height: height)
    NSColor(white: 0.08, alpha: 0.82).setFill()
    NSBezierPath(roundedRect: rect, xRadius: height / 2, yRadius: height / 2).fill()
    let textRect = rect.insetBy(dx: 14, dy: (height - textSize.height) / 2)
    (text as NSString).draw(in: textRect, withAttributes: attributes)
  }
}

/// The selector across every display: one key-taking panel per display,
/// the pure `CaptureSelector` deciding, `finish` closing everything once.
final class CaptureSelectorController {
  private struct Shown {
    var id: UInt32
    var panel: CaptureKeyPanel
    var view: CaptureSelectorView
  }

  private var selector: CaptureSelector
  private let hints: CaptureHints
  private var shown: [Shown] = []
  private var monitors: [Any] = []
  private var completion: ((CaptureSelection) -> Void)?
  /// With a bar: what it shows, and what its switches ended as.
  private var bar: CaptureBar?
  private(set) var what: CaptureWhat
  private(set) var options = CaptureOptions()
  /// The bar chose another kind of capture; the selection is `cancelled`.
  private(set) var switchedTo: CaptureWhat?
  private var works: [UInt32: CGRect] = [:]
  /// The camera's bubble, up while its switch is on.
  private(set) var camera: CaptureCamera?
  private var frames: [UInt32: AnnotateScreen] = [:]

  init(selector: CaptureSelector, hints: CaptureHints) {
    self.selector = selector
    self.hints = hints
    what = selector.purpose == .screenshot ? .screenshot : .video
  }

  /// Adds the bar; before `show`.
  func useBar(_ labels: CaptureBarLabels, what: CaptureWhat, options: CaptureOptions) {
    self.what = what
    self.options = options
    let bar = CaptureBar(labels: labels)
    bar.onAction = { [weak self] in self?.act($0) }
    self.bar = bar
  }

  /// Hands the camera over to the recording.
  func takeCamera() -> CaptureCamera? {
    defer { camera = nil }
    return camera
  }

  /// One panel per display, over `image` when the display was frozen.
  func show(
    _ screens: [(screen: AnnotateScreen, image: CGImage?)],
    completion: @escaping (CaptureSelection) -> Void
  ) {
    self.completion = completion
    for (screen, image) in screens {
      let panel = CaptureKeyPanel(frame: screen.frame, level: CaptureLevels.selector)
      panel.ignoresMouseEvents = false
      panel.acceptsMouseMovedEvents = true
      let bounds = NSRect(origin: .zero, size: screen.frame.size)
      let container = NSView(frame: bounds)
      if let image {
        let picture = NSImageView(frame: bounds)
        picture.image = NSImage(cgImage: image, size: screen.frame.size)
        picture.imageScaling = .scaleAxesIndependently
        container.addSubview(picture)
      }
      let view = CaptureSelectorView(frame: bounds)
      view.hints = hints
      view.mode = selector.mode
      view.showsHint = bar == nil
      let id = screen.id
      frames[id] = screen
      let visible = screen.visibleFrame
      works[id] = CGRect(
        x: visible.minX - screen.frame.minX, y: screen.frame.maxY - visible.maxY,
        width: visible.width, height: visible.height)
      view.cursor = { [weak self] point in self?.cursor(point, on: id) ?? .crosshair }
      view.onMouse = { [weak self] kind, point in self?.mouse(kind, point, on: id) }
      view.onMove = { [weak self] point in self?.moved(point, on: id) }
      container.addSubview(view)
      panel.contentView = container
      panel.onKey = { [weak self] key in self?.key(key) }
      shown.append(Shown(id: id, panel: panel, view: view))
      panel.orderFrontRegardless()
    }
    let mouse = NSEvent.mouseLocation
    if let under = screens.first(where: { AnnotateGeometry.contains(mouse, $0.screen) }) {
      selector.moved(AnnotateGeometry.local(mouse, on: under.screen), on: under.screen.id)
    }
    let front = shown.first { $0.id == selector.pointer?.display } ?? shown.first
    front?.panel.makeKey()
    // The panels hear keys while one of them is key; Escape also reaches
    // a global monitor while the app may monitor keys (Accessibility).
    let onEscape: (NSEvent) -> Void = { [weak self] event in
      if event.keyCode == CaptureKeys.escape { self?.finish(.cancelled) }
    }
    if let monitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown, handler: onEscape) {
      monitors.append(monitor)
    }
    let local = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
      guard let self, self.completion != nil else { return event }
      // A size being typed keeps its keys.
      if self.bar?.editing == true { return event }
      self.key(event.keyCode)
      return nil
    }
    if let local { monitors.append(local) }
    if bar != nil, selector.adjusts, let last = CaptureRemembered.load(),
      frames[last.display] != nil
    {
      selector.setRatio(last.ratio)
      if selector.mode == .area { selector.setArea(last.rect, on: last.display) }
    }
    refresh()
    if options.camera {
      options.camera = false
      switchCamera()
    }
  }

  private func cursor(_ point: CGPoint, on display: UInt32) -> NSCursor {
    if onBar(point, display) { return .arrow }
    guard selector.mode == .area else { return .pointingHand }
    switch selector.gripAt(point, on: display) {
    case .draw: return .crosshair
    case .move: return .openHand
    case .resize(let handle):
      return NSCursor.frameResize(position: Self.position(handle), directions: .all)
    }
  }

  private static func position(_ handle: CaptureHandle) -> NSCursor.FrameResizePosition {
    switch (handle.x, handle.y) {
    case (-1, -1): return .topLeft
    case (1, -1): return .topRight
    case (-1, 1): return .bottomLeft
    case (1, 1): return .bottomRight
    case (0, -1): return .top
    case (0, 1): return .bottom
    case (-1, _): return .left
    default: return .right
    }
  }

  /// The bar's frame in its display's top-left points.
  private var barFrame: CGRect {
    guard let bar, let holder = bar.superview else { return .null }
    return CGRect(
      x: bar.frame.minX, y: holder.bounds.height - bar.frame.maxY, width: bar.frame.width,
      height: bar.frame.height)
  }

  private func onBar(_ point: CGPoint, _ display: UInt32) -> Bool {
    guard let bar, !bar.isHidden, let holder = bar.superview,
      shown(display)?.view.superview === holder
    else { return false }
    return barFrame.contains(point)
  }

  private func shown(_ display: UInt32) -> Shown? { shown.first { $0.id == display } }

  // MARK: The bar

  private func act(_ action: CaptureBarAction) {
    guard completion != nil else { return }
    switch action {
    case .what(let next):
      guard next != what else { return }
      // A movie and a GIF record alike; a picture freezes the screen.
      if next.purpose == what.purpose {
        what = next
        break
      }
      switchedTo = next
      finish(.cancelled)
      return
    case .mode(let mode): selector.setMode(mode)
    case .ratio(let ratio): selector.setRatio(ratio)
    case .width(let width): selector.setSize(width: CGFloat(width), height: nil)
    case .height(let height): selector.setSize(width: nil, height: CGFloat(height))
    case .microphone:
      if options.microphone {
        options.microphone = false
      } else {
        ask(.audio) { [weak self] allowed in
          self?.options.microphone = allowed
          self?.refresh()
        }
      }
    case .systemAudio: options.systemAudio.toggle()
    case .camera: switchCamera()
    case .countdown: options.nextCountdown()
    case .go:
      go()
      return
    case .close:
      finish(.cancelled)
      return
    }
    refresh()
  }

  private func go() {
    if let selection = selector.returnKey() {
      finish(selection)
    } else if selector.mode == .display, let display = selector.pointer?.display {
      finish(.display(display))
    }
  }

  private func switchCamera() {
    if let camera {
      camera.close()
      self.camera = nil
      options.camera = false
      refresh()
      return
    }
    ask(.video) { [weak self] allowed in
      guard let self, self.completion != nil, allowed,
        let camera = CaptureCamera(region: self.cameraRegion())
      else { return }
      self.camera = camera
      self.options.camera = true
      camera.show()
      self.refresh()
    }
  }

  /// Where the camera's bubble belongs now, in AppKit's global points.
  private func cameraRegion() -> CGRect {
    if selector.mode == .area, let area = selector.area, let screen = frames[area.display] {
      return CaptureGeometry.global(area.rect, on: screen)
    }
    let display = selector.pointer?.display ?? shown.first?.id
    return display.flatMap { frames[$0] }?.visibleFrame ?? .zero
  }

  /// Asks macOS for the microphone or the camera the first time. Its
  /// question would open under the selector, which steps aside meanwhile.
  private func ask(_ kind: AVMediaType, _ then: @escaping (Bool) -> Void) {
    guard AVCaptureDevice.authorizationStatus(for: kind) == .notDetermined else {
      let allowed = AVCaptureDevice.authorizationStatus(for: kind) == .authorized
      if !allowed { NSSound.beep() }
      then(allowed)
      return
    }
    for item in shown { item.panel.orderOut(nil) }
    AVCaptureDevice.requestAccess(for: kind) { [weak self] granted in
      DispatchQueue.main.async {
        guard let self, self.completion != nil else { return }
        for item in self.shown { item.panel.orderFrontRegardless() }
        self.shown.first?.panel.makeKey()
        then(granted)
      }
    }
  }

  private func placeBar() {
    guard let bar else { return }
    // Out of the way while the mouse is down.
    bar.isHidden = selector.press != nil
    let area = selector.mode == .area ? selector.area : nil
    guard let display = area?.display ?? selector.pointer?.display ?? shown.first?.id,
      let item = shown(display), let holder = item.view.superview, let work = works[display]
    else { return }
    bar.show(
      CaptureBarState(
        what: what, mode: selector.mode, options: options, ratio: selector.ratio,
        size: area?.rect.size))
    if bar.superview !== holder { holder.addSubview(bar) }
    let origin = CaptureBarLayout.origin(bar: bar.frame.size, area: area?.rect, work: work)
    bar.setFrameOrigin(
      NSPoint(x: origin.x, y: holder.bounds.height - origin.y - bar.frame.height))
  }

  /// Closes every panel and answers once; later calls do nothing.
  func finish(_ selection: CaptureSelection) {
    guard let completion else { return }
    self.completion = nil
    for monitor in monitors { NSEvent.removeMonitor(monitor) }
    monitors.removeAll()
    if bar != nil, case .area(let display, let rect) = selection {
      CaptureRemembered(display: display, rect: rect, ratio: selector.ratio).save()
    }
    if case .cancelled = selection {
      camera?.close()
      camera = nil
    }
    bar?.onAction = nil
    bar?.removeFromSuperview()
    for item in shown {
      item.view.cursor = nil
      item.view.onMouse = nil
      item.view.onMove = nil
      item.panel.onKey = nil
      item.panel.orderOut(nil)
      item.panel.close()
    }
    shown.removeAll()
    NSCursor.arrow.set()
    completion(selection)
  }

  private func key(_ code: UInt16) {
    guard completion != nil else { return }
    switch code {
    case CaptureKeys.escape:
      finish(.cancelled)
    case CaptureKeys.space:
      selector.toggleMode()
      refresh()
    case CaptureKeys.returnKey, CaptureKeys.enter:
      go()
    default:
      guard let way = CaptureKeys.arrows[code] else { return }
      let step: CGFloat = NSEvent.modifierFlags.contains(.shift) ? 10 : 1
      selector.nudge(dx: way.x * step, dy: way.y * step)
      refresh()
    }
  }

  private func moved(_ point: CGPoint, on display: UInt32) {
    guard completion != nil else { return }
    // The windows behind the bar are not what the pointer is on.
    if onBar(point, display) { return }
    selector.moved(point, on: display)
    refresh()
  }

  private func mouse(_ kind: AnnotateMouse, _ point: CGPoint, on display: UInt32) {
    guard completion != nil else { return }
    switch kind {
    case .down:
      selector.down(point, on: display)
    case .dragged:
      selector.dragged(point)
    case .up:
      if let selection = selector.up(point) {
        finish(selection)
        return
      }
    }
    refresh()
  }

  private func refresh() {
    for item in shown {
      item.view.mode = selector.mode
      item.view.scene = selector.scene(on: item.id)
    }
    placeBar()
    if selector.press == nil { camera?.place(in: cameraRegion()) }
  }
}

// MARK: Countdown

final class CaptureCountdownView: NSView {
  var number = 3 {
    didSet { if number != oldValue { needsDisplay = true } }
  }

  override var isOpaque: Bool { false }

  override func draw(_ dirtyRect: NSRect) {
    NSColor(white: 0.08, alpha: 0.88).setFill()
    NSBezierPath(roundedRect: bounds, xRadius: 28, yRadius: 28).fill()
    let attributes: [NSAttributedString.Key: Any] = [
      .font: NSFont.monospacedDigitSystemFont(ofSize: 64, weight: .semibold),
      .foregroundColor: NSColor.white,
    ]
    let text = "\(number)" as NSString
    let size = text.size(withAttributes: attributes)
    text.draw(
      at: NSPoint(x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2),
      withAttributes: attributes)
  }
}

/// 3, 2, 1 in the middle of the recorded display; Escape cancels.
final class CaptureCountdown {
  static let size = CGSize(width: 140, height: 140)

  private let panel: CaptureKeyPanel
  private let view: CaptureCountdownView
  private var remaining: Int
  private var timer: Timer?
  private var monitors: [Any] = []
  private var completion: ((Bool) -> Void)?

  /// `completion` gets true when the count ran out, false when cancelled.
  init(screen: AnnotateScreen, seconds: Int, completion: @escaping (Bool) -> Void) {
    let size = CaptureCountdown.size
    let frame = CGRect(
      x: (screen.frame.midX - size.width / 2).rounded(),
      y: (screen.frame.midY - size.height / 2).rounded(), width: size.width,
      height: size.height)
    panel = CaptureKeyPanel(frame: frame, level: CaptureLevels.countdown)
    view = CaptureCountdownView(frame: NSRect(origin: .zero, size: size))
    remaining = max(seconds, 1)
    self.completion = completion
    view.number = remaining
    panel.contentView = view
    panel.ignoresMouseEvents = true
  }

  func start() {
    panel.onKey = { [weak self] key in
      if key == CaptureKeys.escape { self?.finish(false) }
    }
    let onEscape: (NSEvent) -> Void = { [weak self] event in
      if event.keyCode == CaptureKeys.escape { self?.finish(false) }
    }
    if let monitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown, handler: onEscape) {
      monitors.append(monitor)
    }
    let local = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
      guard event.keyCode == CaptureKeys.escape, let self else { return event }
      self.finish(false)
      return nil
    }
    if let local { monitors.append(local) }
    panel.orderFrontRegardless()
    panel.makeKey()
    let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in self?.tick() }
    RunLoop.main.add(timer, forMode: .common)
    self.timer = timer
  }

  /// Closes the panel and answers once.
  func finish(_ ranOut: Bool) {
    guard let completion else { return }
    self.completion = nil
    timer?.invalidate()
    timer = nil
    for monitor in monitors { NSEvent.removeMonitor(monitor) }
    monitors.removeAll()
    panel.onKey = nil
    panel.orderOut(nil)
    panel.close()
    completion(ranOut)
  }

  private func tick() {
    remaining -= 1
    if remaining <= 0 {
      finish(true)
    } else {
      view.number = remaining
    }
  }
}

// MARK: Outline

final class CaptureOutlineView: NSView {
  override var isOpaque: Bool { false }

  override func draw(_ dirtyRect: NSRect) {
    let red = NSColor(
      srgbRed: AnnotateInkLook.red.r, green: AnnotateInkLook.red.g,
      blue: AnnotateInkLook.red.b, alpha: 1)
    red.setStroke()
    let ring = CaptureLook.outline
    let path = NSBezierPath(rect: bounds.insetBy(dx: ring / 2, dy: ring / 2))
    path.lineWidth = ring
    path.stroke()
  }
}

/// The ring just outside what records; the pointer passes through it.
final class CaptureOutlinePanel: AnnotatePanel {
  init(region: CGRect, on screen: AnnotateScreen) {
    let frame = CaptureGeometry.outlineFrame(region, on: screen)
    super.init(frame: frame, level: CaptureLevels.outline)
    ignoresMouseEvents = true
    contentView = CaptureOutlineView(frame: NSRect(origin: .zero, size: frame.size))
  }
}
