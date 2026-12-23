import AppIntents

// The actions of the Shortcuts app. Titles and descriptions are read by the compiler, so they
// have to be plain literals.

struct StartDictation: AppIntent {
  static let title: LocalizedStringResource = "Start Dictation"
  static let description = IntentDescription(
    "Starts a hands-free dictation into the app in front. Run Stop Dictation to finish it.")
  static let openAppWhenRun = false

  func perform() async throws -> some IntentResult {
    _ = try await Bridge.shared.run("start_dictation")
    return .result()
  }
}

struct StopDictation: AppIntent {
  static let title: LocalizedStringResource = "Stop Dictation"
  static let description = IntentDescription(
    "Finishes the dictation that is recording and types its text.")
  static let openAppWhenRun = false

  func perform() async throws -> some IntentResult {
    _ = try await Bridge.shared.run("stop_dictation")
    return .result()
  }
}

struct StartMeeting: AppIntent {
  static let title: LocalizedStringResource = "Start Meeting"
  static let description = IntentDescription(
    "Creates a note and starts recording a meeting into it.")
  static let openAppWhenRun = false

  func perform() async throws -> some IntentResult {
    _ = try await Bridge.shared.run("start_meeting")
    return .result()
  }
}

struct StopMeeting: AppIntent {
  static let title: LocalizedStringResource = "Stop Meeting"
  static let description = IntentDescription(
    "Stops recording the meeting.")
  static let openAppWhenRun = false

  func perform() async throws -> some IntentResult {
    _ = try await Bridge.shared.run("stop_meeting")
    return .result()
  }
}

struct GetLastDictation: AppIntent {
  static let title: LocalizedStringResource = "Get Last Dictation"
  static let description = IntentDescription(
    "Returns the text of your last dictation, waiting for it when it is still being transcribed.")
  static let openAppWhenRun = false

  func perform() async throws -> some IntentResult & ReturnsValue<String> {
    let text = try await Bridge.shared.run("last_dictation")
    return .result(value: text)
  }
}

let actions: [any AppIntent.Type] = [
  StartDictation.self, StopDictation.self, StartMeeting.self, StopMeeting.self,
  GetLastDictation.self,
]
