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

/// Why the Vulkan renderer was switched off for OpenGL ES, said once on the
/// login screen (`ui/login/vulkan_fallback_notice.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VulkanFallback {
    /// The driver lacks a feature or a limit the renderer needs
    /// (`aurora_render::backend_choice::vulkan_gaps`), or lists no adapter.
    Unsupported,
    /// The device or the renderer could not be made.
    StartFailed,
    /// The app ended while Vulkan was starting (a driver crash): found at
    /// the next launch.
    StartCrashed,
    /// The GPU device was lost during the session.
    DeviceLost,
}

#[cfg(any(target_os = "android", test))]
impl VulkanFallback {
    /// The reason of a renderer that failed to start on Vulkan.
    pub fn of_start_error(e: &aurora_render::RenderError) -> Self {
        match e {
            aurora_render::RenderError::Unsupported(_) | aurora_render::RenderError::NoAdapter(_) => Self::Unsupported,
            _ => Self::StartFailed,
        }
    }
}

/// Which renderer an Android launch starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartChoice {
    OpenGlEs,
    Vulkan,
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
    /// Set (on disk) while the Vulkan renderer starts, cleared once it has
    /// drawn its first frames: still set at the next launch, the app ended
    /// in the driver while it started, and OpenGL ES is used instead.
    pub vulkan_starting: bool,
    /// Why Vulkan was switched off; Preferences says it until Vulkan is
    /// chosen again.
    pub vulkan_fallback: Option<VulkanFallback>,
    /// The login screen has said `vulkan_fallback` once.
    pub vulkan_fallback_seen: bool,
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
            vulkan_starting: false,
            vulkan_fallback: None,
            vulkan_fallback_seen: false,
        }
    }
}

impl MobilePrefs {
    /// The renderer a launch starts with; `first_start`: the first start of
    /// this process (a later one is a resume after Android took the window
    /// away, which sets `vulkan_starting` again itself). `forced`: the
    /// launch's `AURORA_BACKEND` (`forced_backend`), which wins over the
    /// choice without changing it.
    #[cfg(any(target_os = "android", test))]
    pub fn start_choice(&mut self, first_start: bool, forced: Option<StartChoice>) -> StartChoice {
        match forced {
            Some(StartChoice::OpenGlEs) => return StartChoice::OpenGlEs,
            Some(StartChoice::Vulkan) => {
                self.vulkan_starting = true;
                return StartChoice::Vulkan;
            }
            None => {}
        }
        if self.graphics_backend != MobileBackend::Vulkan {
            return StartChoice::OpenGlEs;
        }
        if first_start && self.vulkan_starting {
            self.fall_back(VulkanFallback::StartCrashed);
            return StartChoice::OpenGlEs;
        }
        self.vulkan_starting = true;
        StartChoice::Vulkan
    }

    /// Vulkan failed: OpenGL ES from now on (this launch when it can still
    /// start, the next ones too), and the reason kept for the login screen.
    /// The user can choose Vulkan again in Preferences.
    pub fn fall_back(&mut self, why: VulkanFallback) {
        self.graphics_backend = MobileBackend::OpenGlEs;
        self.vulkan_starting = false;
        self.vulkan_fallback = Some(why);
        self.vulkan_fallback_seen = false;
    }

    /// The user chose a renderer in Preferences: choosing Vulkan again
    /// forgets why it was switched off.
    pub fn choose_backend(&mut self, backend: MobileBackend) {
        self.graphics_backend = backend;
        if backend == MobileBackend::Vulkan {
            self.vulkan_fallback = None;
            self.vulkan_fallback_seen = false;
        }
    }

    /// The reason for the login screen, once (`vulkan_fallback_seen`).
    #[cfg(any(target_os = "android", test))]
    pub fn take_unseen_fallback(&mut self) -> Option<VulkanFallback> {
        if self.vulkan_fallback_seen {
            return None;
        }
        let why = self.vulkan_fallback?;
        self.vulkan_fallback_seen = true;
        Some(why)
    }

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
    serde_json::from_slice(&bytes).unwrap_or_default()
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
    prefs.fall_back(VulkanFallback::DeviceLost);
    set(prefs);
    true
}

