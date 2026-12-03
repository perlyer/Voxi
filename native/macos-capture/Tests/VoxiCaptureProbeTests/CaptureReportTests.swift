import Foundation
import XCTest
@testable import VoxiCaptureProbe

final class CaptureReportTests: XCTestCase {
    func testUnavailableRMSValuesRemainPresentAsNullInJSON() throws {
        let report = CaptureReport(
            system_frames: 0,
            microphone_frames: 0,
            video_callbacks: 0,
            system_rms_dbfs: nil,
            microphone_rms_dbfs: nil,
            device_boundaries: [],
            errors: []
        )

        let data = try JSONEncoder().encode(report)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertTrue(json["system_rms_dbfs"] is NSNull)
        XCTAssertTrue(json["microphone_rms_dbfs"] is NSNull)
    }
}
