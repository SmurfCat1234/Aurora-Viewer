//! Mobile-only collapsible game-style HUD.
//!
//! Strictly isolated for touch devices (`FormFactor::is_touch_device()`):
//! desktop bars (`ui/bars/*`) remain 100% unchanged for clean upstream merges.
//!
//! Includes:
//! - Compact top bar: top-left main menu button (the desktop brand/wolf menu
//!   adapted for touch with a responsive drill-down & searchable drawer),
//!   region pill, mini FPS indicator, and Collapse/Expand HUD ("Cinema Mode")
//!   toggle.
//! - Mini-chat overlay: last 3 local chat lines in translucent pills (tap to
//!   open full Chat sheet).
//! - Compact horizontally scrollable bottom dock with 44dp touch targets.

use crate::theme::Palette;
use crate::touch::{FormFactor, ResponsiveLayout};
use crate::ui::icons::Icons;
use crate::ui::toolbar::commands::{self, Catalogue, Entry};
use crate::ui::widgets;
use egui::{Color32, CornerRadius, FontId, Id, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::collections::{BTreeMap, HashSet};

const DOCK_BTN_SIZE: f32 = 44.0;
const MINI_CHAT_MAX_LINES: usize = 3;

/// Persistent state of the collapsible mobile HUD.
#[derive(Debug, Default)]
pub struct MobileHudState {
    /// When `true`, hides top/bottom HUD chrome and mini-chat ("Cinema Mode"),
    /// leaving only a discreet corner restore button.
    pub collapsed: bool,
    /// Whether the top-left main menu drawer is currently open.
    pub menu_open: bool,
    /// Drill-down submenu breadcrumb stack `(command_id, display_label)`.
    menu_path: Vec<(String, String)>,
    /// Live search query inside the mobile main menu drawer.
    menu_query: String,
    /// Rects that tap-away clicks should not close the menu over
    /// (e.g. touch-pad jump/crouch buttons that sit behind the backdrop).
    pub tap_away_exclude_rects: Vec<Rect>,
}

impl MobileHudState {
    /// Close the mobile main menu and reset navigation/search state.
    pub fn close_menu(&mut self) {
        self.menu_open = false;
        self.menu_path.clear();
        self.menu_query.clear();
    }

    /// Handle hardware/gesture Back on Android: step up one submenu level or
    /// close the main menu. Returns `true` if the Back event was consumed.
    pub fn handle_back(&mut self) -> bool {
        if !self.menu_open {
            return false;
        }
        if !self.menu_query.is_empty() {
            self.menu_query.clear();
        } else if self.menu_path.pop().is_none() {
            self.menu_open = false;
        }
        true
    }
}

/// Read-only snapshot passed into `MobileHudState::show` each frame.
pub struct MobileHudContext<'a> {
    pub region_name: &'a str,
    pub fps: f32,
    pub unread_chat: usize,
    pub voice_connected: bool,
    pub mic_on: bool,
    pub recent_chat: Vec<(&'a str, &'a str)>,
    pub icons: Option<&'a Icons>,
    pub menu_layout: Option<&'a BTreeMap<String, Vec<String>>>,
}

/// Actions triggered by tapping mobile HUD controls.
#[derive(Debug, Default)]
pub struct MobileHudAction {
    pub open_chat: bool,
    pub open_inventory: bool,
    pub open_people: bool,
    pub open_places: bool,
    pub open_worldmap: bool,
    pub open_appearance: bool,
    pub open_gestures: bool,
    pub toggle_minimap: bool,
    pub open_search: bool,
    pub open_photo: bool,
    pub open_options: bool,
    pub toggle_mic: bool,
    pub toggle_vr: bool,
}

