// One screenshot or recording at a time: the lifecycle machine, the
// selector, the countdown, the recorder with its outline and capsule, and
// what the host reads back. As in `AnnotateSession`, the machine and the
// windows live on the main thread; the host's calls come from its worker
// threads, hop to the main thread only for short steps, and wait for the
// user and ScreenCaptureKit where they are. Events and the status sit
// behind a lock, so polling never waits on the main thread.

import AppKit
import Carbon.HIToolbox
import Foundation
import ScreenCaptureKit

enum CaptureTimeouts {
  /// How long a selector may stay up.
  static let selection: Double = 15 * 60
  static let screenshot: Double = 10
}

/// What the start of a capture read on the main thread, before any of
/// its windows showed.
private struct CaptureBegin {
  var screens: [AnnotateScreen]
  var pointer: AnnotateScreen
  var front: AnnotateFrontApp
  /// Front to back, at the normal level.
  var windows: [CaptureWindow]
}

/// What the selector chose, as the recorder and the reply need it.
private struct CaptureTarget {
  var screen: AnnotateScreen
  /// The display's points from its top-left corner.
  var region: CGRect
  var kind: CaptureMode
  var window: CaptureWindow?
}

/// A recording's windows and recorder, from its start to its finish. Main
/// thread.
private final class CaptureRecording {
  let target: CaptureTarget
  let url: URL
  let size: (width: Int, height: Int)
  /// Around an area or a display; a recorded window moves, so it has none.
  let outline: CaptureOutlinePanel?
  let panel: CaptureControlsPanel
  var camera: CaptureCamera?
  var recorder: CaptureRecorder?
  var warnings: [String] = []
  var clicks: [CaptureClick] = []
  var keys: [CaptureKeyPress] = []
  /// The shortcuts used are kept.
  var keepsKeys = false
  var drawing: CaptureDrawing?
  var monitors: [Any] = []
  var muted = false
  /// What records now, in AppKit's global points: a window's moves.
  var region: CGRect
  /// This app's own windows the filter shows.
  var ownWindows: Set<UInt32> = []
  var activity: NSObjectProtocol?

  init(
    target: CaptureTarget, url: URL, size: (width: Int, height: Int), labels: CaptureLabels,
    microphone: Bool, camera: CaptureCamera?
  ) {
    self.target = target
    self.url = url
    self.size = size
    self.camera = camera
    region = CaptureGeometry.global(target.region, on: target.screen)
    outline =
      target.window == nil ? CaptureOutlinePanel(region: target.region, on: target.screen) : nil
    panel = CaptureControlsPanel(
      screen: target.screen, labels: labels.bar ?? CaptureBarLabels(), words: labels.capsule,
      microphone: microphone)
  }
}

/// What the selector answered, with the bar's switches.
private struct CaptureChoice {
  var selection: CaptureSelection
  var options: CaptureOptions
  var what: CaptureWhat
  var switched: CaptureWhat?
  var camera: CaptureCamera?
}

/// A recording being finished, or finished and not yet claimed.
private final class CaptureFinish {
  let url: URL
  private let group = DispatchGroup()
  private let outcome = AnnotateLocked<Result<CaptureRecordResult, AnnotateFailure>?>(nil)

  init(url: URL) {
    self.url = url
    group.enter()
  }

  var isDone: Bool { outcome.get() != nil }

  func complete(_ result: Result<CaptureRecordResult, AnnotateFailure>) {
    let first = outcome.update { value -> Bool in
      guard value == nil else { return false }
      value = result
      return true
    }
    if first { group.leave() }
  }

  func wait(_ seconds: Double) -> Result<CaptureRecordResult, AnnotateFailure> {
    _ = group.wait(timeout: .now() + seconds)
    return outcome.get()
      ?? .failure(AnnotateFailure(.timeout, "the recording did not finish in time"))
  }
}

/// What a finishing recording hands its worker.
private struct CaptureFinishing {
  var recording: CaptureRecording
  var recorder: CaptureRecorder
  var durationMs: Int
  var endedBy: String
}

final class CaptureSession {
  /// Enough for any recording; past it no more are kept.
  private static let maxKeys = 1000
  static let shared = CaptureSession()

  private struct Mailbox {
    var events: [CaptureEvent] = []
    var phase = CapturePhase.idle
    /// The recording's start on the host clock, in seconds.
    var startedAt: Double?
  }

  private enum FinishStep {
    case run(CaptureFinishing, CaptureFinish)
    case wait(CaptureFinish)
    /// Nothing to finish or wait for.
    case idle
  }

  private let mailbox = AnnotateLocked(Mailbox())
  private let pending = AnnotateLocked<CaptureFinish?>(nil)

  // Main thread only.
  private var machine = CaptureMachine()
  private var selector: CaptureSelectorController?
  private var countdown: CaptureCountdown?
  private var recording: CaptureRecording?
  private var timer: Timer?
  /// The stream failed after it started but before the recording began.
  private var failedEarly = false

  // MARK: Any thread

