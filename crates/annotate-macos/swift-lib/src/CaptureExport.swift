// The video editor's export: the parts of the movie that stay, one after
// the other, each frame drawn over its background with its zoom, its clicks
// and shortcuts and the camera, and its sounds at their volumes, into a new
// MP4. The arithmetic is `CaptureEditModel`'s. One export at a time; it
// blocks a worker thread while `progress` and `cancel` answer from any.

import AVFoundation
import AppKit
import CoreImage
import CoreImage.CIFilterBuiltins
import CoreText
import Foundation

final class CaptureExport {
  static let shared = CaptureExport()

  private enum State {
    case idle
    /// Preparing: there is no session to stop yet.
    case starting(cancelled: Bool)
    case running(AVAssetExportSession)
  }

  private let state = AnnotateLocked<State>(.idle)
  private let starting = NSLock()

  /// 0 to 1; nil when nothing is being exported.
  var progress: Double? {
    switch state.get() {
    case .idle: return nil
    case .starting: return 0
    case .running(let session): return Double(session.progress)
    }
  }

  func cancel() {
    starting.lock()
    defer { starting.unlock() }
    switch state.get() {
    case .idle: break
    case .starting: state.set(.starting(cancelled: true))
    case .running(let session): session.cancelExport()
    }
  }

  private func claim() -> Bool {
    starting.lock()
    defer { starting.unlock() }
    guard case .idle = state.get() else { return false }
    state.set(.starting(cancelled: false))
    return true
  }

  /// False when `cancel` came while preparing.
  private func launch(_ session: AVAssetExportSession, _ done: @escaping () -> Void) -> Bool {
    starting.lock()
    defer { starting.unlock() }
    if case .starting(cancelled: true) = state.get() { return false }
    session.exportAsynchronously(completionHandler: done)
    state.set(.running(session))
    return true
  }

  /// Off the main thread, for as long as it takes.
  func run(_ request: CaptureExportRequest) -> Result<CaptureExportReply, AnnotateFailure> {
    if let problem = request.problem() { return .failure(problem) }
    guard FileManager.default.fileExists(atPath: request.video) else {
      return .failure(AnnotateFailure(.invalidArgument, "\(request.video) does not exist"))
    }
    guard claim() else {
      return .failure(AnnotateFailure(.busy, "another export is under way"))
    }
    defer { state.set(.idle) }
    let out = URL(fileURLWithPath: request.outPath)
    if let failure = CaptureMedia.createParent(of: out) { return .failure(failure) }

    let prepared: Prepared
    switch Self.prepare(request) {
    case .failure(let failure): return .failure(failure)
    case .success(let value): prepared = value
    }
    let preset =
      request.hevc == true
      ? AVAssetExportPresetHEVCHighestQuality : AVAssetExportPresetHighestQuality
    guard let session = AVAssetExportSession(asset: prepared.movie, presetName: preset) else {
      return .failure(AnnotateFailure(.recording, "no exporter for this movie"))
    }
    try? FileManager.default.removeItem(at: out)
    session.outputURL = out
    session.outputFileType = .mp4
    session.videoComposition = prepared.picture
    session.audioMix = prepared.sound
    session.shouldOptimizeForNetworkUse = true
    let done = DispatchSemaphore(value: 0)
    guard launch(session, { done.signal() }) else {
      return .failure(AnnotateFailure(.cancelled, "the export was cancelled"))
    }
    done.wait()
    guard session.status == .completed else {
      try? FileManager.default.removeItem(at: out)
      if session.status == .cancelled {
        return .failure(AnnotateFailure(.cancelled, "the export was cancelled"))
      }
      let why = session.error.map { "\($0)" } ?? "no reason given"
      return .failure(AnnotateFailure(.recording, "could not export the movie: \(why)"))
    }
    return .success(
      CaptureExportReply(
        path: out.path, widthPx: Int(prepared.picture.renderSize.width),
        heightPx: Int(prepared.picture.renderSize.height),
        durationMs: Int((prepared.movie.duration.seconds * 1000).rounded())))
  }

  // MARK: Movie

  private struct Prepared {
    var movie: AVMutableComposition
    var picture: AVMutableVideoComposition
    var sound: AVAudioMix
  }

  private struct Source {
    /// Tracks only point back to it.
    var asset: AVURLAsset
    var video: AVAssetTrack
    var size: CGSize
    var duration: Double
  }