impl MobileHudAction {
    /// Apply any panel-open requests triggered by the mobile HUD.
    pub fn apply(self, ctx: &egui::Context, panels: &mut super::Panels) {
        if self.open_chat {
            widgets::open_floater(ctx, "conversations", &mut panels.chat);
        }
        if self.open_inventory {
            widgets::open_floater(ctx, "inventory", &mut panels.inventory);
        }
        if self.open_people {
            widgets::open_floater(ctx, "people", &mut panels.people);
        }
        if self.open_places {
            widgets::open_floater(ctx, "places", &mut panels.places);
        }
        if self.open_worldmap {
            widgets::open_floater(ctx, "worldmap", &mut panels.world_map);
        }
        if self.open_appearance {
            widgets::open_floater(ctx, "appearance", &mut panels.appearance);
        }
        if self.open_gestures {
            widgets::open_floater(ctx, "gestures", &mut panels.gestures);
        }
        if self.toggle_minimap {
            panels.minimap = !panels.minimap;
        }
        if self.open_search {
            widgets::open_floater(ctx, crate::ui::search::WINDOW, &mut panels.search);
        }
        if self.open_photo {
            widgets::open_floater(ctx, crate::ui::snapshot::WINDOW, &mut panels.snapshot);
        }
        if self.open_options {
            widgets::open_floater(ctx, crate::ui::options::WINDOW, &mut panels.settings);
        }
    }
}

impl MobileHudState {
    /// Draw the collapsible game-style mobile HUD. No-op on desktop platforms.
    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, info: &MobileHudContext<'_>) -> MobileHudAction {
        let mut action = MobileHudAction::default();
        if !FormFactor::is_touch_device() {
            return action;
        }
        let layout = ResponsiveLayout::from_ctx(ctx);
        if layout.ime_visible() && !self.menu_open {
            return action;
        }
        let usable = layout.usable_rect;
        let bar_h = top_bar_height(layout.form_factor);

        // Cinema Mode (HUD collapsed): show only a single discreet restore button.
        if self.collapsed {
            self.close_menu();
            let btn_pos = Pos2::new(usable.right() - 48.0, usable.top() + 8.0);
            egui::Area::new(Id::unique("mobile_hud_restore"))
                .order(egui::Order::Foreground)
                .fixed_pos(btn_pos)
                .show(ctx, |ui| {
                    if hud_icon_pill(ui, p, "eye", 40.0, false).clicked() {
                        self.collapsed = false;
                    }
                });
            return action;
        }

        // 1. Compact Top Bar (Left: main menu button + region pill; Right: FPS + mic + Cinema toggle).
        egui::Area::new(Id::unique("mobile_hud_top"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(usable.left() + 8.0, usable.top() + 6.0))
            .show(ctx, |ui| {
                let row_w = (usable.width() - 16.0).max(200.0);
                let right_controls_w = 56.0 + bar_h + if info.voice_connected { bar_h + 6.0 } else { 0.0 } + 18.0;
                let menu_btn_w = main_menu_button_width(layout.form_factor, usable.width(), bar_h);
                let pill_max_w = (row_w - menu_btn_w - right_controls_w - 12.0).clamp(96.0, 220.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(row_w, bar_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let menu_resp = main_menu_button(ui, p, info.icons, Vec2::new(menu_btn_w, bar_h), self.menu_open);
                        if menu_resp.clicked() {
                            crate::touch::trigger_haptic(crate::touch::HapticKind::Tap);
                            if self.menu_open {
                                self.close_menu();
                            } else {
                                self.menu_open = true;
                                self.menu_path.clear();
                                self.menu_query.clear();
                                ctx.request_repaint();
                            }
                        }
                        let region_label = if info.region_name.is_empty() {
                            crate::brand::APP_NAME
                        } else {
                            info.region_name
                        };
                        if region_pill(ui, p, region_label, pill_max_w, bar_h).clicked() {
                            self.close_menu();
                            action.open_worldmap = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if hud_icon_pill(ui, p, "eye-off", bar_h, false).clicked() {
                                self.close_menu();
                                self.collapsed = true;
                            }
                            if info.voice_connected {
                                let mic_icon = if info.mic_on { "microphone" } else { "microphone-off" };
                                if hud_icon_pill(ui, p, mic_icon, bar_h, info.mic_on).clicked() {
                                    action.toggle_mic = true;
                                }
                            }
                            fps_badge(ui, p, info.fps, bar_h);
                        });
                    },
                );
            });

