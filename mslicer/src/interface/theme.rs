//! Application look: a flat charcoal interface with a single blue accent.

use egui::{Color32, CornerRadius, Stroke, Theme, Visuals};

/// Accent used for selection, primary actions and the active workflow stage.
pub const ACCENT: Color32 = Color32::from_rgb(47, 123, 255);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(82, 146, 255);
pub const ON_ACCENT: Color32 = Color32::WHITE;

pub fn visuals(theme: Theme) -> Visuals {
    let mut visuals = match theme {
        Theme::Dark => dark(),
        Theme::Light => light(),
    };

    let radius = CornerRadius::same(6);
    let widgets = &mut visuals.widgets;
    for widget in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        widget.corner_radius = radius;
    }

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.collapsing_header_frame = true;
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_HOVER);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.slider_trailing_fill = true;

    visuals
}

fn dark() -> Visuals {
    let mut visuals = Visuals::dark();
    let gray = Color32::from_gray;

    visuals.panel_fill = Color32::from_rgb(30, 32, 37);
    visuals.window_fill = Color32::from_rgb(36, 38, 44);
    visuals.extreme_bg_color = Color32::from_rgb(20, 21, 25);
    visuals.faint_bg_color = Color32::from_rgb(38, 41, 47);
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(54, 57, 65));

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = Color32::from_rgb(30, 32, 37);
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(54, 57, 65));
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, gray(190));

    widgets.inactive.bg_fill = Color32::from_rgb(48, 51, 59);
    widgets.inactive.weak_bg_fill = Color32::from_rgb(48, 51, 59);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, gray(215));

    widgets.hovered.bg_fill = Color32::from_rgb(62, 66, 77);
    widgets.hovered.weak_bg_fill = Color32::from_rgb(62, 66, 77);
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.hovered.fg_stroke = Stroke::new(1.5_f32, gray(245));

    widgets.active.bg_fill = ACCENT;
    widgets.active.weak_bg_fill = ACCENT;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_HOVER);
    widgets.active.fg_stroke = Stroke::new(2.0_f32, ON_ACCENT);

    widgets.open.bg_fill = Color32::from_rgb(54, 58, 67);
    widgets.open.weak_bg_fill = Color32::from_rgb(54, 58, 67);

    visuals
}

fn light() -> Visuals {
    let mut visuals = Visuals::light();
    visuals.panel_fill = Color32::from_rgb(244, 245, 248);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals
}

/// Viewport background behind the build plate.
pub fn viewport_background(theme: Theme) -> Color32 {
    match theme {
        Theme::Dark => Color32::from_rgb(18, 19, 23),
        Theme::Light => Color32::from_rgb(255, 255, 255),
    }
}