  func status() -> CaptureStatus {
    let box = mailbox.get()
    var elapsed = 0
    if let startedAt = box.startedAt, box.phase == .recording || box.phase == .finishing {
      elapsed = max(0, Int(((Self.now() - startedAt) * 1000).rounded(.down)))
    }
    return CaptureStatus(phase: box.phase, elapsedMs: elapsed)
  }

  func drainEvents() -> [CaptureEvent] {
    mailbox.update { mailbox in
      defer { mailbox.events.removeAll() }
      return mailbox.events
    }
  }

  /// For the cards, from the main thread.
  func post(_ event: CaptureEvent) {
    mailbox.update { $0.events.append(event) }
  }

  private static func now() -> Double {
    AnnotateHostClock.timebase.seconds(AnnotateHostClock.now())
  }

  // MARK: Main thread

  /// No selector, countdown or recording; Annotate checks this before it
  /// records.
  var isIdle: Bool { machine.isIdle }

  // MARK: Screenshots (worker)

  func screenshot(_ request: CaptureScreenshotRequest) -> Result<
    CaptureOutcome<CaptureShot>, AnnotateFailure
  > {
    if let problem = request.problem() { return .failure(problem) }
    let begin: CaptureBegin
    switch annotateOnMain({ reserve(.screenshot, maxDuration: 0) }) {
    case .success(let value): begin = value
    case .failure(let failure): return .failure(failure)
    }
    defer { annotateOnMain { release() } }

    let content: SCShareableContent
    switch AnnotateSession.shareableContent() {
    case .success(let value): content = value
    case .failure(let failure): return .failure(failure)
    }
    let frozen = request.mode == .fullscreen ? [begin.pointer] : begin.screens
    let images: [UInt32: CGImage]
    switch freeze(frozen, content, cursor: request.cursor) {
    case .success(let value): images = value
    case .failure(let failure): return .failure(failure)
    }

    let target: CaptureTarget
    if request.mode == .fullscreen {
      target = CaptureTarget(
        screen: begin.pointer, region: CGRect(origin: .zero, size: begin.pointer.frame.size),
        kind: .fullscreen, window: nil)
    } else {
      let shown = begin.screens.filter { images[$0.id] != nil }
      let mode: CaptureSelectMode = request.mode == .window ? .window : .area
      let selected = select(
        .screenshot, mode: mode, screens: shown, images: images, windows: begin.windows,
        hints: request.hints, adjusts: request.adjust ?? false,
        bar: request.bar == true ? request.labels?.bar ?? CaptureBarLabels() : nil,
        what: .screenshot, options: CaptureOptions())
      switch selected {
      case .failure(let failure):
        return .failure(failure)
      case .success(let choice):
        if let next = choice.switched { return .success(.switched(next)) }
        guard let chosen = Self.target(choice.selection, screens: shown) else {
          return .success(.cancelled)
        }
        target = chosen
      }
    }
    // The window alone, whatever covers it; what the screen showed when
    // that fails.
    if let window = target.window, let alone = picture(of: window, request.cursor, target.screen) {
      return write(alone, whole: true, target, request, front: begin.front)
        .map { CaptureOutcome.done($0) }
    }
    guard let image = images[target.screen.id] else {
      return .failure(AnnotateFailure(.noDisplay, "the display was not captured"))
    }
    return write(image, whole: false, target, request, front: begin.front).map {
      CaptureOutcome.done($0)
    }
  }

