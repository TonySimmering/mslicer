//! Resin profile library.
//!
//! A resin profile is the subset of the slice config that depends on the resin
//! rather than the printer: layer height, exposure and bottom layer settings.

use common::{
    slice::{ExposureConfig, Height, SliceConfig},
    units::{Milimeters, Seconds},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ResinProfile {
    pub name: String,

    pub slice_height: Milimeters,
    pub exposure_config: ExposureConfig,
    pub first_exposure_config: ExposureConfig,
    pub first_layers: Height,
    pub transition_layers: Height,
}

impl ResinProfile {
    /// Captures the resin dependent settings from a slice config.
    pub fn from_slice_config(name: String, config: &SliceConfig) -> Self {
        Self {
            name,
            slice_height: config.slice_height,
            exposure_config: config.exposure_config.clone(),
            first_exposure_config: config.first_exposure_config.clone(),
            first_layers: config.first_layers,
            transition_layers: config.transition_layers,
        }
    }

    pub fn apply(&self, config: &mut SliceConfig) {
        config.slice_height = self.slice_height;
        config.exposure_config = self.exposure_config.clone();
        config.first_exposure_config = self.first_exposure_config.clone();
        config.first_layers = self.first_layers;
        config.transition_layers = self.transition_layers;
    }

    pub fn matches(&self, config: &SliceConfig) -> bool {
        self.slice_height == config.slice_height
            && self.exposure_config == config.exposure_config
            && self.first_exposure_config == config.first_exposure_config
            && self.first_layers == config.first_layers
            && self.transition_layers == config.transition_layers
    }

    fn generic(name: &str, layer_um: f32, exposure: f32, bottom_exposure: f32) -> Self {
        let exposure_config = |time| ExposureConfig {
            exposure_time: Seconds::new(time),
            ..Default::default()
        };

        Self {
            name: name.into(),
            slice_height: Milimeters::new(layer_um / 1000.0),
            exposure_config: exposure_config(exposure),
            first_exposure_config: exposure_config(bottom_exposure),
            first_layers: Height::Layers(5),
            transition_layers: Height::Layers(5),
        }
    }
}

/// Generic starting points for common resin types on mono LCD printers. These
/// are not tuned for a specific resin, always run an exposure test.
pub fn builtin_resins() -> Vec<ResinProfile> {
    vec![
        ResinProfile::generic("Standard — 50 μm", 50.0, 2.5, 30.0),
        ResinProfile::generic("Standard — 30 μm", 30.0, 2.0, 30.0),
        ResinProfile::generic("ABS-Like — 50 μm", 50.0, 3.0, 35.0),
        ResinProfile::generic("Water Washable — 50 μm", 50.0, 2.5, 30.0),
        ResinProfile::generic("Tough / Engineering — 50 μm", 50.0, 3.5, 40.0),
    ]
}
