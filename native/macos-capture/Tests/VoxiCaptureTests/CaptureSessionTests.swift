import Testing
import CoreAudio
import Foundation
import ScreenCaptureKit
@testable import VoxiCapture

@Test func inputChangeRequestsOneRebind() {
    var state = DeviceChangeState(inputEndpoint: 10, outputEndpoint: 20)
    #expect(state.observe(role: .microphone, endpointID: 10) == .none)
    #expect(state.observe(role: .microphone, endpointID: 11) == .rebindMicrophone)
    #expect(state.observe(role: .microphone, endpointID: 11) == .none)
}

@Test func outputChangeIsBoundaryOnly() {
    var state = DeviceChangeState(inputEndpoint: 10, outputEndpoint: 20)
    #expect(state.observe(role: .audio, endpointID: 21) == .boundaryOnly)
}

@Test func productionDeviceObserversUseDedicatedQueueForRegistrationAndRemoval() async {
    let registrar = RecordingAudioPropertyListenerRegistrar()
    let factory = RecordingStreamFactory()
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        listenerRegistrar: registrar
    )

    #expect(session.installDeviceObserverForTesting())
    session.removeDeviceObserverForTesting()

    #expect(registrar.addedQueueLabels == [
        "dev.voxi.capture.device-observer",
        "dev.voxi.capture.device-observer",
    ])
    #expect(registrar.removedQueueLabels == [
        "dev.voxi.capture.device-observer",
        "dev.voxi.capture.device-observer",
    ])
}

private final class RecordingAudioPropertyListenerRegistrar: AudioPropertyListenerRegistrar {
    private(set) var addedQueueLabels = [String]()
    private(set) var removedQueueLabels = [String]()
    private var listeners = [AudioObjectPropertyListenerBlock]()

    func add(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        addedQueueLabels.append(queue.label)
        listeners.append(listener)
        return noErr
    }

    func remove(
        address: inout AudioObjectPropertyAddress,
        queue: DispatchQueue,
        listener: @escaping AudioObjectPropertyListenerBlock
    ) -> OSStatus {
        removedQueueLabels.append(queue.label)
        listeners.append(listener)
        return noErr
    }
}

@Test func rebindStopsOldBeforeStartingNew() async throws {
    let factory = RecordingStreamFactory()
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)

    #expect(factory.calls == [.start("old"), .stop("old"), .create("new"), .start("new")])
    #expect(session.events.contains(.deviceChanged(role: .microphone, endpointID: 11)))
    #expect(session.events.contains(where: { $0.isGap(for: .microphone) }))
    #expect(session.events.contains(where: { ($0.gapTimestamp ?? 0) > 0 }))
}

@Test func immediateReplacementPcmFollowsBoundaryAndGap() async throws {
    let callbacks = RecordedCallbacks()
    let factory = ImmediatePcmStreamFactory()
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        callbacks: callbacks
    )

    try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)
    factory.emitDelayedOldPcm()
    factory.emitArmedReplacementPcm()

    #expect(callbacks.entries(forGeneration: 2) == [.deviceChanged, .gap, .pcm])
    #expect(!callbacks.pcmSamples(forGeneration: 2).contains(0.1))
    #expect(callbacks.pcmSamples(forGeneration: 2).contains(0.9))
}

private final class ImmediatePcmStreamFactory: CaptureStreamFactory {
    private weak var session: CaptureSession?
    private var initial: ImmediatePcmStream?
    private var replacement: ImmediatePcmStream?

    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream {
        session = output as? CaptureSession
        let stream = ImmediatePcmStream(factory: self)
        replacement = stream
        return stream
    }

    func initialStream(microphoneID: String) -> (any CaptureStream)? {
        let stream = ImmediatePcmStream(factory: self)
        initial = stream
        return stream
    }

    func emitArmedReplacementPcm() {
        guard let replacement, let session else { return }
        session.emitMicrophonePcmForTesting(from: replacement, sample: 0.9)
    }

    func emitDelayedOldPcm() {
        guard let initial, let session else { return }
        session.emitMicrophonePcmForTesting(from: initial, sample: 0.1)
    }

    private final class ImmediatePcmStream: CaptureStream {
        unowned let factory: ImmediatePcmStreamFactory

