use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    pub display_id: Option<u32>,
    pub mode: String,
    pub strip_mapping: String,
    pub lamp_mapping: String,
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
            lamp_mapping: "solid".into(),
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
            30
        } else {
            20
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
    pub lamp_mapping: String,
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
            lamp_mapping: "solid".into(),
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
            lamp_mapping: self.lamp_mapping.clone(),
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
        self.lamp_mapping = cfg.lamp_mapping;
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
                    lamp_mapping: if key == "lamp_mapping" { text.clone() } else { self.lamp_mapping.clone() },
                    display_id: self.display_id,
                    brightness: self.brightness,
                    saturation: self.saturation,
                    smooth: self.smooth,
                    threshold: self.threshold,
                }
                .normalized();
                self.apply_sync_config(&cfg);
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
}