/// The renderer this start of the app uses (`MobilePrefs::start_choice`),
/// with what it changed saved before Vulkan is touched: a driver that ends
/// the process finds `vulkan_starting` on disk at the next launch.
#[cfg(target_os = "android")]
pub fn begin_start() -> StartChoice {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let first = !STARTED.swap(true, std::sync::atomic::Ordering::Relaxed);
    let mut prefs = current();
    let forced = forced_backend();
    if let Some(f) = forced {
        log::info!(
            "AURORA_BACKEND forces {f:?} for this launch (Preferences: {:?})",
            prefs.graphics_backend
        );
    }
    let choice = prefs.start_choice(first, forced);
    if prefs != current() {
        set(prefs);
    }
    choice
}

/// Vulkan could not start (`VulkanFallback::of_start_error`): saved.
#[cfg(target_os = "android")]
pub fn vulkan_failed(why: VulkanFallback) {
    let mut prefs = current();
    prefs.fall_back(why);
    set(prefs);
}

/// The Vulkan renderer has drawn its first frames: it starts on this device.
#[cfg(target_os = "android")]
pub fn vulkan_started() {
    let mut prefs = current();
    if prefs.vulkan_starting {
        prefs.vulkan_starting = false;
        set(prefs);
    }
}

/// The reason Vulkan was switched off, once: the login screen shows it
/// (Preferences keeps saying it).
#[cfg(target_os = "android")]
pub fn take_vulkan_fallback() -> Option<VulkanFallback> {
    let mut prefs = current();
    let why = prefs.take_unseen_fallback()?;
    set(prefs);
    Some(why)
}

/// `AURORA_BACKEND` for this launch (docs/TESTING.md; on Android also from
/// `files/aurora-env.txt`): `vulkan` or `gl` win over Preferences without
/// changing them; `auto` or nothing leaves the choice to Preferences.
pub fn forced_backend() -> Option<StartChoice> {
    forced_from(std::env::var(aurora_render::backend_choice::ENV_VAR).ok().as_deref())
}

fn forced_from(value: Option<&str>) -> Option<StartChoice> {
    use aurora_render::GraphicsBackend;
    match value.and_then(GraphicsBackend::parse)? {
        GraphicsBackend::Vulkan => Some(StartChoice::Vulkan),
        GraphicsBackend::OpenGl => Some(StartChoice::OpenGlEs),
        GraphicsBackend::Auto | GraphicsBackend::Metal => None,
    }
}

/// The renderer this session draws with, for Preferences and the login
/// screen's renderer button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub vulkan: bool,
    pub gpu: String,
    pub driver: String,
}

impl Running {
    /// The renderer's short name.
    pub fn label(&self) -> &'static str {
        if self.vulkan { "Vulkan" } else { "OpenGL ES" }
    }
}

fn running_store() -> &'static Mutex<Option<Running>> {
    static RUNNING: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    RUNNING.get_or_init(|| Mutex::new(None))
}

/// Said by the app once its renderer has started.
pub fn note_running(info: &aurora_render::GpuInfo) {
    let running = Running {
        vulkan: info.active_backend == aurora_render::ActiveBackend::Vulkan,
        gpu: info.name.clone(),
        driver: info.driver.clone(),
    };
    if let Ok(mut r) = running_store().lock() {
        *r = Some(running);
    }
}

/// The renderer this session draws with, once one has started.
pub fn running() -> Option<Running> {
    running_store().lock().ok().and_then(|r| r.clone())
}

/// Whether this device can run the Vulkan renderer, as Preferences shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VulkanCheck {
    /// Not asked yet (or not on Android).
    Unknown,
    Checking,
    Ready,
    /// The reason, from `aurora_render::vulkan_probe`.
    Unsupported(String),
}

fn check_store() -> &'static Mutex<VulkanCheck> {
    static CHECK: OnceLock<Mutex<VulkanCheck>> = OnceLock::new();
    CHECK.get_or_init(|| Mutex::new(VulkanCheck::Unknown))
}

