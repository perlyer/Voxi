import AVFoundation
import CoreAudio
import CoreMedia
import Foundation
import ScreenCaptureKit

public struct DeviceBoundary: Codable, Equatable, Sendable {
    public let kind: String
    public let previous_device_id: AudioDeviceID
    public let device_id: AudioDeviceID
    public let elapsed_seconds: Double
}

public struct CaptureReport: Codable, Equatable, Sendable {
    public let system_frames: Int
    public let microphone_frames: Int
    public let video_callbacks: Int
    public let system_rms_dbfs: Double?
    public let microphone_rms_dbfs: Double?
    public let device_boundaries: [DeviceBoundary]
    public let errors: [String]

    private enum CodingKeys: String, CodingKey {
        case system_frames
        case microphone_frames
        case video_callbacks
        case system_rms_dbfs
        case microphone_rms_dbfs
        case device_boundaries
        case errors
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(system_frames, forKey: .system_frames)
        try container.encode(microphone_frames, forKey: .microphone_frames)
        try container.encode(video_callbacks, forKey: .video_callbacks)
        if let system_rms_dbfs {
            try container.encode(system_rms_dbfs, forKey: .system_rms_dbfs)
        } else {
            try container.encodeNil(forKey: .system_rms_dbfs)
        }
        if let microphone_rms_dbfs {
            try container.encode(microphone_rms_dbfs, forKey: .microphone_rms_dbfs)
        } else {
            try container.encodeNil(forKey: .microphone_rms_dbfs)
        }
        try container.encode(device_boundaries, forKey: .device_boundaries)
        try container.encode(errors, forKey: .errors)
    }
}

public final class CaptureProbe: NSObject {
    private let requestedMicrophoneID: String?
    private let state = CaptureState()
    private var stream: SCStream?
    private var deviceMonitor: DeviceChangeMonitor?

    public init(requestedMicrophoneID: String? = nil) {
        self.requestedMicrophoneID = requestedMicrophoneID
    }

    public func run(seconds: Double) async -> CaptureReport {
        guard seconds > 0 else {
            state.append(error: "--seconds must be greater than zero")
            return state.report()
        }

        guard await microphoneAccessIsGranted() else {
            state.append(error: "microphone permission is not granted for this app bundle")
            return state.report()
        }

        do {
            let content = try await SCShareableContent.excludingDesktopWindows(
                false,
                onScreenWindowsOnly: false
            )
            guard let display = content.displays.first else {
                throw ProbeError.noDisplay
            }

            let plan = CaptureConfiguration.plan(sampleRate: 48_000, systemChannels: 2)
            let configuration = SCStreamConfiguration()
            configuration.capturesAudio = true
            configuration.captureMicrophone = true
            configuration.microphoneCaptureDeviceID = requestedMicrophoneID
                ?? AVCaptureDevice.default(for: .audio)?.uniqueID
            configuration.sampleRate = plan.sampleRate
            configuration.channelCount = plan.systemChannels
            configuration.excludesCurrentProcessAudio = plan.excludesCurrentProcessAudio

            let filter = SCContentFilter(display: display, excludingWindows: [])
            let stream = SCStream(filter: filter, configuration: configuration, delegate: self)
            self.stream = stream

            let systemQueue = DispatchQueue(label: "dev.voxi.capture-probe.system-audio")
            let microphoneQueue = DispatchQueue(label: "dev.voxi.capture-probe.microphone")
            try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: systemQueue)
            try stream.addStreamOutput(self, type: .microphone, sampleHandlerQueue: microphoneQueue)

            let deviceMonitor = DeviceChangeMonitor(state: state)
            self.deviceMonitor = deviceMonitor
            do {
                try deviceMonitor.start()
            } catch {
                state.append(error: "Core Audio device listener: \(error)")
            }

            try await stream.startCapture()
            try await Task.sleep(for: .seconds(seconds))
            try await stream.stopCapture()
            deviceMonitor.stop()
        } catch {
            state.append(error: String(describing: error))
            if let stream {
                try? await stream.stopCapture()
            }
            deviceMonitor?.stop()
        }

        stream = nil
        deviceMonitor = nil
        return state.report()
    }

    private func microphoneAccessIsGranted() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return true
        case .notDetermined:
            return await AVCaptureDevice.requestAccess(for: .audio)
        case .denied, .restricted:
            return false
        @unknown default:
            return false
        }
    }
}

extension CaptureProbe: SCStreamOutput {
    public func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of outputType: SCStreamOutputType
    ) {
        guard sampleBuffer.isValid, CMSampleBufferDataIsReady(sampleBuffer) else {
            state.append(error: "received an invalid or unready sample buffer for output type \(outputType.rawValue)")
            return
        }

        switch outputType {
        case .audio:
            state.recordSystemAudio(sampleBuffer)
        case .microphone:
            state.recordMicrophone(sampleBuffer)
        case .screen:
            state.recordUnexpectedVideoCallback()
        @unknown default:
            state.append(error: "received unknown stream output type \(outputType.rawValue)")
        }
    }
}

