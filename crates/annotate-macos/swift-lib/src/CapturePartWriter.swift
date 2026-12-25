// The files a recording keeps beside its movie, for the editor: the picture
// without the camera, the camera, the microphone and the system's sound.
// Each is written with the movie's own times, so they stay together through
// pauses. The movie matters more than they do: one that fails is dropped
// and the recording goes on. Everything happens on the recorder's queue.

import AVFoundation
import CoreMedia
import CoreVideo
import Foundation

enum CapturePart: String, CaseIterable {
  case screen
  case camera
  case microphone
  case system

  var fileName: String {
    switch self {
    case .screen: return "screen.mp4"
    case .camera: return "camera.mp4"
    case .microphone: return "microphone.m4a"
    case .system: return "system.m4a"
    }
  }
}

final class CapturePartWriter {
  let part: CapturePart
  let url: URL
  private let writer: AVAssetWriter
  private let input: AVAssetWriterInput
  private let pixels: AVAssetWriterInputPixelBufferAdaptor?
  private let size: (width: Int, height: Int)
  private var mixer: CaptureMixer
  private var lastTime: Double = -1
  private var lastPicture: CVPixelBuffer?
  private var wrote = false
  private var dropped = 0

  private init?(
    _ part: CapturePart, in dir: URL, type: AVFileType, input: AVAssetWriterInput,
    size: (width: Int, height: Int), format: OSType?
  ) {
    self.part = part
    self.input = input
    self.size = size
    url = dir.appendingPathComponent(part.fileName)
    mixer = CaptureMixer(sources: [part.rawValue])
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    try? FileManager.default.removeItem(at: url)
    guard let writer = try? AVAssetWriter(outputURL: url, fileType: type), writer.canAdd(input)
    else { return nil }
    self.writer = writer
    writer.shouldOptimizeForNetworkUse = true
    input.expectsMediaDataInRealTime = true
    pixels = format.map { format in
      AVAssetWriterInputPixelBufferAdaptor(
        assetWriterInput: input,
        sourcePixelBufferAttributes: [
          kCVPixelBufferPixelFormatTypeKey as String: format,
          kCVPixelBufferWidthKey as String: size.width,
          kCVPixelBufferHeightKey as String: size.height,
          kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
        ])
    }
    writer.add(input)
    guard writer.startWriting() else { return nil }
    writer.startSession(atSourceTime: .zero)
  }

  static func video(
    _ part: CapturePart, in dir: URL, width: Int, height: Int, fps: Int, hevc: Bool, format: OSType
  ) -> CapturePartWriter? {
    CapturePartWriter(
      part, in: dir, type: .mp4,
      input: AVAssetWriterInput(
        mediaType: .video,
        outputSettings: CaptureRecorder.videoSettings(
          width: width, height: height, fps: fps, hevc: hevc)),
      size: (width, height), format: format)
  }

  static func sound(_ part: CapturePart, in dir: URL) -> CapturePartWriter? {
    CapturePartWriter(
      part, in: dir, type: .m4a,
      input: AVAssetWriterInput(mediaType: .audio, outputSettings: CaptureRecorder.soundSettings),
      size: (0, 0), format: nil)
  }

  /// `picture` at `time`. The same one again is only written now and then,
  /// so players can seek in a still movie.
  func append(_ picture: CVPixelBuffer, at time: Double) {
    guard writer.status == .writing, let pixels,
      CVPixelBufferGetWidth(picture) == size.width, CVPixelBufferGetHeight(picture) == size.height
    else { return }
    // The first picture stands for whatever came before it.
    let at = lastTime < 0 ? 0 : time
    guard at > lastTime else { return }
    if picture === lastPicture, at - lastTime < CaptureRecorder.repeatEvery { return }
    guard input.isReadyForMoreMediaData else {
      dropped += 1
      return
    }
    guard pixels.append(picture, withPresentationTime: CaptureRecorder.time(at)) else { return }
    lastTime = at
    lastPicture = picture
    wrote = true
  }

  func hear(at frame: Int, _ samples: [Float], gain: Float) {
    // Nothing takes the samples out again once the file failed.
    guard writer.status == .writing else { return }
    mixer.push(part.rawValue, at: frame, samples, gain: gain)
  }

  func writeSound(until seconds: Double, all: Bool) {
    guard writer.status == .writing, pixels == nil else { return }
    if CaptureRecorder.write(&mixer, to: input, until: seconds, all: all) { wrote = true }
  }

  /// Ends the file at `length`; `done` runs once it is written.
  func finish(at length: Double, _ done: @escaping () -> Void) {
    guard writer.status == .writing else { return done() }
    if pixels != nil, wrote, let lastPicture, lastTime < length - 0.001,
      input.isReadyForMoreMediaData
    {
      _ = pixels?.append(lastPicture, withPresentationTime: CaptureRecorder.time(length - 0.001))
    }
    input.markAsFinished()
    writer.endSession(atSourceTime: CaptureRecorder.time(length))
    writer.finishWriting { done() }
  }

  var isWhole: Bool { wrote && writer.status == .completed }

  /// What to tell the log about it; nil when all is well.
  var warning: String? {
    if !isWhole {
      let why = writer.error.map { "\($0)" } ?? "nothing was written"
      return "the \(part.rawValue) was not kept apart: \(why)"
    }
    return dropped > 0 ? "\(dropped) frames of the \(part.rawValue) were dropped" : nil
  }

  func cancel() {
    if writer.status == .writing { writer.cancelWriting() }
    try? FileManager.default.removeItem(at: url)
  }
}