  /// Waits for what `body` reads of an asset.
  private static func wait<T>(_ body: @escaping () async -> T?) -> T? {
    let loaded = AnnotateLocked<T?>(nil)
    let done = DispatchSemaphore(value: 0)
    Task.detached {
      loaded.set(await body())
      done.signal()
    }
    guard done.wait(timeout: .now() + CaptureMedia.loadTimeout) == .success else { return nil }
    return loaded.get()
  }

  private static func load(_ path: String) -> Source? {
    let asset = AVURLAsset(url: URL(fileURLWithPath: path))
    return wait { () async -> Source? in
      guard let video = try? await asset.loadTracks(withMediaType: .video).first,
        let size = try? await video.load(.naturalSize),
        let range = try? await video.load(.timeRange), range.end.seconds.isFinite
      else { return nil }
      return Source(asset: asset, video: video, size: size, duration: range.end.seconds)
    }
  }

  static func tracks(_ asset: AVURLAsset, _ type: AVMediaType) -> [AVAssetTrack] {
    wait { () async -> [AVAssetTrack]? in try? await asset.loadTracks(withMediaType: type) } ?? []
  }

  private static func prepare(_ request: CaptureExportRequest) -> Result<Prepared, AnnotateFailure>
  {
    guard let source = load(request.picturePath) else {
      return .failure(AnnotateFailure(.extract, "could not read \(request.picturePath)"))
    }
    let clips = CaptureEdit.kept(request.clips, duration: source.duration * 1000)
    guard !clips.isEmpty else {
      return .failure(AnnotateFailure(.invalidArgument, "nothing of the movie is left"))
    }
    let movie = AVMutableComposition()
    guard
      let video = movie.addMutableTrack(
        withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid)
    else {
      return .failure(AnnotateFailure(.internal, "could not lay out the movie"))
    }
    // Kept until the movie is laid out: a track doesn't keep its asset.
    let heard = request.sounds.map { sound in
      (asset: AVURLAsset(url: URL(fileURLWithPath: sound.path)), gain: sound.gain)
    }
    let mix = AVMutableAudioMix()
    var audio: [(from: AVAssetTrack, to: AVMutableCompositionTrack)] = []
    for (asset, gain) in heard {
      for track in tracks(asset, .audio) {
        guard
          let made = movie.addMutableTrack(
            withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
        else { continue }
        let volume = AVMutableAudioMixInputParameters(track: made)
        volume.setVolume(gain, at: .zero)
        mix.inputParameters.append(volume)
        audio.append((from: track, to: made))
      }
    }
    var at = CMTime.zero
    for clip in clips {
      let start = CMTime(seconds: clip.startMs / 1000, preferredTimescale: 60_000)
      let end = CMTime(seconds: clip.endMs / 1000, preferredTimescale: 60_000)
      let range = CMTimeRange(start: start, end: end)
      do {
        try video.insertTimeRange(range, of: source.video, at: at)
      } catch {
        return .failure(AnnotateFailure(.recording, "could not cut the movie: \(error)"))
      }
      // The sound can end a little before the picture.
      for (from, to) in audio { try? to.insertTimeRange(range, of: from, at: at) }
      at = at + range.duration
    }

    // Encoders need even sides.
    let output = CGSize(width: request.width & ~1, height: request.height & ~1)
    let artist = CaptureArtist(
      video: source.size, output: output, backdrop: request.backdrop, zooms: request.zooms,
      clips: clips,
      marks: CaptureArtistMarks(
        clicks: request.clicks ?? [], keys: request.keys ?? [],
        camera: request.cameraPath.flatMap { CaptureCameraReader($0) },
        moves: request.cameraMoves ?? [], place: request.camera))
    let picture = AVMutableVideoComposition(
      asset: movie,
      applyingCIFiltersWithHandler: { frame in
        let ms = frame.compositionTime.seconds * 1000
        frame.finish(with: artist.draw(frame.sourceImage, at: ms), context: artist.context)
      })
    picture.renderSize = output
    picture.frameDuration = CMTime(value: 1, timescale: CMTimeScale(min(max(request.fps, 1), 120)))
    picture.colorPrimaries = AVVideoColorPrimaries_ITU_R_709_2
    picture.colorTransferFunction = AVVideoTransferFunction_ITU_R_709_2
    picture.colorYCbCrMatrix = AVVideoYCbCrMatrix_ITU_R_709_2
    return .success(Prepared(movie: movie, picture: picture, sound: mix))
  }
}

/// The camera's pictures in the order the export asks for them, more or
/// less: frames are drawn a few at a time, so the last ones stay at hand.
final class CaptureCameraReader {
  private static let kept = 12
  /// Further ahead than this, starting again there is quicker.
  private static let jump: Double = 5

