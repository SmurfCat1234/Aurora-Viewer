//! Isolated mobile/touch ergonomic preferences persisted separately from
//! desktop `Settings` (`mobile_settings.json`) to keep upstream merges
//! conflict-free and desktop behavior 100% untouched.

use crate::graphics_presets::Preset;
use crate::settings::Settings;
use crate::theme::Palette;
use crate::ui::touch_pad::TouchPadMode;
use crate::ui::widgets;
use egui::{RichText, Vec2};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Preferred graphics backend on mobile (Android).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MobileBackend {
    /// Automatic mobile backend (uses stable OpenGL ES 3.0+ on Android).
    Auto,
    /// Opt-in Vulkan mobile renderer (falls back to OpenGL ES if Vulkan fails
    /// to open or suffers a GPU device loss).
    Vulkan,
    /// Start directly with the high-parity OpenGL ES 3.0+ renderer (default on
    /// Android for maximum stability across Mali/Adreno/PowerVR drivers).
    #[default]
    OpenGlEs,
}

/// User-configurable mobile/touch ergonomics.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MobilePrefs {
    /// Floating (appears where left thumb touches) vs Fixed bottom-left stick.
    pub floating_pad: bool,
    /// Opacity multiplier for the virtual pad overlay (`0.3..=1.0`).
    pub pad_opacity: f32,
    /// Touch camera orbit sensitivity multiplier (`0.3..=2.5`).
    pub camera_sensitivity: f32,
    /// Swap thumbstick (right) and action cluster (left) for left-handed play.
    pub left_handed: bool,
    /// Short haptic feedback on long-press, Auto-Run lock, and actions.
    pub haptics_enabled: bool,
    /// Allow dragging the virtual thumbstick strongly upward to lock Auto-Run.
    pub auto_run_enabled: bool,
    /// Preferred Android graphics backend (Auto / Vulkan / OpenGL ES).
    pub graphics_backend: MobileBackend,
}

impl Default for MobilePrefs {
    fn default() -> Self {
        Self {
            floating_pad: true,
            pad_opacity: 0.78,
            camera_sensitivity: 1.0,
            left_handed: false,
            haptics_enabled: true,
            auto_run_enabled: true,
            graphics_backend: MobileBackend::OpenGlEs,
        }
    }
}

impl MobilePrefs {
    pub fn pad_mode(self) -> TouchPadMode {
        if self.floating_pad {
            TouchPadMode::Floating
        } else {
            TouchPadMode::Fixed
        }
    }
}

fn store() -> &'static Mutex<MobilePrefs> {
    static STORE: OnceLock<Mutex<MobilePrefs>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(load_from_disk()))
}

fn prefs_path() -> PathBuf {
    crate::settings::config_dir().join("mobile_settings.json")
}

fn load_from_disk() -> MobilePrefs {
    let Ok(bytes) = std::fs::read(prefs_path()) else {
        return MobilePrefs::default();
    };
    let mut prefs: MobilePrefs = serde_json::from_slice(&bytes).unwrap_or_default();
    // Android always defaults to OpenGL ES for maximum driver stability.
    if cfg!(target_os = "android") {
        prefs.graphics_backend = MobileBackend::OpenGlEs;
    }
    prefs
}

fn save_to_disk(prefs: MobilePrefs) {
    let path = prefs_path();
    if let Ok(json) = serde_json::to_vec_pretty(&prefs) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::atomic_file::write(&path, &json);
    }
}

/// Snapshot of the current mobile ergonomic settings.
pub fn current() -> MobilePrefs {
    store().lock().map(|g| *g).unwrap_or_default()
}

/// Update and persist mobile ergonomic settings.
pub fn set(prefs: MobilePrefs) {
    if let Ok(mut guard) = store().lock() {
        *guard = prefs;
    }
    save_to_disk(prefs);
}

