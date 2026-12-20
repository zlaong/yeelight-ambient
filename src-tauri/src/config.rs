use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

pub const STRIP_SEGMENTS: usize = 8;
pub const MAX_BOUNDARY_PCT: f32 = 120.0;
const MIN_BOUNDARY_GAP: f32 = 0.1;

fn default_true() -> bool {
    true
}

pub fn default_strip_boundaries() -> Vec<f32> {
    (0..=STRIP_SEGMENTS)
        .map(|index| ((index as f32) * 100.0 / STRIP_SEGMENTS as f32 * 10.0).round() / 10.0)
        .collect()
}

/// 校验并规整灯带 9 个边界点（0% 左上角起，顺时针周长百分比）。
/// 要求 9 个值、都在 0–120% 内、相邻至少相差 0.1%，统一保留一位小数。
pub fn normalize_strip_boundaries(values: &[f32]) -> Result<Vec<f32>, String> {
    if values.len() != STRIP_SEGMENTS + 1 {
        return Err(format!("灯带分段需要 {} 个边界值", STRIP_SEGMENTS + 1));
    }
    let mut normalized = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        if !value.is_finite() {
            return Err("灯带分段边界必须是有效数字".into());
        }
        let rounded = (value.clamp(0.0, MAX_BOUNDARY_PCT) * 10.0).round() / 10.0;
        if *value < -0.001 || *value > MAX_BOUNDARY_PCT + 0.001 {
            return Err(format!("第 {} 个边界超出 0–{}% 范围", index + 1, MAX_BOUNDARY_PCT));
        }
        if let Some(previous) = normalized.last() {
            if rounded - *previous < MIN_BOUNDARY_GAP - 0.001 {
                return Err("相邻边界至少间隔 0.1%".into());
            }
        }
        normalized.push(rounded);
    }
    Ok(normalized)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    pub display_id: Option<u32>,
    pub mode: String,
    pub strip_mapping: String,
    #[serde(default = "default_true")]
    pub strip_enabled: bool,
    #[serde(default = "default_strip_boundaries")]
    pub strip_boundaries: Vec<f32>,
    /// 校准预览模式：不抓屏，直接输出 8 段固定高对比校准色，避免抓屏开销和色彩偏差。
    #[serde(default)]
    pub calibration_palette: bool,
    pub lamp_mapping: String,
    #[serde(default = "default_true")]
    pub lamp_enabled: bool,
    pub brightness: u32,
    pub saturation: u32,
    pub smooth: u32,
    pub threshold: u32,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            display_id: None,
            mode: "screen".into(),
            strip_mapping: "segments".into(),
            strip_enabled: true,
            strip_boundaries: default_strip_boundaries(),
            calibration_palette: false,
            lamp_mapping: "solid".into(),
            lamp_enabled: true,
            brightness: 80,
            saturation: 120,
            smooth: 45,
            threshold: 8,
        }
    }
}

impl SyncConfig {
    pub fn normalized(mut self) -> Self {
        self.mode = match self.mode.as_str() {
            "game" => "game".into(),
            _ => "screen".into(),
        };
        self.strip_mapping = match self.strip_mapping.as_str() {
            "solid" => "solid".into(),
            _ => "segments".into(),
        };
        self.strip_boundaries = normalize_strip_boundaries(&self.strip_boundaries)
            .unwrap_or_else(|_| default_strip_boundaries());
        self.lamp_mapping = match self.lamp_mapping.as_str() {
            "zones" => "zones".into(),
            _ => "solid".into(),
        };
        self.brightness = self.brightness.clamp(10, 100);
        self.saturation = self.saturation.clamp(80, 160);
        self.smooth = self.smooth.min(100);
        self.threshold = self.threshold.min(30);
        self
    }

