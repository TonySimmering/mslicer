use egui::Context;

use crate::{core::App, interface::panels::supports::process_pending_supports};

pub mod drag_and_drop;
pub mod side_toolbar;
pub mod top_bar;
pub mod welcome;

pub fn ui(app: &mut App, ctx: &Context) {
    drag_and_drop::update(app, ctx);
    welcome::ui(app, ctx);
    process_pending_supports(app);
    top_bar::ui(app, ctx);
    side_toolbar::ui(app, ctx);
}
