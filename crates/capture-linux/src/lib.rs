use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};
#[cfg(target_os = "linux")]
use std::thread::JoinHandle;

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureMetrics, CaptureSink,
    PreparedCapture,
};

pub fn bytes_ne_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

pub fn rms_f32(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let sum_sq: f64 = samples
        .iter()
        .filter(|s| s.is_finite())
        .map(|&s| f64::from(s) * f64::from(s))
        .sum();
    Some((sum_sq / samples.len() as f64).sqrt() as f32)
}

pub fn resolve_monitor_device_name(pactl_default_sink: Option<&str>) -> String {
    match pactl_default_sink.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sink) if sink.ends_with(".monitor") => sink.to_owned(),
        Some(sink) => format!("{sink}.monitor"),
        None => "@DEFAULT_MONITOR@".to_owned(),
    }
}

pub fn store_level(slot: &AtomicU32, rms: Option<f32>) {
    if let Some(value) = rms {
        slot.store(value.to_bits(), Ordering::Release);
    }
}

pub fn load_level(slot: &AtomicU32) -> Option<f32> {
    let bits = slot.load(Ordering::Acquire);
    if bits == 0 {
        None
    } else {
        Some(f32::from_bits(bits))
    }
}

pub struct LinuxCaptureAdapter {
    running: Arc<AtomicBool>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
    #[cfg(target_os = "linux")]
    threads: Vec<JoinHandle<()>>,
    started: bool,
}

impl Default for LinuxCaptureAdapter {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            system_level: Arc::new(AtomicU32::new(0)),
            microphone_level: Arc::new(AtomicU32::new(0)),
            #[cfg(target_os = "linux")]
            threads: Vec::new(),
            started: false,
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{
        process::Command,
        sync::{
            atomic::{AtomicBool, AtomicU32, Ordering},
            Arc,
        },
        thread::{self, JoinHandle},
        time::Instant,
    };

    use libpulse_binding::{
        def::BufferAttr,
        sample::{Format, Spec},
        stream::Direction,
    };
    use libpulse_simple_binding::Simple;
    use voxi_capture_api::{CaptureError, CaptureEvent, CaptureSink, PcmFrame};
    use voxi_domain::{TimestampNs, TrackRole};

    use super::{bytes_ne_to_f32, resolve_monitor_device_name, rms_f32, store_level};

    const SAMPLE_RATE: u32 = 48_000;
    const CHUNK_FRAMES: usize = 1920; // 40ms @ 48kHz

    fn monotonic_ns(start: Instant) -> TimestampNs {
        TimestampNs(start.elapsed().as_nanos().min(u64::MAX as u128) as u64)
    }

