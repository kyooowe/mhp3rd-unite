use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    Native16x9,
    Ultrawide21x9,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowMode {
    Windowed,
    Borderless,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FpsTarget {
    Fps30,
    Fps60,
    Fps90,
    Fps120,
    Fps144,
    Fps165,
    Fps180,
    Uncapped,
}

impl FpsTarget {
    pub fn frame_interval_us(self) -> u64 {
        match self {
            Self::Fps30 => 33_333,
            Self::Fps60 => 16_667,
            Self::Fps90 => 11_111,
            Self::Fps120 => 8_333,
            Self::Fps144 => 6_944,
            Self::Fps165 => 6_061,
            Self::Fps180 => 5_556,
            Self::Uncapped => 0,
        }
    }

    pub fn emulation_interval_us(self) -> u64 {
        if matches!(self, Self::Fps30 | Self::Fps60 | Self::Fps90 | Self::Fps120) {
            16_667
        } else {
            self.frame_interval_us()
        }
    }

    pub fn interpolates(self) -> bool {
        matches!(self, Self::Fps60 | Self::Fps90 | Self::Fps120)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fps30 => "30 FPS",
            Self::Fps60 => "60 FPS",
            Self::Fps90 => "90 FPS",
            Self::Fps120 => "120 FPS",
            Self::Fps144 => "144 Hz Fast-Forward",
            Self::Fps165 => "165 Hz Fast-Forward",
            Self::Fps180 => "180 Hz Fast-Forward",
            Self::Uncapped => "Uncapped Fast-Forward",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AdhocConfig {
    pub enabled: bool,
    pub hunter_nickname: String,
    pub relay_host: String,
    pub relay_port: u16,
    pub auto_sync_mods: bool,
}

impl Default for AdhocConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hunter_nickname: "Hunter".to_string(),
            relay_host: "myneighbors.local".to_string(),
            relay_port: 27312,
            auto_sync_mods: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBindings {
    pub bindings: BTreeMap<String, String>,
    pub invert_camera_y: bool,
}

impl Default for KeyBindings {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for (action, key) in [
            ("Cross (Evade / Confirm)", "Space"),
            ("Circle (Gather / Cancel)", "E"),
            ("Square (Use Item / Sheathe)", "R"),
            ("Triangle (Attack)", "F"),
            ("L Trigger (Camera Reset / Target)", "Q"),
            ("R Trigger (Sprint / Guard)", "Shift"),
            ("Start (Menu)", "Escape"),
            ("Select (Kick / Gesture)", "Tab"),
            ("Move Up", "W"),
            ("Move Down", "S"),
            ("Move Left", "A"),
            ("Move Right", "D"),
            ("Camera Up (D-Pad Up)", "ArrowUp"),
            ("Camera Down (D-Pad Down)", "ArrowDown"),
            ("Camera Left (D-Pad Left)", "ArrowLeft"),
            ("Camera Right (D-Pad Right)", "ArrowRight"),
        ] {
            bindings.insert(action.to_string(), key.to_string());
        }
        Self {
            bindings,
            invert_camera_y: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub iso_path: Option<PathBuf>,
    pub resolution_scale: u32,
    pub adaptive_resolution: bool,
    pub performance_overlay: bool,
    pub lightweight_interpolation: bool,
    pub thermal_scaling: bool,
    pub direct_vulkan: bool,
    pub window_resolution: Option<[u32; 2]>,
    pub msaa_samples: u32,
    pub anisotropic_filtering: u32,
    pub fullscreen: bool,
    pub window_mode: Option<WindowMode>,
    pub vsync: bool,
    pub vulkan: bool,
    pub fps_target: FpsTarget,
    pub aspect_ratio: AspectRatio,
    pub item_hud_percent: u8,
    pub status_hud_percent: u8,
    pub buff_hud_percent: u8,
    pub map_hud_percent: u8,
    pub select_box_hud_percent: u8,
    pub weapon_hud: bool,
    pub weapon_hints: bool,
    pub weapon_gauges: bool,
    pub weapon_ammo: bool,
    pub weapon_hud_percent: u8,
    pub weapon_hud_opacity: u8,
    #[cfg(any(test, target_os = "android"))]
    pub touch: crate::touch::Settings,
    pub mouse_camera: bool,
    pub mouse_sensitivity: f32,
    pub right_stick_camera: bool,
    #[cfg(not(target_os = "android"))]
    pub controller: crate::controller::Settings,
    pub target_camera_lock: bool,
    pub target_camera_follow: bool,
    pub master_volume: f32,
    pub bgm_volume: f32,
    pub sfx_volume: f32,
    pub controls: KeyBindings,
    pub enabled_mods: Vec<String>,
    pub adhoc: AdhocConfig,
    pub total_playtime_secs: u64,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            iso_path: None,
            resolution_scale: if cfg!(target_os = "android") { 2 } else { 4 },
            adaptive_resolution: false,
            performance_overlay: false,
            lightweight_interpolation: cfg!(target_os = "android"),
            thermal_scaling: true,
            direct_vulkan: cfg!(target_arch = "aarch64"),
            window_resolution: None,
            msaa_samples: 4,
            anisotropic_filtering: 8,
            fullscreen: false,
            window_mode: None,
            vsync: true,
            vulkan: !cfg!(all(target_os = "android", target_arch = "x86_64")),
            fps_target: if cfg!(target_os = "android") {
                FpsTarget::Fps30
            } else {
                FpsTarget::Fps60
            },
            aspect_ratio: AspectRatio::Native16x9,
            item_hud_percent: if cfg!(target_os = "android") { 75 } else { 50 },
            status_hud_percent: 50,
            buff_hud_percent: 60,
            map_hud_percent: 60,
            select_box_hud_percent: 50,
            weapon_hud: true,
            weapon_hints: true,
            weapon_gauges: true,
            weapon_ammo: true,
            weapon_hud_percent: 100,
            weapon_hud_opacity: 95,
            #[cfg(any(test, target_os = "android"))]
            touch: Default::default(),
            mouse_camera: true,
            mouse_sensitivity: 0.1,
            right_stick_camera: true,
            #[cfg(not(target_os = "android"))]
            controller: Default::default(),
            target_camera_lock: true,
            target_camera_follow: false,
            master_volume: 1.0,
            bgm_volume: 0.85,
            sfx_volume: 1.0,
            controls: KeyBindings::default(),
            enabled_mods: Vec::new(),
            adhoc: AdhocConfig::default(),
            total_playtime_secs: 0,
        }
    }
}

impl LauncherConfig {
    pub fn window_mode(&self) -> WindowMode {
        self.window_mode.unwrap_or(if self.fullscreen {
            WindowMode::Fullscreen
        } else {
            WindowMode::Windowed
        })
    }

    pub fn config_path() -> PathBuf {
        PathBuf::from("mhp3rd-unite.toml")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(cfg) = toml::from_str(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::LauncherConfig;

    #[test]
    fn hud_sizes_have_independent_defaults_and_save_independently() {
        let mut cfg: LauncherConfig = toml::from_str("resolution_scale = 2").unwrap();
        assert_eq!(
            (
                cfg.item_hud_percent,
                cfg.status_hud_percent,
                cfg.map_hud_percent,
                cfg.select_box_hud_percent
            ),
            (50, 50, 60, 50)
        );
        assert_eq!(cfg.buff_hud_percent, 60);
        cfg.buff_hud_percent = 85;
        cfg.item_hud_percent = 100;
        cfg.status_hud_percent = 75;
        cfg.map_hud_percent = 65;
        cfg.select_box_hud_percent = 80;
        let saved = toml::to_string(&cfg).unwrap();
        let loaded: LauncherConfig = toml::from_str(&saved).unwrap();
        assert_eq!(loaded.buff_hud_percent, 85);
        assert_eq!(
            (
                loaded.item_hud_percent,
                loaded.status_hud_percent,
                loaded.map_hud_percent,
                loaded.select_box_hud_percent
            ),
            (100, 75, 65, 80)
        );
    }
}