/// The Vulkan check, started on a thread of its own the first time
/// Preferences asks (an instance of its own and the adapters' features: a
/// few milliseconds, no window touched). A session drawing with Vulkan
/// needs no check.
pub fn vulkan_check() -> VulkanCheck {
    if running().is_some_and(|r| r.vulkan) {
        return VulkanCheck::Ready;
    }
    let Ok(mut state) = check_store().lock() else {
        return VulkanCheck::Unknown;
    };
    if *state == VulkanCheck::Unknown && cfg!(target_os = "android") {
        *state = VulkanCheck::Checking;
        let spawned = std::thread::Builder::new().name("aurora-vulkan-check".into()).spawn(|| {
            let result = match std::panic::catch_unwind(aurora_render::vulkan_probe) {
                Ok(Ok(())) => VulkanCheck::Ready,
                Ok(Err(aurora_render::RenderError::Unsupported(why))) => VulkanCheck::Unsupported(why),
                Ok(Err(e)) => VulkanCheck::Unsupported(e.to_string()),
                Err(_) => VulkanCheck::Unsupported("the Vulkan driver panicked".into()),
            };
            log::info!("Preferences: Vulkan check: {result:?}");
            if let Ok(mut s) = check_store().lock() {
                *s = result;
            }
        });
        if spawned.is_err() {
            *state = VulkanCheck::Unknown;
        }
    }
    state.clone()
}