        init(factory: ImmediatePcmStreamFactory) { self.factory = factory }

        func startCapture() async throws {
            // Replacement start emits immediately, while CaptureSession deliberately remains
            // unarmed. That callback must be suppressed.
            if let session = factory.session {
                session.emitMicrophonePcmForTesting(from: self, sample: 0.5)
            }
        }

        func stopCapture() async throws {}
    }
}

@Test func rebindStopsReplacementWhenItsStartFails() async {
    let factory = RecordingStreamFactory(failingStartFor: "new")
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    await #expect(throws: RecordingStreamFactory.Failure.self) {
        try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)
    }

    #expect(factory.calls == [.start("old"), .stop("old"), .create("new"), .start("new"), .stop("new")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func rebindFailureDuringCreateLeavesNoActiveStream() async {
    let factory = RecordingStreamFactory(failingCreateFor: "new")
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    await #expect(throws: RecordingStreamFactory.Failure.self) {
        try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)
    }

    #expect(factory.calls == [.start("old"), .stop("old"), .create("new")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func unavailableMicrophoneStopsActiveStream() async {
    let factory = RecordingStreamFactory()
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    await session.microphoneUnavailableForTesting()

    #expect(factory.calls == [.start("old"), .stop("old")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func failedRebindStopRetainsOldStreamForOuterStopRetry() async {
    let factory = RecordingStreamFactory(failingStopOnceFor: "old")
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    await #expect(throws: RecordingStreamFactory.Failure.self) {
        try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)
    }

    #expect(session.hasActiveStreamForTesting)
    #expect(session.stop() == 0)
    #expect(factory.calls == [.start("old"), .stop("old"), .stop("old")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func failedUnavailableStopRetainsOldStreamForOuterStopRetry() async {
    let factory = RecordingStreamFactory(failingStopOnceFor: "old")
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    await session.microphoneUnavailableForTesting()

    #expect(session.hasActiveStreamForTesting)
    #expect(session.stop() == 0)
    #expect(factory.calls == [.start("old"), .stop("old"), .stop("old")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func stoppedSessionIgnoresQueuedRebindCallback() async throws {
    let factory = RecordingStreamFactory()
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")
    _ = session.stop()

    try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)

    #expect(factory.calls == [.start("old"), .stop("old")])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func failedStopRetainsSessionAndRetryCanQuiesce() async throws {
    let factory = RecordingStreamFactory(failingStopOnceFor: "old")
    let callbacks = RecordedCallbacks()
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        callbacks: callbacks
    )

    #expect(session.stop() == -20)
    callbacks.emitMicrophonePcm()
    #expect(callbacks.pcmCount == 1)
    #expect(session.hasActiveStreamForTesting)
    #expect(session.stop() == 0)
    #expect(!session.hasActiveStreamForTesting)
}

@Test func acknowledgedStopWaitsForQueuedCallbackAndDisarmsFurtherDelivery() async throws {
    let factory = RecordingStreamFactory()
    let callbacks = RecordedCallbacks(blockFirstPcm: true)
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        callbacks: callbacks
    )
    let source = UncheckedCaptureStream(try #require(factory.stream(for: "old")))
    let stopStatus = LockedValue<Int32?>(nil)
    let stopFinished = DispatchSemaphore(value: 0)

    DispatchQueue.global().async {
        session.emitMicrophonePcmForTesting(from: source.value, sample: 0.25)
    }
    #expect(callbacks.waitUntilPcmIsBlocked() == .success)
    DispatchQueue.global().async {
        stopStatus.set(session.stop())
        stopFinished.signal()
    }

    let earlyStop = wait(for: stopFinished, timeout: .now() + 0.05)
    #expect(earlyStop == .timedOut)
    callbacks.releaseBlockedPcm()
    if earlyStop == .timedOut {
        #expect(wait(for: stopFinished, timeout: .now() + 1) == .success)
    }
    #expect(stopStatus.get() == 0)
    #expect(callbacks.pcmCount == 1)

    session.emitMicrophonePcmForTesting(from: source.value, sample: 0.5)
    #expect(callbacks.pcmCount == 1)
}

