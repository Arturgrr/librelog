// The replay's eyes and pen: a low-rate ScreenCaptureKit stream of the
// display under the pointer whose newest picture the host takes as a JPEG,
// and a writer that makes an H.264 MP4 of the JPEGs the host kept. What is
// kept, for how long and what an excluded window drops are the host's
// (`plugins/screen-history`); nothing here touches the disk but the movie.

import AVFoundation
import AppKit
import CoreImage
import CoreMedia
import CoreVideo
import Foundation
import ImageIO
import ScreenCaptureKit

struct ReplayStartRequest: Decodable {
  var fps: Int32
  /// The longest side of the pictures, in pixels.
  var longest: Int
}

struct ReplayExcludeRequest: Decodable {
  /// Bundle ids or names of apps to leave out, in any case.
  var apps: [String]
}

struct ReplayWriteRequest: Decodable {
  struct Picture: Decodable {
    var path: String
    var at_ms: Int64
  }

  var pictures: [Picture]
  var length_ms: Int64
  var out: String
}

final class ScreenReplay: NSObject, SCStreamDelegate, SCStreamOutput {
  static let shared = ScreenReplay()

  private struct State {
    var stream: SCStream?
    var display: SCDisplay?
    var newest: CVPixelBuffer?
    var ended: String?
  }

  private let state = AnnotateLocked(State())
  private let frames = DispatchQueue(label: "librelog.replay.frames")
  private let images = CIContext(options: [.cacheIntermediates: false])

