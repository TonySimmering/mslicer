use clone_macro::clone;
use common::progress::Progress;
use nalgebra::Vector3;
use tools::auto_orient::{OrientConfig, auto_orient};

use crate::{
    core::{
        history::ModelChange,
        project::model::{Model, ModelId},
    },
    task::{PollResult, Task, TaskApp, TaskStatus, thread::TaskThread},
};

/// Finds and applies the orientation that needs the least supports while
/// keeping layer cross-sections small.
pub struct AutoOrient {
    progress: Progress,
    handle: TaskThread<Option<Vector3<f32>>>,

    model: ModelId,
}

impl AutoOrient {
    pub fn new(model: &Model) -> Self {
        let progress = Progress::new();
        let mesh = model.mesh.inner().clone();

        Self {
            model: model.id,
            handle: TaskThread::spawn(clone!([progress], move || {
                auto_orient(&mesh, &OrientConfig::default(), &progress)
            })),
            progress,
        }
    }
}

impl Task for AutoOrient {
    fn poll(&mut self, app: &mut TaskApp) -> PollResult {
        self.handle
            .poll(app, "Failed to Auto Orient")
            .into_poll_result(|rotation| {
                let platform = app.project.slice_config.platform_size;
                if let Some(rotation) = rotation
                    && let Some(model) = app.project.model(self.model)
                {
                    let (id, old_rotation) = (model.id, model.mesh.rotation());
                    let old_position = model.mesh.position();

                    // Rotate in place, then drop the model back onto the bed.
                    let center = model.bounds.center();
                    model.set_rotation(&platform, rotation);
                    model.set_bounds_center(&platform, center);
                    model.align_to_bed();
                    model.update_oob(&platform);

                    // Supports were placed for the old orientation.
                    model.supports.clear();
                    // Drain holes would no longer point down.
                    model.hollow = None;

                    app.history
                        .track_model(id, ModelChange::Position(old_position));
                    app.history
                        .track_model(id, ModelChange::Rotation(old_rotation));
                }

                PollResult::complete()
            })
    }

    fn status(&self) -> Option<TaskStatus<'_>> {
        Some(TaskStatus {
            name: "Finding Best Orientation".into(),
            details: None,
            progress: self.progress.progress(),
        })
    }
}