        // 1b. Responsive Main Menu Drawer (anchored under the top-left brand button).
        if self.menu_open {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.handle_back();
            } else {
                self.show_main_menu(ctx, p, info, &layout, bar_h);
            }
        }

        // Hide mini-chat and bottom dock while a phone sheet/drawer is open so
        // the active sheet owns the screen cleanly.
        if widgets::mobile_container::has_active_sheet(ctx) {
            return action;
        }

        // 2. Mini-Chat Overlay (top-left, below top bar, max 3 recent lines).
        if !self.menu_open && !info.recent_chat.is_empty() {
            let chat_w = (usable.width() * 0.58).clamp(180.0, 320.0);
            let chat_pos = Pos2::new(usable.left() + 10.0, usable.top() + bar_h + 14.0);
            egui::Area::new(Id::unique("mobile_mini_chat"))
                .order(egui::Order::Foreground)
                .fixed_pos(chat_pos)
                .show(ctx, |ui| {
                    let frame = egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(p.panel.r(), p.panel.g(), p.panel.b(), 155))
                        .corner_radius(ui.visuals().window_corner_radius)
                        .inner_margin(egui::Margin::symmetric(8, 6));
                    let resp = frame
                        .show(ui, |ui| {
                            ui.set_max_width(chat_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (sender, msg) in info.recent_chat.iter().take(MINI_CHAT_MAX_LINES) {
                                let line = if sender.is_empty() {
                                    (*msg).to_owned()
                                } else {
                                    format!("{sender}: {msg}")
                                };
                                ui.add(egui::Label::new(RichText::new(line).size(11.5).color(p.ink)).truncate());
                            }
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        action.open_chat = true;
                    }
                });
        }

        // 3. Compact Scrollable Bottom Dock (centered pill bar; wider in landscape to show more icons).
        let max_dock_w = if layout.form_factor == FormFactor::CompactPortrait {
            460.0
        } else {
            (usable.width() - 280.0).max(520.0)
        };
        let dock_w = (usable.width() - 20.0).clamp(200.0, max_dock_w);
        let dock_h = DOCK_BTN_SIZE + 10.0;
        let dock_pos = Pos2::new(usable.center().x - dock_w * 0.5, usable.bottom() - dock_h - 6.0);
        egui::Area::new(Id::unique("mobile_hud_dock"))
            .order(egui::Order::Foreground)
            .fixed_pos(dock_pos)
            .show(ctx, |ui| {
                let bg = Color32::from_rgba_unmultiplied(p.bar.r(), p.bar.g(), p.bar.b(), 215);
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0, p.ink.gamma_multiply(0.12)))
                    .corner_radius(ui.visuals().window_corner_radius)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_max_width(dock_w - 16.0);
                        widgets::horizontal_scrollable_row(ui, "mobile_bottom_dock", bg, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if dock_button(ui, p, "messages-filled", info.unread_chat).clicked() {
                                action.open_chat = true;
                            }
                            if dock_button(ui, p, "folder-filled", 0).clicked() {
                                action.open_inventory = true;
                            }
                            if dock_button(ui, p, "users-group", 0).clicked() {
                                action.open_people = true;
                            }
                            if dock_button(ui, p, "map-pin-filled", 0).clicked() {
                                action.open_places = true;
                            }
                            if dock_button(ui, p, "map", 0).clicked() {
                                action.open_worldmap = true;
                            }
                            if dock_button(ui, p, "compass-filled", 0).clicked() {
                                action.toggle_minimap = true;
                            }
                            if dock_button(ui, p, "shirt-filled", 0).clicked() {
                                action.open_appearance = true;
                            }
                            if dock_button(ui, p, "hand-click", 0).clicked() {
                                action.open_gestures = true;
                            }
                            if dock_button(ui, p, "search-filled", 0).clicked() {
                                action.open_search = true;
                            }
                            if dock_button(ui, p, "camera-filled", 0).clicked() {
                                action.open_photo = true;
                            }
                            #[cfg(target_os = "android")]
                            if dock_button(ui, p, "device-vision-pro-filled", 0).clicked() {
                                action.toggle_vr = true;
                            }
                            if dock_button(ui, p, "settings-filled", 0).clicked() {
                                action.open_options = true;
                            }
                        });
                    });
            });

        action
    }
}

