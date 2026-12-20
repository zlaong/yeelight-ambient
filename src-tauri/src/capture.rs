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

/// Windows 上用 GDI 直接把整个屏幕缩到 160×90 再取色：
/// 只拷贝约 57 KB，而不是每帧复制 33 MB 的 4K 画面，CPU/内存占用低很多。
#[cfg(target_os = "windows")]
mod windows_gdi {
    use super::{CapturedFrame, RecvTimeoutError};
    use std::mem::size_of;
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HBITMAP, HGDIOBJ, ReleaseDC,
        SelectObject, SetStretchBltMode, SRCCOPY, StretchBlt,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    const CAPTURE_WIDTH: u32 = 160;
    const CAPTURE_HEIGHT: u32 = 90;

    pub struct CaptureSession {
        screen_dc: HDC,
        mem_dc: HDC,
        bitmap: HBITMAP,
        old_object: HGDIOBJ,
        bits: *mut u8,
        width: u32,
        height: u32,
        src_width: i32,
        src_height: i32,
        interval: Duration,
        next_frame: Instant,
    }

    impl CaptureSession {
        pub fn open(_display_id: Option<u32>, fps: u32) -> Result<Self, String> {
            let src_width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1);
            let src_height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1);
            let screen_dc = unsafe { GetDC(None) };
            if screen_dc.0.is_null() {
                return Err("无法获取屏幕画布".into());
            }
            let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
            if mem_dc.0.is_null() {
                unsafe { ReleaseDC(None, screen_dc) };
                return Err("无法创建抓屏内存画布".into());
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: CAPTURE_WIDTH as i32,
                biHeight: -(CAPTURE_HEIGHT as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = match unsafe {
                CreateDIBSection(
                    Some(screen_dc),
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    None,
                    0,
                )
            } {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    unsafe {
                        let _ = DeleteDC(mem_dc);
                        ReleaseDC(None, screen_dc);
                    }
                    return Err(format!("创建抓屏位图失败：{error}"));
                }
            };
            if bits.is_null() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(bitmap.0));
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                }
                return Err("抓屏位图为空".into());
            }
            let old_object = unsafe { SelectObject(mem_dc, HGDIOBJ(bitmap.0)) };
            unsafe {
                SetStretchBltMode(mem_dc, COLORONCOLOR);
            }
            let interval = Duration::from_millis(1000 / fps.clamp(1, 30) as u64);
            Ok(Self {
                screen_dc,
                mem_dc,
                bitmap,
                old_object,
                bits: bits as *mut u8,
                width: CAPTURE_WIDTH,
                height: CAPTURE_HEIGHT,
                src_width,
                src_height,
                interval,
                next_frame: Instant::now(),
            })
        }

        pub fn recv_timeout(&mut self, _timeout: Duration) -> Result<CapturedFrame, RecvTimeoutError> {
            let now = Instant::now();
            if self.next_frame > now {
                thread::sleep(self.next_frame - now);
            }
            let now = Instant::now();
            let mut next = self.next_frame + self.interval;
            if next <= now {
                next = now + self.interval;
            }
            self.next_frame = next;

            let ok = unsafe {
                StretchBlt(
                    self.mem_dc,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                    Some(self.screen_dc),
                    0,
                    0,
                    self.src_width,
                    self.src_height,
                    SRCCOPY,
                )
            };
            if !ok.as_bool() {
                return Err(RecvTimeoutError::Timeout);
            }

            let len = (self.width * self.height * 4) as usize;
            let slice = unsafe { std::slice::from_raw_parts(self.bits, len) };
            let mut raw = slice.to_vec();
            for pixel in raw.chunks_exact_mut(4) {
                pixel.swap(0, 2); // GDI 输出 BGRA，转成 RGBA
                pixel[3] = 255;
            }
            Ok(CapturedFrame {
                width: self.width,
                height: self.height,
                raw,
            })
        }

        pub fn stop(&self) {}
    }

    impl Drop for CaptureSession {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem_dc, self.old_object);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.mem_dc);
                ReleaseDC(None, self.screen_dc);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows_gdi::CaptureSession;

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

/// 按屏幕周边顺时针方向取样：上左、上中、上右、右、下右、下中、下左、左。
fn perimeter_regions(segments: usize) -> Vec<(f32, f32, f32, f32)> {
    if segments == 8 {
        return vec![
            (0.0, 0.0, 0.34, 0.24),
            (0.33, 0.0, 0.67, 0.24),
            (0.66, 0.0, 1.0, 0.24),
            (0.88, 0.24, 1.0, 0.76),
            (0.66, 0.76, 1.0, 1.0),
            (0.33, 0.76, 0.67, 1.0),
            (0.0, 0.76, 0.34, 1.0),
            (0.0, 0.24, 0.12, 0.76),
        ];
    }
    let n = segments.max(1) as f32;
    (0..segments.max(1))
        .map(|i| {
            let x0 = i as f32 / n;
            let x1 = (i + 1) as f32 / n;
            (x0, 0.0, x1, 1.0)
        })
        .collect()
}

pub fn sample_frame(raw: &[u8], width: u32, height: u32, segments: usize) -> FrameSample {
    let strip: Vec<Color> = perimeter_regions(segments)
        .into_iter()
        .map(|bounds| avg_region(raw, width, height, bounds))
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
        let sample = sample_frame(&raw, width, height, 8);
        assert_eq!(sample.strip.len(), 8);
        // 上左是绿色
        assert!(sample.strip[0][1] > sample.strip[0][2]);
        // 下中是蓝色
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
        let side_sample = sample_frame(&side_raw, width, height, 8);
        assert!(side_sample.lamp_left[1] > side_sample.lamp_left[2]);
        assert!(side_sample.lamp_right[2] > side_sample.lamp_right[1]);
    }
}
