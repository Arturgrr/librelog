// Capture's movie recorder: a ScreenCaptureKit stream whose frames and
// sound this writes itself, so a recording can pause, start over, mix the
// microphone with the Mac's sound into one track and carry the camera.
// (Annotate keeps `AnnotateRecorder`, which lets ScreenCaptureKit write.)
//
// The stream runs before the recording begins, so the countdown ends on a
// frame that is already there. The movie is written as a QuickTime file in
// fragments, which survives a crash, and becomes an MP4 when it ends.
// Everything after `start` happens on `queue`.

import AVFoundation
import CoreImage
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

struct CaptureRecorderPlan {
  var filter: SCContentFilter
  var width: Int
  var height: Int
  /// Part of the display in its points; nil for all the filter shows.
  var sourceRect: CGRect?
  var fps: Int
  var showsCursor: Bool
  var systemAudio: Bool
  var microphone: Bool
  var hevc: Bool
  /// The QuickTime file being written; the MP4 lands beside it.
  var url: URL
  /// The camera's last picture and where it goes in the movie, 0 to 1 from
  /// the top-left corner, with its corners' radius as a share of its side.
  var camera: (() -> CaptureCameraFrame?)?
}

struct CaptureCameraFrame {
  var pixels: CVPixelBuffer
  var rect: CGRect
  var radius: CGFloat
}

struct CaptureRecorderOutcome {
  var url: URL
  var durationMs: Int
  var warnings: [String]
  var failure: AnnotateFailure?
}

final class CaptureRecorder: NSObject, SCStreamDelegate, SCStreamOutput {
  static let startTimeout: Double = 10
  static let finishTimeout: Double = 60
  static let streamStopTimeout: Double = 10
  /// A still screen sends no frames: the last one is written again this
  /// often, so the movie keeps its length and players can seek in it.
  static let repeatEvery: Double = 0.25

  /// Called on `queue` when the stream or the writer stops by itself.
  var onFailure: ((String) -> Void)?

  private let queue = DispatchQueue(label: "librelog.capture.recorder", qos: .userInteractive)
  private let firstFrame = DispatchSemaphore(value: 0)
  /// The microphone's loudness, 0 to 1, for the controls.
  private let level = AnnotateLocked<Double>(0)

  // On `queue`, except in `start`, before any handler runs.
  private var plan: CaptureRecorderPlan?
  private var stream: SCStream?
  private var last: CVPixelBuffer?
  private var clock: CaptureMovieClock?
  private var movie: Movie?
  private var mixer = CaptureMixer(sources: [])
  private var converters: [String: AVAudioConverter] = [:]
  private var muted = false
  private var stopping = false
  private var failed: String?
  private var timer: DispatchSourceTimer?
  private lazy var images = CIContext(options: [.cacheIntermediates: false])
  private var dropped = 0

  /// The file being written.
  private struct Movie {
    var writer: AVAssetWriter
    var video: AVAssetWriterInput
    var pixels: AVAssetWriterInputPixelBufferAdaptor
    var audio: AVAssetWriterInput?
    /// The last frame's time, in the movie's seconds.
    var lastTime: Double = -1
  }

  private static func now() -> Double {
    AnnotateHostClock.timebase.seconds(AnnotateHostClock.now())
  }

  var microphoneLevel: Double { level.get() }

  // MARK: Start

  /// Runs the stream and waits for its first frame; nothing is written
  /// until `begin`. Off the main thread.
  func start(_ plan: CaptureRecorderPlan) -> AnnotateFailure? {
    self.plan = plan
    let configuration = SCStreamConfiguration()
    configuration.width = plan.width
    configuration.height = plan.height
    configuration.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(plan.fps))
    configuration.showsCursor = plan.showsCursor
    configuration.queueDepth = 8
    configuration.scalesToFit = true
    configuration.captureResolution = .best
    // The movie is Rec. 709, and says so: a wide-gamut screen's own colours
    // would come out washed or oversaturated in players that assume it.
    configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    configuration.colorSpaceName = CGColorSpace.itur_709
    configuration.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_709_2
    configuration.ignoreShadowsSingleWindow = true
    if let sourceRect = plan.sourceRect { configuration.sourceRect = sourceRect }
    configuration.capturesAudio = plan.systemAudio
    if plan.systemAudio {
      configuration.excludesCurrentProcessAudio = true
      configuration.sampleRate = CaptureMixer.rate
      configuration.channelCount = CaptureMixer.channels
    }
    configuration.captureMicrophone = plan.microphone

