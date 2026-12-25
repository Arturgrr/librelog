// A recording's edit as plain data and arithmetic: which parts stay, the
// background around the picture and the zooms. The desktop app's preview
// (`apps/desktop/src/capture/video/layout.ts`) does the same sums, and both
// are tested with the same numbers.

import CoreGraphics
import Foundation

/// A part of the movie that stays, in its own milliseconds.
struct CaptureClip: Codable, Equatable {
  var startMs: Double
  var endMs: Double

  enum CodingKeys: String, CodingKey {
    case startMs = "start_ms"
    case endMs = "end_ms"
  }
}

struct CaptureZoom: Codable, Equatable {
  var startMs: Double
  var endMs: Double
  /// 1 for none.
  var scale: Double
  /// The point it closes in on, 0 to 1 from the picture's top-left corner.
  var x: Double
  var y: Double

  enum CodingKeys: String, CodingKey {
    case startMs = "start_ms"
    case endMs = "end_ms"
    case scale
    case x
    case y
  }
}

struct CaptureBackdrop: Codable, Equatable {
  /// "#rrggbb" colours: none for no background, one for a plain one, two
  /// or more for a gradient.
  var colors: [String] = []
  /// Degrees, as CSS counts them: 180 goes down.
  var angle: Double = 135
  /// A picture instead of the colours.
  var image: String?
  /// Space around the picture, as a share of the output's shorter side.
  var padding: Double = 0
  /// The picture's corners, as a share of its shorter side.
  var radius: Double = 0
  /// 0 to 1.
  var shadow: Double = 0

  var isNone: Bool { colors.isEmpty && image == nil }
}

struct CaptureExportRequest: Decodable {
  var video: String
  var outPath: String
  /// The movie's size, in pixels.
  var width: Int
  var height: Int
  var fps: Int
  var hevc: Bool?
  var clips: [CaptureClip]
  var zooms: [CaptureZoom]
  var backdrop: CaptureBackdrop
  var muted: Bool?
  /// What the recording kept apart; a recording without any is only
  /// `video`.
  var parts: CaptureParts?
  var volumes: CaptureVolumes?
  /// Where the edit put the camera; as recorded without it.
  var camera: CaptureCameraPlace?
  var cameraMoves: [CaptureCameraMove]?
  var cameraHidden: Bool?
  /// Shown in the movie; empty for none.
  var clicks: [CaptureClick]?
  var keys: [CaptureKeyPress]?

  enum CodingKeys: String, CodingKey {
    case parts
    case volumes
    case camera
    case cameraMoves = "camera_moves"
    case cameraHidden = "camera_hidden"
    case clicks
    case keys
    case video
    case outPath = "out_path"
    case width
    case height
    case fps
    case hevc
    case clips
    case zooms
    case backdrop
    case muted
  }

  func problem() -> AnnotateFailure? {
    guard video.hasPrefix("/"), outPath.hasPrefix("/") else {
      return AnnotateFailure(.invalidArgument, "video and out_path must be absolute paths")
    }
    let kept = [parts?.screen, parts?.camera, parts?.microphone, parts?.system]
    guard kept.allSatisfy({ $0?.hasPrefix("/") ?? true }) else {
      return AnnotateFailure(.invalidArgument, "parts must be absolute paths")
    }
    guard width >= 2, height >= 2, width <= 8192, height <= 8192 else {
      return AnnotateFailure(.invalidArgument, "the size must be 2 to 8192 pixels a side")
    }
    guard clips.contains(where: { $0.endMs > $0.startMs }) else {
      return AnnotateFailure(.invalidArgument, "nothing of the movie is left")
    }
    return nil
  }
}

/// One sound of an export and how loud it is.
struct CaptureSound: Equatable {
  var path: String
  var gain: Float
}

extension CaptureExportRequest {
  /// The picture everything is drawn on: without the camera when the
  /// camera's own file is there to put back.
  var picturePath: String { hasCamera ? parts?.screen ?? video : video }

  private var hasCamera: Bool { parts?.screen != nil && parts?.camera != nil }

  /// The camera's file, when it still has to be drawn.
  var cameraPath: String? { hasCamera && cameraHidden != true ? parts?.camera : nil }

  /// The sounds that are heard: both tracks when they were kept apart,
  /// the movie's own otherwise.
  var sounds: [CaptureSound] {
    if muted == true { return [] }
    let all: [CaptureSound]
    if let microphone = parts?.microphone, let system = parts?.system {
      all = [
        CaptureSound(path: microphone, gain: CaptureVolumes.gain(volumes?.microphone)),
        CaptureSound(path: system, gain: CaptureVolumes.gain(volumes?.system)),
      ]
    } else {
      all = [CaptureSound(path: video, gain: CaptureVolumes.gain(volumes?.sound))]
    }
    return all.filter { $0.gain > 0 }
  }
}