static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OPEN_PANEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// "Restart now" was pressed (the app restarts at its next frame).
#[cfg(target_os = "android")]
pub fn take_restart_request() -> bool {
    RESTART.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Preferences opens on this panel (the login screen's renderer button).
pub fn request_panel() {
    OPEN_PANEL.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether Preferences was asked to open on this panel.
pub fn take_panel_request() -> bool {
    OPEN_PANEL.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Whether the renderer chosen differs from the one running (a restart
/// applies it); `forced`: an `AURORA_BACKEND` that fixes this launch's.
pub fn restart_needed(chosen: MobileBackend, running: Option<&Running>, forced: Option<StartChoice>) -> bool {
    let Some(running) = running else {
        return false;
    };
    let wanted_vulkan = match forced {
        Some(f) => f == StartChoice::Vulkan,
        None => chosen == MobileBackend::Vulkan,
    };
    wanted_vulkan != running.vulkan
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
        backend_section(ui, p, &mut prefs);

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

/// The renderer choice: what runs now, OpenGL ES / Auto / Vulkan (Vulkan
/// greyed out with its reason on a device that cannot run it), why Vulkan
/// was switched off, and a restart to apply a new choice.
fn backend_section(ui: &mut egui::Ui, p: &Palette, prefs: &mut MobilePrefs) {
    ui.label(
        RichText::new(aurora_i18n::tr!("mobile-backend-title"))
            .size(15.0)
            .strong()
            .color(p.ink),
    );
    let running = running();
    if let Some(r) = &running {
        let line = aurora_i18n::tr!("mobile-backend-running", backend = r.label(), gpu = r.gpu.clone());
        ui.add(egui::Label::new(RichText::new(line).size(13.0).color(p.ink)).wrap());
        ui.add(egui::Label::new(RichText::new(&r.driver).size(11.5).color(p.muted)).wrap());
    }
    let check = vulkan_check();
    let unsupported = matches!(check, VulkanCheck::Unsupported(_));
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
            // (a Vulkan already chosen stays selectable, to see it chosen)
            let enabled = !(mode == MobileBackend::Vulkan && unsupported && prefs.graphics_backend != mode);
            let clicked = ui
                .add_enabled_ui(enabled, |ui| {
                    widgets::action_button(ui, p, "cpu", label, kind, Vec2::new(0.0, 36.0)).clicked()
                })
                .inner;
            if clicked {
                prefs.choose_backend(mode);
            }
        }
    });
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.muted)).wrap());
    };
    muted(ui, aurora_i18n::tr!("mobile-backend-hint"));
    if prefs.graphics_backend == MobileBackend::Auto {
        muted(ui, aurora_i18n::tr!("mobile-backend-auto"));
    }
    match &check {
        VulkanCheck::Unknown => {}
        VulkanCheck::Checking => muted(ui, aurora_i18n::tr!("mobile-backend-vulkan-checking")),
        VulkanCheck::Ready => muted(ui, aurora_i18n::tr!("mobile-backend-vulkan-ready")),
        VulkanCheck::Unsupported(why) => {
            let text = aurora_i18n::tr!("mobile-backend-vulkan-unsupported", reason = why.clone());
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.amber)).wrap());
        }
    }
    if prefs.graphics_backend != MobileBackend::Vulkan
        && let Some(why) = prefs.vulkan_fallback
    {
        let text = match why {
            VulkanFallback::Unsupported => aurora_i18n::tr!("mobile-backend-off-unsupported"),
            VulkanFallback::StartFailed => aurora_i18n::tr!("mobile-backend-off-start-failed"),
            VulkanFallback::StartCrashed => aurora_i18n::tr!("mobile-backend-off-start-crashed"),
            VulkanFallback::DeviceLost => aurora_i18n::tr!("mobile-backend-off-device-lost"),
        };
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.amber)).wrap());
    }
    let forced = forced_backend();
    if forced.is_some() {
        let value = std::env::var(aurora_render::backend_choice::ENV_VAR).unwrap_or_default();
        muted(ui, &aurora_i18n::tr!("mobile-backend-forced", value = value));
    }
    if restart_needed(prefs.graphics_backend, running.as_ref(), forced) {
        ui.add(
            egui::Label::new(
                RichText::new(aurora_i18n::tr!("mobile-backend-restart-needed"))
                    .size(12.5)
                    .color(p.ink),
            )
            .wrap(),
        );
        if cfg!(target_os = "android")
            && widgets::action_button(
                ui,
                p,
                "refresh",
                aurora_i18n::tr!("mobile-backend-restart-now"),
                widgets::ActionKind::Primary,
                Vec2::new(0.0, 36.0),
            )
            .clicked()
        {
            RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
        }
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

    #[test]
    fn vulkan_start_choice_follows_the_backend_and_the_crash_guard() {
        // OpenGL ES and Auto start OpenGL ES, and set nothing
        for backend in [MobileBackend::OpenGlEs, MobileBackend::Auto] {
            let mut prefs = MobilePrefs {
                graphics_backend: backend,
                ..MobilePrefs::default()
            };
            assert_eq!(prefs.start_choice(true, None), StartChoice::OpenGlEs);
            assert!(!prefs.vulkan_starting);
        }
        // Vulkan: the guard is set before the driver is touched
        let mut prefs = MobilePrefs {
            graphics_backend: MobileBackend::Vulkan,
            ..MobilePrefs::default()
        };
        assert_eq!(prefs.start_choice(true, None), StartChoice::Vulkan);
        assert!(prefs.vulkan_starting);
        // a resume in the same process starts Vulkan again
        assert_eq!(prefs.start_choice(false, None), StartChoice::Vulkan);
        // the next launch finds the guard still set: the driver ended the app
        assert_eq!(prefs.start_choice(true, None), StartChoice::OpenGlEs);
        assert_eq!(prefs.graphics_backend, MobileBackend::OpenGlEs);
        assert!(!prefs.vulkan_starting);
        assert_eq!(prefs.vulkan_fallback, Some(VulkanFallback::StartCrashed));
    }

    #[test]
    fn a_failed_vulkan_start_switches_to_opengl_es_with_its_reason() {
        use aurora_render::RenderError;
        assert_eq!(
            VulkanFallback::of_start_error(&RenderError::Unsupported("descriptor indexing".into())),
            VulkanFallback::Unsupported
        );
        assert_eq!(
            VulkanFallback::of_start_error(&RenderError::NoAdapter("none".into())),
            VulkanFallback::Unsupported
        );
        for e in [
            RenderError::Device("x".into()),
            RenderError::DeviceLost,
            RenderError::Surface("x".into()),
        ] {
            assert_eq!(VulkanFallback::of_start_error(&e), VulkanFallback::StartFailed);
        }
        let mut prefs = MobilePrefs {
            graphics_backend: MobileBackend::Vulkan,
            vulkan_starting: true,
            ..MobilePrefs::default()
        };
        prefs.fall_back(VulkanFallback::Unsupported);
        assert_eq!(prefs.graphics_backend, MobileBackend::OpenGlEs);
        assert!(!prefs.vulkan_starting);
        assert_eq!(prefs.vulkan_fallback, Some(VulkanFallback::Unsupported));
    }

    #[test]
    fn older_mobile_settings_files_still_load() {
        let prefs: MobilePrefs = serde_json::from_str(r#"{"graphics_backend":"Vulkan"}"#).expect("deserialize");
        assert_eq!(prefs.graphics_backend, MobileBackend::Vulkan);
        assert!(!prefs.vulkan_starting);
        assert_eq!(prefs.vulkan_fallback, None);
    }

    #[test]
    fn aurora_backend_wins_for_the_launch_without_changing_the_choice() {
        assert_eq!(forced_from(Some("vulkan")), Some(StartChoice::Vulkan));
        assert_eq!(forced_from(Some("GL")), Some(StartChoice::OpenGlEs));
        assert_eq!(forced_from(Some("auto")), None);
        assert_eq!(forced_from(Some("nonsense")), None);
        assert_eq!(forced_from(None), None);
        let mut prefs = MobilePrefs::default();
        assert_eq!(prefs.start_choice(true, Some(StartChoice::Vulkan)), StartChoice::Vulkan);
        assert_eq!(prefs.graphics_backend, MobileBackend::OpenGlEs);
        assert!(prefs.vulkan_starting);
        let mut prefs = MobilePrefs {
            graphics_backend: MobileBackend::Vulkan,
            ..MobilePrefs::default()
        };
        assert_eq!(prefs.start_choice(true, Some(StartChoice::OpenGlEs)), StartChoice::OpenGlEs);
        assert_eq!(prefs.graphics_backend, MobileBackend::Vulkan);
        assert!(!prefs.vulkan_starting);
    }

    #[test]
    fn the_fallback_reason_is_said_once_and_kept_until_vulkan_is_chosen() {
        let mut prefs = MobilePrefs {
            graphics_backend: MobileBackend::Vulkan,
            ..MobilePrefs::default()
        };
        prefs.fall_back(VulkanFallback::Unsupported);
        assert_eq!(prefs.take_unseen_fallback(), Some(VulkanFallback::Unsupported));
        assert_eq!(prefs.take_unseen_fallback(), None);
        // Preferences still knows why
        assert_eq!(prefs.vulkan_fallback, Some(VulkanFallback::Unsupported));
        prefs.choose_backend(MobileBackend::Auto);
        assert_eq!(prefs.vulkan_fallback, Some(VulkanFallback::Unsupported));
        prefs.choose_backend(MobileBackend::Vulkan);
        assert_eq!(prefs.vulkan_fallback, None);
    }

    #[test]
    fn a_restart_is_offered_when_the_choice_differs_from_the_running_renderer() {
        let gles = Running {
            vulkan: false,
            gpu: "Mali".into(),
            driver: String::new(),
        };
        let vk = Running {
            vulkan: true,
            ..gles.clone()
        };
        assert!(restart_needed(MobileBackend::Vulkan, Some(&gles), None));
        assert!(!restart_needed(MobileBackend::OpenGlEs, Some(&gles), None));
        assert!(!restart_needed(MobileBackend::Auto, Some(&gles), None));
        assert!(restart_needed(MobileBackend::Auto, Some(&vk), None));
        assert!(!restart_needed(MobileBackend::Vulkan, Some(&vk), None));
        // AURORA_BACKEND fixes the launch: the choice waits for a launch without it
        assert!(!restart_needed(MobileBackend::Vulkan, Some(&gles), Some(StartChoice::OpenGlEs)));
        // nothing running yet
        assert!(!restart_needed(MobileBackend::Vulkan, None, None));
        assert_eq!(gles.label(), "OpenGL ES");
        assert_eq!(vk.label(), "Vulkan");
    }
}