    fn detect_monitor_source() -> String {
        let output = Command::new("pactl").arg("get-default-sink").output().ok();
        let default_sink = output
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok());
        resolve_monitor_device_name(default_sink.as_deref())
    }

    pub fn spawn_capture_threads(
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        mic_level: Arc<AtomicU32>,
        sys_level: Arc<AtomicU32>,
    ) -> Result<Vec<JoinHandle<()>>, CaptureError> {
        let start = Instant::now();
        let monitor_source = detect_monitor_source();

        let mic_thread = {
            let sink = Arc::clone(&sink);
            let running = Arc::clone(&running);
            thread::Builder::new()
                .name("voxi-pulse-mic".to_owned())
                .spawn(move || {
                    if let Err(()) = capture_stream(
                        None,
                        "Voxi Microphone",
                        TrackRole::Microphone,
                        1,
                        sink.clone(),
                        running,
                        mic_level,
                        start,
                    ) {
                        sink.push_event(CaptureEvent::Fatal { code: 201 });
                    }
                })
                .map_err(|_| CaptureError::NativeFailure(201))?
        };

        let sys_thread = {
            let sink = Arc::clone(&sink);
            let running = Arc::clone(&running);
            thread::Builder::new()
                .name("voxi-pulse-monitor".to_owned())
                .spawn(move || {
                    if let Err(()) = capture_stream(
                        Some(monitor_source.as_str()),
                        "Voxi System Audio",
                        TrackRole::System,
                        2,
                        sink.clone(),
                        running,
                        sys_level,
                        start,
                    ) {
                        sink.push_event(CaptureEvent::Fatal { code: 202 });
                    }
                })
                .map_err(|_| CaptureError::NativeFailure(202))?
        };

        Ok(vec![mic_thread, sys_thread])
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_stream(
        device: Option<&str>,
        stream_name: &str,
        role: TrackRole,
        channels: u8,
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        level_slot: Arc<AtomicU32>,
        start: Instant,
    ) -> Result<(), ()> {
        let spec = Spec {
            format: Format::FLOAT32NE,
            channels,
            rate: SAMPLE_RATE,
        };
        let chunk_bytes = CHUNK_FRAMES * usize::from(channels) * 4;
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: chunk_bytes as u32,
        };
        let simple = Simple::new(
            None,
            "Voxi",
            Direction::Record,
            device,
            stream_name,
            &spec,
            None,
            Some(&attr),
        )
        .map_err(|_| ())?;

        let mut buffer = vec![0u8; chunk_bytes];
        while running.load(Ordering::Acquire) {
            simple.read(&mut buffer).map_err(|_| ())?;
            let samples = bytes_ne_to_f32(&buffer);
            store_level(&level_slot, rms_f32(&samples));
            sink.push_pcm(PcmFrame {
                role,
                samples,
                timestamp_ns: monotonic_ns(start),
            });
        }
        Ok(())
    }
}

#[async_trait]
impl CaptureAdapter for LinuxCaptureAdapter {
    async fn prepare(&mut self, _config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        #[cfg(target_os = "linux")]
        {
            Ok(PreparedCapture)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        if self.started {
            return Err(CaptureError::InvalidLifecycle);
        }
        #[cfg(target_os = "linux")]
        {
            self.system_level.store(0, Ordering::Release);
            self.microphone_level.store(0, Ordering::Release);
            self.running.store(true, Ordering::Release);
            match platform::spawn_capture_threads(
                sink,
                Arc::clone(&self.running),
                Arc::clone(&self.microphone_level),
                Arc::clone(&self.system_level),
            ) {
                Ok(threads) => {
                    self.threads = threads;
                    self.started = true;
                    Ok(())
                }
                Err(err) => {
                    self.running.store(false, Ordering::Release);
                    Err(err)
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = sink;
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        self.running.store(false, Ordering::Release);
        #[cfg(target_os = "linux")]
        {
            for handle in self.threads.drain(..) {
                let _ = handle.join();
            }
        }
        self.started = false;
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels {
            system_rms: load_level(&self.system_level),
            microphone_rms: load_level(&self.microphone_level),
        }
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics::default()
    }
}

impl Drop for LinuxCaptureAdapter {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        #[cfg(target_os = "linux")]
        {
            for handle in self.threads.drain(..) {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_monitor_name() {
        assert_eq!(
            resolve_monitor_device_name(Some("alsa_output.pci.analog-stereo\n")),
            "alsa_output.pci.analog-stereo.monitor"
        );
        assert_eq!(
            resolve_monitor_device_name(Some("custom.monitor")),
            "custom.monitor"
        );
        assert_eq!(resolve_monitor_device_name(None), "@DEFAULT_MONITOR@");
        assert_eq!(
            resolve_monitor_device_name(Some("   ")),
            "@DEFAULT_MONITOR@"
        );
    }

    #[test]
    fn decodes_native_endian_f32_pcm() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0.75_f32.to_ne_bytes());
        bytes.extend_from_slice(&(-0.5_f32).to_ne_bytes());
        assert_eq!(bytes_ne_to_f32(&bytes), vec![0.75, -0.5]);
    }
}
