mod capture;
mod config;
mod sync_engine;
mod yeelight;

use capture::DisplayInfo;
use config::{normalize_strip_boundaries, Settings, SyncConfig};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use sync_engine::{SyncController, SyncStatus};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use yeelight::{DeviceInfo, DeviceView};

#[derive(Clone)]
struct CalibrationSession {
    started_preview: bool,
    original_config: Option<SyncConfig>,
    current_boundaries: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
struct CalibrationInit {
    boundaries: Vec<f32>,
    segment_count: u32,
    brightness: u32,
    saturation: u32,
    sync_running: bool,
    preview_started: bool,
    preview_error: Option<String>,
}

struct AppState {
    devices: Mutex<Vec<DeviceInfo>>,
    settings: Mutex<Settings>,
    sync: SyncController,
    settings_path: PathBuf,
    calibration: Mutex<Option<CalibrationSession>>,
}

impl AppState {
    fn new(app: &AppHandle) -> Result<Self, String> {
        let dir = app
            .path()
            .app_config_dir()
            .map_err(|e| format!("读取配置目录失败：{e}"))?;
        let settings_path = dir.join("settings.json");
        let settings = Settings::load(&settings_path);
        Ok(Self {
            devices: Mutex::new(Vec::new()),
            settings: Mutex::new(settings),
            sync: SyncController::new(app.clone()),
            settings_path,
            calibration: Mutex::new(None),
        })
    }
}

fn device_by_kind(state: &AppState, kind: &str) -> Result<DeviceInfo, String> {
    state
        .devices
        .lock()
        .map_err(|_| "设备列表锁失败".to_string())?
        .iter()
        .find(|device| device.kind == kind)
        .cloned()
        .ok_or_else(|| {
            if kind == "strip" {
                "还没有发现灯带，请先重新扫描设备".to_string()
            } else {
                "还没有发现屏幕挂灯，请先重新扫描设备".to_string()
            }
        })
}

fn ensure_devices(state: &AppState) -> Result<Vec<DeviceInfo>, String> {
    let mut devices = state
        .devices
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    if devices.is_empty() {
        devices = yeelight::discover(Duration::from_millis(2600))?;
        if let Ok(mut guard) = state.devices.lock() {
            *guard = devices.clone();
        }
    }
    if devices.is_empty() {
        return Err("没有发现可用的 Yeelight 设备，请检查灯是否开机以及局域网控制是否开启".into());
    }
    Ok(devices)
}

fn strip_segment_count(state: &AppState) -> u32 {
    state
        .devices
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .iter()
                .find(|device| device.kind == "strip")
                .map(|device| device.segment_count)
        })
        .filter(|&count| count > 0)
        .unwrap_or(8)
}

#[tauri::command(async)]
fn discover_devices(state: State<'_, AppState>) -> Result<Vec<DeviceInfo>, String> {
    let devices = yeelight::discover(Duration::from_millis(2600))?;
    if let Ok(mut guard) = state.devices.lock() {
        *guard = devices.clone();
    }
    Ok(devices)
}

#[tauri::command(async)]
fn get_device_states(state: State<'_, AppState>) -> Vec<DeviceView> {
    let devices = state
        .devices
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    devices.iter().map(yeelight::device_view).collect()
}

#[tauri::command(async)]
fn set_strip_power(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    let device = device_by_kind(&state, "strip")?;
    yeelight::set_strip_power(&device.ip, on)
}

#[tauri::command(async)]
fn set_strip_brightness(state: State<'_, AppState>, value: u32) -> Result<(), String> {
    let device = device_by_kind(&state, "strip")?;
    yeelight::set_strip_brightness(&device.ip, value)
}

#[tauri::command(async)]
fn set_lamp_backlight_power(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    let device = device_by_kind(&state, "lamp")?;
    yeelight::set_lamp_backlight_power(&device.ip, on)
}

#[tauri::command(async)]
fn set_lamp_backlight_brightness(state: State<'_, AppState>, value: u32) -> Result<(), String> {
    let device = device_by_kind(&state, "lamp")?;
    yeelight::set_lamp_backlight_brightness(&device.ip, value)
}

