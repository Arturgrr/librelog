// The selector's bar as plain state: what it offers for each kind of
// capture, and where it sits. `CaptureBar` draws it. Points are the
// display's own, from its top-left corner.

import CoreGraphics
import Foundation

/// What the bar can capture.
enum CaptureWhat: String, Codable, Equatable {
  case screenshot
  case video
  case gif

  var purpose: CapturePurpose { self == .screenshot ? .screenshot : .recording }
}

/// What a recording takes besides the screen; the bar's switches.
struct CaptureOptions: Codable, Equatable {
  var microphone = false
  var systemAudio = false
  var camera = false
  /// Seconds.
  var countdown = 0

  static let countdowns = [0, 3, 5, 10]

  enum CodingKeys: String, CodingKey {
    case microphone
    case systemAudio = "system_audio"
    case camera
    case countdown = "countdown_s"
  }

  mutating func nextCountdown() {
    let next = Self.countdowns.first { $0 > countdown }
    countdown = next ?? 0
  }
}

enum CaptureBarAction: Equatable {
  case what(CaptureWhat)
  case mode(CaptureSelectMode)
  case ratio(CaptureRatio?)
  case width(Double)
  case height(Double)
  case microphone
  case systemAudio
  case camera
  case countdown
  /// The main button: capture or record what is chosen.
  case go
  case close
}

/// What the bar shows.
struct CaptureBarState: Equatable {
  var what: CaptureWhat
  var mode: CaptureSelectMode
  var options: CaptureOptions
  var ratio: CaptureRatio?
  /// The chosen area's size in points; nil when there is none.
  var size: CGSize?

  var records: Bool { what != .screenshot }
  /// The main button works: an area is up, or the mode needs none.
  var ready: Bool { mode == .area ? size != nil : mode == .display }
}

enum CaptureBarLayout {
  static let gap: CGFloat = 16
  static let margin: CGFloat = 12

  /// The bar's top-left corner for a bar of `bar` size: centred at the
  /// bottom of the work area with no area up; with one, under it, else
  /// above it, else inside its foot. Always on the work area.
  static func origin(bar: CGSize, area: CGRect?, work: CGRect) -> CGPoint {
    let left = work.minX + margin
    let right = max(work.maxX - margin - bar.width, left)
    let bottom = max(work.maxY - margin - bar.height, work.minY + margin)
    guard let area else {
      return CGPoint(
        x: min(max((work.midX - bar.width / 2).rounded(), left), right),
        y: max(bottom - 48, work.minY + margin))
    }
    let x = min(max((area.midX - bar.width / 2).rounded(), left), right)
    let under = area.maxY + gap
    if under <= bottom { return CGPoint(x: x, y: under) }
    let above = area.minY - gap - bar.height
    if above >= work.minY + margin { return CGPoint(x: x, y: above) }
    return CGPoint(x: x, y: min(max(area.maxY - gap - bar.height, work.minY + margin), bottom))
  }
}

/// The last area chosen, offered again while its display is there.
struct CaptureRemembered: Codable, Equatable {
  static let key = "librelog.capture.area"

  var display: UInt32
  var x: Double
  var y: Double
  var width: Double
  var height: Double
  var ratio: CaptureRatio?

  init(display: UInt32, rect: CGRect, ratio: CaptureRatio?) {
    self.display = display
    x = Double(rect.minX)
    y = Double(rect.minY)
    width = Double(rect.width)
    height = Double(rect.height)
    self.ratio = ratio
  }

  var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }

  static func load(_ defaults: UserDefaults = .standard) -> CaptureRemembered? {
    defaults.data(forKey: key).flatMap {
      try? JSONDecoder().decode(CaptureRemembered.self, from: $0)
    }
  }

  func save(_ defaults: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { defaults.set(data, forKey: Self.key) }
  }
}

/// The bar's and the controls' words; each one left out stays English.
struct CaptureBarLabels: Decodable, Equatable {
  var screenshot = "Picture"
  var video = "Video"
  var gif = "GIF"
  var area = "Area"
  var window = "Window"
  var screen = "Screen"
  var width = "Width"
  var height = "Height"
  var free = "Free"
  var microphone = "Mic"
  var systemAudio = "Sound"
  var camera = "Camera"
  var countdown = "Timer"
  var capture = "Capture"
  var record = "Record"
  var close = "Close"
  var stop = "Stop recording"
  var pause = "Pause"
  var resume = "Resume"
  var restart = "Start over"
  var mute = "Mute the microphone"
  var unmute = "Unmute the microphone"
  var restartQuestion = "Start over?"
  var discardQuestion = "Discard?"

  init() {}

  init(from decoder: Decoder) throws {
    let words = try decoder.singleValueContainer().decode([String: String?].self)
    func take(_ key: String, _ path: WritableKeyPath<CaptureBarLabels, String>) {
      if let word = words[key] ?? nil, !word.isEmpty { self[keyPath: path] = word }
    }
    take("screenshot", \.screenshot)
    take("video", \.video)
    take("gif", \.gif)
    take("area", \.area)
    take("window", \.window)
    take("screen", \.screen)
    take("width", \.width)
    take("height", \.height)
    take("free", \.free)
    take("microphone", \.microphone)
    take("system_audio", \.systemAudio)
    take("camera", \.camera)
    take("countdown", \.countdown)
    take("capture", \.capture)
    take("record", \.record)
    take("close", \.close)
    take("stop", \.stop)
    take("pause", \.pause)
    take("resume", \.resume)
    take("restart", \.restart)
    take("mute", \.mute)
    take("unmute", \.unmute)
    take("restart_question", \.restartQuestion)
    take("discard_question", \.discardQuestion)
  }
}

/// The recording's controls.
enum CaptureControl: Equatable {
  case stop
  case pause
  case restart
  case mute
  case discard
  /// Yes to the question the controls ask.
  case confirm
  case keep
}

/// What the controls ask before throwing a recording away.
enum CaptureQuestion: Equatable {
  case restart
  case discard
}

struct CaptureControlsState: Equatable {
  var clock = "0:00"
  var paused = false
  var muted = false
  var asking: CaptureQuestion?
}
