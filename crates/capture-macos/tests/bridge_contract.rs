use std::{
    collections::VecDeque,
    ffi::c_void,
    future::Future,
    pin::pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    task::{Context, Poll, Wake, Waker},
    thread,
    time::Duration,
};

use voxi_capture_api::{
    CaptureAdapter, CaptureError, CaptureEvent, CaptureMetrics, CaptureSink, PcmFrame,
};
use voxi_capture_macos::{
    blocked_test_callback_state, invoke_pcm_callback, test_callback_state, Lifecycle,
    MacOsCaptureAdapter, NativeCaptureBridge,
};
use voxi_domain::{TimestampNs, TrackRole};

#[derive(Default)]
struct FakeSink(Mutex<Option<PcmFrame>>);

impl CaptureSink for FakeSink {
    fn push_pcm(&self, frame: PcmFrame) {
        *self.0.lock().expect("sink lock") = Some(frame);
    }
}

impl FakeSink {
    fn take(&self) -> PcmFrame {
        self.0.lock().expect("sink lock").take().expect("frame")
    }
}

#[test]
fn callback_copies_pcm_before_returning_to_screen_capture_kit() {
    let sink = FakeSink::default();
    invoke_pcm_callback(&sink, TrackRole::Microphone, &[1.0, -1.0], 42);
    assert_eq!(sink.take().timestamp_ns, TimestampNs(42));
}

#[test]
fn lifecycle_rejects_second_start_until_stop() {
    let mut lifecycle = Lifecycle::new();
    assert!(lifecycle.begin_start().is_ok());
    assert!(lifecycle.begin_start().is_err());
    lifecycle.finish_stop();
    assert!(lifecycle.begin_start().is_ok());
}

#[test]
fn capture_metrics_expose_each_loss_class() {
    assert_eq!(
        CaptureMetrics::default(),
        CaptureMetrics {
            dropped_system_frames: 0,
            dropped_microphone_frames: 0,
            dropped_control_events: 0,
        }
    );
}

#[test]
fn device_events_keep_the_observed_endpoint_id() {
    let events = [
        CaptureEvent::DeviceObserved {
            role: TrackRole::Microphone,
            endpoint_id: 91,
        },
        CaptureEvent::DeviceChanged {
            role: TrackRole::Microphone,
            endpoint_id: 91,
        },
    ];
    for event in events {
        match event {
            CaptureEvent::DeviceObserved { endpoint_id, .. }
            | CaptureEvent::DeviceChanged { endpoint_id, .. } => assert_eq!(endpoint_id, 91),
            _ => unreachable!("fixture only contains device events"),
        }
    }
}

#[test]
fn replacement_pcm_waits_for_boundary_and_gap_delivery() {
    let mut state = test_callback_state(8, 1);
    state.enqueue_test_pcm(2, &[2.0], 20, 2);
    state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.shutdown();

    assert_eq!(
        state.recorded_order(),
        ["device_changed:2", "gap:2", "pcm:2"]
    );
}

#[test]
fn stale_microphone_pcm_is_dropped_after_a_new_generation_is_delivered() {
    let mut state = test_callback_state(8, 1);
    state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.enqueue_test_pcm(2, &[1.0], 20, 1);
    state.enqueue_test_pcm(2, &[2.0], 21, 2);
    state.shutdown();

    assert_eq!(
        state.recorded_order(),
        ["device_changed:2", "gap:2", "pcm:2"]
    );
}

#[test]
fn worker_trace_preserves_successful_generation_one_then_two_delivery() {
    let mut state = test_callback_state(8, 1);
    state.enqueue_test_pcm(2, &[1.0], 10, 1);
    thread::sleep(Duration::from_millis(20));
    state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.enqueue_test_pcm(2, &[2.0], 20, 2);
    state.shutdown();

    assert_eq!(state.worker_generations(), [1, 2]);
    assert_eq!(
        state.recorded_order(),
        ["pcm:1", "device_changed:2", "gap:2", "pcm:2"]
    );
}