fn hud_icon_pill(ui: &mut egui::Ui, p: &Palette, icon: &str, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if active {
        p.violet.gamma_multiply(0.75)
    } else if resp.is_pointer_button_down_on() {
        p.raised.gamma_multiply(0.85)
    } else {
        Color32::from_rgba_unmultiplied(p.bar.r(), p.bar.g(), p.bar.b(), 195)
    };
    ui.painter().rect_filled(rect, CornerRadius::same((size * 0.3) as u8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same((size * 0.3) as u8),
        Stroke::new(1.0, p.ink.gamma_multiply(0.12)),
        egui::StrokeKind::Inside,
    );
    widgets::paint_glyph(ui.painter(), icon, rect.center(), 18.0, if active { p.on_accent } else { p.ink });
    resp
}

fn region_pill(ui: &mut egui::Ui, p: &Palette, name: &str, max_w: f32, height: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(max_w, height), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.raised.gamma_multiply(0.85)
    } else {
        Color32::from_rgba_unmultiplied(p.bar.r(), p.bar.g(), p.bar.b(), 195)
    };
    let radius = ui.visuals().window_corner_radius;
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter()
        .rect_stroke(rect, radius, Stroke::new(1.0, p.ink.gamma_multiply(0.12)), egui::StrokeKind::Inside);
    widgets::paint_glyph(
        ui.painter(),
        "map-pin-filled",
        Pos2::new(rect.left() + 16.0, rect.center().y),
        14.0,
        p.violet_light,
    );
    widgets::paint_elided(
        ui,
        name,
        Pos2::new(rect.left() + 28.0, rect.center().y),
        (rect.width() - 36.0).max(24.0),
        egui::FontId::proportional(12.5),
        p.ink,
    );
    resp
}

fn fps_badge(ui: &mut egui::Ui, p: &Palette, fps: f32, height: f32) {
    let text = format!("{:.0} FPS", fps.max(0.0));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(56.0, height), Sense::hover());
    let fill = Color32::from_rgba_unmultiplied(p.bar.r(), p.bar.g(), p.bar.b(), 180);
    ui.painter().rect_filled(rect, ui.visuals().window_corner_radius, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0),
        p.muted,
    );
}

/// Responsive top bar height in logical dp for each mobile/tablet size class.
fn top_bar_height(form_factor: FormFactor) -> f32 {
    match form_factor {
        FormFactor::CompactPortrait => 42.0,
        FormFactor::CompactLandscape => 38.0,
        FormFactor::Medium | FormFactor::Expanded => 40.0,
    }
}

/// Responsive width for the top-left main menu button: square touch pill on
/// narrow portrait phones, slightly wider with chevron cue on landscape/tablet.
fn main_menu_button_width(form_factor: FormFactor, usable_width: f32, bar_h: f32) -> f32 {
    if form_factor == FormFactor::CompactPortrait || usable_width < 460.0 {
        bar_h.max(42.0)
    } else {
        (bar_h + 18.0).max(56.0)
    }
}

/// Responsive geometry `(origin, size)` for the mobile main menu drawer.
fn main_menu_drawer_rect(layout: &ResponsiveLayout, bar_h: f32) -> Rect {
    let usable = layout.usable_rect;
    let margin = 8.0;
    let top = usable.top() + bar_h + 12.0;
    let max_w = (usable.width() - margin * 2.0).max(220.0);
    let width = match layout.form_factor {
        FormFactor::CompactPortrait => max_w.min(380.0),
        FormFactor::CompactLandscape => (usable.width() * 0.44).clamp(270.0, 380.0).min(max_w),
        FormFactor::Medium | FormFactor::Expanded => (usable.width() * 0.36).clamp(290.0, 380.0).min(max_w),
    };
    let height = (usable.bottom() - top - 10.0).max(160.0);
    Rect::from_min_size(Pos2::new(usable.left() + margin, top), Vec2::new(width, height))
}