  /// Starts the stream; blocks up to about 20 s. Off the main thread.
  func start(_ request: ReplayStartRequest) -> Result<AnnotateNothing, AnnotateFailure> {
    stop()
    let content: SCShareableContent
    switch AnnotateSession.shareableContent() {
    case .success(let value): content = value
    case .failure(let failure): return .failure(failure)
    }
    let screen = annotateOnMain {
      AnnotateGeometry.screen(
        under: NSEvent.mouseLocation, in: NSScreen.screens.compactMap { AnnotateScreen($0) })
    }
    guard let screen,
      let display = content.displays.first(where: { $0.displayID == screen.id }),
      let size = AnnotateGeometry.pixelSize(
        points: screen.frame.size, scale: screen.scale, longEdge: request.longest)
    else {
      return .failure(AnnotateFailure(.noDisplay, "no display was found"))
    }
    let configuration = SCStreamConfiguration()
    configuration.width = size.width
    configuration.height = size.height
    configuration.minimumFrameInterval = CMTime(value: 1, timescale: max(request.fps, 1))
    configuration.showsCursor = true
    configuration.pixelFormat = kCVPixelFormatType_32BGRA
    let stream = SCStream(
      filter: SCContentFilter(display: display, excludingWindows: []),
      configuration: configuration, delegate: self)
    do {
      try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: frames)
    } catch {
      return .failure(AnnotateFailure(.stream, "could not add the frame handler: \(error)"))
    }
    state.set(State(stream: stream, display: display))
    let started = AnnotateLocked<Error?>(nil)
    let ready = DispatchSemaphore(value: 0)
    stream.startCapture { error in
      started.set(error)
      ready.signal()
    }
    if ready.wait(timeout: .now() + AnnotateRecorder.startTimeout) == .timedOut {
      stop()
      return .failure(
        AnnotateFailure(.timeout, "ScreenCaptureKit did not start the stream in 10 s"))
    }
    if let error = started.get() {
      state.set(State())
      return .failure(AnnotateRecorder.failure(error, "could not start the stream"))
    }
    return .success(AnnotateNothing())
  }

  /// Leaves the running apps named in `request` out of the pictures. Call it
  /// again now and then: an app opened later isn't known yet.
  func exclude(_ request: ReplayExcludeRequest) -> Result<AnnotateNothing, AnnotateFailure> {
    let content: SCShareableContent
    switch AnnotateSession.shareableContent() {
    case .success(let value): content = value
    case .failure(let failure): return .failure(failure)
    }
    let current = state.get()
    guard let stream = current.stream, let display = current.display else {
      return .failure(AnnotateFailure(.notRecording, "the replay is not running"))
    }
    let names = Set(request.apps.map { $0.lowercased() })
    let excluded = content.applications.filter { app in
      names.contains(app.bundleIdentifier.lowercased())
        || names.contains(app.applicationName.lowercased())
    }
    let done = DispatchSemaphore(value: 0)
    let failed = AnnotateLocked<Error?>(nil)
    stream.updateContentFilter(
      SCContentFilter(display: display, excludingApplications: excluded, exceptingWindows: [])
    ) { error in
      failed.set(error)
      done.signal()
    }
    guard done.wait(timeout: .now() + 5) == .success, failed.get() == nil else {
      return .failure(AnnotateFailure(.stream, "the excluded apps could not be left out"))
    }
    return .success(AnnotateNothing())
  }

  /// The newest picture as a JPEG, once; empty when nothing changed.
  func take() -> Data {
    let newest = state.update { state -> CVPixelBuffer? in
      defer { state.newest = nil }
      return state.newest
    }
    guard let newest, let space = CGColorSpace(name: CGColorSpace.sRGB) else { return Data() }
    return images.jpegRepresentation(
      of: CIImage(cvPixelBuffer: newest), colorSpace: space,
      options: [
        CIImageRepresentationOption(
          rawValue: kCGImageDestinationLossyCompressionQuality as String): 0.75
      ]) ?? Data()
  }

  /// Why the stream stopped by itself; nil while it runs.
  func ended() -> String? { state.get().ended }

  func stop() {
    let stream = state.update { state -> SCStream? in
      defer { state = State() }
      return state.stream
    }
    guard let stream else { return }
    let stopped = DispatchSemaphore(value: 0)
    stream.stopCapture { _ in stopped.signal() }
    _ = stopped.wait(timeout: .now() + 3)
  }

  // MARK: SCStreamOutput

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard type == .screen,
      let attachments = CMSampleBufferGetSampleAttachmentsArray(
        sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
      let raw = attachments.first?[.status] as? Int,
      SCFrameStatus(rawValue: raw) == .complete,
      let picture = sampleBuffer.imageBuffer
    else { return }
    state.update { state in
      if state.stream === stream { state.newest = picture }
    }
  }

  // MARK: SCStreamDelegate

  func stream(_ stream: SCStream, didStopWithError error: Error) {
    state.update { state in
      guard state.stream === stream else { return }
      state.newest = nil
      state.ended = error.localizedDescription
    }
  }

  // MARK: Writing

  /// An H.264 MP4 of the pictures, each on screen until the next. Blocks.
  func write(_ request: ReplayWriteRequest) -> Result<AnnotateNothing, AnnotateFailure> {
    func failure(_ what: String) -> Result<AnnotateNothing, AnnotateFailure> {
      .failure(AnnotateFailure(.recording, what))
    }
    guard let first = request.pictures.first,
      let opening = CIImage(contentsOf: URL(fileURLWithPath: first.path))
    else { return failure("the replay's pictures could not be read") }
    // H.264 takes even sizes.
    let width = Int(opening.extent.width) & ~1
    let height = Int(opening.extent.height) & ~1
    let writer: AVAssetWriter
    do {
      writer = try AVAssetWriter(outputURL: URL(fileURLWithPath: request.out), fileType: .mp4)
    } catch {
      return failure("could not create the movie: \(error)")
    }
    let video = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: AVVideoCodecType.h264,
        AVVideoWidthKey: width, AVVideoHeightKey: height,
      ])
    video.expectsMediaDataInRealTime = false
    let pixels = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: video,
      sourcePixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        kCVPixelBufferWidthKey as String: width,
        kCVPixelBufferHeightKey as String: height,
        kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
      ])
    writer.add(video)
    guard writer.startWriting() else {
      return failure("could not start the movie: \(String(describing: writer.error))")
    }
    writer.startSession(atSourceTime: .zero)
    let whole = CGRect(x: 0, y: 0, width: width, height: height)
    for picture in request.pictures {
      let written = autoreleasepool { () -> Bool in
        guard var image = CIImage(contentsOf: URL(fileURLWithPath: picture.path)),
          let pool = pixels.pixelBufferPool
        else { return false }
        // A display that changed size keeps the movie's.
        if Int(image.extent.width) & ~1 != width || Int(image.extent.height) & ~1 != height {
          image = image.transformed(
            by: CGAffineTransform(
              scaleX: CGFloat(width) / image.extent.width,
              y: CGFloat(height) / image.extent.height))
        }
        var buffer: CVPixelBuffer?
        CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer)
        guard let buffer else { return false }
        images.render(
          image, to: buffer, bounds: whole, colorSpace: CGColorSpace(name: CGColorSpace.sRGB))
        let deadline = Date().addingTimeInterval(10)
        while !video.isReadyForMoreMediaData {
          if writer.status != .writing || Date() > deadline { return false }
          Thread.sleep(forTimeInterval: 0.005)
        }
        return pixels.append(
          buffer, withPresentationTime: CMTime(value: picture.at_ms, timescale: 1000))
      }
      guard written else {
        let why = String(describing: writer.error)
        writer.cancelWriting()
        return failure("could not write the movie: \(why)")
      }
    }
    video.markAsFinished()
    writer.endSession(atSourceTime: CMTime(value: request.length_ms, timescale: 1000))
    let finished = DispatchSemaphore(value: 0)
    writer.finishWriting { finished.signal() }
    guard finished.wait(timeout: .now() + 60) == .success, writer.status == .completed else {
      return failure("could not finish the movie: \(String(describing: writer.error))")
    }
    return .success(AnnotateNothing())
  }
}