@Test func failedInitialStartAndCleanupStopRetainStreamUntilOuterStopQuiesces() async throws {
    let factory = RecordingStreamFactory(
        failingStartFor: "old",
        failingStopOnceFor: "old"
    )
    let callbacks = RecordedCallbacks()
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        callbacks: callbacks
    )
    let source = try #require(factory.stream(for: "old"))

    #expect(factory.calls == [.start("old"), .stop("old")])
    #expect(session.hasActiveStreamForTesting)
    session.emitMicrophonePcmForTesting(from: source, sample: 0.25)
    #expect(callbacks.pcmCount == 1)

    #expect(session.stop() == 0)
    #expect(factory.calls == [.start("old"), .stop("old"), .stop("old")])
    #expect(!session.hasActiveStreamForTesting)
    session.emitMicrophonePcmForTesting(from: source, sample: 0.5)
    #expect(callbacks.pcmCount == 1)
}

@Test func failedReplacementStartAndCleanupStopRetainReplacementUntilOuterStopQuiesces() async throws {
    let factory = RecordingStreamFactory(
        failingStartFor: "new",
        failingStopOnceFor: "new"
    )
    let callbacks = RecordedCallbacks()
    let session = await CaptureSession.forTesting(
        factory: factory,
        initialInputID: "old",
        callbacks: callbacks
    )

    await #expect(throws: RecordingStreamFactory.Failure.self) {
        try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)
    }
    let replacement = try #require(factory.stream(for: "new"))

    #expect(factory.calls == [
        .start("old"), .stop("old"), .create("new"), .start("new"), .stop("new")
    ])
    #expect(session.hasActiveStreamForTesting)
    session.emitMicrophonePcmForTesting(from: replacement, sample: 0.25)
    #expect(callbacks.pcmCount == 0)

    #expect(session.stop() == 0)
    #expect(factory.calls == [
        .start("old"), .stop("old"), .create("new"), .start("new"),
        .stop("new"), .stop("new")
    ])
    #expect(!session.hasActiveStreamForTesting)
}

@Test func failedStopRejectsRebindUntilRetry() async throws {
    let factory = RecordingStreamFactory(failingStopOnceFor: "old")
    let session = await CaptureSession.forTesting(factory: factory, initialInputID: "old")

    #expect(session.stop() == -20)
    try await session.rebindMicrophoneForTesting(to: "new", endpointID: 11)

    #expect(factory.calls == [.start("old"), .stop("old")])
    #expect(session.hasActiveStreamForTesting)
    #expect(session.stop() == 0)
}

private final class RecordingStreamFactory: CaptureStreamFactory {
    enum Call: Equatable { case create(String), start(String), stop(String) }
    enum Failure: Error { case create, start, stop }
    private(set) var calls = [Call]()
    private let failingCreateFor: String?
    private let failingStartFor: String?
    private var failingStopFor: String?
    private var streams = [String: RecordingStream]()

    init(
        failingCreateFor: String? = nil,
        failingStartFor: String? = nil,
        failingStopOnceFor: String? = nil
    ) {
        self.failingCreateFor = failingCreateFor
        self.failingStartFor = failingStartFor
        self.failingStopFor = failingStopOnceFor
    }

    func make(microphoneID: String, output: SCStreamOutput, queue: DispatchQueue) async throws -> any CaptureStream {
        calls.append(.create(microphoneID))
        if microphoneID == failingCreateFor { throw Failure.create }
        return makeStream(id: microphoneID)
    }

    func initialStream(microphoneID: String) -> (any CaptureStream)? {
        makeStream(id: microphoneID)
    }

    func stream(for id: String) -> (any CaptureStream)? {
        streams[id]
    }

    private func makeStream(id: String) -> RecordingStream {
        let stream = RecordingStream(id: id, factory: self)
        streams[id] = stream
        return stream
    }

    private final class RecordingStream: CaptureStream {
        let id: String
        unowned let factory: RecordingStreamFactory

        init(id: String, factory: RecordingStreamFactory) {
            self.id = id
            self.factory = factory
        }

