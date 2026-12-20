use super::{CapturedFrame, RecvTimeoutError};
use std::ffi::CString;
use std::io::Write;
use std::mem::size_of;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SAMPLER_DESC,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11_COMPARISON_NEVER,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HBITMAP, HGDIOBJ, ReleaseDC, SelectObject,
    SetStretchBltMode, StretchBlt, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

fn capture_log(message: &str) {
    if let Ok(path) = std::env::var("YEELIGHT_LOG_FILE") {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "[capture] {message}");
        }
    }
}

fn wide_to_string(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/* ---------------- DXGI GPU 抓屏：桌面纹理 → GPU 着色器缩小 → 读回小图 ---------------- */

const FULLSCREEN_SHADER: &str = r#"
Texture2D srcTex : register(t0);
SamplerState srcSampler : register(s0);
struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv : TEXCOORD0;
};
VSOut VSMain(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}
float4 PSMain(VSOut i) : SV_TARGET {
    return float4(srcTex.Sample(srcSampler, i.uv).rgb, 1.0);
}
"#;

fn compile_shader(source: &str, entry: &str, target: &str) -> Result<Vec<u8>, String> {
    let entry_c = CString::new(entry).map_err(|e| e.to_string())?;
    let target_c = CString::new(target).map_err(|e| e.to_string())?;
    let mut blob: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let result = unsafe {
        D3DCompile(
            source.as_ptr() as *const core::ffi::c_void,
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR::from_raw(entry_c.as_ptr() as *const u8),
            PCSTR::from_raw(target_c.as_ptr() as *const u8),
            0,
            0,
            &mut blob,
            Some(&mut errors),
        )
    };
    if let Err(error) = result {
        let detail = errors
            .and_then(|blob| unsafe {
                let size = blob.GetBufferSize();
                if size == 0 {
                    None
                } else {
                    Some(String::from_utf8_lossy(std::slice::from_raw_parts(
                        blob.GetBufferPointer() as *const u8,
                        size,
                    ))
                    .to_string())
                }
            })
            .unwrap_or_default();
        return Err(format!("编译着色器失败：{error} {detail}"));
    }
    let blob = blob.ok_or_else(|| "着色器字节码为空".to_string())?;
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
    };
    Ok(bytes.to_vec())
}

#[allow(dead_code)]
struct GpuCapture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    render_target: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    stage_width: u32,
    stage_height: u32,
    interval: Duration,
    next_frame: Instant,
    last_raw: Option<Vec<u8>>,
    initial_gdi: Option<GdiCapture>,
    empty_logged: bool,
    first_frame_logged: bool,
}

fn create_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    bind_flags: u32,
    cpu_flags: u32,
) -> Result<ID3D11Texture2D, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind_flags,
        CPUAccessFlags: cpu_flags,
        MiscFlags: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .map_err(|e| format!("创建 D3D11 纹理失败：{e}"))?;
    texture.ok_or_else(|| "D3D11 纹理为空".to_string())
}

