//! Configuration persistence and per-user autostart.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::hotkey::Hotkey;
use crate::render::{LevelVisualization, OverlayTheme, MAX_CORNER_RADIUS};
use crate::winutil::wide;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "JustMute";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: Hotkey,
    /// `None` follows the Windows default communications capture endpoint.
    /// `Some(endpoint_id)` pins a specific capture endpoint.
    pub mute_device: Option<String>,
    pub overlay_enabled: bool,
    pub overlay_click_through: bool,
    /// Top-left of the badge in physical screen pixels. `None` uses the
    /// default bottom-right placement on the primary monitor.
    pub overlay_x: Option<i32>,
    pub overlay_y: Option<i32>,
    /// 0..=100, percentage opacity of the badge. 0 is fully transparent
    /// (the overlay also passes mouse input through at 0 %).
    pub overlay_opacity: u8,
    /// Badge appearance. `midnight` is the original look and the default for
    /// older config files; `daylight` and `aurora` are the newer bright themes.
    pub overlay_theme: OverlayTheme,
    /// Pill corner radius in DIPs, 0..=25. `None` follows the selected theme's
    /// default (22 for Midnight, 12 for Daylight/Aurora). `Some(value)` is a
    /// user override and is honoured when switching themes in the config file.
    pub overlay_corner_radius: Option<u8>,
    /// How live microphone loudness is drawn on the badge.
    pub overlay_level_visualization: LevelVisualization,
    pub cues_enabled: bool,
    /// 0..=100. The built-in cues are already gentle; this scales them further.
    pub cue_volume: u8,
    pub start_on_login: bool,
    /// On a graceful exit, restore a microphone that this tool muted.
    pub restore_on_exit: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: Hotkey::default(),
            mute_device: None,
            overlay_enabled: true,
            overlay_click_through: false,
            overlay_x: None,
            overlay_y: None,
            overlay_opacity: 94,
            overlay_theme: OverlayTheme::Midnight,
            overlay_corner_radius: None,
            overlay_level_visualization: LevelVisualization::Both,
            cues_enabled: true,
            cue_volume: 55,
            start_on_login: false,
            restore_on_exit: true,
        }
    }
}

impl Config {
    pub fn clamped(mut self) -> Self {
        self.overlay_opacity = self.overlay_opacity.min(100);
        self.cue_volume = self.cue_volume.min(100);
        if let Some(radius) = self.overlay_corner_radius {
            self.overlay_corner_radius = Some(radius.min(MAX_CORNER_RADIUS as u8));
        }
        if !self.hotkey.is_valid() {
            self.hotkey = Hotkey::default();
        }
        self
    }

    /// Effective pill corner radius in DIPs: custom override if present,
    /// otherwise the selected theme's default.
    pub fn effective_overlay_corner_radius(&self) -> u8 {
        self.overlay_corner_radius
            .unwrap_or_else(|| self.overlay_theme.default_corner_radius())
            .min(MAX_CORNER_RADIUS as u8)
    }
}

static BASE_DIR: OnceLock<PathBuf> = OnceLock::new();

fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(".write-probe");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Pick a writable per-user data directory. Normally `%APPDATA%\JustMute`;
/// if that is unavailable (unusual permissions, portable use, sandboxed
/// environments) fall back to LocalAppData, the temp directory, or next to
/// the executable, in that order.
pub fn base_dir() -> PathBuf {
    BASE_DIR
        .get_or_init(|| {
            let mut candidates: Vec<PathBuf> = Vec::new();
            for var in ["APPDATA", "LOCALAPPDATA", "TEMP"] {
                if let Ok(value) = std::env::var(var) {
                    if !value.is_empty() {
                        candidates.push(PathBuf::from(value).join("JustMute"));
                    }
                }
            }
            if let Ok(exe) = std::env::current_exe() {
                if let Some(parent) = exe.parent() {
                    candidates.push(parent.join("JustMuteData"));
                }
            }
            for candidate in &candidates {
                if std::fs::create_dir_all(candidate).is_ok() && dir_writable(candidate) {
                    return candidate.clone();
                }
            }
            candidates
                .into_iter()
                .next()
                .unwrap_or_else(|| PathBuf::from("JustMuteData"))
        })
        .clone()
}