/// When Android Vulkan suffers a `GPU device lost`, switch to `OpenGlEs` and
/// persist it so the next launch starts directly in stable OpenGL ES mode
/// instead of looping on device loss.
pub fn switch_to_opengl_es_on_device_lost() -> bool {
    let mut prefs = current();
    if prefs.graphics_backend == MobileBackend::OpenGlEs {
        return false;
    }
    prefs.graphics_backend = MobileBackend::OpenGlEs;
    set(prefs);
    true
}

/// Apply the aggressive mobile Vulkan Max-FPS graphics preset:
/// lowest geometry/effect overhead (`Preset::Potato`), 50% render scale
/// (4x fewer shaded pixels on high-DPI mobile screens), no glow pass, and
/// VSync off to avoid 60->30 FPS half-rate drops.
pub fn apply_mobile_max_fps(s: &mut Settings) {
    Preset::Potato.apply(s);
    s.render_scale_auto = false;
    s.render_scale_percent = 50;
    s.glow = false;
    s.vsync = false;
}

/// Apply the balanced mobile graphics preset (`Preset::Low` with automatic
/// display-matched render scale, no glow pass, and VSync enabled).
pub fn apply_mobile_balanced(s: &mut Settings) {
    Preset::Low.apply(s);
    s.render_scale_auto = true;
    s.glow = false;
    s.vsync = true;
}

/// Render the dedicated "Touch / Mobile Controls" settings panel inside
/// Preferences on touch devices.
pub fn show_panel(ui: &mut egui::Ui, p: &Palette, settings: &mut Settings, settings_changed: &mut bool) {
    let mut prefs = current();
    let before = prefs;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.label(RichText::new("Mobile & Touch Controls").size(16.0).strong().color(p.ink));
        ui.label(
            RichText::new("Ergonomic controls for phones and tablets. Desktop settings remain unchanged.")
                .size(12.5)
                .color(p.muted),
        );
        widgets::divider(ui, p);

        widgets::checkbox(
            ui,
            p,
            &mut prefs.floating_pad,
            "Floating virtual thumbstick (spawns where thumb touches)",
        );
        widgets::checkbox(
            ui,
            p,
            &mut prefs.auto_run_enabled,
            "Auto-Run gesture (drag thumbstick up to lock running)",
        );
        widgets::checkbox(
            ui,
            p,
            &mut prefs.left_handed,
            "Left-handed layout (swap thumbstick and action buttons)",
        );
        widgets::checkbox(ui, p, &mut prefs.haptics_enabled, "Haptic feedback (long-press, Auto-Run, actions)");

        ui.add_space(4.0);
        stepper_slider(ui, p, "Touch camera sensitivity", &mut prefs.camera_sensitivity, 0.3..=2.5, 0.1);
        stepper_slider(ui, p, "Virtual pad opacity", &mut prefs.pad_opacity, 0.3..=1.0, 0.05);

        ui.add_space(6.0);
        widgets::divider(ui, p);
        ui.label(RichText::new("Mobile Graphics Backend").size(15.0).strong().color(p.ink));
        ui.label(
            RichText::new("Android always uses OpenGL ES by default for maximum stability across mobile GPUs.")
                .size(12.5)
                .color(p.muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            for (mode, label) in [
                (MobileBackend::OpenGlEs, "OpenGL ES"),
                (MobileBackend::Auto, "Auto"),
                (MobileBackend::Vulkan, "Vulkan"),
            ] {
                let kind = if prefs.graphics_backend == mode {
                    widgets::ActionKind::Primary
                } else {
                    widgets::ActionKind::Flat
                };
                if widgets::action_button(ui, p, "cpu", label, kind, Vec2::new(0.0, 36.0)).clicked() {
                    prefs.graphics_backend = mode;
                }
            }
        });

        ui.add_space(6.0);
        widgets::divider(ui, p);
        ui.label(RichText::new("Mobile Vulkan Performance Preset").size(15.0).strong().color(p.ink));
        ui.label(
            RichText::new("Quickly tune Vulkan graphics for maximum frame rate on mobile GPUs without changing desktop defaults.")
                .size(12.5)
                .color(p.muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let is_max_fps = !settings.render_scale_auto
                && settings.render_scale_percent <= 50
                && !settings.glow
                && !settings.vsync
                && settings.draw_distance <= 64.0;
            let max_kind = if is_max_fps {
                widgets::ActionKind::Primary
            } else {
                widgets::ActionKind::Flat
            };
            if widgets::action_button(ui, p, "bolt", "Max FPS (Vulkan)", max_kind, Vec2::new(0.0, 38.0)).clicked() {
                apply_mobile_max_fps(settings);
                *settings_changed = true;
            }
            if widgets::action_button(ui, p, "gauge", "Balanced (Low)", widgets::ActionKind::Flat, Vec2::new(0.0, 38.0)).clicked() {
                apply_mobile_balanced(settings);
                *settings_changed = true;
            }
        });
        let scale_text = if settings.render_scale_auto {
            format!("Auto ({}%)", settings.render_scale_percent)
        } else {
            format!("{}%", settings.render_scale_percent)
        };
        ui.label(
            RichText::new(format!(
                "Scale: {scale_text}  •  Draw: {}m  •  Glow: {}  •  VSync: {}",
                settings.draw_distance.round() as u32,
                if settings.glow { "On" } else { "Off" },
                if settings.vsync { "On" } else { "Off" },
            ))
            .size(12.0)
            .color(p.muted),
        );

        ui.add_space(8.0);
        if widgets::action_button(
            ui,
            p,
            "refresh",
            "Reset mobile controls",
            widgets::ActionKind::Flat,
            Vec2::new(0.0, 38.0),
        )
        .clicked()
        {
            prefs = MobilePrefs::default();
        }
    });

    if prefs != before {
        set(prefs);
    }
}