impl GpuCapture {
    fn open(display_id: Option<u32>, fps: u32) -> Result<Self, String> {
        let vs_bytes = compile_shader(FULLSCREEN_SHADER, "VSMain", "vs_5_0")?;
        let ps_bytes = compile_shader(FULLSCREEN_SHADER, "PSMain", "ps_5_0")?;
        unsafe {
            let factory: IDXGIFactory1 =
                CreateDXGIFactory1().map_err(|e| format!("创建 DXGI 工厂失败：{e}"))?;
            let mut selected: Option<(IDXGIAdapter1, IDXGIOutput)> = None;
            'adapters: for adapter_index in 0..8u32 {
                let adapter = match factory.EnumAdapters1(adapter_index) {
                    Ok(adapter) => adapter,
                    Err(_) => break,
                };
                for output_index in 0..4u32 {
                    let output = match adapter.EnumOutputs(output_index) {
                        Ok(output) => output,
                        Err(_) => break,
                    };
                    if let Ok(desc) = output.GetDesc() {
                        if desc.AttachedToDesktop.as_bool() {
                            selected = Some((adapter.clone(), output));
                            break 'adapters;
                        }
                    }
                }
            }
            let (adapter, output) =
                selected.ok_or_else(|| "没有找到已接入桌面的显示输出".to_string())?;
            let adapter_desc = adapter.GetDesc().ok();
            let output_desc = output
                .GetDesc()
                .map_err(|e| format!("读取显示输出信息失败：{e}"))?;
            let src_width =
                (output_desc.DesktopCoordinates.right - output_desc.DesktopCoordinates.left).max(1)
                    as u32;
            let src_height =
                (output_desc.DesktopCoordinates.bottom - output_desc.DesktopCoordinates.top).max(1)
                    as u32;
            let output1: IDXGIOutput1 = output
                .cast()
                .map_err(|e| format!("获取 IDXGIOutput1 失败：{e}"))?;
            if let Some(desc) = &adapter_desc {
                capture_log(&format!(
                    "DXGI 适配器：{}（vendor {:04x} device {:04x}），输出：{}，区域 {}x{}",
                    wide_to_string(&desc.Description),
                    desc.VendorId,
                    desc.DeviceId,
                    wide_to_string(&output_desc.DeviceName),
                    src_width,
                    src_height
                ));
            }

            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let mut feature_level = D3D_FEATURE_LEVEL_11_0;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature_level),
                Some(&mut context),
            )
            .map_err(|e| format!("D3D11CreateDevice 失败：{e}"))?;
            let device = device.ok_or_else(|| "D3D11 设备为空".to_string())?;
            let context = context.ok_or_else(|| "D3D11 上下文为空".to_string())?;
            let duplication = output1
                .DuplicateOutput(&device)
                .map_err(|e| format!("DuplicateOutput 失败：{e}"))?;

            // 保持宽高比，把整屏缩到宽度约 240 的小图。
            let stage_width = 240u32;
            let stage_height = ((src_height as f32 * stage_width as f32 / src_width as f32).round()
                as u32)
                .clamp(1, 480);

            let mut vs: Option<ID3D11VertexShader> = None;
            device
                .CreateVertexShader(&vs_bytes, None, Some(&mut vs))
                .map_err(|e| format!("创建顶点着色器失败：{e}"))?;
            let vertex_shader = vs.ok_or_else(|| "顶点着色器为空".to_string())?;
            let mut ps: Option<ID3D11PixelShader> = None;
            device
                .CreatePixelShader(&ps_bytes, None, Some(&mut ps))
                .map_err(|e| format!("创建像素着色器失败：{e}"))?;
            let pixel_shader = ps.ok_or_else(|| "像素着色器为空".to_string())?;
            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
            };
            let mut sampler: Option<ID3D11SamplerState> = None;
            device
                .CreateSamplerState(&sampler_desc, Some(&mut sampler))
                .map_err(|e| format!("创建采样器失败：{e}"))?;
            let sampler = sampler.ok_or_else(|| "采样器为空".to_string())?;

            let render_target = create_texture(
                &device,
                stage_width,
                stage_height,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D11_USAGE_DEFAULT,
                D3D11_BIND_RENDER_TARGET.0 as u32,
                0,
            )?;
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            device
                .CreateRenderTargetView(&render_target, None, Some(&mut rtv))
                .map_err(|e| format!("创建渲染目标视图失败：{e}"))?;
            let rtv = rtv.ok_or_else(|| "渲染目标视图为空".to_string())?;
            let staging = create_texture(
                &device,
                stage_width,
                stage_height,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D11_USAGE_STAGING,
                0,
                D3D11_CPU_ACCESS_READ.0 as u32,
            )?;

            let viewport = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: stage_width as f32,
                Height: stage_height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            context.RSSetViewports(Some(&[viewport]));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            capture_log(&format!(
                "DXGI GPU 抓屏已启用：{src_width}x{src_height} -> {stage_width}x{stage_height}（着色器缩放）"
            ));
            let initial_gdi = GdiCapture::open_with_log(display_id, fps, false).ok();
            let interval = Duration::from_millis(1000 / fps.clamp(1, 30) as u64);
            Ok(Self {
                device,
                context,
                duplication,
                vertex_shader,
                pixel_shader,
                sampler,
                render_target,
                rtv,
                staging,
                stage_width,
                stage_height,
                interval,
                next_frame: Instant::now(),
                last_raw: None,
                initial_gdi,
                empty_logged: false,
                first_frame_logged: false,
            })
        }
    }

    fn try_capture(&mut self) -> Result<Option<Vec<u8>>, String> {
        unsafe {
            let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            match self
                .duplication
                .AcquireNextFrame(5, &mut frame_info, &mut resource)
            {
                Ok(()) => {}
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                    return Err("桌面复制会话失效（锁屏或显示模式切换）".into());
                }
                Err(error) => return Err(format!("AcquireNextFrame 失败：{error}")),
            }

            // LastPresentTime == 0 表示桌面自上次抓取后没有新画面，纹理内容不可用，直接忽略。
            if frame_info.LastPresentTime == 0 && frame_info.AccumulatedFrames == 0 {
                let _ = self.duplication.ReleaseFrame();
                if !self.empty_logged {
                    self.empty_logged = true;
                    capture_log("DXGI 返回空帧（桌面暂时无更新），先沿用上一帧或 GDI 初始帧");
                }
                return Ok(None);
            }

            let capture_result = (|| -> Result<Option<Vec<u8>>, String> {
                let resource = resource.ok_or_else(|| "没有拿到桌面纹理".to_string())?;
                let source: ID3D11Texture2D = resource
                    .cast()
                    .map_err(|e| format!("纹理转换失败：{e}"))?;

                let mut srv: Option<ID3D11ShaderResourceView> = None;
                self.device
                    .CreateShaderResourceView(&source, None, Some(&mut srv))
                    .map_err(|e| format!("创建桌面纹理视图失败：{e}"))?;
                let srv = srv.ok_or_else(|| "桌面纹理视图为空".to_string())?;

                self.context.OMSetRenderTargets(
                    Some(&[Some(self.rtv.clone())]),
                    None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>,
                );
                self.context.VSSetShader(&self.vertex_shader, None);
                self.context.PSSetShader(&self.pixel_shader, None);
                self.context
                    .PSSetShaderResources(0, Some(&[Some(srv)]));
                self.context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
                self.context.Draw(3, 0);
                // 释放对桌面纹理的引用后才能 ReleaseFrame。
                self.context.PSSetShaderResources(0, Some(&[None]));

                self.context.CopyResource(&self.staging, &self.render_target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|e| format!("Map 失败：{e}"))?;
                let row_bytes = (self.stage_width * 4) as usize;
                let pitch = mapped.RowPitch as usize;
                let base = mapped.pData as *const u8;
                let mut raw = Vec::with_capacity(row_bytes * self.stage_height as usize);
                for row in 0..self.stage_height as usize {
                    raw.extend_from_slice(std::slice::from_raw_parts(
                        base.add(row * pitch),
                        row_bytes,
                    ));
                }
                self.context.Unmap(&self.staging, 0);
                if !self.first_frame_logged {
                    self.first_frame_logged = true;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    source.GetDesc(&mut desc);
                    let non_zero = raw.iter().filter(|byte| **byte != 0).count();
                    capture_log(&format!(
                        "首个 DXGI 有效帧：LastPresentTime={} AccumulatedFrames={} 源纹理={}x{} fmt={:?} 非零字节={}/{} 首像素={:?}",
                        frame_info.LastPresentTime,
                        frame_info.AccumulatedFrames,
                        desc.Width,
                        desc.Height,
                        desc.Format,
                        non_zero,
                        raw.len(),
                        &raw[..raw.len().min(4)]
                    ));
                }
                Ok(Some(raw))
            })();
            let _ = self.duplication.ReleaseFrame();
            capture_result
        }
    }

    fn recv_timeout(&mut self, _timeout: Duration) -> Result<CapturedFrame, RecvTimeoutError> {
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

        if self.last_raw.is_none() {
            if let Some(gdi) = self.initial_gdi.as_mut() {
                if let Ok(seed) = gdi.recv_timeout(Duration::from_millis(50)) {
                    self.last_raw = Some(seed.raw);
                    self.initial_gdi = None;
                    capture_log("已用 GDI 抓取初始帧（等待 DXGI 首个有效帧）");
                }
            }
        }

        match self.try_capture() {
            Ok(Some(raw)) => {
                self.initial_gdi = None;
                self.last_raw = Some(raw.clone());
                Ok(CapturedFrame {
                    width: self.stage_width,
                    height: self.stage_height,
                    raw,
                })
            }
            Ok(None) => match &self.last_raw {
                Some(last) => Ok(CapturedFrame {
                    width: self.stage_width,
                    height: self.stage_height,
                    raw: last.clone(),
                }),
                None => Err(RecvTimeoutError::Timeout),
            },
            Err(error) => {
                capture_log(&format!("GPU 抓屏中断：{error}"));
                Err(RecvTimeoutError::Disconnected)
            }
        }
    }
}

