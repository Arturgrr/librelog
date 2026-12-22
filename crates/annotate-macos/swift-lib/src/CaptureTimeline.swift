// A recording's time and sound as plain arithmetic: the movie's clock,
// which stands still while the recording is paused, and the mixer that
// turns the microphone and the system's sound into one track. No clock is
// read here.

import Foundation

/// Host seconds to the movie's seconds, the pauses taken out.
struct CaptureMovieClock: Equatable {
  private(set) var start: Double
  private(set) var pausedAt: Double?
  private var pauses: [(from: Double, to: Double)] = []

  init(start: Double) {
    self.start = start
  }

  static func == (a: CaptureMovieClock, b: CaptureMovieClock) -> Bool {
    a.start == b.start && a.pausedAt == b.pausedAt
      && a.pauses.elementsEqual(b.pauses) { $0.from == $1.from && $0.to == $1.to }
  }

  var paused: Bool { pausedAt != nil }

  mutating func pause(_ now: Double) {
    if pausedAt == nil { pausedAt = max(now, start) }
  }

  mutating func resume(_ now: Double) {
    guard let from = pausedAt else { return }
    pausedAt = nil
    if now > from { pauses.append((from, now)) }
  }

  /// Where `time` falls in the movie; nil before it began or in a pause.
  func movie(_ time: Double) -> Double? {
    guard time >= start else { return nil }
    if let pausedAt, time >= pausedAt { return nil }
    var out = time - start
    for pause in pauses {
      if time >= pause.to {
        out -= pause.to - pause.from
      } else if time >= pause.from {
        return nil
      }
    }
    return out
  }

  /// How long the movie is at `now`.
  func elapsed(_ now: Double) -> Double {
    let end = min(now, pausedAt ?? now)
    let out = pauses.reduce(end - start) { $0 - ($1.to - $1.from) }
    return max(out, 0)
  }
}

/// Sound from several sources summed into one stereo stream. Every source
/// says where in the movie its samples go; silence fills what is missing.
struct CaptureMixer {
  static let rate = 48_000
  static let channels = 2
  /// A source this late is not waited for.
  static let patience = CaptureMixer.rate / 2
  /// Smaller gaps between a source's buffers are its clock wobbling: they
  /// are joined, since a gap there would click.
  static let wobble = CaptureMixer.rate / 20

  private(set) var sources: Set<String>
  /// The first frame not yet handed out.
  private(set) var origin = 0
  private var frames: [Float] = []
  private var ends: [String: Int] = [:]

  init(sources: Set<String>) {
    self.sources = sources
  }

  /// Interleaved stereo `samples` of `source`, the first at `frame`.
  mutating func push(_ source: String, at frame: Int, _ samples: [Float], gain: Float = 1) {
    guard sources.contains(source), !samples.isEmpty else { return }
    var at = frame
    if let end = ends[source], abs(end - frame) < Self.wobble { at = end }
    let count = samples.count / Self.channels
    ends[source] = max(ends[source] ?? 0, at + count)
    // What was already handed out is too late.
    let skip = max(origin - at, 0)
    guard skip < count else { return }
    let first = (at + skip - origin) * Self.channels
    let needed = first + (count - skip) * Self.channels
    if frames.count < needed {
      frames.append(contentsOf: repeatElement(0, count: needed - frames.count))
    }
    for index in 0..<((count - skip) * Self.channels) {
      frames[first + index] += samples[skip * Self.channels + index] * gain
    }
  }

  /// The frames every source has reached, or that are older than
  /// `patience` at `now` (the movie's frame now); `all` takes everything
  /// up to `now`. Nil when there are none.
  mutating func pull(now: Int, all: Bool = false) -> (frame: Int, samples: [Float])? {
    let reached = sources.map { ends[$0] ?? 0 }.min() ?? 0
    let end = all ? now : min(max(reached, now - Self.patience), max(now, reached))
    guard end > origin else { return nil }
    let wanted = (end - origin) * Self.channels
    if frames.count < wanted {
      frames.append(contentsOf: repeatElement(0, count: wanted - frames.count))
    }
    let samples = frames[0..<wanted].map { min(max($0, -1), 1) }
    frames.removeFirst(wanted)
    defer { origin = end }
    return (origin, samples)
  }

  /// How loud `samples` are, 0 to 1, for a meter.
  static func level(_ samples: [Float]) -> Double {
    guard !samples.isEmpty else { return 0 }
    let power = samples.reduce(0) { $0 + Double($1) * Double($1) } / Double(samples.count)
    guard power > 0 else { return 0 }
    // -50 dB is quiet, -5 dB is loud.
    return min(max((10 * log10(power) + 50) / 45, 0), 1)
  }
}

enum CaptureBitrate {
  /// Bits a second for a sharp screen movie: enough for text to stay
  /// crisp, HEVC needing about two thirds as many.
  static func video(width: Int, height: Int, fps: Int, hevc: Bool) -> Int {
    let pixels = Double(width * height) * Double(max(fps, 1))
    let bits = pixels * 0.11 * (hevc ? 0.65 : 1)
    return Int(min(max(bits, 3_000_000), 50_000_000))
  }
}