    let stream = SCStream(filter: plan.filter, configuration: configuration, delegate: self)
    do {
      try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
      if plan.systemAudio {
        try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
      }
      if plan.microphone {
        try stream.addStreamOutput(self, type: .microphone, sampleHandlerQueue: queue)
      }
    } catch {
      return AnnotateFailure(.stream, "could not add the frame handler: \(error)")
    }
    self.stream = stream
    let started = AnnotateLocked<Error?>(nil)
    let ready = DispatchSemaphore(value: 0)
    stream.startCapture { error in
      started.set(error)
      ready.signal()
    }
    if ready.wait(timeout: .now() + Self.startTimeout) == .timedOut {
      abandon()
      return AnnotateFailure(.timeout, "ScreenCaptureKit did not start the stream in 10 s")
    }
    if let error = started.get() {
      abandon()
      return AnnotateRecorder.failure(error, "could not start the stream")
    }
    if firstFrame.wait(timeout: .now() + Self.startTimeout) == .timedOut {
      abandon()
      return AnnotateFailure(.timeout, "ScreenCaptureKit sent no picture in 10 s")
    }
    return nil
  }

  /// Starts writing: the movie's first frame is what shows now.
  func begin() -> AnnotateFailure? {
    queue.sync {
      if let failure = open() { return failure }
      startTimer()
      return nil
    }
  }

  private func open() -> AnnotateFailure? {
    guard let plan else { return AnnotateFailure(.internal, "the recorder has no plan") }
    try? FileManager.default.removeItem(at: plan.url)
    let made: Movie
    do {
      made = try Self.makeMovie(plan)
    } catch {
      return AnnotateFailure(.recording, "could not create the movie: \(error)")
    }
    guard made.writer.startWriting() else {
      let why = made.writer.error.map { "\($0)" } ?? "no reason given"
      return AnnotateFailure(.recording, "could not start the movie: \(why)")
    }
    made.writer.startSession(atSourceTime: .zero)
    movie = made
    var sources = Set<String>()
    if plan.systemAudio { sources.insert("system") }
    if plan.microphone { sources.insert("microphone") }
    mixer = CaptureMixer(sources: sources)
    let now = Self.now()
    clock = CaptureMovieClock(start: now)
    write(at: now)
    return nil
  }

  private static func makeMovie(_ plan: CaptureRecorderPlan) throws -> Movie {
    let writer = try AVAssetWriter(outputURL: plan.url, fileType: .mov)
    writer.movieFragmentInterval = CMTime(seconds: 4, preferredTimescale: 600)
    let color: [String: Any] = [
      AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
      AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
      AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
    ]
    var compression: [String: Any] = [
      AVVideoAverageBitRateKey: CaptureBitrate.video(
        width: plan.width, height: plan.height, fps: plan.fps, hevc: plan.hevc),
      AVVideoExpectedSourceFrameRateKey: plan.fps,
      AVVideoMaxKeyFrameIntervalDurationKey: 2,
      AVVideoAllowFrameReorderingKey: false,
    ]
    if !plan.hevc { compression[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel }
    let video = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: plan.hevc ? AVVideoCodecType.hevc : AVVideoCodecType.h264,
        AVVideoWidthKey: plan.width, AVVideoHeightKey: plan.height,
        AVVideoColorPropertiesKey: color, AVVideoCompressionPropertiesKey: compression,
      ])
    video.expectsMediaDataInRealTime = true
    let pixels = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: video,
      sourcePixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String:
          kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        kCVPixelBufferWidthKey as String: plan.width,
        kCVPixelBufferHeightKey as String: plan.height,
        kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
      ])
    writer.add(video)
    var audio: AVAssetWriterInput?
    if plan.systemAudio || plan.microphone {
      let input = AVAssetWriterInput(
        mediaType: .audio,
        outputSettings: [
          AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: CaptureMixer.rate,
          AVNumberOfChannelsKey: CaptureMixer.channels, AVEncoderBitRateKey: 192_000,
        ])
      input.expectsMediaDataInRealTime = true
      writer.add(input)
      audio = input
    }
    return Movie(writer: writer, video: video, pixels: pixels, audio: audio)
  }

  private func startTimer() {
    timer?.cancel()
    let every = plan?.camera == nil ? Self.repeatEvery : 1 / Double(max(plan?.fps ?? 30, 1))
    let timer = DispatchSource.makeTimerSource(queue: queue)
    timer.schedule(deadline: .now() + every, repeating: every, leeway: .milliseconds(2))
    timer.setEventHandler { [weak self] in self?.tick(every) }
    self.timer = timer
    timer.resume()
  }

  // MARK: Controls

  func pause() {
    queue.async {
      guard self.clock?.paused == false else { return }
      let now = Self.now()
      self.write(at: now)
      self.clock?.pause(now)
    }
  }

  func resume() {
    queue.async {
      guard self.clock?.paused == true else { return }
      let now = Self.now()
      self.clock?.resume(now)
      self.write(at: now)
    }
  }

  /// Throws away what was recorded and begins again, the stream still
  /// running. Off the main thread.
  func restart() -> AnnotateFailure? {
    queue.sync {
      timer?.cancel()
      movie?.writer.cancelWriting()
      movie = nil
      if let failure = open() { return failure }
      startTimer()
      return nil
    }
  }

  /// Changes what the stream shows, the recording going on.
  func show(_ filter: SCContentFilter) {
    queue.async { self.stream?.updateContentFilter(filter) { _ in } }
  }

  func setMuted(_ muted: Bool) {
    queue.async {
      self.muted = muted
      if muted { self.level.set(0) }
    }
  }

  // MARK: Stop

  /// Finishes the movie as an MP4 and stops the stream. Off the main
  /// thread.
  func stop() -> CaptureRecorderOutcome {
    let source = plan?.url ?? URL(fileURLWithPath: "/dev/null")
    var warnings: [String] = []
    var durationMs = 0
    let done = DispatchSemaphore(value: 0)
    let writer: AVAssetWriter? = queue.sync {
      stopping = true
      timer?.cancel()
      timer = nil
      guard let movie, let clock else { return nil }
      let end = Self.now()
      if !clock.paused { write(at: end) }
      // The last frame may sit a hair past the clock.
      let length = max(clock.elapsed(end), self.movie?.lastTime ?? 0)
      durationMs = Int((length * 1000).rounded())
      writeAudio(until: length, all: true)
      if dropped > 0 { warnings.append("\(dropped) frames were dropped") }
      self.movie = nil
      guard movie.writer.status == .writing else { return movie.writer }
      movie.video.markAsFinished()
      movie.audio?.markAsFinished()
      movie.writer.endSession(atSourceTime: Self.time(length))
      movie.writer.finishWriting { done.signal() }
      return movie.writer
    }
    if let stream {
      let stopped = DispatchSemaphore(value: 0)
      stream.stopCapture { _ in stopped.signal() }
      if queue.sync(execute: { failed }) == nil,
        stopped.wait(timeout: .now() + Self.streamStopTimeout) == .timedOut
      {
        warnings.append("ScreenCaptureKit did not stop the stream in 10 s")
      }
    }
    queue.sync {
      stream = nil
      last = nil
    }
    guard let writer else {
      return CaptureRecorderOutcome(
        url: source, durationMs: 0, warnings: warnings,
        failure: AnnotateFailure(.recording, "the recording never began"))
    }
    if writer.status != .failed, writer.status != .cancelled {
      if done.wait(timeout: .now() + Self.finishTimeout) == .timedOut {
        warnings.append("the movie was not finished in 60 s")
      }
    }
    if writer.status != .completed {
      warnings.append("writing the movie: \(writer.error.map { "\($0)" } ?? "unfinished")")
    }
    // A failed writer's fragments still play up to where it stopped.
    guard CaptureMedia.bytes(of: source) > 0 else {
      let why = writer.error.map { "\($0)" } ?? "no movie was written"
      return CaptureRecorderOutcome(
        url: source, durationMs: 0, warnings: warnings,
        failure: AnnotateFailure(.recording, why))
    }
    let target = source.deletingPathExtension().appendingPathExtension("mp4")
    if let problem = Self.repack(source, to: target) {
      warnings.append("kept as a QuickTime movie: \(problem)")
      try? FileManager.default.removeItem(at: target)
      return CaptureRecorderOutcome(
        url: source, durationMs: durationMs, warnings: warnings, failure: nil)
    }
    try? FileManager.default.removeItem(at: source)
    return CaptureRecorderOutcome(
      url: target, durationMs: durationMs, warnings: warnings, failure: nil)
  }

  /// Stops without keeping anything.
  func discard() {
    queue.sync {
      stopping = true
      timer?.cancel()
      timer = nil
      movie?.writer.cancelWriting()
      movie = nil
    }
    abandon()
    if let url = plan?.url { try? FileManager.default.removeItem(at: url) }
  }

  private func abandon() {
    queue.sync { stopping = true }
    guard let stream else { return }
    let stopped = DispatchSemaphore(value: 0)
    stream.stopCapture { _ in stopped.signal() }
    _ = stopped.wait(timeout: .now() + 2)
    self.stream = nil
  }

  /// The movie's tracks copied into an MP4, nothing encoded again; what
  /// went wrong, or nil.
  private static func repack(_ source: URL, to target: URL) -> String? {
    try? FileManager.default.removeItem(at: target)
    guard
      let export = AVAssetExportSession(
        asset: AVURLAsset(url: source), presetName: AVAssetExportPresetPassthrough)
    else {
      return "no exporter"
    }
    export.outputURL = target
    export.outputFileType = .mp4
    export.shouldOptimizeForNetworkUse = true
    let done = DispatchSemaphore(value: 0)
    export.exportAsynchronously { done.signal() }
    guard done.wait(timeout: .now() + finishTimeout) == .success else {
      export.cancelExport()
      return "the MP4 was not ready in 60 s"
    }
    guard export.status == .completed else {
      return export.error.map { "\($0)" } ?? "the MP4 could not be written"
    }
    return nil
  }

  // MARK: Writing (queue)

  private static func time(_ seconds: Double) -> CMTime {
    CMTime(seconds: seconds, preferredTimescale: 60_000)
  }

  private func tick(_ every: Double) {
    guard let clock, !clock.paused, !stopping else { return }
    let now = Self.now()
    let elapsed = clock.elapsed(now)
    if plan?.camera != nil || elapsed - (movie?.lastTime ?? 0) >= every * 0.9 { write(at: now) }
    writeAudio(until: elapsed, all: false)
    if let writer = movie?.writer, writer.status == .failed {
      fail("the movie stopped: \(writer.error.map { "\($0)" } ?? "no reason given")")
    }
  }

  private func fail(_ message: String) {
    guard failed == nil, !stopping else { return }
    failed = message
    onFailure?(message)
  }

  /// Writes the last frame at `host` seconds.
  private func write(at host: Double) {
    guard let last, let at = clock?.movie(host), let movie, movie.writer.status == .writing
    else { return }
    // A frame drawn just before the last one was repeated comes after it.
    let time = max(at, movie.lastTime + 0.001)
    guard movie.video.isReadyForMoreMediaData else {
      dropped += 1
      return
    }
    let picture = withCamera(last) ?? last
    if movie.pixels.append(picture, withPresentationTime: Self.time(max(time, 0))) {
      self.movie?.lastTime = time
    }
  }

  /// `frame` with the camera's picture over it; nil without a camera.
  private func withCamera(_ frame: CVPixelBuffer) -> CVPixelBuffer? {
    guard let camera = plan?.camera?(), let pool = movie?.pixels.pixelBufferPool else { return nil }
    var made: CVPixelBuffer?
    guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made) == kCVReturnSuccess, let made
    else { return nil }
    let screen = CIImage(cvPixelBuffer: frame)
    let size = screen.extent.size
    let rect = CGRect(
      x: camera.rect.minX * size.width, y: (1 - camera.rect.maxY) * size.height,
      width: camera.rect.width * size.width, height: camera.rect.height * size.height)
    guard rect.width >= 2, rect.height >= 2 else { return nil }
    let face = CIImage(cvPixelBuffer: camera.pixels)
    let fill = max(rect.width / face.extent.width, rect.height / face.extent.height)
    // Mirrored, as the bubble on the screen shows it.
    let placed =
      face
      .transformed(
        by: CGAffineTransform(translationX: -face.extent.midX, y: -face.extent.midY)
          .concatenating(CGAffineTransform(scaleX: -fill, y: fill))
          .concatenating(CGAffineTransform(translationX: rect.midX, y: rect.midY))
      )
      .cropped(to: rect)
    let mask = CIFilter(
      name: "CIRoundedRectangleGenerator",
      parameters: [
        "inputExtent": CIVector(cgRect: rect),
        "inputRadius": camera.radius * min(rect.width, rect.height),
        "inputColor": CIColor.white,
      ])?.outputImage
    guard let mask else { return nil }
    let out = placed.applyingFilter(
      "CIBlendWithAlphaMask", parameters: ["inputBackgroundImage": screen, "inputMaskImage": mask])
    CVBufferPropagateAttachments(frame, made)
    images.render(
      out, to: made, bounds: CGRect(origin: .zero, size: size),
      colorSpace: CGColorSpace(name: CGColorSpace.itur_709))
    return made
  }

  private func writeAudio(until seconds: Double, all: Bool) {
    guard let movie, let input = movie.audio, movie.writer.status == .writing,
      all || input.isReadyForMoreMediaData
    else { return }
    let now = Int(seconds * Double(CaptureMixer.rate))
    guard let mixed = mixer.pull(now: now, all: all) else { return }
    guard input.isReadyForMoreMediaData, let buffer = Self.sound(mixed.samples, at: mixed.frame)
    else { return }
    _ = input.append(buffer)
  }

  /// Interleaved stereo floats as a sample buffer at `frame`.
  private static func sound(_ samples: [Float], at frame: Int) -> CMSampleBuffer? {
    let bytesPerFrame = UInt32(CaptureMixer.channels * MemoryLayout<Float>.size)
    var description = AudioStreamBasicDescription(
      mSampleRate: Double(CaptureMixer.rate), mFormatID: kAudioFormatLinearPCM,
      mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
      mBytesPerPacket: bytesPerFrame, mFramesPerPacket: 1, mBytesPerFrame: bytesPerFrame,
      mChannelsPerFrame: UInt32(CaptureMixer.channels), mBitsPerChannel: 32, mReserved: 0)
    var format: CMAudioFormatDescription?
    guard
      CMAudioFormatDescriptionCreate(
        allocator: nil, asbd: &description, layoutSize: 0, layout: nil, magicCookieSize: 0,
        magicCookie: nil, extensions: nil, formatDescriptionOut: &format) == noErr, let format
    else { return nil }
    let length = samples.count * MemoryLayout<Float>.size
    var block: CMBlockBuffer?
    guard
      CMBlockBufferCreateWithMemoryBlock(
        allocator: nil, memoryBlock: nil, blockLength: length, blockAllocator: nil,
        customBlockSource: nil, offsetToData: 0, dataLength: length,
        flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block) == noErr, let block
    else { return nil }
    let copied = samples.withUnsafeBytes { bytes -> OSStatus in
      guard let base = bytes.baseAddress else { return -1 }
      return CMBlockBufferReplaceDataBytes(
        with: base, blockBuffer: block, offsetIntoDestination: 0, dataLength: length)
    }
    guard copied == noErr else { return nil }
    var buffer: CMSampleBuffer?
    let made = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
      allocator: nil, dataBuffer: block, formatDescription: format,
      sampleCount: samples.count / CaptureMixer.channels,
      presentationTimeStamp: CMTime(
        value: CMTimeValue(frame), timescale: CMTimeScale(CaptureMixer.rate)),
      packetDescriptions: nil, sampleBufferOut: &buffer)
    return made == noErr ? buffer : nil
  }

  // MARK: SCStreamOutput (queue)

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard !stopping else { return }
    switch type {
    case .screen: screen(sampleBuffer)
    case .audio: hear("system", sampleBuffer)
    case .microphone: hear("microphone", sampleBuffer)
    @unknown default: break
    }
  }

  private func screen(_ buffer: CMSampleBuffer) {
    guard
      let attachments = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false)
        as? [[SCStreamFrameInfo: Any]],
      let raw = attachments.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
      let pixels = CMSampleBufferGetImageBuffer(buffer)
    else { return }
    let first = last == nil
    last = pixels
    if first { firstFrame.signal() }
    // With the camera on, the timer writes every frame.
    guard plan?.camera == nil else { return }
    write(at: CMSampleBufferGetPresentationTimeStamp(buffer).seconds)
  }

  private func hear(_ source: String, _ buffer: CMSampleBuffer) {
    guard let samples = stereo(source, buffer) else { return }
    let microphone = source == "microphone"
    if microphone { level.set(muted ? 0 : CaptureMixer.level(samples)) }
    guard let at = clock?.movie(CMSampleBufferGetPresentationTimeStamp(buffer).seconds) else {
      return
    }
    // A muted microphone still sends silence, so nothing waits for it.
    mixer.push(
      source, at: Int((at * Double(CaptureMixer.rate)).rounded()), samples,
      gain: microphone && muted ? 0 : 1)
  }

  /// A buffer as 48 kHz interleaved stereo.
  private func stereo(_ source: String, _ buffer: CMSampleBuffer) -> [Float]? {
    let count = CMSampleBufferGetNumSamples(buffer)
    guard count > 0, let description = CMSampleBufferGetFormatDescription(buffer),
      let target = AVAudioFormat(
        commonFormat: .pcmFormatFloat32, sampleRate: Double(CaptureMixer.rate),
        channels: AVAudioChannelCount(CaptureMixer.channels), interleaved: true)
    else { return nil }
    let format = AVAudioFormat(cmAudioFormatDescription: description)
    guard
      let input = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count))
    else { return nil }
    input.frameLength = AVAudioFrameCount(count)
    guard
      CMSampleBufferCopyPCMDataIntoAudioBufferList(
        buffer, at: 0, frameCount: Int32(count), into: input.mutableAudioBufferList) == noErr
    else { return nil }
    // Headphones that switch modes change the microphone's rate midway.
    if converters[source]?.inputFormat != format {
      let made = AVAudioConverter(from: format, to: target)
      made?.channelMap = format.channelCount == 1 ? [0, 0] : [0, 1]
      converters[source] = made
    }
    guard let converter = converters[source] else { return nil }
    let ratio = target.sampleRate / max(format.sampleRate, 1)
    let capacity = AVAudioFrameCount((Double(count) * ratio).rounded(.up)) + 64
    guard let output = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else {
      return nil
    }
    var given = false
    var problem: NSError?
    let status = converter.convert(to: output, error: &problem) { _, state in
      if given {
        state.pointee = .noDataNow
        return nil
      }
      given = true
      state.pointee = .haveData
      return input
    }
    guard status != .error, output.frameLength > 0, let data = output.floatChannelData else {
      return nil
    }
    let total = Int(output.frameLength) * CaptureMixer.channels
    return Array(UnsafeBufferPointer(start: data[0], count: total))
  }

  // MARK: SCStreamDelegate

  func stream(_ stream: SCStream, didStopWithError error: Error) {
    queue.async { self.fail("the stream stopped: \(error)") }
  }
}