extension CaptureProbe: SCStreamDelegate {
    public func stream(_ stream: SCStream, didStopWithError error: any Error) {
        state.append(error: "SCStream stopped: \(error)")
    }
}

private enum ProbeError: LocalizedError {
    case noDisplay

    var errorDescription: String? {
        switch self {
        case .noDisplay:
            return "ScreenCaptureKit returned no shareable display"
        }
    }
}

private final class CaptureState {
    private struct Energy {
        var sumSquares = 0.0
        var sampleCount: UInt64 = 0

        var rmsDBFS: Double? {
            guard sampleCount > 0, sumSquares > 0 else {
                return nil
            }
            return 10 * log10(sumSquares / Double(sampleCount))
        }
    }

    private let lock = NSLock()
    private var systemFrames = 0
    private var microphoneFrames = 0
    private var videoCallbacks = 0
    private var systemEnergy = Energy()
    private var microphoneEnergy = Energy()
    private var boundaries: [DeviceBoundary] = []
    private var errors: [String] = []

    func recordSystemAudio(_ sampleBuffer: CMSampleBuffer) {
        let energy = Self.energy(in: sampleBuffer)
        lock.lock()
        defer { lock.unlock() }
        systemFrames += 1
        if let energy {
            systemEnergy.sumSquares += energy.sumSquares
            systemEnergy.sampleCount += energy.sampleCount
        } else {
            let error = "could not calculate RMS for a system-audio sample buffer"
            if !errors.contains(error) {
                errors.append(error)
            }
        }
    }

    func recordMicrophone(_ sampleBuffer: CMSampleBuffer) {
        let energy = Self.energy(in: sampleBuffer)
        lock.lock()
        defer { lock.unlock() }
        microphoneFrames += 1
        if let energy {
            microphoneEnergy.sumSquares += energy.sumSquares
            microphoneEnergy.sampleCount += energy.sampleCount
        } else {
            let error = "could not calculate RMS for a microphone sample buffer"
            if !errors.contains(error) {
                errors.append(error)
            }
        }
    }

    func recordUnexpectedVideoCallback() {
        lock.lock()
        videoCallbacks += 1
        lock.unlock()
    }

    func append(boundary: DeviceBoundary) {
        lock.lock()
        boundaries.append(boundary)
        lock.unlock()
    }

    func append(error: String) {
        lock.lock()
        if !errors.contains(error) {
            errors.append(error)
        }
        lock.unlock()
    }

    func report() -> CaptureReport {
        lock.lock()
        defer { lock.unlock() }
        return CaptureReport(
            system_frames: systemFrames,
            microphone_frames: microphoneFrames,
            video_callbacks: videoCallbacks,
            system_rms_dbfs: systemEnergy.rmsDBFS,
            microphone_rms_dbfs: microphoneEnergy.rmsDBFS,
            device_boundaries: boundaries,
            errors: errors
        )
    }

    private static func energy(in sampleBuffer: CMSampleBuffer) -> Energy? {
        guard let formatDescription = CMSampleBufferGetFormatDescription(sampleBuffer) else {
            return nil
        }
        let format = AVAudioFormat(cmAudioFormatDescription: formatDescription)

        let frameCount = AVAudioFrameCount(CMSampleBufferGetNumSamples(sampleBuffer))
        guard frameCount > 0, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frameCount) else {
            return nil
        }
        buffer.frameLength = frameCount
        let status = CMSampleBufferCopyPCMDataIntoAudioBufferList(
            sampleBuffer,
            at: 0,
            frameCount: Int32(frameCount),
            into: buffer.mutableAudioBufferList
        )
        guard status == noErr else {
            return nil
        }

        let channelCount = Int(format.channelCount)
        let frames = Int(frameCount)
        let stride = Int(buffer.stride)
        var energy = Energy()

        switch format.commonFormat {
        case .pcmFormatFloat64:
            let buffers = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
            for audioBuffer in buffers {
                guard let data = audioBuffer.mData else { continue }
                let samples = data.assumingMemoryBound(to: Double.self)
                let count = Int(audioBuffer.mDataByteSize) / MemoryLayout<Double>.size
                for index in 0..<count {
                    let sample = samples[index]
                    energy.sumSquares += sample * sample
                    energy.sampleCount += 1
                }
            }
        case .pcmFormatFloat32:
            guard let channels = buffer.floatChannelData else { return nil }
            for channel in 0..<channelCount {
                let samples = channels[channel]
                for frame in 0..<frames {
                    let sample = Double(samples[frame * stride])
                    energy.sumSquares += sample * sample
                    energy.sampleCount += 1
                }
            }
        case .pcmFormatInt16:
            guard let channels = buffer.int16ChannelData else { return nil }
            let scale = Double(Int16.max)
            for channel in 0..<channelCount {
                let samples = channels[channel]
                for frame in 0..<frames {
                    let sample = Double(samples[frame * stride]) / scale
                    energy.sumSquares += sample * sample
                    energy.sampleCount += 1
                }
            }
        case .pcmFormatInt32:
            guard let channels = buffer.int32ChannelData else { return nil }
            let scale = Double(Int32.max)
            for channel in 0..<channelCount {
                let samples = channels[channel]
                for frame in 0..<frames {
                    let sample = Double(samples[frame * stride]) / scale
                    energy.sumSquares += sample * sample
                    energy.sampleCount += 1
                }
            }
        case .otherFormat:
            return nil
        @unknown default:
            return nil
        }

