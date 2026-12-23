// Full-resolution frames from a finished recording, for key frames. Hex
// (MIT, © 2026 Christopher Langton) decodes them the same way in
// `crates/capture/helper/Media.swift`, clamping each time into the movie.

import AVFoundation
import CoreGraphics
import Foundation

enum AnnotateFrames {
  static let durationTimeout: Double = 10
  static let frameTimeout: Double = 15
  static let soundTimeout: Double = 5 * 60

  /// Blocks while it decodes; off the main thread.
  static func extract(_ request: AnnotateExtractRequest) -> Result<
    AnnotateExtractReply, AnnotateFailure
  > {
    guard request.video.hasPrefix("/"), request.dir.hasPrefix("/") else {
      return .failure(AnnotateFailure(.invalidArgument, "video and dir must be absolute paths"))
    }
    guard FileManager.default.fileExists(atPath: request.video) else {
      return .failure(AnnotateFailure(.invalidArgument, "\(request.video) does not exist"))
    }
    let dir = URL(fileURLWithPath: request.dir, isDirectory: true)
    do {
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    } catch {
      return .failure(AnnotateFailure(.io, "could not create \(request.dir): \(error)"))
    }
    let asset = AVURLAsset(url: URL(fileURLWithPath: request.video))
    guard let durationMs = duration(of: asset) else {
      return .failure(AnnotateFailure(.extract, "could not read the movie's length"))
    }
    let generator = AVAssetImageGenerator(asset: asset)
    generator.appliesPreferredTrackTransform = true
    // The frame on screen at that time, not a nearby key frame.
    generator.requestedTimeToleranceBefore = .zero
    generator.requestedTimeToleranceAfter = .zero

    var reply = AnnotateExtractReply(frames: [], failed: [])
    for tMs in request.timesMs {
      let videoMs = AnnotateFiles.videoTime(
        tMs: tMs, offsetMs: request.videoOffsetMs ?? 0, durationMs: durationMs)
      let url = dir.appendingPathComponent(AnnotateFiles.frameName(tMs: tMs))
      switch image(generator, at: videoMs) {
      case .success(let (image, actualMs)):
        if AnnotateImages.write(image, to: url, type: AnnotateImages.png) {
          reply.frames.append(
            AnnotateFrame(tMs: tMs, videoMs: videoMs, actualMs: actualMs, path: url.path))
        } else {
          reply.failed.append(AnnotateFrameFailure(tMs: tMs, message: "could not write the PNG"))
        }
      case .failure(let failure):
        reply.failed.append(AnnotateFrameFailure(tMs: tMs, message: failure.message))
      }
    }
    if reply.frames.isEmpty, let first = reply.failed.first {
      return .failure(AnnotateFailure(.extract, first.message))
    }
    return .success(reply)
  }

  /// The candidates and the sound of a movie recorded elsewhere, as a
  /// recording's own. Blocks while it decodes; off the main thread.
  static func sample(_ request: AnnotateSampleRequest) -> Result<
    AnnotateSampleReply, AnnotateFailure
  > {
    guard request.video.hasPrefix("/"), request.dir.hasPrefix("/") else {
      return .failure(AnnotateFailure(.invalidArgument, "video and dir must be absolute paths"))
    }
    let dir = URL(fileURLWithPath: request.dir, isDirectory: true)
    let folder = dir.appendingPathComponent(AnnotateFiles.candidates, isDirectory: true)
    do {
      try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    } catch {
      return .failure(AnnotateFailure(.io, "could not create \(folder.path): \(error)"))
    }
    let asset = AVURLAsset(url: URL(fileURLWithPath: request.video))
    guard let durationMs = duration(of: asset) else {
      return .failure(AnnotateFailure(.extract, "this file is not a video macOS can read"))
    }
    let full = AVAssetImageGenerator(asset: asset)
    full.appliesPreferredTrackTransform = true
    let first: CGImage
    switch image(full, at: 0) {
    case .success(let (image, _)): first = image
    case .failure(let failure): return .failure(failure)
    }
    let small = AVAssetImageGenerator(asset: asset)
    small.appliesPreferredTrackTransform = true
    let edge = AnnotateRecorder.candidateLongEdge
    small.maximumSize = CGSize(width: edge, height: edge)
    let times = AnnotateFiles.sampleTimes(durationMs: durationMs)
    let near = CMTime(
      value: CMTimeValue(times.count > 1 ? times[1] / 2 : 0), timescale: 1000)
    small.requestedTimeToleranceBefore = near
    small.requestedTimeToleranceAfter = near
    var candidates: [AnnotateCandidate] = []
    for tMs in times {
      guard case .success(let (image, _)) = image(small, at: tMs) else { continue }
      let url = folder.appendingPathComponent(AnnotateFiles.candidateName(tMs: tMs))
      if AnnotateImages.write(image, to: url, type: AnnotateImages.jpeg) {
        candidates.append(AnnotateCandidate(tMs: tMs, path: url.path))
      }
    }
    guard !candidates.isEmpty else {
      return .failure(AnnotateFailure(.extract, "no frame of the video could be read"))
    }
    let audio = dir.appendingPathComponent(AnnotateFiles.audio)
    let heard = sound(of: asset, to: audio)
    // Half a file would pass for the narration.
    if !heard { try? FileManager.default.removeItem(at: audio) }
    return .success(
      AnnotateSampleReply(
        durationMs: durationMs, width: first.width, height: first.height,
        candidates: candidates, audioPath: heard ? audio.path : nil))
  }