/* ---------------- GDI 兜底：整屏 StretchBlt 缩到 160×90 ---------------- */

struct GdiCapture {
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

impl GdiCapture {
    fn open(display_id: Option<u32>, fps: u32) -> Result<Self, String> {
        Self::open_with_log(display_id, fps, true)
    }

    fn open_with_log(_display_id: Option<u32>, fps: u32, log_enabled: bool) -> Result<Self, String> {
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

        let width = 160u32;
        let height = 90u32;
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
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
        if log_enabled {
            capture_log(&format!(
                "GDI 抓屏已启用：{src_width}x{src_height} -> {width}x{height}"
            ));
        }
        let interval = Duration::from_millis(1000 / fps.clamp(1, 30) as u64);
        Ok(Self {
            screen_dc,
            mem_dc,
            bitmap,
            old_object,
            bits: bits as *mut u8,
            width,
            height,
            src_width,
            src_height,
            interval,
            next_frame: Instant::now(),
        })
    }

    fn recv_timeout(&mut self, _timeout: Duration) -> Result<CapturedFrame, RecvTimeoutError> {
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
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        Ok(CapturedFrame {
            width: self.width,
            height: self.height,
            raw,
        })
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_object);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

/* ---------------- 对外统一的抓屏会话：优先 GPU，失败回退 GDI ---------------- */

pub struct CaptureSession {
    gpu: Option<GpuCapture>,
    gdi: Option<GdiCapture>,
}

impl CaptureSession {
    pub fn open(display_id: Option<u32>, fps: u32) -> Result<Self, String> {
        match GpuCapture::open(display_id, fps) {
            Ok(gpu) => Ok(Self {
                gpu: Some(gpu),
                gdi: None,
            }),
            Err(error) => {
                capture_log(&format!("DXGI GPU 抓屏不可用，回退 GDI：{error}"));
                let gdi = GdiCapture::open(display_id, fps)?;
                Ok(Self {
                    gpu: None,
                    gdi: Some(gdi),
                })
            }
        }
    }

    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<CapturedFrame, RecvTimeoutError> {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.recv_timeout(timeout)
        } else if let Some(gdi) = self.gdi.as_mut() {
            gdi.recv_timeout(timeout)
        } else {
            Err(RecvTimeoutError::Disconnected)
        }
    }

    pub fn stop(&self) {}
}