        return energy
    }
}

private final class DeviceChangeMonitor {
    private enum Kind: String {
        case output
        case input
    }

    private let queue = DispatchQueue(label: "dev.voxi.capture-probe.device-boundaries")
    private let state: CaptureState
    private let startedAt = ProcessInfo.processInfo.systemUptime
    private var currentOutput: AudioDeviceID = kAudioObjectUnknown
    private var currentInput: AudioDeviceID = kAudioObjectUnknown
    private var outputListener: AudioObjectPropertyListenerBlock?
    private var inputListener: AudioObjectPropertyListenerBlock?
    private var isStarted = false

    init(state: CaptureState) {
        self.state = state
    }

    func start() throws {
        guard !isStarted else { return }
        currentOutput = try Self.defaultDevice(selector: kAudioHardwarePropertyDefaultOutputDevice)
        currentInput = try Self.defaultDevice(selector: kAudioHardwarePropertyDefaultInputDevice)

        let outputListener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.recordChange(kind: .output)
        }
        let inputListener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.recordChange(kind: .input)
        }

        var outputAddress = Self.address(selector: kAudioHardwarePropertyDefaultOutputDevice)
        var inputAddress = Self.address(selector: kAudioHardwarePropertyDefaultInputDevice)
        let outputStatus = AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject),
            &outputAddress,
            queue,
            outputListener
        )
        guard outputStatus == noErr else {
            throw DeviceMonitorError.listenerRegistration(selector: "default output", status: outputStatus)
        }

        let inputStatus = AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject),
            &inputAddress,
            queue,
            inputListener
        )
        guard inputStatus == noErr else {
            _ = AudioObjectRemovePropertyListenerBlock(
                AudioObjectID(kAudioObjectSystemObject),
                &outputAddress,
                queue,
                outputListener
            )
            throw DeviceMonitorError.listenerRegistration(selector: "default input", status: inputStatus)
        }

        self.outputListener = outputListener
        self.inputListener = inputListener
        isStarted = true
    }

    func stop() {
        guard isStarted else { return }
        var outputAddress = Self.address(selector: kAudioHardwarePropertyDefaultOutputDevice)
        var inputAddress = Self.address(selector: kAudioHardwarePropertyDefaultInputDevice)
        if let outputListener {
            let status = AudioObjectRemovePropertyListenerBlock(
                AudioObjectID(kAudioObjectSystemObject),
                &outputAddress,
                queue,
                outputListener
            )
            if status != noErr {
                state.append(error: "could not remove default-output listener (OSStatus \(status))")
            }
        }
        if let inputListener {
            let status = AudioObjectRemovePropertyListenerBlock(
                AudioObjectID(kAudioObjectSystemObject),
                &inputAddress,
                queue,
                inputListener
            )
            if status != noErr {
                state.append(error: "could not remove default-input listener (OSStatus \(status))")
            }
        }
        isStarted = false
    }

    private func recordChange(kind: Kind) {
        let selector: AudioObjectPropertySelector
        let previous: AudioDeviceID
        switch kind {
        case .output:
            selector = kAudioHardwarePropertyDefaultOutputDevice
            previous = currentOutput
        case .input:
            selector = kAudioHardwarePropertyDefaultInputDevice
            previous = currentInput
        }

        do {
            let device = try Self.defaultDevice(selector: selector)
            guard device != previous else { return }
            switch kind {
            case .output:
                currentOutput = device
            case .input:
                currentInput = device
            }
            state.append(
                boundary: DeviceBoundary(
                    kind: kind.rawValue,
                    previous_device_id: previous,
                    device_id: device,
                    elapsed_seconds: ProcessInfo.processInfo.systemUptime - startedAt
                )
            )
        } catch {
            state.append(error: "Core Audio \(kind.rawValue) device change: \(error)")
        }
    }

    private static func address(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
    }

    private static func defaultDevice(selector: AudioObjectPropertySelector) throws -> AudioDeviceID {
        var address = address(selector: selector)
        var device = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        let status = AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject),
            &address,
            0,
            nil,
            &size,
            &device
        )
        guard status == noErr else {
            throw DeviceMonitorError.deviceLookup(status: status)
        }
        return device
    }
}

private enum DeviceMonitorError: LocalizedError {
    case listenerRegistration(selector: String, status: OSStatus)
    case deviceLookup(status: OSStatus)

    var errorDescription: String? {
        switch self {
        case let .listenerRegistration(selector, status):
            return "could not register \(selector) listener (OSStatus \(status))"
        case let .deviceLookup(status):
            return "could not read default device (OSStatus \(status))"
        }
    }
}