  private let asset: AVURLAsset
  private let track: AVAssetTrack
  private let lock = NSLock()
  private var reader: AVAssetReader?
  private var output: AVAssetReaderTrackOutput?
  private var from: Double = 0
  private var frames: [(at: Double, pixels: CVPixelBuffer)] = []

  init?(_ path: String) {
    asset = AVURLAsset(url: URL(fileURLWithPath: path))
    guard let track = CaptureExport.tracks(asset, .video).first else { return nil }
    self.track = track
  }

  /// The picture that shows at `seconds` of the recording.
  func picture(at seconds: Double) -> CVPixelBuffer? {
    lock.lock()
    defer { lock.unlock() }
    if reader == nil || seconds < from || seconds > (frames.last?.at ?? from) + Self.jump {
      open(at: max(seconds - 0.5, 0))
    }
    while (frames.last?.at ?? -1) <= seconds, let next = read() {
      frames.append(next)
      let past = frames.lastIndex { $0.at <= seconds } ?? 0
      if past > Self.kept { frames.removeFirst(past - Self.kept) }
    }
    return (frames.last { $0.at <= seconds } ?? frames.first)?.pixels
  }

  private func open(at seconds: Double) {
    reader?.cancelReading()
    frames = []
    from = seconds
    output = nil
    reader = try? AVAssetReader(asset: asset)
    guard let reader else { return }
    let output = AVAssetReaderTrackOutput(
      track: track,
      outputSettings: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
      ])
    output.alwaysCopiesSampleData = false
    guard reader.canAdd(output) else { return }
    reader.add(output)
    reader.timeRange = CMTimeRange(
      start: CMTime(seconds: seconds, preferredTimescale: 60_000), duration: .positiveInfinity)
    if reader.startReading() { self.output = output }
  }

  private func read() -> (at: Double, pixels: CVPixelBuffer)? {
    guard reader?.status == .reading, let output else { return nil }
    while let sample = output.copyNextSampleBuffer() {
      let at = CMSampleBufferGetPresentationTimeStamp(sample).seconds
      if let pixels = CMSampleBufferGetImageBuffer(sample), at.isFinite { return (at, pixels) }
    }
    return nil
  }
}

/// What is drawn over the recording's picture.
struct CaptureArtistMarks {
  var clicks: [CaptureClick]
  var keys: [CaptureKeyPress]
  var camera: CaptureCameraReader?
  var moves: [CaptureCameraMove]
  var place: CaptureCameraPlace?
}

/// Draws one edited frame. The background and the picture's rounded shape
/// never change, so they are drawn once.
final class CaptureArtist {
  let context = CIContext(options: [.cacheIntermediates: false])
  private let output: CGSize
  private let zooms: [CaptureZoom]
  private let clips: [CaptureClip]
  private let marks: CaptureArtistMarks
  /// The captions drawn so far: each shows for many frames.
  private let captions = AnnotateLocked<[String: CIImage]>([:])
  /// Where the picture goes, from the bottom-left corner.
  private let frame: CGRect
  private let behind: CIImage
  private let shape: CIImage?

  init(
    video: CGSize, output: CGSize, backdrop: CaptureBackdrop, zooms: [CaptureZoom],
    clips: [CaptureClip], marks: CaptureArtistMarks
  ) {
    self.output = output
    self.marks = marks
    self.zooms = zooms
    self.clips = clips
    let plain = backdrop.isNone
    let top = CaptureEdit.frame(
      video: video, output: output, padding: plain ? 0 : backdrop.padding)
    let frame = CGRect(
      x: top.minX, y: output.height - top.maxY, width: top.width, height: top.height)
    self.frame = frame
    let black = CIImage(color: .black).cropped(to: CGRect(origin: .zero, size: output))
    let radius = plain ? 0 : CGFloat(min(max(backdrop.radius, 0), 0.5)) * min(top.width, top.height)
    behind =
      plain
      ? black
      : Self.backdrop(backdrop, output: output, frame: frame, radius: radius)
        .map { CIImage(cgImage: $0) } ?? black
    shape =
      radius < 0.5
      ? nil
      : Self.bitmap(output) { context in
        context.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
        context.addPath(
          CGPath(roundedRect: frame, cornerWidth: radius, cornerHeight: radius, transform: nil))
        context.fillPath()
      }.map { CIImage(cgImage: $0) }
  }

