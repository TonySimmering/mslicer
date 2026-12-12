use std::{
    mem,
    ops::{Deref, DerefMut},
};

mod logs;
mod models;
mod notes;
mod preferences;
pub mod remote_print;
mod slice_config;
mod sliced;
pub mod supports;
mod tabs;
mod viewport;

use egui_dock::{DockState, Node, NodeIndex, Tree};

use crate::core::config::Config;
pub use tabs::{Tab, Tabs};

pub struct Panels {
    pub dock_state: Option<DockState<Tab>>,
}

impl Panels {
    pub fn new(config: &mut Config) -> Self {
        let mut dock_state = DockState::new(vec![Tab::Viewport]);
        let surface = dock_state.main_surface_mut();

        if let Some(past_state) = &mut config.ui.panels {
            *surface = mem::take(past_state);
        } else {
            default_dock_layout(surface);
        }

        match surface.find_tab(&Tab::Viewport) {
            Some((ni, ti)) => surface.set_active_tab(ni, ti),
            None => *surface = Tree::new(vec![Tab::Viewport]),
        }

        Self {
            dock_state: Some(dock_state),
        }
    }

    pub fn take_inner(&mut self) -> DockState<Tab> {
        self.dock_state.take().unwrap()
    }

    pub fn replace_inner(&mut self, state: DockState<Tab>) {
        (self.dock_state.is_none()).then(|| self.dock_state = Some(state));
    }

    /// Focuses a tab, adding it as a sibling to the viewport if it doesn't
    /// already exist
    pub fn focus_tab(&mut self, tab: Tab) {
        if let Some(panel) = self.find_tab(&tab) {
            self.set_active_tab(panel);
        } else {
            let node = self.find_tab(&Tab::Viewport).unwrap().1;
            let surface = self.main_surface_mut();
            surface.set_focused_node(node);
            surface.push_to_focused_leaf(tab);
        }
    }

    pub fn reset_ui(&mut self) {
        self.dock_state = Some(DockState::new(vec![Tab::Viewport, Tab::Sliced]));
        let surface = self.main_surface_mut();
        default_dock_layout(surface);
    }

    pub fn checkbox(&mut self, tab: Tab, callback: impl FnOnce(&mut bool)) {
        let existing = self.find_tab(&tab);
        let mut open = existing.is_some();
        callback(&mut open);

        if !open && let Some(tab) = existing {
            self.remove_tab(tab);
        } else if open && existing.is_none() {
            self.add_window(vec![tab]);
        }
    }

    /// Keeps the settings column at a constant pixel width when the dock
    /// area changes size (e.g. window resize). `dock_width` is the width
    /// available to the dock area this frame.
    pub fn update(&mut self, dock_width: f32) {
        let surface = self.main_surface_mut();
        let (mut node, _) = surface.find_tab(&Tab::Viewport).unwrap();

        while let Some(parent) = node.parent()
            && parent != NodeIndex::root()
        {
            node = parent;
        }

        let Node::Horizontal(split) = &mut surface[NodeIndex::root()] else {
            return;
        };

        let previous_width = split.rect.width();
        if previous_width <= 0.0 || dock_width <= 0.0 {
            return;
        }

        // Only rescale when the dock area actually changed size, otherwise
        // this would fight the user dragging the splitter.
        if (previous_width - dock_width).abs() < 0.5 {
            return;
        }

        // Smallest fraction the settings column may occupy.
        let min_size = (325.0 / dock_width).min(0.9);
        let change = previous_width / dock_width;
        split.fraction = if node.is_left() {
            // Viewport on the left: the settings column is `1 - fraction`.
            (1.0 - (1.0 - split.fraction) * change).clamp(0.0, 1.0 - min_size)
        } else {
            (split.fraction * change).clamp(min_size, 1.0)
        };
    }
}

fn default_dock_layout(surface: &mut Tree<Tab>) {
    // Viewport on the left with a single settings column on the right: the
    // model list on top and the workflow panels below it.
    let [_old_node, new_node] = surface.split_right(NodeIndex::root(), 0.78, vec![Tab::Models]);
    surface.split_below(
        new_node,
        0.35,
        vec![
            Tab::SliceConfig,
            Tab::Supports,
            Tab::RemotePrint,
            Tab::Preferences,
        ],
    );
}

impl Deref for Panels {
    type Target = DockState<Tab>;

    fn deref(&self) -> &Self::Target {
        self.dock_state.as_ref().unwrap()
    }
}

impl DerefMut for Panels {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.dock_state.as_mut().unwrap()
    }
}