pub fn config_path() -> PathBuf {
    base_dir().join("config.json")
}

pub fn log_path() -> PathBuf {
    base_dir().join("justmute.log")
}

fn parse_config(text: &str) -> Result<Config, String> {
    // Notepad and some editors add a UTF-8 BOM; accept it.
    let stripped = text.trim_start_matches('\u{feff}');
    serde_json::from_str::<Config>(stripped)
        .map(Config::clamped)
        .map_err(|e| e.to_string())
}

/// The active data directory plus the fallback locations used by earlier
/// launches (different integrity levels can make different locations
/// writable). The newest valid config wins, so settings survive a handoff from
/// a normal-permission instance to an elevated instance.
fn candidate_config_paths() -> Vec<PathBuf> {
    let mut candidates = vec![config_path()];
    let mut extras: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            extras.push(dir.join("JustMuteData").join("config.json"));
        }
    }
    for var in ["APPDATA", "LOCALAPPDATA", "TEMP"] {
        if let Ok(value) = std::env::var(var) {
            if !value.is_empty() {
                extras.push(PathBuf::from(value).join("JustMute").join("config.json"));
            }
        }
    }
    for extra in extras {
        let key = extra.to_string_lossy().to_lowercase();
        if candidates
            .iter()
            .all(|p| p.to_string_lossy().to_lowercase() != key)
        {
            candidates.push(extra);
        }
    }
    candidates
}

/// Load configuration. Returns `(config, existed)`.
pub fn load() -> (Config, bool) {
    struct Found {
        modified: SystemTime,
        is_primary: bool,
        path: PathBuf,
        cfg: Config,
    }

    let primary = config_path();
    let candidates = candidate_config_paths();
    let mut best: Option<Found> = None;

    for path in &candidates {
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let is_primary = *path == primary;
        match parse_config(&text) {
            Ok(cfg) => {
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                let replace = match &best {
                    None => true,
                    Some(current) => {
                        modified > current.modified
                            || (modified == current.modified && is_primary && !current.is_primary)
                    }
                };
                if replace {
                    best = Some(Found {
                        modified,
                        is_primary,
                        path: path.clone(),
                        cfg,
                    });
                }
            }
            Err(e) => {
                if is_primary {
                    crate::logging::warn(&format!("配置文件解析失败，将使用默认值：{e}"));
                    let _ = std::fs::write(base_dir().join("config.invalid.json"), &text);
                }
            }
        }
    }

    match best {
        Some(found) => {
            if !found.is_primary {
                let from = found.path.display();
                let to = primary.display();
                match save(&found.cfg) {
                    Ok(()) => crate::logging::info(&format!("已从旧位置迁移配置：{from} -> {to}")),
                    Err(e) => crate::logging::warn(&format!(
                        "读取到旧位置配置（{from}），但迁移到 {to} 失败：{e}；本次仍使用旧配置"
                    )),
                }
            }
            (found.cfg, true)
        }
        None => (Config::default(), false),
    }
}

pub fn save(cfg: &Config) -> Result<(), String> {
    let dir = base_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建配置目录：{e}"))?;
    let data = serde_json::to_string_pretty(cfg).map_err(|e| format!("配置序列化失败：{e}"))?;
    let path = config_path();
    let tmp = dir.join("config.json.tmp");
    std::fs::write(&tmp, data).map_err(|e| format!("写入配置失败：{e}"))?;
    if std::fs::rename(&tmp, &path).is_err() {
        // Fallback for unusual filesystems that refuse replace-on-rename.
        std::fs::write(&path, std::fs::read(&tmp).unwrap_or_default())
            .map_err(|e| format!("写入配置失败：{e}"))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

fn wide_bytes(s: &str) -> Vec<u8> {
    let mut w = wide(s);
    if w.last() != Some(&0) {
        w.push(0);
    }
    let mut bytes = Vec::with_capacity(w.len() * 2);
    for unit in w {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Add or remove the per-user Run entry pointing at this executable.
pub fn apply_autostart(enabled: bool) -> Result<(), String> {
    unsafe {
        let subkey = wide(RUN_KEY);
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
            let exe = exe.to_string_lossy().to_string();
            let command = format!("\"{}\" --autostart", exe);
            let mut key = HKEY::default();
            let opened = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            );
            if opened != ERROR_SUCCESS {
                return Err(format!("无法打开开机启动注册表项：{}", opened.0));
            }
            let name = wide(RUN_VALUE);
            let data = wide_bytes(&command);
            let res = RegSetValueExW(key, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(&data));
            let _ = RegCloseKey(key);
            if res == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("写入开机启动项失败：{}", res.0))
            }
        } else {
            let mut key = HKEY::default();
            let opened = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut key,
            );
            if opened == ERROR_SUCCESS {
                let name = wide(RUN_VALUE);
                let _ = RegDeleteValueW(key, PCWSTR(name.as_ptr()));
                let _ = RegCloseKey(key);
            }
            // Deleting a missing value/key is not an error for us.
            Ok(())
        }
    }
}

