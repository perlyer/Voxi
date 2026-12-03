import AVFoundation
import CoreMedia
import CoreAudio
import Foundation
import ScreenCaptureKit

public typealias VoxiCaptureEventCallback = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32, UInt64, UInt32, UInt32, UInt64) -> Void
public typealias VoxiCapturePcmCallback = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<Float>?, UInt32, UInt64, UInt64) -> Void

protocol CaptureStream: AnyObject {
    func startCapture() async throws
    func stopCapture() async throws
}

extension SCStream: CaptureStream {}

protocol CaptureStreamFactory: AnyObject {
    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream
    func initialStream(microphoneID: String) -> (any CaptureStream)?
}

protocol AudioPropertyListenerRegistrar: AnyObject {
    func add(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus
    func remove(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus
}

protocol CaptureSessionCallbacks: AnyObject {
    var context: UnsafeMutableRawPointer? { get }
    var eventCallback: VoxiCaptureEventCallback { get }
    var pcmCallback: VoxiCapturePcmCallback { get }
}

extension CaptureStreamFactory {
    func initialStream(microphoneID: String) -> (any CaptureStream)? { nil }
}

private final class SystemCaptureStreamFactory: CaptureStreamFactory {
    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        guard let display = content.displays.first else { throw CaptureStreamFactoryError.noDisplay }
        let configuration = SCStreamConfiguration()
        let plan = CapturePlan.productionDefault()
        configuration.capturesAudio = true
        configuration.captureMicrophone = true
        configuration.excludesCurrentProcessAudio = plan.excludesCurrentProcessAudio
        configuration.sampleRate = plan.systemSampleRate
        configuration.microphoneCaptureDeviceID = microphoneID
        let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: configuration, delegate: nil)
        try stream.addStreamOutput(output, type: .audio, sampleHandlerQueue: queue)
        try stream.addStreamOutput(output, type: .microphone, sampleHandlerQueue: queue)
        return stream
    }
}

private final class CoreAudioPropertyListenerRegistrar: AudioPropertyListenerRegistrar {
    func add(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, listener)
    }

    func remove(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue, listener)
    }
}

private enum CaptureStreamFactoryError: Error { case noDisplay }

enum CaptureSessionEvent: Equatable {
    case deviceChanged(role: CaptureOutputType, endpointID: AudioObjectID)
    case gap(role: CaptureOutputType, timestamp: UInt64)

    func isGap(for role: CaptureOutputType) -> Bool {
        if case let .gap(eventRole, _) = self { return eventRole == role }
        return false
    }

    var gapTimestamp: UInt64? {
        if case let .gap(_, timestamp) = self { return timestamp }
        return nil
    }
}

final class CaptureSession: NSObject, SCStreamOutput, @unchecked Sendable {
    private enum LifecycleState {
        case stopped
        case starting
        case running
        case stopping
        case stopFailed
    }

    private let context: UnsafeMutableRawPointer?
    private let eventCallback: VoxiCaptureEventCallback
    private let pcmCallback: VoxiCapturePcmCallback
    private var stream: (any CaptureStream)?
    private let streamFactory: CaptureStreamFactory
    private let listenerRegistrar: AudioPropertyListenerRegistrar
    private var lastTimestamp = [UInt32: UInt64]()
    private var lastFormat = [UInt32: (sampleRate: UInt32, channels: UInt32)]()
    private var generation: UInt64 = 0
    private var microphonePcmArmed = false
    private var activeOutputStream: ObjectIdentifier?
    // One serial queue owns timestamp/format state for both ScreenCaptureKit outputs.
    private let outputStateQueue = DispatchQueue(label: "dev.voxi.capture.output-state")
    // This queue is the single lifecycle owner: it serializes start, stop, rebind,
    // and observer transitions while asynchronous ScreenCaptureKit calls complete.
    private let lifecycleQueue = DispatchQueue(label: "dev.voxi.capture.lifecycle")
    private let deviceObserverQueue = DispatchQueue(label: "dev.voxi.capture.device-observer")
    private var inputDeviceObserverInstalled = false
    private var inputDeviceObserver: AudioObjectPropertyListenerBlock?
    private var outputDeviceObserver: AudioObjectPropertyListenerBlock?
    private var deviceChangeState = DeviceChangeState(inputEndpoint: kAudioObjectUnknown, outputEndpoint: kAudioObjectUnknown)
    private var lifecycleState: LifecycleState = .stopped
    private(set) var events = [CaptureSessionEvent]()