  func draw(_ source: CIImage, at ms: Double) -> CIImage {
    let size = source.extent.size
    let own = CaptureEdit.source(clips, at: ms)
    let view = CaptureEdit.viewport(zooms, at: own)
    let scale = frame.width / (view.width * size.width)
    let lift = frame.height / (view.height * size.height)
    let corner = CGPoint(
      x: source.extent.minX + view.minX * size.width,
      y: source.extent.minY + (1 - view.maxY) * size.height)
    let screen =
      source.clampedToExtent()
      .transformed(
        by: CGAffineTransform(translationX: -corner.x, y: -corner.y)
          .concatenating(CGAffineTransform(scaleX: scale, y: lift))
          .concatenating(CGAffineTransform(translationX: frame.minX, y: frame.minY)),
        highQualityDownsample: scale < 1
      )
      .cropped(to: frame)
    let placed = drawMarks(over: screen, view, at: own)
    guard let shape else {
      return placed.composited(over: behind).cropped(to: CGRect(origin: .zero, size: output))
    }
    let blend = CIFilter.blendWithAlphaMask()
    blend.inputImage = placed
    blend.backgroundImage = behind
    blend.maskImage = shape
    return (blend.outputImage ?? placed).cropped(to: CGRect(origin: .zero, size: output))
  }

  /// The clicks follow the zoom; the camera and the caption stay where they
  /// are on the picture.
  private func drawMarks(over screen: CIImage, _ view: CGRect, at ms: Double) -> CIImage {
    var picture = screen
    let side = min(frame.width, frame.height)
    for (click, progress) in CaptureMarks.clicks(marks.clicks, at: ms) {
      guard let ring = self.ring(progress, side) else { continue }
      let x = frame.minX + (CGFloat(click.x) - view.minX) / view.width * frame.width
      let y = frame.maxY - (CGFloat(click.y) - view.minY) / view.height * frame.height
      picture =
        ring
        .transformed(
          by: CGAffineTransform(
            translationX: x - ring.extent.width / 2, y: y - ring.extent.height / 2)
        )
        .composited(over: picture)
    }
    if let camera = marks.camera?.picture(at: ms / 1000),
      let place = CaptureMarks.camera(marks.moves, fixed: marks.place, at: ms)
    {
      picture =
        CaptureCameraPicture.draw(
          CIImage(cvPixelBuffer: camera), rect: place.rect, radius: CGFloat(place.radius),
          over: picture, in: frame) ?? picture
    }
    if let shown = CaptureMarks.keys(marks.keys, at: ms),
      let caption = self.caption(shown.keys.joined(separator: " "), side)
    {
      let y = frame.minY + CGFloat(CaptureMarks.keysBelow) * side
      picture =
        caption
        .transformed(
          by: CGAffineTransform(translationX: frame.midX - caption.extent.width / 2, y: y)
        )
        .applyingFilter(
          "CIColorMatrix",
          parameters: ["inputAVector": CIVector(x: 0, y: 0, z: 0, w: CGFloat(shown.alpha))]
        )
        .composited(over: picture)
    }
    return picture.cropped(to: frame)
  }

  /// A white ring with a dark edge, to show on any colour.
  private func ring(_ progress: Double, _ side: CGFloat) -> CIImage? {
    let radius = CGFloat(CaptureMarks.clickRadius(progress)) * side
    let line = max(CGFloat(CaptureMarks.clickLine) * side, 1)
    let box = (2 * (radius + 2 * line)).rounded(.up)
    let alpha = CaptureMarks.clickAlpha * (1 - progress)
    return Self.bitmap(CGSize(width: box, height: box)) { context in
      let circle = CGRect(
        x: box / 2 - radius, y: box / 2 - radius, width: 2 * radius, height: 2 * radius)
      context.setStrokeColor(CGColor(gray: 0, alpha: alpha * CaptureMarks.clickEdge))
      context.setLineWidth(2 * line)
      context.strokeEllipse(in: circle)
      context.setStrokeColor(CGColor(gray: 1, alpha: alpha))
      context.setLineWidth(line)
      context.strokeEllipse(in: circle)
    }.map { CIImage(cgImage: $0) }
  }

