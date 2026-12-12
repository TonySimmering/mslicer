//! Vertical tool strip docked to the left edge of the window.

use egui::{Button, Context, Frame, RichText, SidePanel, Ui, Vec2, Widget};
use egui_phosphor::regular::{
    BANDAIDS, CUBE_FOCUS, DROP_HALF_BOTTOM, FOLDER_OPEN, INFO, MAGNIFYING_GLASS, SPARKLE,
    SQUARES_FOUR,
};

use crate::{
    core::{
        App,
        state::{Stage, Tool},
    },
    interface::{panels::supports::auto_support_selected, popup::Popup, shortcuts, tools},
    task::{AutoOrient, MeshRepair},
};

const TOGGLE_HOVER_TIP: &str = "Toggle hover overlay.\nShift click to toggle detailed view.";
const BUTTON_SIZE: f32 = 34.0;

fn tool_button(icon: &str) -> Button<'_> {
    Button::new(RichText::new(icon).size(20.0)).min_size(Vec2::splat(BUTTON_SIZE))
}

pub fn ui(app: &mut App, ctx: &Context) {
    SidePanel::left("side_toolbar")
        .resizable(false)
        .exact_width(BUTTON_SIZE + 12.0)
        .frame(Frame::side_top_panel(&ctx.style()).inner_margin(6))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.vertical_centered(|ui| toolbar(app, ctx, ui));
        });
}

fn toolbar(app: &mut App, ctx: &Context, ui: &mut Ui) {
    if tool_button(FOLDER_OPEN)
        .ui(ui)
        .on_hover_text("Import Model")
        .clicked()
    {
        (shortcuts::IMPORT_MODEL_SHORTCUT.callback)(app, ctx);
    }
    ui.separator();

    for (i, tool) in Tool::ALL.into_iter().enumerate() {
        let button = (tool_button(tool.icon())
            .selected(tool == app.state.tool)
            .ui(ui))
        .on_hover_text(format!("{}\nShortcut: {}", tool.name(), i + 1));

        let shortcut = app.config.keybinds.consume(ui.ctx(), tool.keybind());
        if button.clicked() || shortcut {
            app.state.stage = match tool {
                Tool::Support => Stage::Supports,
                Tool::Select | Tool::Orient => Stage::Prepare,
            };
            app.state.tool = tool;
        }
    }
    ui.separator();

    let has_models = !app.project.models.is_empty();
    let has_selection = app.state.selected.has_models();

    ui.add_enabled_ui(has_models, |ui| {
        if tool_button(SQUARES_FOUR)
            .ui(ui)
            .on_hover_text("Auto Layout\nArrange all models on the build plate.")
            .clicked()
        {
            (shortcuts::LAYOUT_SHORTCUT.callback)(app, ctx);
        }
    });

    ui.add_enabled_ui(has_selection, |ui| {
        if tool_button(CUBE_FOCUS)
            .ui(ui)
            .on_hover_text(
                "Auto Orient\nRotate the selected models to reduce supports and layer area.",
            )
            .on_disabled_hover_text("Select a model to orient it.")
            .clicked()
        {
            let selected = app.state.selected.selected_models().collect::<Vec<_>>();
            for model in app.project.models.iter() {
                if selected.contains(&model.id) {
                    app.tasks.add(AutoOrient::new(model));
                }
            }
        }

        if tool_button(BANDAIDS)
            .ui(ui)
            .on_hover_text("Repair\nRepair the selected models.")
            .on_disabled_hover_text("Select a model to repair it.")
            .clicked()
        {
            let selected = app.state.selected.selected_models().collect::<Vec<_>>();
            for model in app.project.models.iter() {
                if selected.contains(&model.id) {
                    app.tasks.add(MeshRepair::new(model));
                }
            }
        }

        if tool_button(SPARKLE)
            .ui(ui)
            .on_hover_text("Auto Supports\nGenerate supports for the selected models.")
            .on_disabled_hover_text("Select a model to generate supports for it.")
            .clicked()
        {
            auto_support_selected(app);
        }
    });

    if tool_button(DROP_HALF_BOTTOM)
        .ui(ui)
        .on_hover_text("Hollow\nHollow the selected models and add drain holes.")
        .clicked()
    {
        Popup::new_seeded(tools::hollow::NAME, tools::hollow::interface)
            .close_button(true)
            .open(&mut app.popup);
    }

    ui.separator();
    let hover_overlay = &mut app.config.ui.hover_overlay;
    let hover_detail = &mut app.config.ui.hover_overlay_detail;

    let icon = [INFO, MAGNIFYING_GLASS][*hover_detail as usize];
    *[hover_overlay, hover_detail][ui.input(|i| i.modifiers.shift) as usize] ^=
        (tool_button(icon).selected(*hover_overlay).ui(ui))
            .on_hover_text(TOGGLE_HOVER_TIP)
            .clicked();
}
