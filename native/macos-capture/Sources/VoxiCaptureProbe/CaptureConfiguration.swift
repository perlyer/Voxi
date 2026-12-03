public enum CaptureOutput: Equatable, Sendable {
    case systemAudio
    case microphone
    case screen
}

public struct CapturePlan: Equatable, Sendable {
    public let outputs: [CaptureOutput]
    public let sampleRate: Int
    public let systemChannels: Int
    public let excludesCurrentProcessAudio: Bool
}

public enum CaptureConfiguration {
    public static func plan(sampleRate: Int, systemChannels: Int) -> CapturePlan {
        CapturePlan(
            outputs: [.systemAudio, .microphone],
            sampleRate: sampleRate,
            systemChannels: systemChannels,
            excludesCurrentProcessAudio: true
        )
    }
}