  private func caption(_ text: String, _ side: CGFloat) -> CIImage? {
    if let made = captions.get()[text] { return made }
    let size = CGFloat(CaptureMarks.keysSize) * side
    guard let font = CTFontCreateUIFontForLanguage(.system, size, nil) else { return nil }
    let attributes: [NSAttributedString.Key: Any] = [
      NSAttributedString.Key(kCTFontAttributeName as String): font,
      NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(
        gray: 1, alpha: 1),
    ]
    let line = CTLineCreateWithAttributedString(
      NSAttributedString(string: text, attributes: attributes) as CFAttributedString)
    let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
    let padding = CGFloat(CaptureMarks.keysPadding) * size
    let box = CGSize(
      width: (width + 2 * padding).rounded(.up), height: (size + 2 * padding).rounded(.up))
    let radius = CGFloat(CaptureMarks.keysRadius) * size
    let drawn = Self.bitmap(box) { context in
      context.setFillColor(CGColor(gray: 0, alpha: CaptureMarks.keysAlpha))
      context.addPath(
        CGPath(
          roundedRect: CGRect(origin: .zero, size: box), cornerWidth: radius, cornerHeight: radius,
          transform: nil))
      context.fillPath()
      context.textPosition = CGPoint(
        x: padding, y: (box.height - CTFontGetCapHeight(font)) / 2)
      CTLineDraw(line, context)
    }
    guard let drawn else { return nil }
    let image = CIImage(cgImage: drawn)
    captions.update { $0[text] = image }
    return image
  }

  private static func bitmap(_ size: CGSize, _ draw: (CGContext) -> Void) -> CGImage? {
    guard let space = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(
        data: nil, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8,
        bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    context.interpolationQuality = .high
    draw(context)
    return context.makeImage()
  }

  /// The colours or the picture, with the frame's shadow on it.
  private static func backdrop(
    _ backdrop: CaptureBackdrop, output: CGSize, frame: CGRect, radius: CGFloat
  ) -> CGImage? {
    bitmap(output) { context in
      let whole = CGRect(origin: .zero, size: output)
      context.setFillColor(red: 0, green: 0, blue: 0, alpha: 1)
      context.fill(whole)
      if let path = backdrop.image, let image = picture(path, longEdge: 4096) {
        let size = CGSize(width: image.width, height: image.height)
        let fill = max(output.width / size.width, output.height / size.height)
        let drawn = CGSize(width: size.width * fill, height: size.height * fill)
        context.draw(
          image,
          in: CGRect(
            x: (output.width - drawn.width) / 2, y: (output.height - drawn.height) / 2,
            width: drawn.width, height: drawn.height))
      } else {
        paint(backdrop, on: context, whole)
      }
      let shadow = min(max(backdrop.shadow, 0), 1)
      if shadow > 0 {
        let side = min(output.width, output.height)
        context.setShadow(
          offset: CGSize(width: 0, height: -side * CaptureEdit.shadowDrop),
          blur: side * CaptureEdit.shadowBlur,
          color: CGColor(srgbRed: 0, green: 0, blue: 0, alpha: shadow * CaptureEdit.shadowAlpha))
        context.setFillColor(red: 0, green: 0, blue: 0, alpha: 1)
        context.addPath(
          CGPath(roundedRect: frame, cornerWidth: radius, cornerHeight: radius, transform: nil))
        context.fillPath()
      }
    }
  }

  private static func picture(_ path: String, longEdge: Int) -> CGImage? {
    CaptureMedia.pictureThumbnail(URL(fileURLWithPath: path), longEdge: longEdge)
  }

  private static func paint(_ backdrop: CaptureBackdrop, on context: CGContext, _ whole: CGRect) {
    let colors = backdrop.colors.map { hex -> CGColor in
      let (r, g, b) = CaptureEdit.color(hex)
      return CGColor(srgbRed: r, green: g, blue: b, alpha: 1)
    }
    guard colors.count > 1,
      let gradient = CGGradient(
        colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors as CFArray,
        locations: nil)
    else {
      if let only = colors.first {
        context.setFillColor(only)
        context.fill(whole)
      }
      return
    }
    let (from, to) = CaptureEdit.gradient(angle: backdrop.angle, size: whole.size)
    context.drawLinearGradient(
      gradient, start: CGPoint(x: from.x, y: whole.height - from.y),
      end: CGPoint(x: to.x, y: whole.height - to.y),
      options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
  }
}
