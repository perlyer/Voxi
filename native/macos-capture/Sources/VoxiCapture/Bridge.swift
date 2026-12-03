import Foundation

@_cdecl("voxi_capture_create")
public func voxi_capture_create(_ context: UnsafeMutableRawPointer?, _ event: @escaping VoxiCaptureEventCallback, _ pcm: @escaping VoxiCapturePcmCallback) -> UnsafeMutableRawPointer? {
    Unmanaged.passRetained(CaptureSession(context: context, eventCallback: event, pcmCallback: pcm)).toOpaque()
}

@_cdecl("voxi_capture_start")
public func voxi_capture_start(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<CaptureSession>.fromOpaque(handle).takeUnretainedValue().start()
}

@_cdecl("voxi_capture_stop")
public func voxi_capture_stop(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let handle else { return -1 }
    return Unmanaged<CaptureSession>.fromOpaque(handle).takeUnretainedValue().stop()
}

@_cdecl("voxi_capture_destroy")
public func voxi_capture_destroy(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<CaptureSession>.fromOpaque(handle).release()
}