    init(context: UnsafeMutableRawPointer?, eventCallback: @escaping VoxiCaptureEventCallback, pcmCallback: @escaping VoxiCapturePcmCallback, streamFactory: CaptureStreamFactory = SystemCaptureStreamFactory(), listenerRegistrar: AudioPropertyListenerRegistrar = CoreAudioPropertyListenerRegistrar()) {
        self.context = context
        self.eventCallback = eventCallback
        self.pcmCallback = pcmCallback
        self.streamFactory = streamFactory
        self.listenerRegistrar = listenerRegistrar
    }

    static func forTesting(
        factory: CaptureStreamFactory,
        initialInputID: String,
        callbacks: (any CaptureSessionCallbacks)? = nil,
        listenerRegistrar: AudioPropertyListenerRegistrar = CoreAudioPropertyListenerRegistrar()
    ) async -> CaptureSession {
        let session = CaptureSession(
            context: callbacks?.context,
            eventCallback: callbacks?.eventCallback ?? { _, _, _, _, _, _, _ in },
            pcmCallback: callbacks?.pcmCallback ?? { _, _, _, _, _, _ in },
            streamFactory: factory,
            listenerRegistrar: listenerRegistrar
        )
        guard let stream = factory.initialStream(microphoneID: initialInputID) else { return session }
        session.stream = stream
        session.outputStateQueue.sync {
            session.generation = 1
            session.microphonePcmArmed = true
            session.activeOutputStream = ObjectIdentifier(stream)
        }
        do {
            try await stream.startCapture()
            session.lifecycleState = .running
        } catch {
            do {
                try await session.stopAndQuiesce(stream)
                session.stream = nil
                session.lifecycleState = .stopped
            } catch {
                session.lifecycleState = .stopFailed
            }
        }
        return session
    }

    func start() -> Int32 {
        lifecycleQueue.sync { startCaptureSynchronously() }
    }

    func stop() -> Int32 {
        lifecycleQueue.sync { stopCaptureSynchronously() }
    }

    var hasActiveStreamForTesting: Bool {
        lifecycleQueue.sync { stream != nil }
    }

    private func startCaptureSynchronously() -> Int32 {
        guard stream == nil, lifecycleState == .stopped else { return -3 }
        lifecycleState = .starting
        let finished = DispatchSemaphore(value: 0)
        var result: Int32 = -2
        Task { [self] in
            result = await startCapture()
            finished.signal()
        }
        finished.wait()
        return result
    }

    private func stopCaptureSynchronously() -> Int32 {
        guard let stream else {
            removeDeviceObserver()
            lifecycleState = .stopped
            return 0
        }
        lifecycleState = .stopping
        let stopped = DispatchSemaphore(value: 0)
        var result: Int32 = -20
        Task { [self] in
            do {
                try await stopAndQuiesce(stream)
                result = 0
            } catch {
                result = -20
            }
            stopped.signal()
        }
        stopped.wait()
        guard result == 0 else {
            lifecycleState = .stopFailed
            return result
        }
        self.stream = nil
        removeDeviceObserver()
        lifecycleState = .stopped
        return 0
    }

    private func startCapture() async -> Int32 {
        guard await microphoneAccessIsGranted() else {
            emit(.permissionDenied, role: 0, timestamp: 0)
            lifecycleState = .stopped
            return -10
        }
        guard let microphoneID = AVCaptureDevice.default(for: .audio)?.uniqueID else {
            emit(.fatal, role: 0, timestamp: 0, detail: 1)
            lifecycleState = .stopped
            return -11
        }
        let stream: any CaptureStream
        do {
            stream = try await streamFactory.make(microphoneID: microphoneID, output: self, queue: outputStateQueue)
        } catch {
            emit(.fatal, role: 0, timestamp: 0, detail: 2)
            lifecycleState = .stopped
            return -12
        }
        self.stream = stream
        outputStateQueue.sync {
            self.generation = 1
            self.microphonePcmArmed = true
            self.activeOutputStream = ObjectIdentifier(stream)
        }
        do {
            try await stream.startCapture()
        } catch {
            emit(.fatal, role: 0, timestamp: 0, detail: 2)
            do {
                try await stopAndQuiesce(stream)
                self.stream = nil
                lifecycleState = .stopped
            } catch {
                lifecycleState = .stopFailed
            }
            return -12
        }
        guard installDeviceObserver() else {
            do {
                try await stopAndQuiesce(stream)
                self.stream = nil
                lifecycleState = .stopped
            } catch {
                lifecycleState = .stopFailed
            }
            return -13
        }
        lifecycleState = .running
        return 0
    }