    pub fn target_fps(&self) -> u32 {
        if self.mode == "game" {
            20
        } else {
            10
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub autostart: bool,
    pub start_minimized: bool,
    pub auto_game_mode: bool,
    pub restore_on_stop: bool,
    pub idle_low_fps: bool,
    pub language: String,
    pub display_id: Option<u32>,
    pub mode: String,
    pub strip_mapping: String,
    #[serde(default = "default_true")]
    pub strip_enabled: bool,
    #[serde(default = "default_strip_boundaries")]
    pub strip_boundaries: Vec<f32>,
    pub lamp_mapping: String,
    #[serde(default = "default_true")]
    pub lamp_enabled: bool,
    pub brightness: u32,
    pub saturation: u32,
    pub smooth: u32,
    pub threshold: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autostart: false,
            start_minimized: false,
            auto_game_mode: false,
            restore_on_stop: true,
            idle_low_fps: true,
            language: "简体中文".into(),
            display_id: None,
            mode: "screen".into(),
            strip_mapping: "segments".into(),
            strip_enabled: true,
            strip_boundaries: default_strip_boundaries(),
            lamp_mapping: "solid".into(),
            lamp_enabled: true,
            brightness: 80,
            saturation: 120,
            smooth: 45,
            threshold: 8,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .map(|mut s| {
                s.brightness = s.brightness.clamp(10, 100);
                s.saturation = s.saturation.clamp(80, 160);
                s.smooth = s.smooth.min(100);
                s.threshold = s.threshold.min(30);
                s.strip_boundaries = normalize_strip_boundaries(&s.strip_boundaries)
                    .unwrap_or_else(|_| default_strip_boundaries());
                s
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败：{e}"))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| format!("保存设置失败：{e}"))
    }

    pub fn sync_config(&self) -> SyncConfig {
        SyncConfig {
            display_id: self.display_id,
            mode: self.mode.clone(),
            strip_mapping: self.strip_mapping.clone(),
            strip_enabled: self.strip_enabled,
            strip_boundaries: self.strip_boundaries.clone(),
            calibration_palette: false,
            lamp_mapping: self.lamp_mapping.clone(),
            lamp_enabled: self.lamp_enabled,
            brightness: self.brightness,
            saturation: self.saturation,
            smooth: self.smooth,
            threshold: self.threshold,
        }
        .normalized()
    }

    pub fn apply_sync_config(&mut self, cfg: &SyncConfig) {
        let cfg = cfg.clone().normalized();
        self.display_id = cfg.display_id;
        self.mode = cfg.mode;
        self.strip_mapping = cfg.strip_mapping;
        self.strip_enabled = cfg.strip_enabled;
        self.strip_boundaries = cfg.strip_boundaries;
        self.lamp_mapping = cfg.lamp_mapping;
        self.lamp_enabled = cfg.lamp_enabled;
        self.brightness = cfg.brightness;
        self.saturation = cfg.saturation;
        self.smooth = cfg.smooth;
        self.threshold = cfg.threshold;
    }

    pub fn set_value(&mut self, key: &str, value: &Value) -> Result<(), String> {
        match key {
            "autostart" => self.autostart = bool_value(value, key)?,
            "start_minimized" => self.start_minimized = bool_value(value, key)?,
            "auto_game_mode" => self.auto_game_mode = bool_value(value, key)?,
            "restore_on_stop" => self.restore_on_stop = bool_value(value, key)?,
            "idle_low_fps" => self.idle_low_fps = bool_value(value, key)?,
            "strip_enabled" => self.strip_enabled = bool_value(value, key)?,
            "lamp_enabled" => self.lamp_enabled = bool_value(value, key)?,
            "language" => self.language = str_value(value, key)?,
            "display_id" => {
                self.display_id = if value.is_null() {
                    None
                } else {
                    Some(value.as_u64().ok_or_else(|| format!("{key} 需要数字"))? as u32)
                }
            }
            "mode" | "strip_mapping" | "lamp_mapping" => {
                let text = str_value(value, key)?;
                let cfg = SyncConfig {
                    mode: if key == "mode" { text.clone() } else { self.mode.clone() },
                    strip_mapping: if key == "strip_mapping" { text.clone() } else { self.strip_mapping.clone() },
                    strip_enabled: self.strip_enabled,
                    strip_boundaries: self.strip_boundaries.clone(),
                    calibration_palette: false,
                    lamp_mapping: if key == "lamp_mapping" { text.clone() } else { self.lamp_mapping.clone() },
                    lamp_enabled: self.lamp_enabled,
                    display_id: self.display_id,
                    brightness: self.brightness,
                    saturation: self.saturation,
                    smooth: self.smooth,
                    threshold: self.threshold,
                }
                .normalized();
                self.apply_sync_config(&cfg);
            }
            "strip_boundaries" => {
                let values = value
                    .as_array()
                    .ok_or_else(|| "strip_boundaries 需要数字数组".to_string())?;
                let parsed: Result<Vec<f32>, String> = values
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        item.as_f64()
                            .map(|number| number as f32)
                            .ok_or_else(|| format!("第 {} 个边界不是数字", index + 1))
                    })
                    .collect();
                self.strip_boundaries = normalize_strip_boundaries(&parsed?)?;
            }
            "brightness" | "saturation" | "smooth" | "threshold" => {
                let num = value.as_u64().ok_or_else(|| format!("{key} 需要数字"))? as u32;
                let mut cfg = self.sync_config();
                match key {
                    "brightness" => cfg.brightness = num,
                    "saturation" => cfg.saturation = num,
                    "smooth" => cfg.smooth = num,
                    "threshold" => cfg.threshold = num,
                    _ => {}
                }
                self.apply_sync_config(&cfg);
            }
            _ => return Err(format!("未知设置项：{key}")),
        }
        Ok(())
    }
}

fn bool_value(value: &Value, key: &str) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("{key} 需要布尔值"))
}