fn stepper_slider(ui: &mut egui::Ui, p: &Palette, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, step: f32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(13.0).color(p.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.2}", *value)).size(12.5).color(p.muted));
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.add_sized(Vec2::splat(36.0), egui::Button::new("−")).clicked() {
                *value = (*value - step).clamp(*range.start(), *range.end());
            }
            ui.add(egui::Slider::new(value, range.clone()).show_value(false));
            if ui.add_sized(Vec2::splat(36.0), egui::Button::new("+")).clicked() {
                *value = (*value + step).clamp(*range.start(), *range.end());
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_prefs_defaults_and_pad_mode_roundtrip() {
        let prefs = MobilePrefs::default();
        assert_eq!(prefs.pad_mode(), TouchPadMode::Floating);
        assert!(prefs.haptics_enabled);
        assert!(prefs.auto_run_enabled);
        assert!(!prefs.left_handed);

        let fixed = MobilePrefs {
            floating_pad: false,
            auto_run_enabled: false,
            graphics_backend: MobileBackend::Vulkan,
            ..prefs
        };
        assert_eq!(prefs.graphics_backend, MobileBackend::OpenGlEs);
        assert_eq!(fixed.pad_mode(), TouchPadMode::Fixed);
        let json = serde_json::to_string(&fixed).expect("serialize");
        let parsed: MobilePrefs = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, fixed);
    }

    #[test]
    fn mobile_max_fps_preset_reduces_gpu_load() {
        let mut s = Settings::default();
        apply_mobile_max_fps(&mut s);
        assert!(!s.render_scale_auto);
        assert_eq!(s.render_scale_percent, 50);
        assert!(!s.glow);
        assert!(!s.vsync);
        assert!(s.draw_distance <= 64.0);
        assert_eq!(s.shadow_quality, 0);

        apply_mobile_balanced(&mut s);
        assert!(s.render_scale_auto);
        assert!(!s.glow);
        assert!(s.vsync);
    }
}