    private func microphoneAccessIsGranted() async -> Bool {
        if AVCaptureDevice.authorizationStatus(for: .audio) == .authorized { return true }
        return await AVCaptureDevice.requestAccess(for: .audio)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of outputType: SCStreamOutputType) {
        guard sampleBuffer.isValid, CMSampleBufferDataIsReady(sampleBuffer) else { emit(.gap, role: role(outputType), timestamp: 0); return }
        guard outputType == .audio || outputType == .microphone else { return }
        guard acceptsPcm(from: ObjectIdentifier(stream), role: role(outputType)) else { return }
        let timestamp = UInt64(max(0, CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sampleBuffer)) * 1_000_000_000))
        let outputRole = role(outputType)
        if let previous = lastTimestamp[outputRole], timestamp > previous + 1_000_000_000 { emit(.gap, role: outputRole, timestamp: timestamp) }
        lastTimestamp[outputRole] = timestamp
        emitFormatIfChanged(sampleBuffer, role: outputRole, timestamp: timestamp)
        copyPcm(sampleBuffer, role: outputRole, timestamp: timestamp)
    }

    private func copyPcm(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer), let format = CMAudioFormatDescriptionGetStreamBasicDescription(description) else { emit(.fatal, role: role, timestamp: timestamp, detail: 3); return }
        guard AudioBufferListPcmExtractor.supports(format.pointee) else { emit(.fatal, role: role, timestamp: timestamp, detail: 4); return }
        guard let native = AudioBufferListPcmExtractor.copySamples(from: sampleBuffer, format: format.pointee) else { emit(.fatal, role: role, timestamp: timestamp, detail: 7); return }
        guard !native.isEmpty else { return }
        let channels = Int(format.pointee.mChannelsPerFrame)
        let canonicalChannels = role == CaptureOutputType.audio.rawValue ? 2 : 1
        let converted = PcmConverter.convertInterleaved(native, inputChannels: channels, outputChannels: canonicalChannels)
        let resampled = PcmConverter.resample(converted, channels: canonicalChannels, inputRate: format.pointee.mSampleRate, outputRate: 48_000)
        resampled.withUnsafeBufferPointer { pcmCallback(context, role, $0.baseAddress, UInt32($0.count), timestamp, generation) }
    }

    private func emitFormatIfChanged(_ sampleBuffer: CMSampleBuffer, role: UInt32, timestamp: UInt64) {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer), let format = CMAudioFormatDescriptionGetStreamBasicDescription(description) else { return }
        let value = (UInt32(format.pointee.mSampleRate), format.pointee.mChannelsPerFrame)
        guard lastFormat[role]?.sampleRate != value.0 || lastFormat[role]?.channels != value.1 else { return }
        lastFormat[role] = value
        emit(.formatChanged, role: role, timestamp: timestamp, detail: value.0, channels: value.1)
    }

    private func role(_ type: SCStreamOutputType) -> UInt32 { type == .audio ? CaptureOutputType.audio.rawValue : CaptureOutputType.microphone.rawValue }
    // This is the sole ownership/arming decision for production SCStream callbacks and the
    // minimal test delivery seam. It runs on outputStateQueue in both cases.
    private func acceptsPcm(from source: ObjectIdentifier, role: UInt32) -> Bool {
        guard activeOutputStream == source else { return false }
        return role != CaptureOutputType.microphone.rawValue || microphonePcmArmed
    }
    private func emit(_ kind: CaptureEventKind, role: UInt32, timestamp: UInt64, detail: UInt32 = 0, channels: UInt32 = 0) { eventCallback(context, kind.rawValue, role, timestamp, detail, channels, generation) }

    private func installDeviceObserver() -> Bool {
        guard !inputDeviceObserverInstalled else { return true }
        deviceChangeState = DeviceChangeState(inputEndpoint: Self.defaultInputDeviceID(), outputEndpoint: Self.defaultOutputDeviceID())
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        let observer: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.lifecycleQueue.async { [weak self] in self?.observeInputDeviceChange() }
        }
        inputDeviceObserver = observer
        guard listenerRegistrar.add(address: &address, queue: deviceObserverQueue, listener: observer) == noErr else {
            emit(.fatal, role: 0, timestamp: 0, detail: 5)
            inputDeviceObserver = nil
            return false
        }
        var outputAddress = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        let outputObserver: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.lifecycleQueue.async { [weak self] in self?.observeOutputDeviceChange() }
        }
        outputDeviceObserver = outputObserver
        guard listenerRegistrar.add(address: &outputAddress, queue: deviceObserverQueue, listener: outputObserver) == noErr else {
            _ = listenerRegistrar.remove(address: &address, queue: deviceObserverQueue, listener: observer)
            inputDeviceObserver = nil
            outputDeviceObserver = nil
            emit(.fatal, role: 0, timestamp: 0, detail: 6)
            return false
        }
        inputDeviceObserverInstalled = true
        return true
    }

    private func removeDeviceObserver() {
        guard inputDeviceObserverInstalled else { return }
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        if let inputDeviceObserver {
            _ = listenerRegistrar.remove(address: &address, queue: deviceObserverQueue, listener: inputDeviceObserver)
        }
        var outputAddress = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        if let outputDeviceObserver {
            _ = listenerRegistrar.remove(address: &outputAddress, queue: deviceObserverQueue, listener: outputDeviceObserver)
        }
        inputDeviceObserver = nil
        outputDeviceObserver = nil
        inputDeviceObserverInstalled = false
    }

    func installDeviceObserverForTesting() -> Bool {
        installDeviceObserver()
    }

    func removeDeviceObserverForTesting() {
        removeDeviceObserver()
    }

    private func observeInputDeviceChange() {
        guard lifecycleState == .running else { return }
        let endpointID = Self.defaultInputDeviceID()
        emit(.deviceObserved, role: CaptureOutputType.microphone.rawValue, timestamp: 0, detail: endpointID)
        guard deviceChangeState.observe(role: .microphone, endpointID: endpointID) == .rebindMicrophone else { return }
        guard let microphoneID = AVCaptureDevice.default(for: .audio)?.uniqueID else {
            microphoneUnavailable()
            return
        }
        rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID)
    }

    private func observeOutputDeviceChange() {
        guard lifecycleState == .running else { return }
        let endpointID = Self.defaultOutputDeviceID()
        emit(.deviceObserved, role: CaptureOutputType.audio.rawValue, timestamp: 0, detail: endpointID)
        guard deviceChangeState.observe(role: .audio, endpointID: endpointID) == .boundaryOnly else { return }
        emit(.deviceChanged, role: CaptureOutputType.audio.rawValue, timestamp: 0, detail: endpointID)
        events.append(.deviceChanged(role: .audio, endpointID: endpointID))
    }

    func rebindMicrophoneForTesting(to microphoneID: String, endpointID: AudioObjectID) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            lifecycleQueue.async { [weak self] in
                guard let self else { continuation.resume(throwing: CancellationError()); return }
                self.rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID, completion: continuation)
            }
        }
    }

    func microphoneUnavailableForTesting() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            lifecycleQueue.async { [weak self] in
                self?.microphoneUnavailable()
                continuation.resume()
            }
        }
    }

    private func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID) {
        rebindMicrophone(microphoneID: microphoneID, endpointID: endpointID, completion: nil)
    }

    private func rebindMicrophone(microphoneID: String, endpointID: AudioObjectID, completion: CheckedContinuation<Void, Error>?) {
        guard lifecycleState == .running else { completion?.resume(); return }
        guard let oldStream = stream else { completion?.resume(); return }
        let finished = DispatchSemaphore(value: 0)
        Task { [self] in
            defer { finished.signal() }
            var replacement: (any CaptureStream)?
            do {
                try await stopAndQuiesce(oldStream)
            } catch {
                lifecycleState = .stopFailed
                emit(.fatal, role: 0, timestamp: 0, detail: 9)
                completion?.resume(throwing: error)
                return
            }
            self.stream = nil
            do {
                let newStream = try await streamFactory.make(microphoneID: microphoneID, output: self, queue: outputStateQueue)
                replacement = newStream
                self.stream = newStream
                outputStateQueue.sync {
                    self.microphonePcmArmed = false
                    self.activeOutputStream = ObjectIdentifier(newStream)
                }
                try await newStream.startCapture()
                let timestamp = DispatchTime.now().uptimeNanoseconds
                outputStateQueue.sync {
                    self.generation += 1
                    emit(.deviceChanged, role: CaptureOutputType.microphone.rawValue, timestamp: 0, detail: endpointID)
                    emit(.gap, role: CaptureOutputType.microphone.rawValue, timestamp: timestamp, detail: endpointID)
                    self.microphonePcmArmed = true
                }
                events.append(.deviceChanged(role: .microphone, endpointID: endpointID))
                events.append(.gap(role: .microphone, timestamp: timestamp))
                completion?.resume()
            } catch {
                if let replacement {
                    do {
                        try await stopAndQuiesce(replacement)
                        self.stream = nil
                        lifecycleState = .stopped
                    } catch {
                        lifecycleState = .stopFailed
                    }
                } else {
                    lifecycleState = .stopped
                }
                emit(.fatal, role: 0, timestamp: 0, detail: 9)
                completion?.resume(throwing: error)
            }
        }
        finished.wait()
    }

    // The test stream fixture reaches the same ownership and arming decision as the native
    // output callback without having to manufacture a ScreenCaptureKit CMSampleBuffer.
    func emitMicrophonePcmForTesting(from source: any CaptureStream, sample: Float) {
        outputStateQueue.sync {
            guard acceptsPcm(from: ObjectIdentifier(source), role: CaptureOutputType.microphone.rawValue) else { return }
            var sample = sample
            withUnsafePointer(to: &sample) { pcmCallback(context, CaptureOutputType.microphone.rawValue, $0, 1, 1, generation) }
        }
    }

    private func microphoneUnavailable() {
        guard let oldStream = stream else {
            lifecycleState = .stopped
            emit(.fatal, role: 0, timestamp: 0, detail: 8)
            return
        }
        let finished = DispatchSemaphore(value: 0)
        var stopped = false
        Task { [self] in
            do {
                try await stopAndQuiesce(oldStream)
                stopped = true
            } catch {
                stopped = false
            }
            finished.signal()
        }
        finished.wait()
        guard stopped else {
            lifecycleState = .stopFailed
            emit(.fatal, role: 0, timestamp: 0, detail: 8)
            return
        }
        stream = nil
        lifecycleState = .stopped
        emit(.fatal, role: 0, timestamp: 0, detail: 8)
    }

    // Acknowledged stop is not callback quiescence until every sample handler already queued
    // by ScreenCaptureKit has run. Disarming on the same serial queue both drains those handlers
    // and prevents any later callback from crossing the zero-status ownership boundary.
    private func stopAndQuiesce(_ stream: any CaptureStream) async throws {
        try await stream.stopCapture()
        let source = ObjectIdentifier(stream)
        outputStateQueue.sync {
            guard activeOutputStream == source else { return }
            microphonePcmArmed = false
            activeOutputStream = nil
        }
    }

    private static func defaultInputDeviceID() -> AudioObjectID {
        defaultDeviceID(selector: kAudioHardwarePropertyDefaultInputDevice)
    }

    private static func defaultOutputDeviceID() -> AudioObjectID {
        defaultDeviceID(selector: kAudioHardwarePropertyDefaultOutputDevice)
    }

    private static func defaultDeviceID(selector: AudioObjectPropertySelector) -> AudioObjectID {
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr else { return kAudioObjectUnknown }
        return device
    }
}

