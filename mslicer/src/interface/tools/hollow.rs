use const_format::concatcp;
use egui::{DragValue, Ui};
use egui_phosphor::regular::{DROP_HALF_BOTTOM, TRASH};

use crate::{
    interface::{components::grid, popup::PopupApp},
    task::HollowModel,
};

pub const NAME: &str = "Hollow";
pub const DESCRIPTION: &str = "Hollows the selected models to save resin and reduce suction forces. The outside of the model is unchanged; the cavity and drain holes are removed when slicing, so check the result in the layer preview.";

const ORDER_TIP: &str = "Orient and lift the model first: drain holes are drilled straight down from the lowest point of each cavity.";

pub fn interface(app: &mut PopupApp, ui: &mut Ui) -> bool {
    ui.set_max_width(380.0);
    ui.label(DESCRIPTION);
    ui.add_space(8.0);

    let config = &mut app.state.hollow_config;
    grid("hollow").show(ui, |ui| {
        ui.label("Wall Thickness");
        DragValue::new(&mut config.wall_thickness)
            .suffix(" mm")
            .speed(0.05)
            .range(0.5..=20.0)
            .ui_in(ui);
        ui.end_row();

        ui.label("Drain Holes");
        DragValue::new(&mut config.drain_holes)
            .range(0..=6)
            .ui_in(ui);
        ui.end_row();

        ui.label("Hole Diameter");
        ui.horizontal(|ui| {
            DragValue::new(&mut config.drain_hole_diameter)
                .suffix(" mm")
                .speed(0.05)
                .range(1.0..=10.0)
                .ui_in(ui);
            ui.take_available_width();
        });
        ui.end_row();
    });

    ui.add_space(8.0);
    ui.label(ORDER_TIP);
    ui.add_space(8.0);

    let selected = app.state.selected.selected_models().collect::<Vec<_>>();
    let hollowed = (app.project.models.iter())
        .filter(|x| selected.contains(&x.id) && x.hollow.is_some())
        .count();

    if selected.is_empty() {
        ui.label("Select one or more models to hollow them.");
    } else {
        for model in (app.project.models.iter()).filter(|x| selected.contains(&x.id)) {
            match &model.hollow {
                Some(hollow) => ui.label(format!(
                    "{}: hollowed, {:.1} mm wall, {} hole{}, {:.1} ml saved",
                    model.name,
                    hollow.wall_thickness,
                    hollow.holes,
                    ["", "s"][(hollow.holes != 1) as usize],
                    hollow.volume / 1000.0
                )),
                None => ui.label(format!("{}: solid", model.name)),
            };
        }
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!selected.is_empty(), |ui| {
            if ui.button(concatcp!(DROP_HALF_BOTTOM, " Hollow")).clicked() {
                let config = app.state.hollow_config.clone();
                for model in (app.project.models.iter()).filter(|x| selected.contains(&x.id)) {
                    app.tasks.add(HollowModel::new(model, config.clone()));
                }
            }
        });

        ui.add_enabled_ui(hollowed > 0, |ui| {
            if ui.button(concatcp!(TRASH, " Make Solid")).clicked() {
                for model in app.project.models.iter_mut() {
                    if selected.contains(&model.id) {
                        model.hollow = None;
                    }
                }
            }
        });
    });

    false
}

trait UiIn {
    fn ui_in(self, ui: &mut Ui);
}

impl UiIn for DragValue<'_> {
    fn ui_in(self, ui: &mut Ui) {
        ui.add(self);
    }
}