#[test]
fn barrier_overflow_latches_the_generation_gate_closed() {
    let mut state = blocked_test_callback_state(32, 1);
    for _ in 0..=16 {
        state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    }
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.enqueue_test_event(2, 2, 0, 12, 0, 3);
    state.enqueue_test_event(4, 2, 29, 12, 0, 3);
    state.enqueue_test_pcm(2, &[2.0], 20, 2);
    state.enqueue_test_pcm(2, &[3.0], 30, 3);
    state.release_and_shutdown();

    assert_eq!(state.metrics().dropped_control_events, 4);
    assert_eq!(
        state
            .recorded_order()
            .iter()
            .filter(|entry| *entry == "pcm:2")
            .count(),
        0
    );
    assert_eq!(state.fatal_count(), 1);
    assert!(!state.recorded_order().contains(&"pcm:2".to_string()));
    assert!(!state.recorded_order().contains(&"pcm:3".to_string()));
}

#[test]
fn pending_generation_capacity_edge_releases_without_loss() {
    let mut state = test_callback_state(300, 1);
    for _ in 0..256 {
        state.enqueue_test_pcm(2, &[2.0], 20, 2);
    }
    wait_for_worker_handoffs(&state, 256);
    state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.shutdown();

    assert_eq!(
        state
            .recorded_order()
            .iter()
            .filter(|entry| entry.as_str() == "pcm:2")
            .count(),
        256
    );
    assert_eq!(state.metrics().dropped_microphone_frames, 0);
    assert_eq!(state.fatal_count(), 0);
}

#[test]
fn pending_generation_overflow_drops_all_pending_and_future_microphone_pcm() {
    let mut state = test_callback_state(300, 1);
    for _ in 0..=256 {
        state.enqueue_test_pcm(2, &[2.0], 20, 2);
    }
    wait_for_worker_handoffs(&state, 257);
    state.enqueue_test_event(2, 2, 0, 11, 0, 2);
    state.enqueue_test_event(4, 2, 19, 11, 0, 2);
    state.enqueue_test_pcm(2, &[2.0], 21, 2);
    state.enqueue_test_event(2, 2, 0, 12, 0, 3);
    state.enqueue_test_event(4, 2, 29, 12, 0, 3);
    state.enqueue_test_pcm(2, &[3.0], 30, 3);
    state.shutdown();

    assert!(!state
        .recorded_order()
        .iter()
        .any(|entry| entry.starts_with("pcm:")));
    assert_eq!(state.metrics().dropped_microphone_frames, 259);
    assert_eq!(state.fatal_count(), 1);
}

fn wait_for_worker_handoffs(state: &voxi_capture_macos::CallbackTestState, count: usize) {
    for _ in 0..1_000 {
        if state.worker_generations().len() >= count {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("worker did not process {count} handoffs");
}

#[test]
fn saturated_device_observation_keeps_latest_and_exact_loss() {
    let mut state = blocked_test_callback_state(8, 1);
    for endpoint in [91, 92, 93] {
        state.enqueue_test_event(6, 2, 0, endpoint, 0, 1);
    }
    state.release_and_shutdown();

    assert_eq!(state.latest_observed_endpoint(), Some(93));
    assert_eq!(state.metrics().dropped_control_events, 2);
}

#[derive(Default)]
struct RecordingSink {
    frames: Mutex<Vec<PcmFrame>>,
    events: Mutex<Vec<CaptureEvent>>,
    received: Condvar,
}

#[derive(Default)]
struct BlockingSink {
    blocked: std::sync::atomic::AtomicBool,
    gate: (Mutex<bool>, Condvar),
}

impl BlockingSink {
    fn wait_until_blocked(&self) {
        let mut released = self.gate.0.lock().expect("gate lock");
        while !self.blocked.load(Ordering::Acquire) {
            released = self.gate.1.wait(released).expect("gate wait");
        }
    }

    fn release(&self) {
        *self.gate.0.lock().expect("gate lock") = true;
        self.gate.1.notify_all();
    }
}

impl CaptureSink for BlockingSink {
    fn push_pcm(&self, _frame: PcmFrame) {
        if !self.blocked.swap(true, Ordering::AcqRel) {
            self.gate.1.notify_all();
            let mut released = self.gate.0.lock().expect("gate lock");
            while !*released {
                released = self.gate.1.wait(released).expect("gate wait");
            }
        }
    }
}

impl RecordingSink {
    fn pcm_samples(&self) -> Vec<Vec<f32>> {
        let frames = self.frames.lock().expect("sink lock");
        let (frames, _) = self
            .received
            .wait_timeout_while(frames, Duration::from_secs(1), |frames| frames.is_empty())
            .expect("sink wait");
        frames.iter().map(|frame| frame.samples.clone()).collect()
    }

    fn events(&self) -> Vec<CaptureEvent> {
        self.events.lock().expect("sink lock").clone()
    }
}

impl CaptureSink for RecordingSink {
    fn push_pcm(&self, frame: PcmFrame) {
        self.frames.lock().expect("sink lock").push(frame);
        self.received.notify_all();
    }

    fn push_event(&self, event: CaptureEvent) {
        self.events.lock().expect("sink lock").push(event);
    }
}

struct FailingStartBridge {
    context: usize,
    event_callback: unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64),
    pcm_callback: unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64),
    destroy_count: Arc<AtomicUsize>,
}