/// Top-left main menu button (mobile counterpart of the desktop brand/wolf menu
/// button), styled as a touch-friendly rounded pill with active accent state.
fn main_menu_button(ui: &mut egui::Ui, p: &Palette, icons: Option<&Icons>, size: Vec2, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let radius = CornerRadius::same((size.y * 0.30).round() as u8);
    let fill = if open {
        p.violet.gamma_multiply(0.86)
    } else if resp.is_pointer_button_down_on() {
        p.raised.gamma_multiply(0.92)
    } else {
        Color32::from_rgba_unmultiplied(p.bar.r(), p.bar.g(), p.bar.b(), 215)
    };
    let border = if open {
        Stroke::new(1.2, p.violet_light.gamma_multiply(0.85))
    } else {
        Stroke::new(1.0, p.ink.gamma_multiply(0.18))
    };
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().rect_stroke(rect, radius, border, egui::StrokeKind::Inside);

    let tint = if open { p.on_accent } else { p.ink };
    let show_chevron = size.x >= size.y + 12.0;
    let icon_center = if show_chevron {
        Pos2::new(rect.left() + size.y * 0.5, rect.center().y)
    } else {
        rect.center()
    };
    paint_menu_icon(ui, icons, "wolf", icon_center, 20.0, tint, "menu-2");
    if show_chevron {
        let chevron = if open { "chevron-up" } else { "chevron-down" };
        widgets::paint_glyph(
            ui.painter(),
            chevron,
            Pos2::new(rect.right() - 13.0, rect.center().y),
            13.0,
            if open { p.on_accent } else { p.muted },
        );
    }
    resp.on_hover_text(aurora_i18n::tr!("ui-bars-aurora-menu"))
}

fn paint_menu_icon(
    ui: &egui::Ui,
    icons: Option<&Icons>,
    name: &str,
    center: Pos2,
    size: f32,
    tint: Color32,
    fallback_glyph: &str,
) {
    if let Some(tex) = icons.and_then(|i| i.get(name)) {
        let r = Rect::from_center_size(center, Vec2::splat(size));
        ui.painter().image(
            tex.id(),
            r,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            tint,
        );
    } else {
        widgets::paint_glyph(ui.painter(), fallback_glyph, center, size * 0.9, tint);
    }
}

