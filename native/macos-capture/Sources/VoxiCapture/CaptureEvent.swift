import CoreAudio
import Foundation

public enum CaptureOutputType: UInt32, CaseIterable, Sendable {
    case audio = 1
    case microphone = 2
}

public struct CapturePlan: Equatable, Sendable {
    public let outputTypes: [CaptureOutputType]
    public let systemSampleRate: Int
    public let excludesCurrentProcessAudio: Bool

    public static func productionDefault() -> Self {
        Self(outputTypes: [.audio, .microphone], systemSampleRate: 48_000, excludesCurrentProcessAudio: true)
    }
}

enum CaptureEventKind: UInt32 {
    case permissionDenied = 1, deviceChanged, formatChanged, gap, fatal, deviceObserved
}

enum DeviceChangeAction: Equatable {
    case none
    case boundaryOnly
    case rebindMicrophone
}

struct DeviceChangeState {
    private var inputEndpoint: AudioObjectID
    private var outputEndpoint: AudioObjectID

    init(inputEndpoint: AudioObjectID, outputEndpoint: AudioObjectID) {
        self.inputEndpoint = inputEndpoint
        self.outputEndpoint = outputEndpoint
    }

    mutating func observe(role: CaptureOutputType, endpointID: AudioObjectID) -> DeviceChangeAction {
        switch role {
        case .microphone:
            guard endpointID != inputEndpoint else { return .none }
            inputEndpoint = endpointID
            return .rebindMicrophone
        case .audio:
            guard endpointID != outputEndpoint else { return .none }
            outputEndpoint = endpointID
            return .boundaryOnly
        }
    }
}

public enum PcmConverter {
    public static func convertPlanarBytes(_ planes: [[Float]], channels: Int) -> [Float] {
        guard channels > 0, planes.count == channels, let frames = planes.first?.count,
              planes.allSatisfy({ $0.count == frames }) else { return [] }
        return (0..<frames).flatMap { frame in (0..<channels).map { planes[$0][frame] } }
    }
    public static func convertInterleaved(_ input: [Float], inputChannels: Int, outputChannels: Int) -> [Float] {
        guard inputChannels > 0, outputChannels > 0 else { return [] }
        return input.chunked(into: inputChannels).flatMap { frame in
            if outputChannels == 1 { return [frame.reduce(0, +) / Float(frame.count)] }
            return (0..<outputChannels).map { $0 < frame.count ? frame[$0] : 0 }
        }
    }

    public static func convertPlanar(_ input: [[Float]], outputChannels: Int) -> [Float] {
        guard let frames = input.first?.count, outputChannels > 0 else { return [] }
        if outputChannels == 1 {
            return (0..<frames).map { index in input.reduce(0) { $0 + $1[index] } / Float(input.count) }
        }
        return (0..<frames).flatMap { frame in (0..<outputChannels).map { channel in channel < input.count ? input[channel][frame] : 0 } }
    }

    public static func resample(_ input: [Float], channels: Int, inputRate: Double, outputRate: Double) -> [Float] {
        guard channels > 0, inputRate > 0, outputRate > 0, inputRate != outputRate else { return input }
        let frames = input.count / channels
        let outputFrames = Int((Double(frames) * outputRate / inputRate).rounded())
        return (0..<outputFrames).flatMap { outputFrame in
            let inputFrame = min(frames - 1, Int(Double(outputFrame) * inputRate / outputRate))
            return Array(input[(inputFrame * channels)..<(inputFrame * channels + channels)])
        }
    }
}

private extension Array {
    func chunked(into size: Int) -> [[Element]] {
        stride(from: 0, to: count - (count % size), by: size).map { Array(self[$0..<$0 + size]) }
    }
}

public final class DeviceBoundaryTracker {
    private var deviceID: String?
    public init(initialDeviceID: String?) { deviceID = initialDeviceID }
    public func installBaseline(defaultDeviceID: String?) { deviceID = defaultDeviceID }
    public func update(defaultDeviceID: String?) -> Bool {
        guard deviceID != defaultDeviceID else { return false }
        deviceID = defaultDeviceID
        return true
    }
}

public struct PcmLayout {
    private let isFloat32: Bool
    private let channels: Int
    private let interleaved: Bool
    private let bytesPerFrame: Int
    public var isSupported: Bool {
        isFloat32 && channels > 0 && channels <= 32 && bytesPerFrame == (interleaved ? channels * 4 : 4)
    }
    public static func float32(channels: Int, interleaved: Bool, bytesPerFrame: Int) -> Self { Self(isFloat32: true, channels: channels, interleaved: interleaved, bytesPerFrame: bytesPerFrame) }
    public static func signedInteger(channels: Int) -> Self { Self(isFloat32: false, channels: channels, interleaved: true, bytesPerFrame: channels * 2) }
}
