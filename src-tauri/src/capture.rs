use serde::{Deserialize, Serialize};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

pub type Color = [f32; 3];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct FrameSample {
    pub strip: Vec<Color>,
    pub lamp: Color,
    pub lamp_left: Color,
    pub lamp_right: Color,
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub raw: Vec<u8>,
}

pub fn list_displays() -> Result<Vec<DisplayInfo>, String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("读取显示器列表失败：{e}"))?;
    let mut displays = Vec::new();
    for monitor in &monitors {
        let id = match monitor.id() {
            Ok(id) => id,
            Err(_) => continue,
        };
        displays.push(DisplayInfo {
            id,
            name: monitor
                .friendly_name()
                .unwrap_or_else(|_| format!("显示器 {id}")),
            width: monitor.width().unwrap_or(0),
            height: monitor.height().unwrap_or(0),
            scale_factor: monitor.scale_factor().unwrap_or(1.0),
            is_primary: monitor.is_primary().unwrap_or(false),
        });
    }
    Ok(displays)
}

#[cfg(not(target_os = "windows"))]
fn friendly_capture_error(error: impl ToString) -> String {
    let raw = error.to_string();
    let lower = raw.to_lowercase();
    let permission = lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("tcc")
        || lower.contains("not authorized")
        || lower.contains("declined")
        || lower.contains("not allowed")
        || lower.contains("shareable content")
        || lower.contains("screen capture kit");
    if permission {
        if cfg!(target_os = "macos") {
            return format!(
                "无法抓取屏幕：请在 macOS「系统设置 → 隐私与安全性 → 屏幕录制」中允许 Yeelight Ambient（或运行它的终端），并确认显示器已唤醒，然后重启应用再试。（{raw}）"
            );
        }
        return format!("无法抓取屏幕：请检查系统的屏幕录制权限。（{raw}）");
    }
    format!("无法抓取屏幕：{raw}")
}

#[cfg(not(target_os = "windows"))]
pub struct CaptureSession {
    recorder: xcap::VideoRecorder,
    frames: xcap::FrameReceiver,
}

#[cfg(not(target_os = "windows"))]
impl CaptureSession {
    pub fn open(display_id: Option<u32>, fps: u32) -> Result<Self, String> {
        use xcap::{Monitor, OutputSize, VideoRecorderOptions};
        let monitors = Monitor::all().map_err(friendly_capture_error)?;
        let monitor = display_id
            .and_then(|wanted| monitors.iter().find(|m| m.id().ok() == Some(wanted)))
            .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
            .or_else(|| monitors.first())
            .ok_or_else(|| "没有找到可用的显示器".to_string())?;

        let options = VideoRecorderOptions::default()
            .fps(fps.clamp(1, 30))
            .captures_cursor(false)
            .excludes_own_windows(true)
            .output_size(OutputSize::Logical)
            .channel_capacity(1);

        let (recorder, frames) = monitor
            .video_recorder_with_options(options)
            .map_err(friendly_capture_error)?;
        recorder.start().map_err(friendly_capture_error)?;
        Ok(Self { recorder, frames })
    }

    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<CapturedFrame, RecvTimeoutError> {
        let frame = self.frames.recv_timeout(timeout)?;
        Ok(CapturedFrame {
            width: frame.width,
            height: frame.height,
            raw: frame.raw,
        })
    }

    pub fn stop(&self) {
        let _ = self.recorder.stop();
    }
}

#[cfg(target_os = "windows")]
#[path = "capture_win.rs"]
mod capture_win;

#[cfg(target_os = "windows")]
pub use capture_win::CaptureSession;