#[tauri::command(async)]
fn set_lamp_main_power(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    let device = device_by_kind(&state, "lamp")?;
    yeelight::set_lamp_main_power(&device.ip, on)
}

#[tauri::command(async)]
fn set_lamp_main_temp(state: State<'_, AppState>, kelvin: u32) -> Result<(), String> {
    let device = device_by_kind(&state, "lamp")?;
    yeelight::set_lamp_main_temp(&device.ip, kelvin)
}

#[tauri::command(async)]
fn start_sync(state: State<'_, AppState>, config: SyncConfig) -> Result<(), String> {
    let config = config.normalized();
    let devices = ensure_devices(&state)?;
    let restore_on_stop = if let Ok(mut settings) = state.settings.lock() {
        settings.apply_sync_config(&config);
        let _ = settings.save(&state.settings_path);
        settings.restore_on_stop
    } else {
        true
    };
    state.sync.start(config, &devices, restore_on_stop)
}

#[tauri::command(async)]
fn open_calibration(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("calibration") {
        let _ = window.show();
        let _ = window.set_fullscreen(true);
        let _ = window.set_focus();
        return Ok(());
    }
    let url = tauri::WebviewUrl::App("calibration.html".into());
    tauri::WebviewWindowBuilder::new(&app, "calibration", url)
        .title("灯带分段校准")
        .decorations(false)
        .fullscreen(true)
        .resizable(false)
        .skip_taskbar(true)
        .build()
        .map(|_| ())
        .map_err(|error| format!("打开校准窗口失败：{error}"))
}

#[tauri::command(async)]
fn calibration_begin(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CalibrationInit, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置锁失败".to_string())?
        .clone();
    let mut guard = state
        .calibration
        .lock()
        .map_err(|_| "校准状态锁失败".to_string())?;
    if let Some(session) = guard.as_mut() {
        return Ok(CalibrationInit {
            boundaries: session.current_boundaries.clone(),
            segment_count: strip_segment_count(&state),
            brightness: settings.brightness,
            saturation: settings.saturation,
            sync_running: state.sync.status().running,
            preview_started: session.started_preview,
            preview_error: None,
        });
    }

    let original_config = settings.sync_config();
    let mut preview_config = original_config.clone();
    preview_config.strip_enabled = true;
    preview_config.strip_mapping = "segments".into();
    preview_config.strip_boundaries = settings.strip_boundaries.clone();
    preview_config.calibration_palette = true;

    let mut started_preview = false;
    let mut preview_error = None;
    if state.sync.status().running {
        if let Err(error) = state.sync.update_config(preview_config) {
            preview_error = Some(error);
        }
    } else {
        match ensure_devices(&state) {
            Ok(devices) => {
                match state
                    .sync
                    .start(preview_config, &devices, settings.restore_on_stop)
                {
                    Ok(()) => started_preview = true,
                    Err(error) => preview_error = Some(error),
                }
            }
            Err(error) => preview_error = Some(error),
        }
    }

    if app.get_webview_window("calibration").is_none() {
        if started_preview {
            let _ = state.sync.stop();
        } else {
            let _ = state.sync.update_config(original_config);
        }
        return Err("校准窗口已关闭".into());
    }

    let segment_count = strip_segment_count(&state);
    let sync_running = state.sync.status().running;
    *guard = Some(CalibrationSession {
        started_preview,
        original_config: Some(original_config),
        current_boundaries: settings.strip_boundaries.clone(),
    });
    Ok(CalibrationInit {
        boundaries: settings.strip_boundaries,
        segment_count,
        brightness: settings.brightness,
        saturation: settings.saturation,
        sync_running,
        preview_started: started_preview,
        preview_error,
    })
}