unsafe extern "C" fn ignored_event_callback(
    _context: *mut c_void,
    _kind: u32,
    _role: u32,
    _timestamp_ns: u64,
    _detail: u32,
    _channels: u32,
    _generation: u64,
) {
}

unsafe extern "C" fn ignored_pcm_callback(
    _context: *mut c_void,
    _role: u32,
    _samples: *const f32,
    _count: u32,
    _timestamp_ns: u64,
    _generation: u64,
) {
}

impl FailingStartBridge {
    fn new() -> Self {
        Self {
            context: 0,
            event_callback: ignored_event_callback,
            pcm_callback: ignored_pcm_callback,
            destroy_count: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn destroy_count(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.destroy_count)
    }
}

impl NativeCaptureBridge for FailingStartBridge {
    fn create(
        &mut self,
        context: *mut c_void,
        event_callback: unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64),
        pcm_callback: unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64),
    ) -> *mut c_void {
        self.context = context as usize;
        self.event_callback = event_callback;
        self.pcm_callback = pcm_callback;
        std::ptr::NonNull::<u8>::dangling().as_ptr().cast()
    }

    fn start(&mut self, _session: *mut c_void) -> i32 {
        let samples = [0.25_f32];
        for _ in 0..4096 {
            unsafe {
                (self.pcm_callback)(
                    self.context as *mut c_void,
                    1,
                    samples.as_ptr(),
                    samples.len() as u32,
                    1,
                    1,
                );
            }
        }
        unsafe {
            (self.event_callback)(self.context as *mut c_void, 5, 0, 0, 77, 0, 1);
        }
        -12
    }

    fn stop(&mut self, _session: *mut c_void) -> i32 {
        0
    }

    fn destroy(&mut self, _session: *mut c_void) {
        self.destroy_count.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn failed_native_start_drains_callback_evidence_and_snapshots_metrics() {
    let sink = Arc::new(RecordingSink::default());
    let bridge = FailingStartBridge::new();
    let destroy_count = bridge.destroy_count();
    let mut adapter = MacOsCaptureAdapter::with_bridge(Box::new(bridge));

    assert!(matches!(
        block_on(adapter.start(sink.clone())),
        Err(CaptureError::NativeFailure(12))
    ));
    assert_eq!(destroy_count.load(Ordering::Acquire), 1);
    assert!(adapter.metrics().dropped_system_frames > 0);
    assert!(sink.events().contains(&CaptureEvent::Fatal { code: 77 }));
}

struct FakeNativeBridge {
    stop_results: VecDeque<i32>,
    destroy_count: Arc<AtomicUsize>,
}

impl FakeNativeBridge {
    fn with_stop_results(results: impl IntoIterator<Item = i32>) -> Self {
        Self {
            stop_results: results.into_iter().collect(),
            destroy_count: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn destroy_count(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.destroy_count)
    }
}

impl NativeCaptureBridge for FakeNativeBridge {
    fn create(
        &mut self,
        _context: *mut c_void,
        _event_callback: unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64),
        _pcm_callback: unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64),
    ) -> *mut c_void {
        std::ptr::NonNull::<u8>::dangling().as_ptr().cast()
    }

    fn start(&mut self, _session: *mut c_void) -> i32 {
        0
    }

    fn stop(&mut self, _session: *mut c_void) -> i32 {
        self.stop_results.pop_front().unwrap_or(0)
    }

    fn destroy(&mut self, _session: *mut c_void) {
        self.destroy_count.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn failed_native_stop_retains_callback_state_until_retry() {
    let sink = Arc::new(RecordingSink::default());
    let bridge = FakeNativeBridge::with_stop_results([-20, 0]);
    let destroy_count = bridge.destroy_count();
    let mut adapter = MacOsCaptureAdapter::with_bridge(Box::new(bridge));

    block_on(adapter.start(sink.clone())).unwrap();
    assert!(matches!(
        block_on(adapter.stop()),
        Err(CaptureError::NativeFailure(20))
    ));
    assert_eq!(destroy_count.load(Ordering::Acquire), 0);
    assert!(matches!(
        block_on(adapter.start(sink.clone())),
        Err(CaptureError::InvalidLifecycle)
    ));
    adapter.invoke_test_pcm(2, &[0.25], 1);
    assert_eq!(sink.pcm_samples(), vec![vec![0.25]]);
    assert!(block_on(adapter.stop()).is_ok());
    assert_eq!(destroy_count.load(Ordering::Acquire), 1);
}

#[test]
fn failed_native_stop_exposes_live_loss_metrics_before_retry() {
    let sink = Arc::new(BlockingSink::default());
    let bridge = FakeNativeBridge::with_stop_results([-20, 0]);
    let mut adapter = MacOsCaptureAdapter::with_bridge(Box::new(bridge));

    block_on(adapter.start(sink.clone())).unwrap();
    adapter.invoke_test_pcm(1, &[0.25], 1);
    sink.wait_until_blocked();
    for timestamp in 2..=301 {
        adapter.invoke_test_pcm(1, &[0.25], timestamp);
    }

    assert!(matches!(
        block_on(adapter.stop()),
        Err(CaptureError::NativeFailure(20))
    ));
    let dropped_system_frames = adapter.metrics().dropped_system_frames;

    sink.release();
    assert!(block_on(adapter.stop()).is_ok());
    assert_eq!(dropped_system_frames, 44);
}

struct UnquiescentFailingStartBridge {
    context: usize,
    pcm_callback: unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64),
    sink: Arc<BlockingSink>,
    stop_results: VecDeque<i32>,
}

impl UnquiescentFailingStartBridge {
    fn new(sink: Arc<BlockingSink>) -> Self {
        Self {
            context: 0,
            pcm_callback: ignored_pcm_callback,
            sink,
            stop_results: [-20, 0].into_iter().collect(),
        }
    }

    fn emit(&self, timestamp_ns: u64) {
        let samples = [0.25_f32];
        unsafe {
            (self.pcm_callback)(
                self.context as *mut c_void,
                1,
                samples.as_ptr(),
                samples.len() as u32,
                timestamp_ns,
                1,
            );
        }
    }
}

impl NativeCaptureBridge for UnquiescentFailingStartBridge {
    fn create(
        &mut self,
        context: *mut c_void,
        _event_callback: unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64),
        pcm_callback: unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64),
    ) -> *mut c_void {
        self.context = context as usize;
        self.pcm_callback = pcm_callback;
        std::ptr::NonNull::<u8>::dangling().as_ptr().cast()
    }

    fn start(&mut self, _session: *mut c_void) -> i32 {
        self.emit(1);
        self.sink.wait_until_blocked();
        for timestamp in 2..=301 {
            self.emit(timestamp);
        }
        -12
    }

    fn stop(&mut self, _session: *mut c_void) -> i32 {
        self.stop_results.pop_front().unwrap_or(0)
    }

    fn destroy(&mut self, _session: *mut c_void) {}
}

#[test]
fn failed_start_with_unquiescent_stop_exposes_live_loss_metrics_until_retry() {
    let sink = Arc::new(BlockingSink::default());
    let bridge = UnquiescentFailingStartBridge::new(sink.clone());
    let mut adapter = MacOsCaptureAdapter::with_bridge(Box::new(bridge));

    assert!(matches!(
        block_on(adapter.start(sink.clone())),
        Err(CaptureError::NativeFailure(20))
    ));
    let dropped_system_frames = adapter.metrics().dropped_system_frames;

    sink.release();
    assert!(block_on(adapter.stop()).is_ok());
    assert_eq!(dropped_system_frames, 44);
}

fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}