        func startCapture() async throws {
            factory.calls.append(.start(id))
            if id == factory.failingStartFor { throw Failure.start }
        }
        func stopCapture() async throws {
            factory.calls.append(.stop(id))
            if id == factory.failingStopFor {
                factory.failingStopFor = nil
                throw Failure.stop
            }
        }
    }
}

private final class RecordedCallbacks: CaptureSessionCallbacks {
    enum Entry: Equatable { case deviceChanged, gap, pcm }
    private let lock = NSLock()
    private var storedPcmCount = 0
    private var recorded = [(UInt64, Entry)]()
    private var samples = [(UInt64, Float)]()
    private let blockFirstPcm: Bool
    private let blocked = DispatchSemaphore(value: 0)
    private let release = DispatchSemaphore(value: 0)
    var context: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
    var eventCallback: VoxiCaptureEventCallback { Self.event }
    var pcmCallback: VoxiCapturePcmCallback { Self.pcm }
    var pcmCount: Int { lock.withLock { storedPcmCount } }

    init(blockFirstPcm: Bool = false) {
        self.blockFirstPcm = blockFirstPcm
    }

    private static let event: VoxiCaptureEventCallback = { context, kind, _, _, _, _, generation in
        guard let context else { return }
        let callbacks = Unmanaged<RecordedCallbacks>.fromOpaque(context).takeUnretainedValue()
        callbacks.lock.withLock {
            if kind == CaptureEventKind.deviceChanged.rawValue { callbacks.recorded.append((generation, .deviceChanged)) }
            if kind == CaptureEventKind.gap.rawValue { callbacks.recorded.append((generation, .gap)) }
        }
    }
    private static let pcm: VoxiCapturePcmCallback = { context, _, samples, count, _, generation in
        guard let context else { return }
        let callbacks = Unmanaged<RecordedCallbacks>.fromOpaque(context).takeUnretainedValue()
        if callbacks.blockFirstPcm && callbacks.pcmCount == 0 {
            callbacks.blocked.signal()
            callbacks.release.wait()
        }
        callbacks.lock.withLock {
            callbacks.storedPcmCount += 1
            callbacks.recorded.append((generation, .pcm))
            if let samples, count > 0 { callbacks.samples.append((generation, samples[0])) }
        }
    }

    func emitMicrophonePcm() {
        var sample: Float = 0.25
        withUnsafePointer(to: &sample) { samples in
            pcmCallback(context, CaptureOutputType.microphone.rawValue, samples, 1, 0, 2)
        }
    }

    func entries(forGeneration generation: UInt64) -> [Entry] {
        lock.withLock { recorded.filter { $0.0 == generation }.map(\.1) }
    }

    func pcmSamples(forGeneration generation: UInt64) -> [Float] {
        lock.withLock { samples.filter { $0.0 == generation }.map(\.1) }
    }

    func waitUntilPcmIsBlocked() -> DispatchTimeoutResult {
        blocked.wait(timeout: .now() + 1)
    }

    func releaseBlockedPcm() {
        release.signal()
    }
}

private struct UncheckedCaptureStream: @unchecked Sendable {
    let value: any CaptureStream

    init(_ value: any CaptureStream) {
        self.value = value
    }
}

private func wait(
    for semaphore: DispatchSemaphore,
    timeout: DispatchTime
) -> DispatchTimeoutResult {
    semaphore.wait(timeout: timeout)
}

private final class LockedValue<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    init(_ value: Value) {
        self.value = value
    }

    func get() -> Value {
        lock.withLock { value }
    }

    func set(_ value: Value) {
        lock.withLock { self.value = value }
    }
}

@Test func productionConfigurationRegistersAudioAndMicrophoneOnly() {
    let plan = CapturePlan.productionDefault()
    #expect(plan.outputTypes == [.audio, .microphone])
    #expect(plan.systemSampleRate == 48_000)
    #expect(plan.excludesCurrentProcessAudio)
}

@Test func converterDownmixesInterleavedSystemAudioToStereo() {
    let pcm = PcmConverter.convertInterleaved([1, 10, 100, 2, 20, 200], inputChannels: 3, outputChannels: 2)
    #expect(pcm == [1, 10, 2, 20])
}

@Test func converterDownmixesPlanarMicrophoneToMono() {
    let pcm = PcmConverter.convertPlanar([[1, 2], [3, 4]], outputChannels: 1)
    #expect(pcm == [2, 3])
}

