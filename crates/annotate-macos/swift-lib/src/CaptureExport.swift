// The video editor's export: the parts of the movie that stay, one after
// the other, each frame drawn over its background with its zoom, into a new
// MP4. The arithmetic is `CaptureEditModel`'s. One export at a time; it
// blocks a worker thread while `progress` and `cancel` answer from any.

import AVFoundation
import AppKit
import CoreImage
import CoreImage.CIFilterBuiltins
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
  }

  private struct Source {
    var video: AVAssetTrack
    var audio: [AVAssetTrack]
    var size: CGSize
    var duration: Double
  }

  private static func load(_ url: URL) -> Source? {
    let asset = AVURLAsset(url: url)
    let loaded = AnnotateLocked<Source?>(nil)
    let done = DispatchSemaphore(value: 0)
    Task.detached {
      defer { done.signal() }
      guard let video = try? await asset.loadTracks(withMediaType: .video).first,
        let size = try? await video.load(.naturalSize),
        let range = try? await video.load(.timeRange), range.end.seconds.isFinite
      else { return }
      let audio = (try? await asset.loadTracks(withMediaType: .audio)) ?? []
      loaded.set(Source(video: video, audio: audio, size: size, duration: range.end.seconds))
    }
    guard done.wait(timeout: .now() + CaptureMedia.loadTimeout) == .success else { return nil }
    return loaded.get()
  }

  private static func prepare(_ request: CaptureExportRequest) -> Result<Prepared, AnnotateFailure>
  {
    guard let source = load(URL(fileURLWithPath: request.video)) else {
      return .failure(AnnotateFailure(.extract, "could not read \(request.video)"))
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
    let sounds = request.muted == true ? [] : source.audio
    let audio = sounds.compactMap { track in
      movie.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
        .map { (from: track, to: $0) }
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
      clips: clips)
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
    return .success(Prepared(movie: movie, picture: picture))
  }
}

/// Draws one edited frame. The background and the picture's rounded shape
/// never change, so they are drawn once.
final class CaptureArtist {
  let context = CIContext(options: [.cacheIntermediates: false])
  private let output: CGSize
  private let zooms: [CaptureZoom]
  private let clips: [CaptureClip]
  /// Where the picture goes, from the bottom-left corner.
  private let frame: CGRect
  private let behind: CIImage
  private let shape: CIImage?

  init(
    video: CGSize, output: CGSize, backdrop: CaptureBackdrop, zooms: [CaptureZoom],
    clips: [CaptureClip]
  ) {
    self.output = output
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
    let view = CaptureEdit.viewport(zooms, at: CaptureEdit.source(clips, at: ms))
    let scale = frame.width / (view.width * size.width)
    let lift = frame.height / (view.height * size.height)
    let corner = CGPoint(
      x: source.extent.minX + view.minX * size.width,
      y: source.extent.minY + (1 - view.maxY) * size.height)
    let placed =
      source.clampedToExtent()
      .transformed(
        by: CGAffineTransform(translationX: -corner.x, y: -corner.y)
          .concatenating(CGAffineTransform(scaleX: scale, y: lift))
          .concatenating(CGAffineTransform(translationX: frame.minX, y: frame.minY)),
        highQualityDownsample: scale < 1
      )
      .cropped(to: frame)
    guard let shape else {
      return placed.composited(over: behind).cropped(to: CGRect(origin: .zero, size: output))
    }
    let blend = CIFilter.blendWithAlphaMask()
    blend.inputImage = placed
    blend.backgroundImage = behind
    blend.maskImage = shape
    return (blend.outputImage ?? placed).cropped(to: CGRect(origin: .zero, size: output))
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