impl MobileHudState {
    fn show_main_menu(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        info: &MobileHudContext<'_>,
        layout: &ResponsiveLayout,
        bar_h: f32,
    ) {
        let screen = ctx.content_rect();
        let drawer_rect = main_menu_drawer_rect(layout, bar_h);

        // Translucent tap-away backdrop behind the drawer.
        // Order::Middle keeps it below the drawer (Order::Foreground) so taps on
        // menu rows are captured by the drawer, not the backdrop. Drags are
        // consumed here so they don't pass through to the 3D world.
        egui::Area::new(Id::unique("mobile_main_menu_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(105));
                if resp.clicked() {
                    let pointer_pos = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(Pos2::ZERO);
                    if !drawer_rect.contains(pointer_pos)
                        && !self
                            .tap_away_exclude_rects
                            .iter()
                            .any(|r| r.contains(pointer_pos))
                    {
                        self.close_menu();
                    }
                }
            });

        let row_h = if layout.form_factor == FormFactor::CompactPortrait {
            44.0
        } else {
            40.0
        };
        let catalogue = commands::catalogue(ctx);
        let empty_layout = BTreeMap::new();
        let menu_layout = info.menu_layout.unwrap_or(&empty_layout);
        let mut close_now = false;

        egui::Area::new(Id::unique("mobile_main_menu_drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(drawer_rect.min)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(p.panel.r(), p.panel.g(), p.panel.b(), 246))
                    .stroke(Stroke::new(1.0, p.ink.gamma_multiply(0.16)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(10));
                frame.show(ui, |ui| {
                    let inner_w = (drawer_rect.width() - 20.0).max(200.0);
                    let inner_h = (drawer_rect.height() - 20.0).max(160.0);
                    ui.set_width(inner_w);
                    ui.set_max_height(inner_h);

                    // Header: fixed compact height so right-aligned controls never expand vertically.
                    let header_h = 36.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, header_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if let Some((_, current_title)) = self.menu_path.last().cloned() {
                                if header_icon_button(ui, p, "chevron-left", header_h)
                                    .on_hover_text(aurora_i18n::tr!("common-back"))
                                    .clicked()
                                {
                                    crate::touch::trigger_haptic(crate::touch::HapticKind::Tap);
                                    self.menu_path.pop();
                                }
                                let title_w = (inner_w - header_h * 2.0 - 16.0).max(60.0);
                                let (title_rect, _) = ui.allocate_exact_size(Vec2::new(title_w, header_h), Sense::hover());
                                widgets::paint_elided(
                                    ui,
                                    &current_title,
                                    Pos2::new(title_rect.left(), title_rect.center().y),
                                    title_w,
                                    FontId::proportional(15.0),
                                    p.ink,
                                );
                            } else {
                                let (logo_rect, _) = ui.allocate_exact_size(Vec2::new(24.0, header_h), Sense::hover());
                                paint_menu_icon(ui, info.icons, "wolf", logo_rect.center(), 20.0, p.violet_light, "menu-2");
                                let title_w = (inner_w - 24.0 - header_h - 16.0).max(60.0);
                                let (title_rect, _) = ui.allocate_exact_size(Vec2::new(title_w, header_h), Sense::hover());
                                widgets::paint_elided(
                                    ui,
                                    aurora_i18n::tr!("ui-bars-aurora-menu"),
                                    Pos2::new(title_rect.left(), title_rect.center().y),
                                    title_w,
                                    FontId::proportional(15.0),
                                    p.ink,
                                );
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if header_icon_button(ui, p, "x", header_h)
                                    .on_hover_text(aurora_i18n::tr!("common-close"))
                                    .clicked()
                                {
                                    close_now = true;
                                }
                            });
                        },
                    );

                    ui.add_space(6.0);
                    // Search bar: constrained to a fixed single-line height (36 dp) so
                    // egui's internal left_to_right(Center) never stretches vertically.
                    let search_h = 36.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, search_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_height(search_h);
                            ui.set_max_height(search_h);
                            widgets::clearable_search_box(ui, p, &mut self.menu_query, aurora_i18n::tr!("common-search"), inner_w);
                        },
                    );
                    ui.add_space(6.0);
                    widgets::divider(ui, p);
                    ui.add_space(4.0);

                    let list_h = (inner_h - header_h - search_h - 28.0).max(80.0);
                    egui::ScrollArea::vertical()
                        .id_salt("mobile_main_menu_scroll")
                        .max_height(list_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            let query = self.menu_query.trim().to_ascii_lowercase();
                            if query.is_empty() {
                                let parent = self.menu_path.last().map_or("", |(id, _)| id.as_str());
                                let children = catalogue.children(parent, menu_layout);
                                let mut prev_sep = true;
                                for entry in children {
                                    if entry.separator {
                                        if !prev_sep {
                                            ui.add_space(2.0);
                                            widgets::divider(ui, p);
                                            ui.add_space(2.0);
                                            prev_sep = true;
                                        }
                                        continue;
                                    }
                                    prev_sep = false;
                                    if entry.info {
                                        let label = crate::ui::toolbar::label(&entry.button);
                                        ui.add_space(2.0);
                                        ui.label(RichText::new(label).size(11.5).color(p.muted));
                                        continue;
                                    }
                                    let label = crate::ui::toolbar::label(&entry.button);
                                    if mobile_menu_row(ui, p, info.icons, entry, label, None, row_h).clicked() {
                                        if entry.group {
                                            crate::touch::trigger_haptic(crate::touch::HapticKind::Tap);
                                            self.menu_path.push((entry.button.command.clone(), label.to_owned()));
                                        } else if entry.enabled {
                                            crate::touch::trigger_haptic(crate::touch::HapticKind::Confirm);
                                            commands::request(ctx, &entry.button.command);
                                            ctx.request_repaint();
                                            close_now = true;
                                        }
                                    }
                                }
                            } else {
                                let mut matches = Vec::new();
                                collect_search_matches(&catalogue, menu_layout, "", &mut Vec::new(), &query, &mut HashSet::new(), &mut matches);
                                for (entry, label, crumb) in matches {
                                    let sub = if crumb.is_empty() { None } else { Some(crumb.as_str()) };
                                    if mobile_menu_row(ui, p, info.icons, entry, &label, sub, row_h).clicked() && entry.enabled {
                                        crate::touch::trigger_haptic(crate::touch::HapticKind::Confirm);
                                        commands::request(ctx, &entry.button.command);
                                        ctx.request_repaint();
                                        close_now = true;
                                    }
                                }
                            }
                        });
                });
            });

        if close_now {
            self.close_menu();
        }
    }
}