fn avg_region(raw: &[u8], width: u32, height: u32, bounds: (f32, f32, f32, f32)) -> Color {
    let (w, h) = (width as i64, height as i64);
    if w <= 0 || h <= 0 {
        return [0.0, 0.0, 0.0];
    }
    let x0 = ((bounds.0.clamp(0.0, 1.0) * width as f32) as i64).clamp(0, w - 1);
    let y0 = ((bounds.1.clamp(0.0, 1.0) * height as f32) as i64).clamp(0, h - 1);
    let x1 = (((bounds.2.clamp(0.0, 1.0) * width as f32) as i64).max(x0 + 1)).min(w);
    let y1 = (((bounds.3.clamp(0.0, 1.0) * height as f32) as i64).max(y0 + 1)).min(h);

    let cols = 12i64;
    let rows = 8i64;
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut count = 0.0f64;

    for iy in 0..rows {
        let y = y0 + (iy * (y1 - y0 - 1)) / (rows - 1).max(1);
        for ix in 0..cols {
            let x = x0 + (ix * (x1 - x0 - 1)) / (cols - 1).max(1);
            let idx = ((y * w + x) * 4) as usize;
            if idx + 2 < raw.len() {
                sum_r += raw[idx] as f64;
                sum_g += raw[idx + 1] as f64;
                sum_b += raw[idx + 2] as f64;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return [0.0, 0.0, 0.0];
    }
    [
        (sum_r / count) as f32,
        (sum_g / count) as f32,
        (sum_b / count) as f32,
    ]
}

fn effective_boundaries(boundaries: &[f32], segments: usize) -> Vec<f32> {
    let count = segments.max(1);
    if boundaries.len() == count + 1
        && boundaries.iter().all(|value| value.is_finite())
        && boundaries.windows(2).all(|pair| pair[1] > pair[0] + 0.01)
    {
        return boundaries.to_vec();
    }
    (0..=count)
        .map(|index| index as f32 * 100.0 / count as f32)
        .collect()
}

/// 按百分比沿屏幕外圈取点（0% 左上角，顺时针），再按每条边等比例向内缩进。
fn perimeter_point(width: f32, height: f32, pct: f32, inset: f32) -> (f32, f32) {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let total = 2.0 * (w + h);
    let d = (pct.rem_euclid(100.0) / 100.0) * total;
    let inner_w = (w - 2.0 * inset).max(1.0);
    let inner_h = (h - 2.0 * inset).max(1.0);
    if d <= w {
        (inset + (d / w) * inner_w, inset)
    } else if d <= w + h {
        (w - inset, inset + ((d - w) / h) * inner_h)
    } else if d <= 2.0 * w + h {
        (w - inset - ((d - w - h) / w) * inner_w, h - inset)
    } else {
        (inset, h - inset - ((d - 2.0 * w - h) / h) * inner_h)
    }
}

fn avg_patch(raw: &[u8], width: u32, height: u32, cx: f32, cy: f32, half: i32) -> Color {
    let w = width as i64;
    let h = height as i64;
    if w <= 0 || h <= 0 {
        return [0.0, 0.0, 0.0];
    }
    let x0 = cx.round() as i64;
    let y0 = cy.round() as i64;
    let ys = (y0 - half as i64).max(0);
    let ye = (y0 + half as i64).min(h - 1);
    let xs = (x0 - half as i64).max(0);
    let xe = (x0 + half as i64).min(w - 1);
    let mut sum = [0.0f64; 3];
    let mut count = 0.0f64;
    for y in ys..=ye {
        for x in xs..=xe {
            let idx = ((y * w + x) * 4) as usize;
            if idx + 2 < raw.len() {
                sum[0] += raw[idx] as f64;
                sum[1] += raw[idx + 1] as f64;
                sum[2] += raw[idx + 2] as f64;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return [0.0, 0.0, 0.0];
    }
    [
        (sum[0] / count) as f32,
        (sum[1] / count) as f32,
        (sum[2] / count) as f32,
    ]
}

fn sample_perimeter_span(
    raw: &[u8],
    width: u32,
    height: u32,
    start_pct: f32,
    end_pct: f32,
    inset: f32,
    half: i32,
) -> Color {
    let span = (end_pct - start_pct).max(0.0);
    let count = if span <= 0.001 {
        1
    } else {
        ((span / 2.5).ceil() as usize).clamp(3, 20)
    };
    let mut sum = [0.0f64; 3];
    for index in 0..count {
        let t = (index as f32 + 0.5) / count as f32;
        let pct = start_pct + span * t;
        let (cx, cy) = perimeter_point(width as f32, height as f32, pct, inset);
        let color = avg_patch(raw, width, height, cx, cy, half);
        sum[0] += color[0] as f64;
        sum[1] += color[1] as f64;
        sum[2] += color[2] as f64;
    }
    let count = count as f64;
    [
        (sum[0] / count) as f32,
        (sum[1] / count) as f32,
        (sum[2] / count) as f32,
    ]
}

/// 按用户校准的周长百分比边界逐段取样，支持末尾留空和超过 100% 绕回。
pub fn sample_frame(
    raw: &[u8],
    width: u32,
    height: u32,
    boundaries: &[f32],
    segments: usize,
) -> FrameSample {
    let count = segments.max(1);
    let bounds = effective_boundaries(boundaries, count);
    let min_dim = (width as f32).min(height as f32).max(1.0);
    // 校准色带从屏幕边缘向内约 5%–11%，取 3.5% 深度的 5×5 小块，既落在纯色块内又避免边缘发虚。
    let inset = min_dim * 0.035;
    let half = ((min_dim / 60.0).round() as i32).max(1);
    let strip: Vec<Color> = (0..count)
        .map(|index| {
            sample_perimeter_span(
                raw,
                width,
                height,
                bounds[index],
                bounds[index + 1],
                inset,
                half,
            )
        })
        .collect();
    let count = strip.len().max(1) as f32;
    let mut sum = [0.0f32; 3];
    for color in &strip {
        sum[0] += color[0];
        sum[1] += color[1];
        sum[2] += color[2];
    }
    FrameSample {
        lamp: [sum[0] / count, sum[1] / count, sum[2] / count],
        lamp_left: avg_region(raw, width, height, (0.0, 0.0, 0.5, 1.0)),
        lamp_right: avg_region(raw, width, height, (0.5, 0.0, 1.0, 1.0)),
        strip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_frame(width: u32, height: u32) -> Vec<u8> {
        let mut raw = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                if y < height / 2 {
                    raw[idx + 1] = 255; // 上半屏绿
                } else {
                    raw[idx + 2] = 255; // 下半屏蓝
                }
                raw[idx + 3] = 255;
            }
        }
        raw
    }

    #[test]
    fn samples_perimeter_segments() {
        let (width, height) = (16, 10);
        let raw = test_frame(width, height);
        let sample = sample_frame(&raw, width, height, &[], 8);
        assert_eq!(sample.strip.len(), 8);
        // 上左是绿色
        assert!(sample.strip[0][1] > sample.strip[0][2]);
        // 下中偏右是蓝色
        assert!(sample.strip[5][2] > sample.strip[5][1]);
        // 整体平均既有绿也有蓝
        assert!(sample.lamp[1] > 50.0);
        assert!(sample.lamp[2] > 50.0);
        // 上下分色的画面里，左右半屏各自都混有绿和蓝
        assert!(sample.lamp_left[1] > 50.0 && sample.lamp_left[2] > 50.0);
        assert!(sample.lamp_right[1] > 50.0 && sample.lamp_right[2] > 50.0);

        // 左右分色的画面里，左半屏偏绿、右半屏偏蓝
        let mut side_raw = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                if x < width / 2 {
                    side_raw[idx + 1] = 255;
                } else {
                    side_raw[idx + 2] = 255;
                }
                side_raw[idx + 3] = 255;
            }
        }
        let side_sample = sample_frame(&side_raw, width, height, &[], 8);
        assert!(side_sample.lamp_left[1] > side_sample.lamp_left[2]);
        assert!(side_sample.lamp_right[2] > side_sample.lamp_right[1]);
    }

    #[test]
    fn custom_boundaries_support_gap_and_wrap() {
        let (width, height) = (20, 10);
        let raw = test_frame(width, height);
        let gap_bounds = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0];
        let sample = sample_frame(&raw, width, height, &gap_bounds, 8);
        assert_eq!(sample.strip.len(), 8);
        // 最后一段覆盖到 70%–80%（底边偏左），仍是下半屏的蓝色
        assert!(sample.strip[7][2] > sample.strip[7][1]);

        let wrap_bounds = [0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0, 105.0, 115.0];
        let wrapped = sample_frame(&raw, width, height, &wrap_bounds, 8);
        assert_eq!(wrapped.strip.len(), 8);
        // 段 8 从 105% 绕回上边左段，应采到上半屏的绿色
        assert!(wrapped.strip[7][1] > wrapped.strip[7][2]);
    }
}
