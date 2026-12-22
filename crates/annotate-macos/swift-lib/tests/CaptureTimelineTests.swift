import XCTest

@testable import AnnotateMacOS

final class CaptureTimelineTests: XCTestCase {
  func testPausesAreTakenOutOfTheMovie() {
    var clock = CaptureMovieClock(start: 10)
    XCTAssertNil(clock.movie(9))
    XCTAssertEqual(clock.movie(12), 2)
    clock.pause(13)
    XCTAssertNil(clock.movie(14))
    XCTAssertEqual(clock.elapsed(20), 3)
    clock.resume(23)
    // Sound from inside the pause that arrives after it stays out.
    XCTAssertNil(clock.movie(20))
    XCTAssertEqual(clock.movie(24), 4)
    XCTAssertEqual(clock.elapsed(24), 4)
  }

  func testTwoSourcesBecomeOneTrack() {
    var mixer = CaptureMixer(sources: ["mic", "system"])
    mixer.push("mic", at: 0, [0.25, 0.25, 0.25, 0.25])
    XCTAssertNil(mixer.pull(now: 2))
    mixer.push("system", at: 0, [0.5, 0.5])
    let first = mixer.pull(now: 2)
    XCTAssertEqual(first?.frame, 0)
    XCTAssertEqual(first?.samples, [0.75, 0.75])
    let rest = mixer.pull(now: 3, all: true)
    XCTAssertEqual(rest?.frame, 1)
    XCTAssertEqual(rest?.samples, [0.25, 0.25, 0, 0])
  }

  func testASilentSourceIsNotWaitedForForever() {
    var mixer = CaptureMixer(sources: ["mic", "system"])
    let second = [Float](repeating: 0.1, count: CaptureMixer.rate * 2)
    mixer.push("mic", at: 0, second)
    let pulled = mixer.pull(now: CaptureMixer.rate)
    XCTAssertEqual(pulled?.samples.count, (CaptureMixer.rate - CaptureMixer.patience) * 2)
    // What comes later than that is dropped, not written over.
    mixer.push("system", at: 0, [1, 1])
    XCTAssertEqual(mixer.pull(now: CaptureMixer.rate, all: true)?.samples.first, 0.1)
  }

  func testASourcesWobblingTimesLeaveNoGap() {
    var mixer = CaptureMixer(sources: ["mic"])
    mixer.push("mic", at: 0, [Float](repeating: 0.5, count: 960))
    mixer.push("mic", at: 500, [Float](repeating: 0.5, count: 960))
    XCTAssertEqual(mixer.pull(now: 960)?.samples, [Float](repeating: 0.5, count: 1920))
  }
}

final class CapturePauseTests: XCTestCase {
  func testTheControlsClockStopsWhilePausedAndTheLimitCountsOnlyWhatRecords() {
    var machine = CaptureMachine()
    XCTAssertTrue(machine.reserve(.recording, annotateIdle: true, maxDuration: 10))
    XCTAssertTrue(machine.selected())
    XCTAssertTrue(machine.started(now: 100))
    machine.pause(now: 104)
    XCTAssertEqual(machine.elapsedMs(now: 150), 4000)
    XCTAssertEqual(machine.tick(now: 150), [])
    machine.resume(now: 200)
    XCTAssertEqual(machine.elapsedMs(now: 201), 5000)
    machine.ask(.restart, now: 201)
    XCTAssertEqual(machine.question, .restart)
    machine.restarted(now: 202)
    XCTAssertNil(machine.question)
    XCTAssertEqual(machine.elapsedMs(now: 203), 1000)
    XCTAssertEqual(machine.tick(now: 212), [.cap])
  }
}