#[tauri::command(async)]
fn calibration_preview(state: State<'_, AppState>, boundaries: Vec<f32>) -> Result<(), String> {
    let normalized = normalize_strip_boundaries(&boundaries)?;
    let mut guard = state
        .calibration
        .lock()
        .map_err(|_| "校准状态锁失败".to_string())?;
    let Some(session) = guard.as_mut() else {
        return Err("校准窗口尚未准备好".into());
    };
    session.current_boundaries = normalized.clone();
    let mut config = state
        .settings
        .lock()
        .map_err(|_| "设置锁失败".to_string())?
        .sync_config();
    config.strip_enabled = true;
    config.strip_mapping = "segments".into();
    config.strip_boundaries = normalized;
    config.calibration_palette = true;
    let _ = state.sync.update_config(config);
    Ok(())
}

fn cancel_calibration_session(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let session = state
        .calibration
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(session) = session {
        if session.started_preview {
            let _ = state.sync.stop();
        } else if let Some(original_config) = session.original_config {
            let _ = state.sync.update_config(original_config);
        }
    }
}

#[tauri::command(async)]
fn calibration_finish(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    boundaries: Option<Vec<f32>>,
) -> Result<(), String> {
    let commit = action == "commit";
    if commit {
        let normalized = normalize_strip_boundaries(boundaries.as_deref().unwrap_or(&[]))?;
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置锁失败".to_string())?
            .clone();
        settings.strip_boundaries = normalized;
        settings.save(&state.settings_path)?;
        if let Ok(mut guard) = state.settings.lock() {
            *guard = settings;
        }
    }

    let session = state
        .calibration
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(session) = session {
        if session.started_preview {
            let _ = state.sync.stop();
        } else {
            let target = if commit {
                state
                    .settings
                    .lock()
                    .ok()
                    .map(|guard| guard.sync_config())
            } else {
                session.original_config
            };
            if let Some(config) = target {
                let _ = state.sync.update_config(config);
            }
        }
    }

    if commit {
        if let Ok(guard) = state.settings.lock() {
            let _ = app.emit("settings-updated", guard.clone());
        }
    }
    if let Some(window) = app.get_webview_window("calibration") {
        let _ = window.close();
    }
    show_main_window(&app);
    Ok(())
}

#[tauri::command(async)]
fn stop_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.sync.stop()
}

#[tauri::command(async)]
fn update_sync_config(state: State<'_, AppState>, config: SyncConfig) -> Result<(), String> {
    let config = config.normalized();
    if let Ok(mut settings) = state.settings.lock() {
        settings.apply_sync_config(&config);
        let _ = settings.save(&state.settings_path);
    }
    let _ = state.sync.update_config(config);
    Ok(())
}

#[tauri::command]
fn get_runtime_status(state: State<'_, AppState>) -> SyncStatus {
    state.sync.status()
}

fn scene_preset(scene_id: &str) -> Result<(Vec<u32>, bool, u32, u32), String> {
    match scene_id {
        "relax" => Ok((vec![0xFFB07A], false, 0xFF9E7A, 55)),
        "movie" => Ok((vec![0x4F46E5], false, 0x4338CA, 35)),
        "game" => Ok((
            vec![
                0xFF3D81, 0xA855F7, 0x6366F1, 0x22D3EE, 0x22D3EE, 0x6366F1, 0xA855F7, 0xFF3D81,
            ],
            true,
            0x22D3EE,
            85,
        )),
        "night" => Ok((vec![0xFF8A5B], false, 0xB45309, 20)),
        _ => Err(format!("未知场景：{scene_id}")),
    }
}

