use clone_macro::clone;
use common::{progress::Progress, units::Milimeters};
use nalgebra::Vector3;
use tools::supports::{
    auto::{AutoPlacement, GeneratedSupports, PlacementConfig},
    mesh::SupportPreset,
};

use crate::{
    core::project::model::{Model, ModelId},
    interface::popup::{Popup, PopupIcon},
    task::{PollResult, Task, TaskApp, TaskStatus, thread::TaskThread},
};

pub struct GenerateSupports {
    model: ModelId,
    preset: SupportPreset,

    progress: Progress,
    handle: TaskThread<GeneratedSupports>,
}

impl GenerateSupports {
    pub fn new(
        platform: Vector3<Milimeters>,
        placement: PlacementConfig,
        support: SupportPreset,
        model: &Model,
    ) -> Option<Self> {
        let progress = Progress::new();
        let generator = AutoPlacement::new(placement, support.clone(), platform);

        if let Some(half_ege) = model.half_edge.clone()
            && let Some(bvh) = model.bvh.clone()
        {
            let mesh = model.mesh.clone();
            return Some(Self {
                model: model.id,
                preset: support,

                handle: TaskThread::spawn(clone!([progress], move || {
                    generator.generate_supports(&mesh, &half_ege, &bvh, &progress)
                })),
                progress,
            });
        }

        None
    }
}

impl Task for GenerateSupports {
    fn poll(&mut self, app: &mut TaskApp) -> PollResult {
        self.handle
            .poll(app, "Failed to Generate Supports")
            .into_poll_result(|supports| {
                let unsupported = supports.unsupported;
                if let Some(model) = app.project.model(self.model) {
                    model.supports.replace_auto(&self.preset, supports);
                }

                if unsupported > 0 {
                    let body = format!(
                        "{unsupported} overhang point{} could not be reached by a support from the build plate. Check the model for unsupported areas, or try a different orientation.",
                        ["", "s"][(unsupported != 1) as usize]
                    );
                    Popup::simple("Some Areas Unsupported", PopupIcon::Warning, body)
                        .open(app.popup);
                }

                PollResult::complete()
            })
    }

    fn status(&self) -> Option<TaskStatus<'_>> {
        Some(TaskStatus {
            name: "Generating Supports".into(),
            details: None,
            progress: self.progress.progress(),
        })
    }
}