  /// Writes the movie's sound, every track mixed, as the 16 kHz mono WAV a
  /// transcriber takes. False when it has none or it can't be read.
  private static func sound(of asset: AVURLAsset, to url: URL) -> Bool {
    let loaded = AnnotateLocked<[AVAssetTrack]>([])
    let done = DispatchSemaphore(value: 0)
    Task {
      loaded.set((try? await asset.loadTracks(withMediaType: .audio)) ?? [])
      done.signal()
    }
    let tracks = done.wait(timeout: .now() + durationTimeout) == .success ? loaded.get() : []
    guard !tracks.isEmpty, let reader = try? AVAssetReader(asset: asset) else { return false }
    let settings: [String: Any] = [
      AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000, AVNumberOfChannelsKey: 1,
      AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
      AVLinearPCMIsNonInterleaved: false,
    ]
    let output = AVAssetReaderAudioMixOutput(audioTracks: tracks, audioSettings: settings)
    guard reader.canAdd(output) else { return false }
    reader.add(output)
    guard let writer = try? AVAssetWriter(outputURL: url, fileType: .wav) else { return false }
    let input = AVAssetWriterInput(mediaType: .audio, outputSettings: settings)
    guard writer.canAdd(input) else { return false }
    writer.add(input)
    guard reader.startReading(), writer.startWriting() else { return false }
    writer.startSession(atSourceTime: .zero)
    let finished = DispatchSemaphore(value: 0)
    let queue = DispatchQueue(label: "librelog.annotate.sound")
    input.requestMediaDataWhenReady(on: queue) {
      while input.isReadyForMoreMediaData {
        if let buffer = output.copyNextSampleBuffer(), input.append(buffer) { continue }
        input.markAsFinished()
        finished.signal()
        return
      }
    }
    let inTime = finished.wait(timeout: .now() + soundTimeout) == .success
    if !inTime {
      reader.cancelReading()
      writer.cancelWriting()
      return false
    }
    let written = DispatchSemaphore(value: 0)
    writer.finishWriting { written.signal() }
    return written.wait(timeout: .now() + durationTimeout) == .success
      && writer.status == .completed && reader.status == .completed
  }

  private static func duration(of asset: AVURLAsset) -> Int? {
    let loaded = AnnotateLocked<CMTime?>(nil)
    let done = DispatchSemaphore(value: 0)
    Task {
      loaded.set(try? await asset.load(.duration))
      done.signal()
    }
    guard done.wait(timeout: .now() + durationTimeout) == .success,
      let duration = loaded.get(), duration.isValid, duration.seconds.isFinite,
      duration.seconds > 0
    else {
      return nil
    }
    return Int((duration.seconds * 1000).rounded(.down))
  }

  private static func image(_ generator: AVAssetImageGenerator, at videoMs: Int) -> Result<
    (CGImage, Int), AnnotateFailure
  > {
    let answer = AnnotateLocked<(image: CGImage?, actual: CMTime, error: Error?)?>(nil)
    let done = DispatchSemaphore(value: 0)
    let time = CMTime(value: CMTimeValue(videoMs), timescale: 1000)
    generator.generateCGImageAsynchronously(for: time) { image, actual, error in
      answer.set((image, actual, error))
      done.signal()
    }
    guard done.wait(timeout: .now() + frameTimeout) == .success, let reply = answer.get() else {
      return .failure(AnnotateFailure(.timeout, "no frame at \(videoMs) ms in 15 s"))
    }
    guard let image = reply.image else {
      let detail = reply.error.map { "\($0)" } ?? "no image"
      return .failure(AnnotateFailure(.extract, "no frame at \(videoMs) ms: \(detail)"))
    }
    var actualMs = videoMs
    if reply.actual.isValid && reply.actual.seconds.isFinite {
      actualMs = Int((reply.actual.seconds * 1000).rounded())
    }
    return .success((image, actualMs))
  }
}