@Test func deviceBoundaryRequiresAnActualChange() {
    let tracker = DeviceBoundaryTracker(initialDeviceID: "one")
    #expect(!tracker.update(defaultDeviceID: "one"))
    #expect(tracker.update(defaultDeviceID: "two"))
    #expect(!tracker.update(defaultDeviceID: "two"))
}

@Test func layoutValidationRejectsIntegerAndMalformedFloatPcm() {
    #expect(PcmLayout.float32(channels: 2, interleaved: true, bytesPerFrame: 8).isSupported)
    #expect(!PcmLayout.float32(channels: 2, interleaved: true, bytesPerFrame: 4).isSupported)
    #expect(!PcmLayout.signedInteger(channels: 2).isSupported)
}

@Test func observerBaselineIsTakenAtInstallNotConstruction() {
    let tracker = DeviceBoundaryTracker(initialDeviceID: nil)
    tracker.installBaseline(defaultDeviceID: "changed-during-startup")
    #expect(!tracker.update(defaultDeviceID: "changed-during-startup"))
    #expect(tracker.update(defaultDeviceID: "after-startup"))
}

@Test func productionAudioBufferListExtractionCopiesDistinctPlanarBuffers() {
    let buffers = AudioBufferList.allocate(maximumBuffers: 2)
    defer { buffers.unsafeMutablePointer.deallocate() }
    buffers.count = 2
    var left: [Float] = [1, 2]
    var right: [Float] = [3, 4]

    let samples = left.withUnsafeMutableBufferPointer { leftBuffer in
        right.withUnsafeMutableBufferPointer { rightBuffer in
            buffers[0] = AudioBuffer(leftBuffer, numberOfChannels: 1)
            buffers[1] = AudioBuffer(rightBuffer, numberOfChannels: 1)
            return AudioBufferListPcmExtractor.copySamples(
                from: buffers.unsafePointer,
                format: planarFloat32Format(channels: 2),
                frameCount: 2
            )
        }
    }

    #expect(samples == [1, 3, 2, 4])

    left = [9, 9]
    right = [8, 8]
    #expect(samples == [1, 3, 2, 4])
}

@Test func productionAudioBufferListExtractionRejectsTruncatedPlane() {
    let buffers = AudioBufferList.allocate(maximumBuffers: 2)
    defer { buffers.unsafeMutablePointer.deallocate() }
    buffers.count = 2
    var left: [Float] = [1, 2]
    var right: [Float] = [3]

    let samples = left.withUnsafeMutableBufferPointer { leftBuffer in
        right.withUnsafeMutableBufferPointer { rightBuffer in
            buffers[0] = AudioBuffer(leftBuffer, numberOfChannels: 1)
            buffers[1] = AudioBuffer(rightBuffer, numberOfChannels: 1)
            return AudioBufferListPcmExtractor.copySamples(
                from: buffers.unsafePointer,
                format: planarFloat32Format(channels: 2),
                frameCount: 2
            )
        }
    }

    #expect(samples == nil)
}

@Test func productionAudioBufferListExtractionRejectsMisalignedFloatData() {
    let buffers = AudioBufferList.allocate(maximumBuffers: 1)
    defer { buffers.unsafeMutablePointer.deallocate() }
    buffers.count = 1
    let storage = UnsafeMutableRawPointer.allocate(byteCount: 9, alignment: MemoryLayout<Float>.alignment)
    defer { storage.deallocate() }
    buffers[0] = AudioBuffer(
        mNumberChannels: 1,
        mDataByteSize: 8,
        mData: storage.advanced(by: 1)
    )

    let samples = AudioBufferListPcmExtractor.copySamples(
        from: buffers.unsafePointer,
        format: planarFloat32Format(channels: 1),
        frameCount: 2
    )

    #expect(samples == nil)
}

private func planarFloat32Format(channels: UInt32) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription(
        mSampleRate: 48_000,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked | kAudioFormatFlagIsNonInterleaved,
        mBytesPerPacket: 4,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4,
        mChannelsPerFrame: channels,
        mBitsPerChannel: 32,
        mReserved: 0
    )
}
