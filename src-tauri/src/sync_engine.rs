use crate::capture::{sample_frame, CaptureSession, Color, FrameSample};
use crate::config::SyncConfig;
use crate::yeelight::{self, DeviceInfo, LightSnapshot, UdpSession};
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Default)]
pub struct SyncStatus {
    pub running: bool,
    pub fps: f32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewPayload {
    pub strip: Vec<String>,
    pub lamp: Vec<String>,
    pub lamp_mode: String,
}

struct StripRuntime {
    device: DeviceInfo,
    snapshot: LightSnapshot,
    session: UdpSession,
    segment_count: usize,
}

struct LampRuntime {
    device: DeviceInfo,
    snapshot: LightSnapshot,
    session: UdpSession,
}

struct RunningSync {
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<SyncConfig>>,
    join: Option<JoinHandle<()>>,
}

pub struct SyncController {
    app: AppHandle,
    inner: Mutex<Option<RunningSync>>,
    status: Arc<Mutex<SyncStatus>>,
}

impl SyncController {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            inner: Mutex::new(None),
            status: Arc::new(Mutex::new(SyncStatus::default())),
        }
    }

    pub fn status(&self) -> SyncStatus {
        self.status
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn update_config(&self, config: SyncConfig) -> Result<(), String> {
        let config = config.normalized();
        let guard = self.inner.lock().map_err(|_| "同步状态锁失败".to_string())?;
        match guard.as_ref() {
            Some(running) => {
                if let Ok(mut current) = running.config.lock() {
                    *current = config;
                }
                Ok(())
            }
            None => Err("同步还没有开始".into()),
        }
    }

    pub fn start(
        &self,
        config: SyncConfig,
        devices: &[DeviceInfo],
        restore_on_stop: bool,
    ) -> Result<(), String> {
        let config = config.normalized();
        {
            let guard = self.inner.lock().map_err(|_| "同步状态锁失败".to_string())?;
            if guard.is_some() {
                return Err("同步已经在运行".into());
            }
        }

        if !config.strip_enabled && !config.lamp_enabled {
            return Err("请至少选择一盏灯参与同步".into());
        }
        let strip_device = if config.strip_enabled {
            devices.iter().find(|d| d.kind == "strip").cloned()
        } else {
            None
        };
        let lamp_device = if config.lamp_enabled {
            devices.iter().find(|d| d.kind == "lamp").cloned()
        } else {
            None
        };
        if strip_device.is_none() && lamp_device.is_none() {
            return Err("已选择的灯具不在线，请重新扫描或勾选其他灯".into());
        }

        let mut errors: Vec<String> = Vec::new();
        let strip = match strip_device {
            Some(device) => match start_strip(device, &config) {
                Ok(runtime) => Some(runtime),
                Err(error) => {
                    errors.push(format!("灯带启动失败：{error}"));
                    None
                }
            },
            None => None,
        };
        let lamp = match lamp_device {
            Some(device) => match start_lamp(device, &config) {
                Ok(runtime) => Some(runtime),
                Err(error) => {
                    errors.push(format!("挂灯启动失败：{error}"));
                    None
                }
            },
            None => None,
        };

        if strip.is_none() && lamp.is_none() {
            return Err(errors
                .into_iter()
                .next()
                .unwrap_or_else(|| "没有可用的灯光设备".into()));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let shared_config = Arc::new(Mutex::new(config.clone()));
        let status = Arc::clone(&self.status);
        {
            if let Ok(mut guard) = status.lock() {
                *guard = SyncStatus {
                    running: true,
                    fps: 0.0,
                    error: None,
                };
            }
        }
        let _ = self.app.emit(
            "sync-status",
            &SyncStatus {
                running: true,
                fps: 0.0,
                error: None,
            },
        );

        let app = self.app.clone();
        let thread_stop = Arc::clone(&stop);
        let thread_config = Arc::clone(&shared_config);
        let thread_status = Arc::clone(&status);
        let join = thread::Builder::new()
            .name("yeelight-sync".into())
            .spawn(move || {
                run_sync_loop(
                    app,
                    thread_stop,
                    thread_config,
                    strip,
                    lamp,
                    config,
                    restore_on_stop,
                    thread_status,
                );
            })
            .map_err(|e| format!("启动同步线程失败：{e}"))?;

        let mut guard = self.inner.lock().map_err(|_| "同步状态锁失败".to_string())?;
        *guard = Some(RunningSync {
            stop,
            config: shared_config,
            join: Some(join),
        });
        Ok(())
    }

    pub fn stop(&self) -> Result<(), String> {
        let running = {
            let mut guard = self.inner.lock().map_err(|_| "同步状态锁失败".to_string())?;
            guard.take()
        };
        if let Some(mut running) = running {
            running.stop.store(true, Ordering::SeqCst);
            if let Some(join) = running.join.take() {
                let _ = join.join();
            }
        }
        Ok(())
    }
}

fn start_strip(device: DeviceInfo, _config: &SyncConfig) -> Result<StripRuntime, String> {
    let snapshot = yeelight::snapshot(&device.ip, "strip")?;
    if let Err(error) = yeelight::prepare_for_sync(&device.ip, "strip", &snapshot) {
        let _ = yeelight::restore_snapshot(&device.ip, "strip", &snapshot);
        return Err(error);
    }
    let session = match UdpSession::open(&device.ip) {
        Ok(session) => session,
        Err(error) => {
            let _ = yeelight::restore_snapshot(&device.ip, "strip", &snapshot);
            return Err(error);
        }
    };
    let segment_count = if snapshot.strip_length > 0 {
        snapshot.strip_length as usize
    } else if device.segment_count > 0 {
        device.segment_count as usize
    } else {
        8
    };
    Ok(StripRuntime {
        device,
        snapshot,
        session,
        segment_count: segment_count.clamp(1, 32),
    })
}

fn start_lamp(device: DeviceInfo, _config: &SyncConfig) -> Result<LampRuntime, String> {
    let snapshot = yeelight::snapshot(&device.ip, "lamp")?;
    if let Err(error) = yeelight::prepare_for_sync(&device.ip, "lamp", &snapshot) {
        let _ = yeelight::restore_snapshot(&device.ip, "lamp", &snapshot);
        return Err(error);
    }
    let session = match UdpSession::open(&device.ip) {
        Ok(session) => session,
        Err(error) => {
            let _ = yeelight::restore_snapshot(&device.ip, "lamp", &snapshot);
            return Err(error);
        }
    };
    Ok(LampRuntime {
        device,
        snapshot,
        session,
    })
}

fn finalize(
    app: &AppHandle,
    status_arc: &Mutex<SyncStatus>,
    strip: &Option<StripRuntime>,
    lamp: &Option<LampRuntime>,
    restore_on_stop: bool,
    error: Option<String>,
) {
    if restore_on_stop {
        if let Some(runtime) = strip {
            let _ = yeelight::restore_snapshot(&runtime.device.ip, "strip", &runtime.snapshot);
        }
        if let Some(runtime) = lamp {
            let _ = yeelight::restore_snapshot(&runtime.device.ip, "lamp", &runtime.snapshot);
        }
    }
    let status = SyncStatus {
        running: false,
        fps: 0.0,
        error: error.clone(),
    };
    if let Ok(mut guard) = status_arc.lock() {
        *guard = status.clone();
    }
    let _ = app.emit("sync-status", &status);
    if let Some(message) = error {
        let _ = app.emit("sync-toast", &message);
    }
}

fn smooth_step(current: &mut [f32; 3], target: [f32; 3], alpha: f32) {
    for channel in 0..3 {
        current[channel] += (target[channel] - current[channel]) * alpha;
    }
}

fn transform_color(color: Color, saturation: f32, brightness: f32) -> [u8; 3] {
    let luminance = 0.299 * color[0] + 0.587 * color[1] + 0.114 * color[2];
    let mut out = [0u8; 3];
    for channel in 0..3 {
        let value = (luminance + (color[channel] - luminance) * saturation) * brightness;
        out[channel] = value.clamp(0.0, 255.0).round() as u8;
    }
    out
}

fn color_hex(color: Color) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        color[0].clamp(0.0, 255.0).round() as u8,
        color[1].clamp(0.0, 255.0).round() as u8,
        color[2].clamp(0.0, 255.0).round() as u8
    )
}