struct CaptureExportReply: Codable, Equatable {
  var path: String
  var widthPx: Int
  var heightPx: Int
  var durationMs: Int

  enum CodingKeys: String, CodingKey {
    case path
    case widthPx = "width_px"
    case heightPx = "height_px"
    case durationMs = "duration_ms"
  }
}

enum CaptureEdit {
  /// How long a zoom takes to close in, and to open again.
  static let ramp: Double = 600
  /// The full shadow: its blur and drop as shares of the output's shorter
  /// side, and how dark it is.
  static let shadowBlur: CGFloat = 0.06
  static let shadowDrop: CGFloat = 0.02
  static let shadowAlpha: Double = 0.6

  /// Where the picture goes in an output of `output` size: its shape kept,
  /// centred, `padding` of the shorter side around it at least.
  static func frame(video: CGSize, output: CGSize, padding: Double) -> CGRect {
    let inset = CGFloat(min(max(padding, 0), 0.4)) * min(output.width, output.height)
    let room = CGSize(width: output.width - 2 * inset, height: output.height - 2 * inset)
    guard video.width > 0, video.height > 0 else { return .zero }
    let fit = min(room.width / video.width, room.height / video.height)
    let size = CGSize(width: video.width * fit, height: video.height * fit)
    return CGRect(
      x: (output.width - size.width) / 2, y: (output.height - size.height) / 2,
      width: size.width, height: size.height)
  }

  static func ease(_ t: Double) -> Double {
    let t = min(max(t, 0), 1)
    return t * t * (3 - 2 * t)
  }

  /// How far in `zoom` is at `ms`, 0 to 1. A short one has shorter ramps.
  static func amount(_ zoom: CaptureZoom, at ms: Double) -> Double {
    guard ms > zoom.startMs, ms < zoom.endMs else { return 0 }
    let ramp = min(Self.ramp, (zoom.endMs - zoom.startMs) / 2)
    guard ramp > 0 else { return 0 }
    return ease(min((ms - zoom.startMs) / ramp, (zoom.endMs - ms) / ramp))
  }

  /// The part of the picture that shows at `ms`, 0 to 1 from its top-left
  /// corner.
  static func viewport(_ zooms: [CaptureZoom], at ms: Double) -> CGRect {
    guard let zoom = zooms.first(where: { ms > $0.startMs && ms < $0.endMs }) else {
      return CGRect(x: 0, y: 0, width: 1, height: 1)
    }
    let scale = 1 + (min(max(zoom.scale, 1), 5) - 1) * amount(zoom, at: ms)
    let side = 1 / scale
    func start(_ focus: Double) -> Double { min(max(focus - side / 2, 0), 1 - side) }
    return CGRect(x: start(zoom.x), y: start(zoom.y), width: side, height: side)
  }

  /// The clips worth keeping, in order, on a movie `duration` long.
  static func kept(_ clips: [CaptureClip], duration: Double) -> [CaptureClip] {
    clips.map {
      CaptureClip(startMs: min(max($0.startMs, 0), duration), endMs: min($0.endMs, duration))
    }.filter { $0.endMs - $0.startMs >= 1 }
  }

  /// The movie's own time at `ms` of the edited one.
  static func source(_ clips: [CaptureClip], at ms: Double) -> Double {
    var left = ms
    for clip in clips {
      let length = clip.endMs - clip.startMs
      if left < length { return clip.startMs + left }
      left -= length
    }
    return clips.last?.endMs ?? ms
  }

  /// "#rrggbb" as red, green and blue from 0 to 1; black when unreadable.
  static func color(_ hex: String) -> (r: Double, g: Double, b: Double) {
    let digits = hex.hasPrefix("#") ? String(hex.dropFirst()) : hex
    guard digits.count == 6, let value = Int(digits, radix: 16) else { return (0, 0, 0) }
    return (
      Double(value >> 16 & 255) / 255, Double(value >> 8 & 255) / 255, Double(value & 255) / 255
    )
  }

  /// The ends of a gradient at `angle` over `size`, as CSS lays them, from
  /// the top-left corner.
  static func gradient(angle: Double, size: CGSize) -> (from: CGPoint, to: CGPoint) {
    let radians = angle * .pi / 180
    let (dx, dy) = (CGFloat(sin(radians)), CGFloat(-cos(radians)))
    let half = (abs(size.width * dx) + abs(size.height * dy)) / 2
    let middle = CGPoint(x: size.width / 2, y: size.height / 2)
    return (
      CGPoint(x: middle.x - dx * half, y: middle.y - dy * half),
      CGPoint(x: middle.x + dx * half, y: middle.y + dy * half)
    )
  }
}

/// How far an export is; nil when there is none.
struct CaptureExportProgress: Codable, Equatable {
  var progress: Double?
}