fn header_icon_button(ui: &mut egui::Ui, p: &Palette, glyph: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.raised
    } else if resp.hovered() {
        p.raised.gamma_multiply(0.65)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    }
    widgets::paint_glyph(ui.painter(), glyph, rect.center(), 18.0, p.ink);
    resp
}

fn mobile_menu_row(
    ui: &mut egui::Ui,
    p: &Palette,
    icons: Option<&Icons>,
    entry: &Entry,
    label: &str,
    subtitle: Option<&str>,
    row_h: f32,
) -> egui::Response {
    let width = ui.available_width().max(160.0);
    let height = if subtitle.is_some() { (row_h + 8.0).max(48.0) } else { row_h };
    let sense = if entry.group || entry.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let active_interactive = entry.group || entry.enabled;
    let fill = if !active_interactive {
        Color32::TRANSPARENT
    } else if resp.is_pointer_button_down_on() {
        p.violet.gamma_multiply(0.32)
    } else if resp.hovered() {
        p.raised.gamma_multiply(0.75)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    }

    let ink = if active_interactive { p.ink } else { p.muted_dim };
    let icon_tint = if !active_interactive {
        p.muted_dim
    } else if entry.checked == Some(true) {
        p.violet_light
    } else {
        p.muted
    };
    let icon_center = Pos2::new(rect.left() + 18.0, rect.center().y);
    paint_menu_icon(ui, icons, &entry.button.icon, icon_center, 18.0, icon_tint, &entry.button.icon);

    let right_reserve = if entry.group || entry.checked.is_some() { 28.0 } else { 10.0 };
    let text_left = rect.left() + 36.0;
    let text_w = (rect.right() - right_reserve - text_left).max(40.0);
    if let Some(sub) = subtitle {
        widgets::paint_elided(
            ui,
            label,
            Pos2::new(text_left, rect.center().y - 7.5),
            text_w,
            FontId::proportional(13.5),
            ink,
        );
        widgets::paint_elided(
            ui,
            sub,
            Pos2::new(text_left, rect.center().y + 8.5),
            text_w,
            FontId::proportional(11.0),
            p.muted,
        );
    } else {
        widgets::paint_elided(
            ui,
            label,
            Pos2::new(text_left, rect.center().y),
            text_w,
            FontId::proportional(14.0),
            ink,
        );
    }

    if entry.group {
        widgets::paint_glyph(
            ui.painter(),
            "chevron-right",
            Pos2::new(rect.right() - 14.0, rect.center().y),
            15.0,
            p.muted,
        );
    } else if entry.checked == Some(true) {
        widgets::paint_glyph(
            ui.painter(),
            "check",
            Pos2::new(rect.right() - 14.0, rect.center().y),
            16.0,
            p.violet_light,
        );
    }

    resp
}

