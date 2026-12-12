use std::{fs, path::Path};

use anyhow::Result;
use common::slice::SliceConfig;

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::{
    core::config::{
        peripherals::{RemotePrintConfig, SpacenavConfig},
        printers::{PresetGuid, PrinterPreset, PrinterRef},
        render::RenderConfig,
        resins::{ResinProfile, builtin_resins},
        sliced::SlicedConfig,
        ui::UiConfig,
    },
    interface::keybinds::Keybinds,
};

pub mod peripherals;
pub mod printers;
pub mod render;
pub mod resins;
pub mod sliced;
pub mod ui;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ui: UiConfig,
    pub render: RenderConfig,
    pub sliced: SlicedConfig,
    pub spacenav: SpacenavConfig,
    pub remote_print: RemotePrintConfig,
    // todo: extract defaults into a preset system
    pub default_slice_config: SliceConfig,
    pub default_printer: PrinterRef,
    pub keybinds: Keybinds,

    pub printers: Vec<PrinterPreset>,
    pub resins: Vec<ResinProfile>,
    #[cfg(windows)]
    pub portable: bool,
}

impl Config {
    pub fn load_or_default(config_dir: &Path) -> Self {
        match Self::load(config_dir) {
            Ok(config) => config,
            Err(err) => {
                // todo: copy old config so its not lost
                warn!("Failed to load config, using defaults: {}", err);
                Config::default()
            }
        }
    }

    pub fn load(config_dir: &Path) -> Result<Self> {
        let config_file = config_dir.join("config.toml");
        Ok(if config_file.exists() {
            let file = fs::read(&config_file)?;
            let string = String::from_utf8_lossy(&file);
            let config = toml::from_str(&string)?;
            info!("Successfully loaded config file");
            config
        } else {
            info!("No config file found, using defaults");
            Self::default()
        })
    }

    pub fn save(&self, config_dir: &Path) -> Result<()> {
        fs::create_dir_all(config_dir)?;

        let config_file = config_dir.join("config.toml");
        let string = toml::to_string(self)?;
        fs::write(config_file, string)?;
        Ok(())
    }
}

/// Printer selected on first launch.
const DEFAULT_PRINTER: &str = "Mars 5 Ultra";

impl Default for Config {
    fn default() -> Self {
        // Start out with a usable printer and resin instead of an unset one.
        let mut default_slice_config = SliceConfig::default();
        let mut default_printer = PrinterRef::Unset;
        if let Some(preset) =
            PresetGuid::global_by_name(DEFAULT_PRINTER).and_then(|guid| guid.resolve(&[]))
        {
            default_slice_config.platform_resolution = preset.resolution;
            default_slice_config.platform_size = preset.volume;
            default_printer = PrinterRef::Preset(preset.guid);
        }
        if let Some(resin) = builtin_resins().first() {
            resin.apply(&mut default_slice_config);
        }

        Self {
            ui: Default::default(),
            render: Default::default(),
            sliced: Default::default(),
            spacenav: Default::default(),
            remote_print: Default::default(),
            default_slice_config,
            default_printer,
            keybinds: Default::default(),

            printers: Vec::new(),
            resins: Vec::new(),
            #[cfg(windows)]
            portable: false,
        }
    }
}