fn str_value(value: &Value, key: &str) -> Result<String, String> {
    value
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("{key} 需要字符串"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_validate_and_normalize_values() {
        let mut settings = Settings::default();
        settings.set_value("mode", &json!("game")).unwrap();
        assert_eq!(settings.mode, "game");
        settings.set_value("brightness", &json!(120)).unwrap();
        assert_eq!(settings.brightness, 100);
        settings.set_value("saturation", &json!(50)).unwrap();
        assert_eq!(settings.saturation, 80);
        settings.set_value("display_id", &json!(2)).unwrap();
        assert_eq!(settings.display_id, Some(2));
        settings.set_value("restore_on_stop", &json!(false)).unwrap();
        assert!(!settings.restore_on_stop);
        let config = settings.sync_config();
        assert_eq!(config.mode, "game");
        assert_eq!(config.brightness, 100);
        assert_eq!(config.display_id, Some(2));
        assert!(settings.set_value("unknown", &json!(1)).is_err());
    }

    #[test]
    fn sync_device_selection_defaults_true_and_persists() {
        let defaults = Settings::default();
        assert!(defaults.strip_enabled);
        assert!(defaults.lamp_enabled);
        let mut settings = Settings::default();
        settings.set_value("lamp_enabled", &json!(false)).unwrap();
        assert!(!settings.lamp_enabled);
        assert!(settings.sync_config().lamp_enabled == false);
        assert!(settings.sync_config().strip_enabled);
        assert!(settings.set_value("strip_enabled", &json!("x")).is_err());
    }

    #[test]
    fn strip_boundaries_validate_gap_and_wrap() {
        assert_eq!(
            default_strip_boundaries(),
            vec![0.0, 12.5, 25.0, 37.5, 50.0, 62.5, 75.0, 87.5, 100.0]
        );
        let mut settings = Settings::default();
        let bounds = json!([0.0, 10.0, 25.0, 40.0, 55.0, 70.0, 85.0, 100.0, 105.0]);
        settings.set_value("strip_boundaries", &bounds).unwrap();
        assert_eq!(settings.strip_boundaries[8], 105.0);
        assert_eq!(settings.sync_config().strip_boundaries[7], 100.0);

        // 相邻间隔太小或数量不对都应被拒绝，原值保持不变
        let too_close = json!([0.0, 10.0, 10.0, 40.0, 55.0, 70.0, 85.0, 100.0, 105.0]);
        assert!(settings.set_value("strip_boundaries", &too_close).is_err());
        assert_eq!(settings.strip_boundaries[8], 105.0);
        assert!(settings.set_value("strip_boundaries", &json!([0.0, 100.0])).is_err());
    }

    #[test]
    fn old_settings_without_boundaries_use_default() {
        let old = r#"{"autostart":false,"start_minimized":false,"auto_game_mode":false,"restore_on_stop":true,"idle_low_fps":true,"language":"简体中文","display_id":null,"mode":"screen","strip_mapping":"segments","lamp_mapping":"solid","brightness":70,"saturation":120,"smooth":45,"threshold":8}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.brightness, 70);
        assert_eq!(settings.strip_boundaries, default_strip_boundaries());
    }
}