fn collect_search_matches<'a>(
    catalogue: &'a Catalogue,
    menu_layout: &BTreeMap<String, Vec<String>>,
    parent: &str,
    path: &mut Vec<String>,
    query: &str,
    visited: &mut HashSet<String>,
    out: &mut Vec<(&'a Entry, String, String)>,
) {
    if !visited.insert(parent.to_owned()) {
        return;
    }
    for entry in catalogue.children(parent, menu_layout) {
        if entry.separator || entry.info {
            continue;
        }
        let label = crate::ui::toolbar::label(&entry.button);
        if entry.group {
            path.push(label.to_owned());
            collect_search_matches(catalogue, menu_layout, &entry.button.command, path, query, visited, out);
            path.pop();
        } else {
            let crumb = path.join(" › ");
            let haystack = format!("{label} {crumb}").to_ascii_lowercase();
            if query.split_whitespace().all(|word| haystack.contains(word)) {
                out.push((entry, label.to_owned(), crumb));
            }
        }
    }
    visited.remove(parent);
}

fn dock_button(ui: &mut egui::Ui, p: &Palette, icon: &str, badge: usize) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(DOCK_BTN_SIZE), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.raised
    } else if resp.hovered() {
        p.raised.gamma_multiply(0.6)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, ui.visuals().widgets.inactive.corner_radius, fill);
    }
    widgets::paint_glyph(ui.painter(), icon, rect.center(), 20.0, p.ink);
    if badge > 0 {
        let dot = Rect::from_center_size(Pos2::new(rect.right() - 10.0, rect.top() + 10.0), Vec2::splat(16.0));
        ui.painter().circle_filled(dot.center(), 8.0, p.violet);
        let label = if badge > 9 { "9+".into() } else { badge.to_string() };
        ui.painter().text(
            dot.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(9.5),
            p.on_accent,
        );
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_hud_is_noop_on_desktop() {
        let ctx = egui::Context::default();
        let p = crate::theme::Theme::default().palette();
        let mut hud = MobileHudState::default();
        let info = MobileHudContext {
            region_name: "Sandbox",
            fps: 60.0,
            unread_chat: 2,
            voice_connected: true,
            mic_on: false,
            recent_chat: vec![("Alice", "Hello!")],
            icons: None,
            menu_layout: None,
        };
        let mut action = MobileHudAction::default();
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                action = hud.show(ui.ctx(), &p, &info);
            },
        );
        if !FormFactor::is_touch_device() {
            assert!(output.shapes.is_empty());
            assert!(!action.open_chat);
        }
    }

    #[test]
    fn mobile_main_menu_drawer_is_responsive_across_form_factors() {
        let portrait = ResponsiveLayout {
            form_factor: FormFactor::CompactPortrait,
            screen_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(390.0, 844.0)),
            usable_rect: Rect::from_min_max(Pos2::new(0.0, 32.0), Pos2::new(390.0, 828.0)),
            safe_insets: crate::touch::SafeInsets::default(),
            ime_bottom_dp: 0.0,
        };
        let p_rect = main_menu_drawer_rect(&portrait, top_bar_height(FormFactor::CompactPortrait));
        assert!(p_rect.left() >= portrait.usable_rect.left());
        assert!(p_rect.right() <= portrait.usable_rect.right());
        assert!(p_rect.width() >= 340.0);

        let landscape = ResponsiveLayout {
            form_factor: FormFactor::CompactLandscape,
            screen_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(844.0, 390.0)),
            usable_rect: Rect::from_min_max(Pos2::new(32.0, 0.0), Pos2::new(828.0, 378.0)),
            safe_insets: crate::touch::SafeInsets::default(),
            ime_bottom_dp: 0.0,
        };
        let l_rect = main_menu_drawer_rect(&landscape, top_bar_height(FormFactor::CompactLandscape));
        assert!(l_rect.width() <= 380.0);
        assert!(l_rect.right() < landscape.usable_rect.center().x + 40.0);
    }

    #[test]
    fn mobile_main_menu_back_steps_out_of_submenus_then_closes() {
        let mut hud = MobileHudState::default();
        assert!(!hud.handle_back());
        hud.menu_open = true;
        hud.menu_path.push(("menu:world".into(), "World".into()));
        hud.menu_query = "map".into();
        assert!(hud.handle_back());
        assert!(hud.menu_query.is_empty());
        assert!(hud.menu_open);
        assert!(hud.handle_back());
        assert!(hud.menu_path.is_empty());
        assert!(hud.menu_open);
        assert!(hud.handle_back());
        assert!(!hud.menu_open);
    }
}