enum AudioBufferListPcmExtractor {
    static func supports(_ format: AudioStreamBasicDescription) -> Bool {
        let flags = format.mFormatFlags
        let isFloat = (flags & kAudioFormatFlagIsFloat) != 0
        let isPacked = (flags & kAudioFormatFlagIsPacked) != 0
        let isBigEndian = (flags & kAudioFormatFlagIsBigEndian) != 0
        let isSignedInteger = (flags & kAudioFormatFlagIsSignedInteger) != 0
        let isPlanar = (flags & kAudioFormatFlagIsNonInterleaved) != 0
        let channels = Int(format.mChannelsPerFrame)
        let bytesPerFrame = isPlanar ? MemoryLayout<Float>.size : channels * MemoryLayout<Float>.size

        return format.mFormatID == kAudioFormatLinearPCM
            && format.mSampleRate.isFinite
            && format.mSampleRate > 0
            && format.mBitsPerChannel == 32
            && isFloat
            && isPacked
            && !isBigEndian
            && !isSignedInteger
            && channels > 0
            && channels <= 32
            && format.mFramesPerPacket == 1
            && format.mBytesPerFrame == UInt32(bytesPerFrame)
            && format.mBytesPerPacket == UInt32(bytesPerFrame)
    }

    static func copySamples(
        from sampleBuffer: CMSampleBuffer,
        format: AudioStreamBasicDescription
    ) -> [Float]? {
        guard supports(format) else { return nil }
        var requiredSize = 0
        var status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: &requiredSize,
            bufferListOut: nil,
            bufferListSize: 0,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment),
            blockBufferOut: nil
        )
        guard status == noErr, requiredSize >= MemoryLayout<AudioBufferList>.size else { return nil }

        let storage = UnsafeMutableRawPointer.allocate(
            byteCount: requiredSize,
            alignment: MemoryLayout<AudioBufferList>.alignment
        )
        defer { storage.deallocate() }
        let audioBufferList = storage.bindMemory(to: AudioBufferList.self, capacity: 1)
        var retainedBlockBuffer: CMBlockBuffer?
        status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: nil,
            bufferListOut: audioBufferList,
            bufferListSize: requiredSize,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment),
            blockBufferOut: &retainedBlockBuffer
        )
        guard status == noErr, retainedBlockBuffer != nil else { return nil }
        return copySamples(
            from: UnsafePointer(audioBufferList),
            format: format,
            frameCount: CMSampleBufferGetNumSamples(sampleBuffer)
        )
    }

    static func copySamples(
        from audioBufferList: UnsafePointer<AudioBufferList>,
        format: AudioStreamBasicDescription,
        frameCount: Int
    ) -> [Float]? {
        guard supports(format), frameCount >= 0 else { return nil }
        let channels = Int(format.mChannelsPerFrame)
        let isPlanar = (format.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let expectedBufferCount = isPlanar ? channels : 1
        let buffers = UnsafeMutableAudioBufferListPointer(
            UnsafeMutablePointer(mutating: audioBufferList)
        )
        guard buffers.count == expectedBufferCount else { return nil }

        let bytesPerFrame = Int(format.mBytesPerFrame)
        let (expectedBytes, overflow) = frameCount.multipliedReportingOverflow(by: bytesPerFrame)
        guard !overflow else { return nil }
        if frameCount == 0 {
            return buffers.allSatisfy { $0.mDataByteSize == 0 } ? [] : nil
        }

        var ownedBuffers = [[Float]]()
        ownedBuffers.reserveCapacity(expectedBufferCount)
        for buffer in buffers {
            let expectedChannels = isPlanar ? 1 : channels
            guard buffer.mNumberChannels == UInt32(expectedChannels),
                  Int(buffer.mDataByteSize) == expectedBytes,
                  buffer.mDataByteSize % UInt32(MemoryLayout<Float>.size) == 0,
                  let data = buffer.mData,
                  Int(bitPattern: data) % MemoryLayout<Float>.alignment == 0 else { return nil }
            let floatCount = expectedBytes / MemoryLayout<Float>.size
            let source = data.assumingMemoryBound(to: Float.self)
            ownedBuffers.append(Array(UnsafeBufferPointer(start: source, count: floatCount)))
        }

        return isPlanar
            ? PcmConverter.convertPlanarBytes(ownedBuffers, channels: channels)
            : ownedBuffers[0]
    }
}
