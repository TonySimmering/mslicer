use clone_macro::clone;
use common::progress::Progress;
use slicer::geometry::mesh::Mesh;
use tools::hollow::{HollowConfig, Hollowed, hollow};

use crate::{
    core::project::model::{Hollow, Model, ModelId},
    interface::popup::{Popup, PopupIcon},
    task::{PollResult, Task, TaskApp, TaskStatus, thread::TaskThread},
};

const TOO_THIN: &str =
    "This model is too thin to hollow with the selected wall thickness, it was left solid.";
const BLOCKED: &str = "A drain hole opens directly onto the build plate. Lift the model (for example by adding supports) and hollow it again, otherwise resin can't drain.";
const HOLE_PRECISION: u32 = 16;

/// Hollows a model, storing the cavity and drain holes on it as a negative
/// volume that is removed while slicing.
pub struct HollowModel {
    progress: Progress,
    handle: TaskThread<Option<Hollowed>>,

    model: ModelId,
    name: String,
    config: HollowConfig,
}

impl HollowModel {
    pub fn new(model: &Model, config: HollowConfig) -> Self {
        let progress = Progress::new();
        let mesh = model.mesh.clone();

        Self {
            model: model.id,
            name: model.name.clone(),
            handle: TaskThread::spawn(clone!([progress, config], move || {
                hollow(&mesh, &config, &progress)
            })),
            config,
            progress,
        }
    }
}

impl Task for HollowModel {
    fn poll(&mut self, app: &mut TaskApp) -> PollResult {
        self.handle
            .poll(app, "Failed to Hollow Model")
            .into_poll_result(|result| {
                let Some(model) = app.project.model(self.model) else {
                    return PollResult::complete();
                };

                let Some(result) = result else {
                    model.hollow = None;
                    Popup::simple("Model Not Hollowed", PopupIcon::Warning, TOO_THIN)
                        .open(app.popup);
                    return PollResult::complete();
                };

                // Store in the model's local space so it follows the model.
                let (vertices, faces) = result.negative_volume(HOLE_PRECISION);
                let vertices = (vertices.iter())
                    .map(|x| model.mesh.inv_transform(x))
                    .collect::<Vec<_>>();

                model.hollow = Some(Hollow {
                    mesh: Mesh::new(vertices, faces),
                    wall_thickness: self.config.wall_thickness,
                    holes: result.holes.len(),
                    volume: result.cavity_volume,
                });

                if result.blocked_by_plate {
                    Popup::simple("Drain Hole Blocked", PopupIcon::Warning, BLOCKED)
                        .open(app.popup);
                }

                PollResult::complete()
            })
    }

    fn status(&self) -> Option<TaskStatus<'_>> {
        Some(TaskStatus {
            name: "Hollowing Model".into(),
            details: Some(format!("For `{}`", self.name)),
            progress: self.progress.progress(),
        })
    }
}