  /// Every display in `screens` at its own pixels, this app's chrome left
  /// out. Waits up to `CaptureTimeouts.screenshot`.
  private func freeze(
    _ screens: [AnnotateScreen], _ content: SCShareableContent, cursor: Bool
  ) -> Result<[UInt32: CGImage], AnnotateFailure> {
    let images = AnnotateLocked<[UInt32: CGImage]>([:])
    let errors = AnnotateLocked<[Error]>([])
    let group = DispatchGroup()
    let excluded = Self.ownChrome(content, ids: [])
    for screen in screens {
      guard let display = content.displays.first(where: { $0.displayID == screen.id }) else {
        continue
      }
      let filter = SCContentFilter(display: display, excludingWindows: excluded)
      let configuration = SCStreamConfiguration()
      configuration.width = max(Int((screen.frame.width * screen.scale).rounded()), 1)
      configuration.height = max(Int((screen.frame.height * screen.scale).rounded()), 1)
      configuration.showsCursor = cursor
      let id = screen.id
      group.enter()
      SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration) {
        image, error in
        if let image {
          images.update { $0[id] = image }
        } else if let error {
          errors.update { $0.append(error) }
        }
        group.leave()
      }
    }
    _ = group.wait(timeout: .now() + CaptureTimeouts.screenshot)
    let taken = images.get()
    if !taken.isEmpty { return .success(taken) }
    if !CGPreflightScreenCaptureAccess() {
      return .failure(AnnotateFailure(.permission, "Screen Recording is not allowed"))
    }
    if let error = errors.get().first {
      return .failure(AnnotateRecorder.failure(error, "could not capture the screen"))
    }
    return .failure(AnnotateFailure(.timeout, "ScreenCaptureKit did not capture the screen"))
  }

  /// A window by itself, its corners clear and without its shadow.
  private func picture(of window: CaptureWindow, _ cursor: Bool, _ screen: AnnotateScreen)
    -> CGImage?
  {
    guard case .success(let content) = AnnotateSession.shareableContent(),
      let found = content.windows.first(where: { $0.windowID == window.id })
    else { return nil }
    let filter = SCContentFilter(desktopIndependentWindow: found)
    let configuration = SCStreamConfiguration()
    let scale = CGFloat(filter.pointPixelScale)
    configuration.width = max(Int((filter.contentRect.width * scale).rounded()), 1)
    configuration.height = max(Int((filter.contentRect.height * scale).rounded()), 1)
    configuration.showsCursor = cursor
    configuration.ignoreShadowsSingleWindow = true
    configuration.shouldBeOpaque = false
    configuration.captureResolution = .best
    let answer = AnnotateLocked<CGImage?>(nil)
    let done = DispatchSemaphore(value: 0)
    SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration) {
      image, _ in
      answer.set(image)
      done.signal()
    }
    _ = done.wait(timeout: .now() + 3)
    return answer.get()
  }

  /// The crop of the frozen display, or a `whole` picture, written with
  /// its thumbnail.
  private func write(
    _ image: CGImage, whole: Bool, _ target: CaptureTarget, _ request: CaptureScreenshotRequest,
    front: AnnotateFrontApp
  ) -> Result<CaptureShot, AnnotateFailure> {
    let size = target.screen.frame.size
    let crop = CaptureGeometry.cropRect(
      target.region, display: size, imageWidth: image.width, imageHeight: image.height)
    guard let picture = whole ? image : crop.flatMap({ image.cropping(to: $0) }) else {
      return .failure(AnnotateFailure(.internal, "the selection is empty"))
    }
    let scale = Double(target.screen.scale)
    let out = URL(fileURLWithPath: request.outPath)
    if let failure = CaptureMedia.createParent(of: out) { return .failure(failure) }
    guard
      CaptureMedia.writeImage(
        picture, to: out, format: request.imageFormat, quality: request.quality, scale: scale)
    else {
      return .failure(AnnotateFailure(.io, "could not write \(out.path)"))
    }
    var thumbnail: String?
    if let path = request.thumbnailPath {
      let url = URL(fileURLWithPath: path)
      if let failure = CaptureMedia.createParent(of: url) { return .failure(failure) }
      guard let small = CaptureMedia.shrunk(picture, longEdge: request.longEdge),
        AnnotateImages.write(small, to: url, type: AnnotateImages.png)
      else {
        return .failure(AnnotateFailure(.io, "could not write \(url.path)"))
      }
      thumbnail = path
    }
    let app = target.window.map { $0.owner } ?? front.name
    let title = target.window.map { $0.title } ?? front.windowTitle
    return .success(
      CaptureShot(
        path: out.path, thumbnailPath: thumbnail, widthPx: picture.width,
        heightPx: picture.height, scale: scale, kind: target.kind, displayId: target.screen.id,
        rect: CaptureRect(target.region), app: app, windowTitle: title))
  }

  // MARK: Recording (worker)

  func recordStart(_ request: CaptureRecordRequest) -> Result<
    CaptureOutcome<CaptureRecordingStarted>, AnnotateFailure
  > {
    if let problem = request.problem() { return .failure(problem) }
    let url = URL(fileURLWithPath: request.outPath)
    if FileManager.default.fileExists(atPath: url.path) {
      return .failure(AnnotateFailure(.invalidArgument, "\(url.path) already exists"))
    }
    if let failure = CaptureMedia.createParent(of: url) { return .failure(failure) }
    let begin: CaptureBegin
    switch annotateOnMain({ reserve(.recording, maxDuration: request.maxDuration) }) {
    case .success(let value): begin = value
    case .failure(let failure): return .failure(failure)
    }
    var running = false
    var wroteMovie = false
    defer {
      if !running {
        annotateOnMain { abortStart() }
        if wroteMovie {
          for kind in ["mov", "mp4"] {
            let file = url.deletingPathExtension().appendingPathExtension(kind)
            try? FileManager.default.removeItem(at: file)
          }
        }
      }
    }

    let words = request.labels ?? CaptureLabels()
    var options = request.options
    var what = request.what ?? .video
    var camera: CaptureCamera?
    var target: CaptureTarget
    if request.mode == .fullscreen {
      target = CaptureTarget(
        screen: begin.pointer, region: CGRect(origin: .zero, size: begin.pointer.frame.size),
        kind: .fullscreen, window: nil)
      if options.camera, CaptureCamera.allowed() {
        camera = annotateOnMain {
          let made = CaptureCamera(region: begin.pointer.visibleFrame)
          made?.show()
          return made
        }
      }
    } else {
      let selected = select(
        .recording, mode: request.mode == .window ? .window : .area, screens: begin.screens,
        images: [:], windows: begin.windows, hints: request.hints, adjusts: request.bar ?? false,
        bar: request.bar == true ? words.bar ?? CaptureBarLabels() : nil, what: what,
        options: options)
      switch selected {
      case .failure(let failure):
        return .failure(failure)
      case .success(let choice):
        if let next = choice.switched { return .success(.switched(next)) }
        guard let chosen = Self.target(choice.selection, screens: begin.screens) else {
          annotateOnMain { choice.camera?.close() }
          return .success(.cancelled)
        }
        target = chosen
        options = choice.options
        what = choice.what
        camera = choice.camera
      }
    }
    // The camera's bubble goes with whatever fails before the recording
    // owns it.
    var loose = camera
    defer { if let loose { annotateOnMain { loose.close() } } }
    let counting = annotateOnMain { () -> Bool in
      let next = machine.selected()
      flush()
      return next
    }
    guard counting else { return .success(.cancelled) }

    let screen = target.screen
    let content: SCShareableContent
    switch AnnotateSession.shareableContent() {
    case .success(let value): content = value
    case .failure(let failure): return .failure(failure)
    }
    let picked = target.window.flatMap { window in
      content.windows.first { $0.windowID == window.id }
    }
    if target.window != nil, picked == nil { target.window = nil }
    if picked == nil {
      target.region = CaptureGeometry.evenRegion(
        target.region, scale: screen.scale, size: screen.frame.size)
    }
    let filter: SCContentFilter
    var points = target.region.size
    var scale = screen.scale
    if let picked {
      // The window itself: it can move, and others can cover it.
      filter = SCContentFilter(desktopIndependentWindow: picked)
      points = filter.contentRect.size
      scale = CGFloat(filter.pointPixelScale)
    } else {
      guard let made = Self.displayFilter(content, screen) else {
        return .failure(AnnotateFailure(.noDisplay, "the display to record is gone"))
      }
      filter = made
    }
    // Settings' scale and height shrink the movie; it never grows.
    let shrink = CGFloat(request.shrink(height: Int((points.height * scale).rounded())))
    guard
      let size = CaptureGeometry.recordingSize(
        points, scale: scale * shrink,
        nativeWidth: Int((max(screen.frame.width, points.width) * scale).rounded()),
        nativeHeight: Int((max(screen.frame.height, points.height) * scale).rounded()))
    else {
      return .failure(AnnotateFailure(.invalidArgument, "the selection is empty"))
    }
    let source = url.deletingPathExtension().appendingPathExtension("mov")
    let gif = what == .gif
    let shownCamera = camera
    let ready = annotateOnMain { () -> Bool in
      guard machine.phase == .countdown, !machine.cancelRequested else { return false }
      let current = CaptureRecording(
        target: target, url: url, size: size, labels: words,
        microphone: options.microphone && !gif, camera: shownCamera)
      current.ownWindows = Self.ownNormalWindows()
      current.keepsKeys = request.keys == true && !gif
      current.drawing = CaptureDrawing(
        keys: (request.draw ?? []).compactMap { CaptureDrawKey($0) }, on: target.screen,
        region: target.region)
      shownCamera?.place(in: current.region)
      current.outline?.orderFrontRegardless()
      recording = current
      return true
    }
    guard ready else { return .success(.cancelled) }
    loose = nil
    let ink = annotateOnMain { recording?.drawing?.ink }

    let whole = target.region.size == screen.frame.size
    let recorder = CaptureRecorder()
    recorder.onFailure = { _ in
      DispatchQueue.main.async { self.streamFailed() }
    }
    let plan = CaptureRecorderPlan(
      filter: filter, width: size.width, height: size.height,
      sourceRect: picked != nil || whole ? nil : target.region, fps: request.frameRate,
      showsCursor: request.cursor, systemAudio: options.systemAudio && !gif,
      microphone: options.microphone && !gif, hevc: request.hevc, url: source,
      camera: shownCamera.map { camera in { camera.frame() } }, ink: ink,
      parts: gif ? nil : request.partsDir.map { URL(fileURLWithPath: $0, isDirectory: true) })
    if let failure = recorder.start(plan) { return .failure(failure) }
    // The stream runs through the countdown, so nothing is late after it.
    if options.countdown > 0, !runCountdown(options.countdown, on: screen) {
      recorder.discard()
      return .success(.cancelled)
    }
    wroteMovie = true
    if let failure = recorder.begin() {
      recorder.discard()
      return .failure(failure)
    }
    let began = annotateOnMain { () -> Bool in
      guard let current = recording, machine.started(now: Self.now()) else { return false }
      current.recorder = recorder
      startTicking(current)
      flush()
      if failedEarly {
        // The host learns of it from `record_stopped`, as of any failure
        // while recording.
        failedEarly = false
        finishByItself(reason: "stream_error")
      }
      return true
    }
    guard began else {
      // Cancelled while the stream started.
      recorder.discard()
      return .success(.cancelled)
    }
    running = true
    return .success(
      .done(
        CaptureRecordingStarted(
          kind: target.kind, displayId: screen.id, rect: CaptureRect(target.region),
          widthPx: size.width, heightPx: size.height, scale: Double(screen.scale),
          options: request.bar == true ? options : nil, what: what)))
  }

  /// The display without this app's chrome (panels, HUDs, cards), now or
  /// later; its normal windows show like any app's.
  private static func displayFilter(_ content: SCShareableContent, _ screen: AnnotateScreen)
    -> SCContentFilter?
  {
    guard let display = content.displays.first(where: { $0.displayID == screen.id }) else {
      return nil
    }
    let pid = ProcessInfo.processInfo.processIdentifier
    let mine = content.applications.filter { $0.processID == pid }
    let normal = content.windows.filter {
      $0.owningApplication?.processID == pid && $0.windowLayer == 0
    }
    return SCContentFilter(
      display: display, excludingApplications: mine, exceptingWindows: normal)
  }

  private static func ownNormalWindows() -> Set<UInt32> {
    let pid = ProcessInfo.processInfo.processIdentifier
    return Set(CaptureWindowList.read().filter { $0.pid == pid }.map { $0.id })
  }

  func recordStop() -> Result<CaptureRecordResult, AnnotateFailure> {
    let step: FinishStep
    switch annotateOnMain({ beginFinishing(endedBy: "stop") }) {
    case .failure(let failure): return .failure(failure)
    case .success(let value): step = value
    }
    let result: Result<CaptureRecordResult, AnnotateFailure>
    switch step {
    case .run(let finishing, let finish):
      result = runFinish(finishing, finish)
    case .wait(let finish):
      result = finish.wait(CaptureRecorder.finishTimeout * 3)
    case .idle:
      return .failure(AnnotateFailure(.notRecording, "nothing is recording"))
    }
    claim()
    return result
  }

  /// Ends whatever a recording is at and deletes its movie. Nothing to
  /// cancel is fine.
  func recordCancel() -> Result<AnnotateNothing, AnnotateFailure> {
    let step = annotateOnMain { () -> FinishStep in
      switch machine.requestCancel() {
      case .nothing, .finishing:
        if let finish = pending.get() { return .wait(finish) }
        return .idle
      case .selector:
        selector?.finish(.cancelled)
        return .idle
      case .starting:
        // The start's worker sees the flag and cleans up.
        countdown?.finish(false)
        return .idle
      case .recording:
        switch beginFinishing(endedBy: "cancel") {
        case .success(let next): return next
        case .failure: return .idle
        }
      }
    }
    switch step {
    case .idle:
      return .success(AnnotateNothing())
    case .run(let finishing, let started):
      finishing.recorder.discard()
      annotateOnMain {
        started.complete(.failure(AnnotateFailure(.notRecording, "the recording was discarded")))
        machine.reset()
        flush()
      }
    case .wait(let waiting):
      if case .success(let result) = waiting.wait(CaptureRecorder.finishTimeout * 3) {
        try? FileManager.default.removeItem(atPath: result.videoPath)
      }
    }
    claim()
    return .success(AnnotateNothing())
  }

  /// Shows the selector and waits for it on this worker.
  private func select(
    _ purpose: CapturePurpose, mode: CaptureSelectMode, screens: [AnnotateScreen],
    images: [UInt32: CGImage], windows: [CaptureWindow], hints: CaptureHints, adjusts: Bool,
    bar: CaptureBarLabels?, what: CaptureWhat, options: CaptureOptions
  ) -> Result<CaptureChoice, AnnotateFailure> {
    let nothing = CaptureChoice(
      selection: .cancelled, options: options, what: what, switched: nil, camera: nil)
    guard !screens.isEmpty else { return .failure(AnnotateFailure(.noDisplay, "no display")) }
    let answer = AnnotateLocked<CaptureSelection?>(nil)
    let done = DispatchSemaphore(value: 0)
    let shown = annotateOnMain { () -> Bool in
      guard machine.phase == .selecting, !machine.cancelRequested else { return false }
      let displays = screens.map { CaptureDisplay(id: $0.id, bounds: CGDisplayBounds($0.id)) }
      let controller = CaptureSelectorController(
        selector: CaptureSelector(
          purpose: purpose, mode: mode, displays: displays, windows: windows, adjusts: adjusts),
        hints: hints)
      if let bar { controller.useBar(bar, what: what, options: options) }
      selector = controller
      controller.show(screens.map { (screen: $0, image: images[$0.id]) }) { selection in
        answer.set(selection)
        done.signal()
      }
      return true
    }
    guard shown else { return .success(nothing) }
    let timedOut = done.wait(timeout: .now() + CaptureTimeouts.selection) == .timedOut
    let choice = annotateOnMain { () -> CaptureChoice in
      defer { selector = nil }
      guard let selector else { return nothing }
      selector.finish(.cancelled)
      return CaptureChoice(
        selection: answer.get() ?? .cancelled, options: selector.options, what: selector.what,
        switched: selector.switchedTo, camera: selector.takeCamera())
    }
    if timedOut || choice.switched != nil { annotateOnMain { choice.camera?.close() } }
    if timedOut {
      return .failure(AnnotateFailure(.timeout, "nothing was selected in 15 minutes"))
    }
    return .success(choice)
  }

  /// Counts down on this worker; false when cancelled.
  private func runCountdown(_ seconds: Int, on screen: AnnotateScreen) -> Bool {
    let ranOut = AnnotateLocked(false)
    let done = DispatchSemaphore(value: 0)
    let shown = annotateOnMain { () -> Bool in
      guard machine.phase == .countdown, !machine.cancelRequested else { return false }
      let counter = CaptureCountdown(screen: screen, seconds: seconds) { finished in
        ranOut.set(finished)
        done.signal()
      }
      countdown = counter
      counter.start()
      return true
    }
    guard shown else { return false }
    _ = done.wait(timeout: .now() + Double(seconds) + 5)
    return annotateOnMain { () -> Bool in
      countdown?.finish(false)
      countdown = nil
      return ranOut.get() && machine.phase == .countdown && !machine.cancelRequested
    }
  }

  /// Builds the result from the recorder's outcome; marks the session
  /// idle. On the calling worker.
  private func runFinish(_ finishing: CaptureFinishing, _ finish: CaptureFinish) -> Result<
    CaptureRecordResult, AnnotateFailure
  > {
    let outcome = finishing.recorder.stop()
    let current = finishing.recording
    let result: Result<CaptureRecordResult, AnnotateFailure>
    if let failure = outcome.failure {
      result = .failure(failure)
    } else {
      result = .success(
        CaptureRecordResult(
          videoPath: outcome.url.path, durationMs: outcome.durationMs,
          widthPx: current.size.width, heightPx: current.size.height,
          endedBy: finishing.endedBy, warnings: current.warnings + outcome.warnings,
          clicks: current.clicks, parts: outcome.parts.map { $0.rawValue },
          cameraMoves: outcome.cameraMoves, keys: current.keys))
    }
    annotateOnMain {
      finish.complete(result)
      machine.reset()
      if finishing.endedBy == "cap" || finishing.endedBy == "stream_error" {
        machine.stoppedByItself(reason: finishing.endedBy)
      }
      flush()
    }
    return result
  }

  /// The host has the finished recording: nothing pending, and no
  /// `record_stopped` left to tell of it.
  private func claim() {
    pending.set(nil)
    mailbox.update { mailbox in mailbox.events.removeAll { $0.type == .recordStopped } }
  }

  private static func target(
    _ selection: CaptureSelection, screens: [AnnotateScreen]
  ) -> CaptureTarget? {
    func find(_ id: UInt32) -> AnnotateScreen? { screens.first { $0.id == id } }
    switch selection {
    case .cancelled:
      return nil
    case .area(let display, let rect):
      guard let screen = find(display), !rect.isEmpty else { return nil }
      return CaptureTarget(screen: screen, region: rect, kind: .area, window: nil)
    case .window(let display, let rect, let window):
      guard let screen = find(display) else { return nil }
      if rect.isEmpty {
        return CaptureTarget(
          screen: screen, region: CGRect(origin: .zero, size: screen.frame.size),
          kind: .fullscreen, window: nil)
      }
      return CaptureTarget(screen: screen, region: rect, kind: .window, window: window)
    case .display(let display):
      guard let screen = find(display) else { return nil }
      return CaptureTarget(
        screen: screen, region: CGRect(origin: .zero, size: screen.frame.size),
        kind: .fullscreen, window: nil)
    }
  }

  /// This app's chrome (panels, HUDs, cards: anything above the normal
  /// level) and the windows in `ids`; its normal windows are captured like
  /// any app's.
  private static func ownChrome(_ content: SCShareableContent, ids: Set<Int>) -> [SCWindow] {
    let pid = ProcessInfo.processInfo.processIdentifier
    return content.windows.filter { window in
      window.owningApplication?.processID == pid
        && (window.windowLayer != 0 || ids.contains(Int(window.windowID)))
    }
  }

  // MARK: Main thread steps

  private func reserve(_ purpose: CapturePurpose, maxDuration: Double) -> Result<
    CaptureBegin, AnnotateFailure
  > {
    if purpose == .recording, machine.isIdle, pending.get()?.isDone == true {
      // An unclaimed recording that ended by itself; its movie stays.
      claim()
    }
    guard
      machine.reserve(
        purpose, annotateIdle: AnnotateSession.shared.isIdle, maxDuration: maxDuration)
    else {
      let what = machine.isIdle ? "Annotate is recording" : "a capture is \(machine.phase.rawValue)"
      return .failure(AnnotateFailure(.busy, what))
    }
    if purpose == .recording {
      // A stop or discard left from the last recording is not this one's.
      mailbox.update { mailbox in
        mailbox.events.removeAll { $0.type == .recordStop || $0.type == .recordDiscard }
      }
    }
    let screens = NSScreen.screens.compactMap { AnnotateScreen($0) }
    guard let pointer = AnnotateGeometry.screen(under: NSEvent.mouseLocation, in: screens) else {
      machine.reset()
      flush()
      return .failure(AnnotateFailure(.noDisplay, "no display"))
    }
    failedEarly = false
    let begin = CaptureBegin(
      screens: screens, pointer: pointer, front: AnnotateFront.read(),
      windows: CaptureWindowList.read())
    flush()
    return .success(begin)
  }

  /// A screenshot is done: back to idle.
  private func release() {
    selector?.finish(.cancelled)
    selector = nil
    machine.reset()
    flush()
  }

  /// A start that did not reach recording: every window goes.
  private func abortStart() {
    selector?.finish(.cancelled)
    selector = nil
    countdown?.finish(false)
    countdown = nil
    tearDownRecording()
    machine.reset()
    flush()
  }

  private func startTicking(_ current: CaptureRecording) {
    current.panel.controls.onAction = { [weak self] in self?.control($0) }
    current.panel.orderFrontRegardless()
    current.activity = ProcessInfo.processInfo.beginActivity(
      options: [.idleDisplaySleepDisabled, .userInitiated], reason: "Recording the screen")
    let clicked: (NSEvent) -> Void = { [weak self] _ in self?.clicked(NSEvent.mouseLocation) }
    let mouse: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown]
    if let monitor = NSEvent.addGlobalMonitorForEvents(matching: mouse, handler: clicked) {
      current.monitors.append(monitor)
    }
    let local = NSEvent.addLocalMonitorForEvents(matching: mouse) { event in
      // Not the controls' own buttons.
      if !(event.window is AnnotatePanel) { clicked(event) }
      return event
    }
    if let local { current.monitors.append(local) }
    if current.keepsKeys { watchKeys(current) }
    current.drawing?.start { [weak self] in
      guard let self else { return false }
      return self.machine.phase == .recording && !self.machine.isPaused
    }
    let timer = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in self?.tick() }
    RunLoop.main.add(timer, forMode: .common)
    self.timer = timer
    tick()
  }

  /// Keys going down in other apps reach a monitor only with
  /// Accessibility; without it none are kept.
  private func watchKeys(_ current: CaptureRecording) {
    let global = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] event in
      self?.pressed(event)
    }
    if let global { current.monitors.append(global) }
    let local = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
      self?.pressed(event)
      return event
    }
    if let local { current.monitors.append(local) }
  }

  private func beginFinishing(endedBy: String) -> Result<FinishStep, AnnotateFailure> {
    switch machine.phase {
    case .selecting, .countdown:
      return .failure(AnnotateFailure(.busy, "the recording has not started"))
    case .idle, .finishing:
      if let finish = pending.get() { return .success(.wait(finish)) }
      return .failure(AnnotateFailure(.notRecording, "nothing is recording"))
    case .recording:
      guard let finishing = finishing(endedBy: endedBy) else {
        return .failure(AnnotateFailure(.internal, "the recording has no recorder"))
      }
      let finish = CaptureFinish(url: finishing.recording.url)
      pending.set(finish)
      return .success(.run(finishing, finish))
    }
  }

  /// Recording to finishing: the windows go.
  private func finishing(endedBy: String) -> CaptureFinishing? {
    guard let current = recording, let recorder = current.recorder else { return nil }
    let durationMs = machine.elapsedMs(now: Self.now())
    guard machine.finishing() else { return nil }
    tearDownRecording()
    flush()
    return CaptureFinishing(
      recording: current, recorder: recorder, durationMs: durationMs, endedBy: endedBy)
  }

  /// The stream or its output stopped by itself: finish now while
  /// recording, or as soon as the recording begins.
  private func streamFailed() {
    switch machine.phase {
    case .recording: finishByItself(reason: "stream_error")
    case .countdown: failedEarly = true
    case .idle, .selecting, .finishing: break
    }
  }

  /// The cap or a stream failure: finish on a worker; `record_stop`
  /// collects it.
  private func finishByItself(reason: String) {
    guard machine.phase == .recording, let finishing = finishing(endedBy: reason) else { return }
    let finish = CaptureFinish(url: finishing.recording.url)
    pending.set(finish)
    DispatchQueue.global(qos: .userInitiated).async {
      _ = self.runFinish(finishing, finish)
    }
  }

  /// Every window and timer of the recording goes.
  private func tearDownRecording() {
    timer?.invalidate()
    timer = nil
    if let current = recording {
      for monitor in current.monitors { NSEvent.removeMonitor(monitor) }
      current.monitors.removeAll()
      if let activity = current.activity { ProcessInfo.processInfo.endActivity(activity) }
      current.activity = nil
      current.panel.controls.onAction = nil
      current.camera?.close()
      current.camera = nil
      current.drawing?.close()
      current.drawing = nil
      for panel in [current.outline, current.panel].compactMap({ $0 }) {
        panel.orderOut(nil)
        panel.close()
      }
    }
    recording = nil
  }

  /// A click on what records, for the editor's zooms.
  private func clicked(_ mouse: CGPoint) {
    guard let current = recording, machine.phase == .recording, !machine.isPaused,
      current.region.contains(mouse), current.region.width > 0, current.region.height > 0
    else { return }
    current.clicks.append(
      CaptureClick(
        tMs: machine.elapsedMs(now: Self.now()),
        x: Double((mouse.x - current.region.minX) / current.region.width),
        y: Double((current.region.maxY - mouse.y) / current.region.height)))
  }

  /// A key went down: kept only when it is a shortcut, never what is typed.
  private func pressed(_ event: NSEvent) {
    guard let current = recording, machine.phase == .recording, !machine.isPaused,
      current.keys.count < Self.maxKeys,
      let keys = CaptureShortcutKeys.kept(
        keyCode: event.keyCode,
        modifiers: CaptureModifiers(flags: UInt64(event.modifierFlags.rawValue)),
        characters: event.characters(byApplyingModifiers: []), repeated: event.isARepeat,
        secure: IsSecureEventInputEnabled())
    else { return }
    current.keys.append(CaptureKeyPress(tMs: machine.elapsedMs(now: Self.now()), keys: keys))
  }

  private func control(_ control: CaptureControl) {
    guard let current = recording, let recorder = current.recorder else { return }
    let now = Self.now()
    switch control {
    case .stop: machine.capsule(.stop, now: now)
    case .pause:
      if machine.isPaused {
        recorder.resume()
        machine.resume(now: now)
      } else {
        recorder.pause()
        machine.pause(now: now)
      }
    case .mute:
      current.muted.toggle()
      recorder.setMuted(current.muted)
    case .restart: machine.ask(.restart, now: now)
    case .discard: machine.capsule(.discard, now: now)
    case .keep: machine.capsule(.keep, now: now)
    case .confirm:
      guard machine.question == .restart else {
        machine.capsule(.confirmDiscard, now: now)
        break
      }
      if recorder.restart() != nil {
        finishByItself(reason: "stream_error")
        return
      }
      current.clicks.removeAll()
      current.keys.removeAll()
      current.drawing?.clear()
      machine.restarted(now: Self.now())
    }
    showControls(current)
    flush()
  }

  private func showControls(_ current: CaptureRecording) {
    let controls = current.panel.controls
    controls.show(
      CaptureControlsState(
        clock: AnnotateMachine.clock(ms: machine.elapsedMs(now: Self.now())),
        paused: machine.isPaused, muted: current.muted, asking: machine.question))
    controls.level = machine.isPaused ? 0 : current.recorder?.microphoneLevel ?? 0
  }

  private func tick() {
    guard let current = recording, machine.phase == .recording else {
      // Nothing records: no window of a recording may stay.
      if machine.phase != .recording && machine.phase != .countdown { tearDownRecording() }
      return
    }
    if machine.tick(now: Self.now()).contains(.cap) {
      finishByItself(reason: "cap")
      return
    }
    if let window = current.target.window {
      if let frame = CaptureWindowList.frame(of: window.id) {
        current.region = frame
        current.camera?.follow(frame)
        current.drawing?.follow(frame)
      }
    } else {
      showOwnWindows(current)
    }
    showControls(current)
    flush()
  }

  /// A window this app opened since joins the recording, as its others
  /// did; panels stay out.
  private func showOwnWindows(_ current: CaptureRecording) {
    let mine = Self.ownNormalWindows()
    guard !mine.isSubset(of: current.ownWindows), let recorder = current.recorder else { return }
    current.ownWindows.formUnion(mine)
    let screen = current.target.screen
    DispatchQueue.global(qos: .userInitiated).async {
      guard case .success(let content) = AnnotateSession.shareableContent(),
        let filter = Self.displayFilter(content, screen)
      else { return }
      recorder.show(filter)
    }
  }

  /// Publishes the machine's events and phase for the host's polls.
  private func flush() {
    let events = machine.drainEvents()
    let phase = machine.phase
    let startedAt = machine.startedAt
    mailbox.update { mailbox in
      mailbox.events.append(contentsOf: events)
      mailbox.phase = phase
      mailbox.startedAt = startedAt
    }
  }
}

