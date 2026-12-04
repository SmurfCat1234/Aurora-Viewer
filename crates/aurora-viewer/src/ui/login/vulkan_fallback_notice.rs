//! The login screen's card on Android when the Vulkan renderer was switched
//! off for OpenGL ES (`ui/mobile_prefs.rs`): the driver cannot run it, it
//! failed to start, it ended the app while it started, or the device was
//! lost. One line of why, and where to choose Vulkan again. Same caution
//! card as `photo_quality_notice.rs`.
use crate::theme::Palette;
use crate::ui::mobile_prefs::VulkanFallback;
use crate::ui::{
    icons::Icons,
    widgets::{self, ActionKind},
};
use egui::{RichText, Sense, Vec2};

/// The card's text for that reason.
pub fn text(why: VulkanFallback) -> &'static str {
    match why {
        VulkanFallback::Unsupported => aurora_i18n::tr!("login-vulkan-fallback-unsupported"),
        VulkanFallback::StartFailed => aurora_i18n::tr!("login-vulkan-fallback-start-failed"),
        VulkanFallback::StartCrashed => aurora_i18n::tr!("login-vulkan-fallback-start-crashed"),
        VulkanFallback::DeviceLost => aurora_i18n::tr!("login-vulkan-fallback-device-lost"),
    }
}

/// Draws the card; true once it was read.
pub fn card(ui: &mut egui::Ui, p: &Palette, icons: &Icons, why: VulkanFallback, width: f32) -> bool {
    let mut read = false;
    super::card_caution(ui, p, 16, |ui| {
        ui.set_width(width - 32.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            if let Some(icon) = icons.get("alert-triangle-filled") {
                egui::Image::new(icon).tint(p.amber).paint_at(ui, r);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(aurora_i18n::tr!("login-vulkan-fallback-title"))
                        .size(15.0)
                        .strong()
                        .color(p.ink),
                )
                .wrap(),
            );
        });
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(text(why)).size(12.5).color(p.ink)).wrap());
        ui.add_space(10.0);
        let ok = aurora_i18n::tr!("login-vulkan-fallback-ok");
        if widgets::action_button(ui, p, "check", ok, ActionKind::Caution, Vec2::new(0.0, 30.0)).clicked() {
            read = true;
        }
    });
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_its_own_text() {
        let all = [
            VulkanFallback::Unsupported,
            VulkanFallback::StartFailed,
            VulkanFallback::StartCrashed,
            VulkanFallback::DeviceLost,
        ];
        let texts: std::collections::HashSet<_> = all.iter().map(|w| text(*w)).collect();
        assert_eq!(texts.len(), all.len());
        assert!(texts.iter().all(|t| !t.is_empty() && !t.starts_with("login-")));
    }
}