/// Read the actual registry state of the Run entry (independent of config).
pub fn autostart_registered() -> bool {
    unsafe {
        let subkey = wide(RUN_KEY);
        let mut key = HKEY::default();
        let opened = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut key,
        );
        if opened != ERROR_SUCCESS {
            return false;
        }
        let name = wide(RUN_VALUE);
        let mut size: u32 = 0;
        let res = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        res == ERROR_SUCCESS
    }
}

/// Ensure the registry entry agrees with the configured preference and points
/// at the current executable. Returns the effective value after syncing.
pub fn sync_autostart(preference: bool) -> bool {
    if preference {
        match apply_autostart(true) {
            Ok(()) => true,
            Err(e) => {
                crate::logging::warn(&e);
                autostart_registered()
            }
        }
    } else {
        let _ = apply_autostart(false);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let cfg = Config::default();
        assert!(cfg.hotkey.is_valid());
        assert_eq!(cfg.hotkey.label(), "Ctrl+Alt+M");
        assert!(cfg.overlay_enabled);
        assert!(cfg.cues_enabled);
        assert!(cfg.restore_on_exit);
        assert_eq!(cfg.overlay_opacity, 94);
        assert_eq!(cfg.overlay_theme, OverlayTheme::Midnight);
        assert_eq!(cfg.overlay_corner_radius, None);
        assert_eq!(cfg.effective_overlay_corner_radius(), 22);
        assert_eq!(cfg.overlay_level_visualization, LevelVisualization::Both);
        assert_eq!(cfg.cue_volume, 55);
    }

    #[test]
    fn clamping_repairs_bad_values() {
        let mut cfg = Config::default();
        cfg.overlay_opacity = 200;
        cfg.cue_volume = 250;
        cfg.overlay_corner_radius = Some(200);
        cfg.hotkey = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk: 0x41,
        };
        let fixed = cfg.clamped();
        assert_eq!(fixed.overlay_opacity, 100);
        assert_eq!(fixed.cue_volume, 100);
        assert_eq!(fixed.overlay_corner_radius, Some(25));
        assert_eq!(fixed.hotkey, Hotkey::default());
    }

    #[test]
    fn json_roundtrip() {
        let cfg = Config::default();
        let text = serde_json::to_string(&cfg).unwrap();
        let decoded: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(decoded.hotkey, cfg.hotkey);
        assert_eq!(decoded.overlay_opacity, cfg.overlay_opacity);
        assert_eq!(decoded.overlay_theme, cfg.overlay_theme);
        assert_eq!(decoded.overlay_corner_radius, cfg.overlay_corner_radius);
        assert_eq!(
            decoded.overlay_level_visualization,
            cfg.overlay_level_visualization
        );
        assert_eq!(decoded.mute_device, None);
    }

    #[test]
    fn utf8_bom_is_accepted() {
        let cfg = Config::default();
        let text = format!("\u{feff}{}", serde_json::to_string(&cfg).unwrap());
        let parsed = parse_config(&text).expect("BOM-prefixed config should parse");
        assert_eq!(parsed.hotkey, cfg.hotkey);
        assert_eq!(parsed.overlay_opacity, cfg.overlay_opacity);
    }

    #[test]
    fn older_config_without_theme_fields_gets_new_defaults() {
        // Exact shape written by the previous release: the new fields are
        // absent, so serde must fill them with original theme + level enabled.
        let old = r#"{
            "hotkey": { "ctrl": false, "alt": true, "shift": false, "win": false, "vk": 192 },
            "mute_device": null,
            "overlay_enabled": true,
            "overlay_click_through": true,
            "overlay_x": 35,
            "overlay_y": 970,
            "overlay_opacity": 65,
            "cues_enabled": true,
            "cue_volume": 55,
            "start_on_login": true,
            "restore_on_exit": true
        }"#;
        let parsed = parse_config(old).expect("older config must remain loadable");
        assert_eq!(parsed.overlay_theme, OverlayTheme::Midnight);
        assert_eq!(parsed.overlay_level_visualization, LevelVisualization::Both);
        assert_eq!(parsed.overlay_opacity, 65);
        assert_eq!(parsed.overlay_x, Some(35));
    }

    #[test]
    fn new_theme_fields_use_stable_json_keys() {
        let mut cfg = Config::default();
        cfg.overlay_theme = OverlayTheme::Aurora;
        cfg.overlay_level_visualization = LevelVisualization::Fill;
        cfg.overlay_corner_radius = Some(7);
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"overlay_theme\":\"aurora\""), "{json}");
        assert!(json.contains("\"overlay_corner_radius\":7"), "{json}");
        assert!(
            json.contains("\"overlay_level_visualization\":\"fill\""),
            "{json}"
        );
        let decoded: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.overlay_theme, OverlayTheme::Aurora);
        assert_eq!(
            decoded.overlay_level_visualization,
            LevelVisualization::Fill
        );
        assert_eq!(decoded.overlay_corner_radius, Some(7));
    }

    #[test]
    fn corner_radius_defaults_follow_theme_and_custom_override_wins() {
        let mut cfg = Config::default();
        assert_eq!(cfg.overlay_theme.default_corner_radius(), 22);
        assert_eq!(cfg.effective_overlay_corner_radius(), 22);
        cfg.overlay_theme = OverlayTheme::Daylight;
        assert_eq!(cfg.effective_overlay_corner_radius(), 12);
        cfg.overlay_theme = OverlayTheme::Aurora;
        assert_eq!(cfg.effective_overlay_corner_radius(), 12);
        cfg.overlay_corner_radius = Some(5);
        assert_eq!(cfg.effective_overlay_corner_radius(), 5);
        cfg.overlay_theme = OverlayTheme::Midnight;
        assert_eq!(cfg.effective_overlay_corner_radius(), 5);
        cfg.overlay_corner_radius = Some(80);
        assert_eq!(cfg.clamped().effective_overlay_corner_radius(), 25);

        // A config written by the previous build has an explicit theme but no
        // corner-radius key. It must pick up that theme's default, not 0/22.
        let previous = r#"{
            "overlay_theme": "daylight",
            "overlay_level_visualization": "both"
        }"#;
        let parsed = parse_config(previous).unwrap();
        assert_eq!(parsed.overlay_corner_radius, None);
        assert_eq!(parsed.effective_overlay_corner_radius(), 12);
    }

    #[test]
    fn opacity_accepts_zero_through_hundred_and_rejects_only_overflow() {
        for (raw, expected) in [
            (0u8, 0u8),
            (1, 1),
            (54, 54),
            (65, 65),
            (100, 100),
            (101, 100),
            (255, 100),
        ] {
            let mut cfg = Config::default();
            cfg.overlay_opacity = raw;
            assert_eq!(
                cfg.clamped().overlay_opacity,
                expected,
                "raw opacity {raw} should clamp to {expected}"
            );
        }

        // 0 % must survive JSON serialisation, parsing and clamping unchanged.
        let mut cfg = Config::default();
        cfg.overlay_opacity = 0;
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"overlay_opacity\":0"), "{json}");
        let decoded = parse_config(&json).unwrap();
        assert_eq!(decoded.overlay_opacity, 0);

        // Configs written by builds that only offered 55–100 % still load.
        let older = r#"{ "overlay_opacity": 65 }"#;
        assert_eq!(parse_config(older).unwrap().overlay_opacity, 65);
    }
}