#[tauri::command(async)]
fn apply_scene(state: State<'_, AppState>, scene_id: String) -> Result<(), String> {
    state.sync.stop()?;
    let (strip_colors, segment_mode, lamp_rgb, lamp_brightness) = scene_preset(&scene_id)?;
    let devices = state
        .devices
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let strip_ip = devices
        .iter()
        .find(|device| device.kind == "strip")
        .map(|device| device.ip.clone());
    let lamp_ip = devices
        .iter()
        .find(|device| device.kind == "lamp")
        .map(|device| device.ip.clone());
    if strip_ip.is_none() && lamp_ip.is_none() {
        return Err("还没有发现设备，请先重新扫描".into());
    }
    yeelight::apply_static_scene(
        strip_ip.as_deref(),
        lamp_ip.as_deref(),
        strip_colors,
        segment_mode,
        lamp_rgb,
        lamp_brightness,
    )
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state
        .settings
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

#[tauri::command(async)]
fn update_setting(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: Value,
) -> Result<Settings, String> {
    let mut next = state
        .settings
        .lock()
        .map_err(|_| "设置锁失败".to_string())?
        .clone();
    next.set_value(&key, &value)?;

    if key == "autostart" {
        let manager = app.autolaunch();
        let result = if next.autostart {
            manager.enable()
        } else {
            manager.disable()
        };
        if let Err(error) = result {
            return Err(format!("设置开机自启失败：{error}"));
        }
    }

    next.save(&state.settings_path)?;
    if let Ok(mut guard) = state.settings.lock() {
        *guard = next.clone();
    }
    if matches!(
        key.as_str(),
        "mode"
            | "strip_mapping"
            | "strip_enabled"
            | "strip_boundaries"
            | "lamp_mapping"
            | "lamp_enabled"
            | "brightness"
            | "saturation"
            | "smooth"
            | "threshold"
            | "display_id"
    ) {
        let _ = state.sync.update_config(next.sync_config());
    }
    Ok(next)
}

#[tauri::command(async)]
fn get_displays() -> Result<Vec<DisplayInfo>, String> {
    capture::list_displays()
}

fn log_line(message: &str) {
    println!("{message}");
    if let Ok(path) = std::env::var("YEELIGHT_LOG_FILE") {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            use std::io::Write;
            let _ = writeln!(file, "{message}");
        }
    }
}

#[tauri::command]
fn frontend_log(message: String) {
    log_line(&format!("[frontend] {message}"));
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "打开主界面", true, None::<&str>)?;
    let toggle_item = MenuItem::with_id(app, "toggle", "开始 / 停止同步", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &toggle_item, &separator, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("Yeelight Ambient")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "toggle" => {
                let _ = app.emit("tray-toggle-sync", ());
            }
            "quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = state.sync.stop();
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    let _tray = builder.build(app)?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![]),
        ))
        .setup(|app| {
            let state = AppState::new(app.handle())
                .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            let start_minimized = state
                .settings
                .lock()
                .map(|settings| settings.start_minimized)
                .unwrap_or(false);
            app.manage(state);
            build_tray(app)?;
            if std::env::var("YEELIGHT_AUTO_SYNC").ok().as_deref() == Some("1") {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(4));
                    let Some(state) = handle.try_state::<AppState>() else {
                        return;
                    };
                    let devices = match yeelight::discover(Duration::from_millis(2600)) {
                        Ok(devices) => devices,
                        Err(error) => {
                            log_line(&format!("[auto] discover failed: {error}"));
                            return;
                        }
                    };
                    if let Ok(mut guard) = state.devices.lock() {
                        *guard = devices.clone();
                    }
                    let (config, restore) = match state.settings.lock() {
                        Ok(settings) => (settings.sync_config(), settings.restore_on_stop),
                        Err(_) => return,
                    };
                    match state.sync.start(config, &devices, restore) {
                        Ok(()) => log_line("[auto] sync start requested"),
                        Err(error) => log_line(&format!("[auto] sync start failed: {error}")),
                    }
                });
            }
            if start_minimized {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "calibration" {
                    cancel_calibration_session(window.app_handle());
                    return;
                }
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            discover_devices,
            get_device_states,
            set_strip_power,
            set_strip_brightness,
            set_lamp_backlight_power,
            set_lamp_backlight_brightness,
            set_lamp_main_power,
            set_lamp_main_temp,
            start_sync,
            stop_sync,
            update_sync_config,
            get_runtime_status,
            apply_scene,
            get_settings,
            update_setting,
            get_displays,
            open_calibration,
            calibration_begin,
            calibration_preview,
            calibration_finish,
            frontend_log,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build Yeelight Ambient")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    let _ = state.sync.stop();
                }
            }
        });
}