/// Other apps' windows the selector can pick, from the window list.
enum CaptureWindowList {
  static let minSize = CGSize(width: 60, height: 40)

  /// Where a window is now, in AppKit's global points; nil when it is gone.
  static func frame(of id: UInt32) -> CGRect? {
    guard let list = CGWindowListCopyWindowInfo([.optionIncludingWindow], id) as? [[String: Any]],
      let bounds = list.first?[kCGWindowBounds as String] as? NSDictionary,
      let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary)
    else { return nil }
    let top = CGDisplayBounds(CGMainDisplayID()).height
    return CGRect(x: frame.minX, y: top - frame.maxY, width: frame.width, height: frame.height)
  }

  /// Front to back: on screen, the normal level, at least 60 × 40 points.
  /// This app's own normal windows count too; its panels, cards and
  /// selector are never at the normal level. Titles show only with Screen
  /// Recording.
  static func read() -> [CaptureWindow] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    guard let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]]
    else {
      return []
    }
    return list.compactMap { info -> CaptureWindow? in
      guard let pid = (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
        (info[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
        let number = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
        let bounds = info[kCGWindowBounds as String] as? NSDictionary,
        let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary),
        frame.width >= minSize.width, frame.height >= minSize.height
      else {
        return nil
      }
      if let alpha = (info[kCGWindowAlpha as String] as? NSNumber)?.doubleValue, alpha <= 0 {
        return nil
      }
      let title = (info[kCGWindowName as String] as? String)?
        .trimmingCharacters(in: .whitespacesAndNewlines)
      return CaptureWindow(
        id: number, pid: pid, frame: frame, owner: info[kCGWindowOwnerName as String] as? String,
        title: title?.isEmpty == false ? title : nil)
    }
  }
}
