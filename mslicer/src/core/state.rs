use std::{sync::Arc, time::Instant};

use common::color::SRgb;
use egui::Vec2;
use egui_phosphor::regular::{CURSOR_CLICK, LINE_SEGMENT, TRIANGLE};
use nalgebra::{Matrix4, Vector2, Vector3};
use slicer::geometry::mesh::Mesh;
use tools::hollow::HollowConfig;
use wgpu::Device;

use crate::{
    core::{
        config::peripherals::Webhook,
        project::model::{Model, ModelId},
        selected::{SelectedModel, SelectedSupports},
    },
    interface::{keybinds::Keybind, tools::Tools},
    render::util::MeshBuffers,
    util::misc::DefaultNum,
};

// todo: organize this...
#[derive(Default)]
pub struct UiState {
    pub close_requested: bool,
    pub queue_reset_ui: bool,
    pub line_support_debug: Vec<[Vector3<f32>; 2]>,
    pub tool: Tool,
    pub stage: Stage,
    pub pending_auto_support: Vec<ModelId>,
    pub resin_name: String,
    pub hollow_config: HollowConfig,

    // support stuff
    pub workspace: WorkspaceHover,
    pub hovered_geometry: Option<GeometryHit>,

    // selections
    pub select_start: Option<Vec2>,
    pub selected: SelectedModel,
    pub selected_supports: SelectedSupports,
    pub support_preview: Option<Mesh>,
    pub selected_remap_point: Option<u8>,

    // remote send ui
    pub working_address: String,
    pub working_filename: String,
    pub remote_print_connecting: RemotePrintConnectStatus,
    /// Live camera views, keyed by printer mainboard id.
    pub camera_feeds: std::collections::HashMap<String, crate::system::camera::CameraFeed>,
    /// Why a printer's live view failed, cleared by retrying.
    pub camera_failed: std::collections::HashMap<String, String>,
    pub shared_webhook: Arc<SharedPrintCompletion>,

    // slice preview
    pub preview_layer: usize,
    pub last_preview_layer: usize,
    pub preview_offset: Vector2<f32>,
    pub preview_scale: f32,
    pub layer_count: (usize, u8),

    pub preview_mode: PreviewMode,
    pub last_preview_interact: Option<Instant>,

    pub reconstruct_subsample: DefaultNum<20, u8>,

    pub anisotropic_aa: bool,

    pub tools: Tools,
    pub move_timeout: u32, // todo: having this in frames is fragile!
}

pub struct PreviewModel {
    pub mesh: MeshBuffers,
    pub faces: usize,

    pub transform: Matrix4<f32>,
    pub color: SRgb<f32>,
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub enum PreviewMode {
    Interactive,
    #[default]
    Static,
}

#[derive(Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Support,
    Orient,
}

/// Workflow stage shown in the top bar.
#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Prepare,
    Supports,
    Preview,
    Device,
}

impl Stage {
    pub const ALL: [Self; 4] = [Self::Prepare, Self::Supports, Self::Preview, Self::Device];

    pub fn name(&self) -> &'static str {
        match self {
            Stage::Prepare => "Prepare",
            Stage::Supports => "Supports",
            Stage::Preview => "Preview",
            Stage::Device => "Device",
        }
    }
}

#[derive(Default)]
pub struct SharedPrintCompletion {
    pub webhook: Webhook,
    pub alert: bool,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct GeometryHit {
    pub model: ModelId,
    pub support: bool,

    pub face: u32,
}

#[derive(Default)]
pub struct WorkspaceHover {
    pub is_moving: bool,
    pub aspect: f32,
    pub uv: Vector2<f32>,
}

#[derive(Default, PartialEq, Eq)]
pub enum RemotePrintConnectStatus {
    #[default]
    None,
    Connecting,
    Scanning,
}

impl PreviewModel {
    pub fn for_model(device: &Device, model: &mut Model) -> Self {
        Self {
            mesh: model.get_buffers(device).clone(),
            faces: model.mesh.face_count(),

            transform: *model.mesh.transformation_matrix(),
            color: model.color.to_srgb(),
        }
    }
}

impl WorkspaceHover {
    pub fn new(is_moving: bool, aspect: f32, uv: Vec2) -> Self {
        Self {
            is_moving,
            aspect,
            uv: Vector2::new(uv.x, uv.y),
        }
    }

    pub fn hovered(&self) -> bool {
        self.uv.x >= 0.0 && self.uv.y >= 0.0
    }
}

impl PreviewMode {
    pub fn other(&self) -> Self {
        match self {
            PreviewMode::Interactive => PreviewMode::Static,
            PreviewMode::Static => PreviewMode::Interactive,
        }
    }
}

impl Tool {
    pub const ALL: [Self; 3] = [Self::Select, Self::Support, Self::Orient];

    pub fn keybind(&self) -> Keybind {
        match self {
            Tool::Select => Keybind::Pointer,
            Tool::Support => Keybind::Support,
            Tool::Orient => Keybind::Orient,
        }
    }

    pub fn icon(&self) -> &str {
        match self {
            Tool::Select => CURSOR_CLICK,
            Tool::Support => LINE_SEGMENT,
            Tool::Orient => TRIANGLE,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Tool::Select => "Select (Default)",
            Tool::Support => "Support Placement",
            Tool::Orient => "Orient to Face",
        }
    }
}