fn average_color(colors: &[Color]) -> Color {
    if colors.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let mut sum = [0.0f32; 3];
    for color in colors {
        sum[0] += color[0];
        sum[1] += color[1];
        sum[2] += color[2];
    }
    let count = colors.len() as f32;
    [sum[0] / count, sum[1] / count, sum[2] / count]
}

fn rgb_u32(color: [u8; 3]) -> u32 {
    yeelight::rgb_int(color[0], color[1], color[2])
}

fn max_delta(previous: &[[u8; 3]], next: &[[u8; 3]]) -> i32 {
    if previous.len() != next.len() {
        return 255;
    }
    let mut max = 0i32;
    for (a, b) in previous.iter().zip(next.iter()) {
        for channel in 0..3 {
            let delta = (a[channel] as i32 - b[channel] as i32).abs();
            if delta > max {
                max = delta;
            }
        }
    }
    max
}

fn calibration_palette_sample(segments: usize) -> FrameSample {
    // 与校准页保持亮一段、黑一段：奇数段红/黄/绿/紫，偶数段熄灭。
    const PALETTE: [[u8; 3]; 8] = [
        [255, 59, 48],
        [0, 0, 0],
        [255, 230, 0],
        [0, 0, 0],
        [46, 230, 90],
        [0, 0, 0],
        [177, 76, 255],
        [0, 0, 0],
    ];
    let count = segments.max(1);
    let strip: Vec<Color> = (0..count)
        .map(|index| {
            let color = PALETTE[index % PALETTE.len()];
            [color[0] as f32, color[1] as f32, color[2] as f32]
        })
        .collect();
    let average = average_color(&strip);
    FrameSample {
        strip,
        lamp: average,
        lamp_left: average,
        lamp_right: average,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_sync_loop(
    app: AppHandle,
    stop: Arc<AtomicBool>,
    shared_config: Arc<Mutex<SyncConfig>>,
    mut strip: Option<StripRuntime>,
    mut lamp: Option<LampRuntime>,
    initial_config: SyncConfig,
    restore_on_stop: bool,
    status_arc: Arc<Mutex<SyncStatus>>,
) {
    let mut config = initial_config.normalized();
    let segments = strip
        .as_ref()
        .map(|runtime| runtime.segment_count)
        .unwrap_or(8);

    let mut active_fps = config.target_fps();
    let mut capture: Option<CaptureSession> = if config.calibration_palette {
        None
    } else {
        match CaptureSession::open(config.display_id, active_fps) {
            Ok(capture) => Some(capture),
            Err(error) => {
                finalize(
                    &app,
                    &status_arc,
                    &strip,
                    &lamp,
                    restore_on_stop,
                    Some(error),
                );
                return;
            }
        }
    };

    let started = Instant::now();
    let mut last_frame_at: Option<Instant> = None;
    let mut palette_tick = Instant::now();
    let mut initialized = false;

    let mut strip_smooth: Vec<Color> = Vec::new();
    let mut lamp_smooth: Color = [0.0, 0.0, 0.0];
    let mut lamp_left_smooth: Color = [0.0, 0.0, 0.0];
    let mut lamp_right_smooth: Color = [0.0, 0.0, 0.0];

    let mut last_strip_sent: Vec<[u8; 3]> = Vec::new();
    let mut last_strip_mapping = config.strip_mapping.clone();
    let mut last_strip_boundaries = config.strip_boundaries.clone();
    let mut last_lamp_sent: Vec<[u8; 3]> = Vec::new();
    let mut last_lamp_mapping = config.lamp_mapping.clone();
    let mut last_bg_bright: Option<u32> = None;

    let mut frames_in_window: u32 = 0;
    let mut window_start = Instant::now();
    let mut last_preview_emit = Instant::now() - Duration::from_secs(1);
    let mut error: Option<String> = None;

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }

        if let Ok(guard) = shared_config.lock() {
            config = guard.clone().normalized();
        }

        let wanted_fps = config.target_fps();
        let want_capture = !config.calibration_palette;
        if want_capture != capture.is_some() || (want_capture && wanted_fps != active_fps) {
            if let Some(active_capture) = capture.take() {
                active_capture.stop();
            }
            active_fps = wanted_fps;
            if want_capture {
                match CaptureSession::open(config.display_id, wanted_fps) {
                    Ok(new_capture) => {
                        capture = Some(new_capture);
                        last_frame_at = Some(Instant::now());
                    }
                    Err(open_error) => {
                        error = Some(open_error);
                        break;
                    }
                }
            } else {
                last_frame_at = None;
                palette_tick = Instant::now();
            }
        }

        if want_capture {
            if let Some(at) = last_frame_at {
                if at.elapsed() > Duration::from_secs(6) {
                    error =
                        Some("屏幕采集超过 6 秒没有新画面，请检查屏幕录制权限或显示器状态".into());
                    break;
                }
            } else if !initialized && started.elapsed() > Duration::from_secs(8) {
                error = Some("没有收到屏幕画面，请检查屏幕录制权限后重试".into());
                break;
            }
        }

        let sample = if let Some(active_capture) = capture.as_mut() {
            let frame = match active_capture.recv_timeout(Duration::from_millis(250)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    error = Some("屏幕采集已中断".into());
                    break;
                }
            };
            if frame.raw.len() < 4 || frame.width == 0 || frame.height == 0 {
                continue;
            }
            last_frame_at = Some(Instant::now());
            frames_in_window += 1;
            sample_frame(
                &frame.raw,
                frame.width,
                frame.height,
                &config.strip_boundaries,
                segments,
            )
        } else {
            let interval = Duration::from_millis(1000 / active_fps.max(1) as u64);
            let now = Instant::now();
            if palette_tick > now {
                thread::sleep(palette_tick - now);
            }
            palette_tick = Instant::now() + interval;
            frames_in_window += 1;
            calibration_palette_sample(segments)
        };

        if !initialized {
            strip_smooth = sample.strip.clone();
            lamp_smooth = sample.lamp;
            lamp_left_smooth = sample.lamp_left;
            lamp_right_smooth = sample.lamp_right;
            initialized = true;
        } else {
            let smooth = config.smooth.clamp(0, 100) as f32 / 100.0;
            let alpha = (1.0 - smooth * 0.88).clamp(0.12, 1.0);
            if strip_smooth.len() != sample.strip.len() {
                strip_smooth = sample.strip.clone();
            } else {
                for (current, target) in strip_smooth.iter_mut().zip(sample.strip.iter()) {
                    smooth_step(current, *target, alpha);
                }
            }
            smooth_step(&mut lamp_smooth, sample.lamp, alpha);
            smooth_step(&mut lamp_left_smooth, sample.lamp_left, alpha);
            smooth_step(&mut lamp_right_smooth, sample.lamp_right, alpha);
        }

        let saturation = config.saturation.clamp(80, 160) as f32 / 100.0;
        let brightness = config.brightness.clamp(10, 100) as f32 / 100.0;
        let threshold = (config.threshold.min(30) as f32 / 100.0 * 255.0).ceil() as i32;

        // ----- 灯带 -----
        if let Some(runtime) = strip.as_mut() {
            if last_strip_mapping != config.strip_mapping
                || last_strip_boundaries != config.strip_boundaries
            {
                last_strip_sent.clear();
                last_strip_mapping = config.strip_mapping.clone();
                last_strip_boundaries = config.strip_boundaries.clone();
            }
            let (next_colors, command_result): (Vec<[u8; 3]>, bool) =
                if config.strip_mapping == "solid" {
                    let average = average_color(&strip_smooth);
                    let transformed = transform_color(average, saturation, brightness);
                    let next = vec![transformed];
                    let should_send = max_delta(&last_strip_sent, &next) >= threshold.max(1);
                    if should_send {
                        match runtime
                            .session
                            .command("set_rgb", json!([rgb_u32(transformed), "sudden", 0]))
                        {
                            Ok(()) => (next, true),
                            Err(send_error) => {
                                error = Some(send_error);
                                break;
                            }
                        }
                    } else {
                        (last_strip_sent.clone(), false)
                    }
                } else {
                    let next: Vec<[u8; 3]> = strip_smooth
                        .iter()
                        .map(|color| transform_color(*color, saturation, brightness))
                        .collect();
                    let should_send = max_delta(&last_strip_sent, &next) >= threshold.max(1);
                    if should_send {
                        let values: Vec<u32> = next.iter().map(|c| rgb_u32(*c)).collect();
                        let params = serde_json::to_value(values).map_err(|e| e.to_string());
                        let params = match params {
                            Ok(params) => params,
                            Err(send_error) => {
                                error = Some(send_error);
                                break;
                            }
                        };
                        match runtime.session.command("set_segment_rgb", params) {
                            Ok(()) => (next, true),
                            Err(send_error) => {
                                error = Some(send_error);
                                break;
                            }
                        }
                    } else {
                        (last_strip_sent.clone(), false)
                    }
                };
            if command_result {
                last_strip_sent = next_colors;
            }
        }

        // ----- 屏幕挂灯 RGB 背光 -----
        if let Some(runtime) = lamp.as_mut() {
            if last_lamp_mapping != config.lamp_mapping {
                last_lamp_sent.clear();
                last_lamp_mapping = config.lamp_mapping.clone();
            }
            let original_bright = runtime.snapshot.bg_bright.clamp(1, 100) as f32;
            let target_bright =
                ((original_bright * brightness).round() as u32).clamp(1, 100);

            if config.lamp_mapping == "zones" {
                if last_bg_bright != Some(target_bright) {
                    if let Err(send_error) = runtime.session.command(
                        "bg_set_bright",
                        json!([target_bright, "sudden", 0]),
                    ) {
                        error = Some(send_error);
                        break;
                    }
                    last_bg_bright = Some(target_bright);
                }
                let left = transform_color(lamp_left_smooth, saturation, 1.0);
                let right = transform_color(lamp_right_smooth, saturation, 1.0);
                let next = vec![left, right];
                if max_delta(&last_lamp_sent, &next) >= threshold.max(1) {
                    let values = json!([rgb_u32(left), rgb_u32(right)]);
                    match runtime.session.command("set_segment_rgb", values) {
                        Ok(()) => {
                            last_lamp_sent = next;
                        }
                        Err(send_error) => {
                            error = Some(send_error);
                            break;
                        }
                    }
                }
            } else {
                let color = transform_color(lamp_smooth, saturation, 1.0);
                let next = vec![color];
                let changed = max_delta(&last_lamp_sent, &next) >= threshold.max(1)
                    || last_bg_bright != Some(target_bright)
                    || last_lamp_mapping != "solid";
                if changed {
                    let params = json!([
                        "color",
                        rgb_u32(color),
                        target_bright,
                        0,
                        "sudden"
                    ]);
                    match runtime.session.command("bg_set_scene", params) {
                        Ok(()) => {
                            last_lamp_sent = next;
                            last_bg_bright = Some(target_bright);
                        }
                        Err(send_error) => {
                            error = Some(send_error);
                            break;
                        }
                    }
                }
            }
        }

        // ----- 预览事件（约 2.5 次/秒，降低界面重绘和 GPU 占用）-----
        if last_preview_emit.elapsed() >= Duration::from_millis(400) {
            let strip_preview = if config.strip_mapping == "solid" {
                vec![color_hex(average_color(&strip_smooth))]
            } else {
                strip_smooth.iter().map(|color| color_hex(*color)).collect()
            };
            let lamp_preview = if config.lamp_mapping == "zones" {
                vec![color_hex(lamp_left_smooth), color_hex(lamp_right_smooth)]
            } else {
                vec![color_hex(lamp_smooth)]
            };
            let payload = PreviewPayload {
                strip: strip_preview,
                lamp: lamp_preview,
                lamp_mode: config.lamp_mapping.clone(),
            };
            let _ = app.emit("sync-preview", &payload);
            last_preview_emit = Instant::now();
        }

        // ----- 帧率与状态事件（约 1 次/秒）-----
        if window_start.elapsed() >= Duration::from_secs(1) {
            let fps = frames_in_window as f32 / window_start.elapsed().as_secs_f32();
            frames_in_window = 0;
            window_start = Instant::now();
            let status = SyncStatus {
                running: true,
                fps: (fps * 10.0).round() / 10.0,
                error: None,
            };
            if let Ok(mut guard) = status_arc.lock() {
                *guard = status.clone();
            }
            let _ = app.emit("sync-status", &status);
        }
    }

    if let Some(active_capture) = capture.as_ref() {
        active_capture.stop();
    }
    finalize(
        &app,
        &status_arc,
        &strip,
        &lamp,
        restore_on_stop,
        error,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_transform_and_smoothing_helpers() {
        let half = transform_color([255.0, 0.0, 0.0], 1.0, 0.5);
        assert_eq!(half, [128, 0, 0]);
        let gray = transform_color([100.0, 200.0, 50.0], 0.0, 1.0);
        assert_eq!(gray[0], gray[1]);
        assert_eq!(gray[1], gray[2]);

        let mut current = [100.0, 100.0, 100.0];
        smooth_step(&mut current, [200.0, 100.0, 0.0], 0.5);
        assert_eq!(current, [150.0, 100.0, 50.0]);

        assert_eq!(max_delta(&[[0, 0, 0]], &[[10, 0, 0]]), 10);
        assert_eq!(max_delta(&[[0, 0, 0]], &[[0, 0, 0]]), 0);
        assert_eq!(max_delta(&[], &[[0, 0, 0]]), 255);
        assert_eq!(color_hex([255.0, 128.0, 0.0]), "#FF8000");
        assert_eq!(average_color(&[[0.0, 0.0, 0.0], [200.0, 100.0, 50.0]]), [100.0, 50.0, 25.0]);
    }

    #[test]
    fn calibration_palette_matches_frontend_colors() {
        let sample = calibration_palette_sample(8);
        assert_eq!(sample.strip.len(), 8);
        assert_eq!(sample.strip[0], [255.0, 59.0, 48.0]);
        assert_eq!(sample.strip[1], [0.0, 0.0, 0.0]);
        assert_eq!(sample.strip[2], [255.0, 230.0, 0.0]);
        assert_eq!(sample.strip[4], [46.0, 230.0, 90.0]);
        assert_eq!(sample.strip[6], [177.0, 76.0, 255.0]);
        assert_eq!(sample.strip[7], [0.0, 0.0, 0.0]);
        assert_eq!(sample.lamp, average_color(&sample.strip));
    }
}
