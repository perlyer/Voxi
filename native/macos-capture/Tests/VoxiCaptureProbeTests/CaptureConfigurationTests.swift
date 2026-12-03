import XCTest
@testable import VoxiCaptureProbe

final class CaptureConfigurationTests: XCTestCase {
    func testAudioOnlyConfigurationNeverRegistersScreenOutput() throws {
        let plan = CaptureConfiguration.plan(sampleRate: 48_000, systemChannels: 2)
        XCTAssertEqual(plan.outputs, [.systemAudio, .microphone])
        XCTAssertFalse(plan.outputs.contains(.screen))
        XCTAssertTrue(plan.excludesCurrentProcessAudio)
    }
}
