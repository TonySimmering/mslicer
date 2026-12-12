use std::f32::consts::TAU;

use common::{
    progress::Progress,
    units::{Milimeter, Milimeters},
};
use nalgebra::Vector3;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use slicer::geometry::{
    mesh::{HalfEdgeMesh, Mesh, orthogonal_basis},
    partitioning::Bvh,
};
use tracing::info;

use crate::supports::mesh::SupportPreset;

pub mod detect;
pub mod quazirandom;
mod route;

pub struct AutoPlacement {
    pub placement: PlacementConfig,
    pub support: SupportPreset,

    pub bed_size: Vector3<Milimeters>,
}

#[derive(Clone)]
pub struct PlacementConfig {
    /// Faces whose normal is within this many degrees of straight down are
    /// supported.
    pub max_angle: f32,
    /// Distance between support contact points in mm.
    pub spacing: f32,
    /// Overhangs lower than this (mm above the plate) are not supported.
    pub min_height: f32,
    /// Tie neighboring support columns together with diagonal braces.
    pub bracing: bool,
    /// Largest gap between two columns that still gets braced, in mm.
    pub brace_distance: f32,
}

/// A diagonal brace between two support columns.
#[derive(Clone, Debug)]
pub struct Brace {
    /// Indices into [`GeneratedSupports::supports`].
    pub supports: [usize; 2],
    pub points: [Vector3<f32>; 2],
}

#[derive(Default)]
pub struct GeneratedSupports {
    /// Contact point, end of the tip and the top of the vertical column.
    pub supports: Vec<[Vector3<f32>; 3]>,
    pub braces: Vec<Brace>,
    /// Number of overhang points no support could reach.
    pub unsupported: usize,
}

impl AutoPlacement {
    pub fn new(
        placement: PlacementConfig,
        support: SupportPreset,
        bed_size: Vector3<Milimeters>,
    ) -> Self {
        Self {
            placement,
            support,

            bed_size,
        }
    }

    pub fn generate_supports(
        &self,
        mesh: &Mesh,
        half_edge: &HalfEdgeMesh,
        bvh: &Bvh,
        progress: &Progress,
    ) -> GeneratedSupports {
        let contacts = self.place_contacts(mesh, half_edge);
        progress.set_total(contacts.len() as u64 + 1);

        let radius = (self.support.radius + self.support.margin).get::<Milimeter>();
        let tip_length = self.support.tip_length.get::<Milimeter>();
        let bed = self.bed_size.xy().map(|x| x.raw()) / 2.0;

        let routed = (contacts.par_iter())
            .map(|contact| {
                let route = route::route_contact(mesh, bvh, radius, tip_length, bed, contact);
                progress.add_complete(1);
                route
            })
            .collect::<Vec<_>>();

        let unsupported = routed.iter().filter(|x| x.is_none()).count();
        let supports = routed.into_iter().flatten().collect::<Vec<_>>();
        let braces = if self.placement.bracing {
            let radius = self.support.radius.get::<Milimeter>();
            route::brace_columns(mesh, bvh, radius, self.placement.brace_distance, &supports)
        } else {
            Vec::new()
        };

        info!(
            "Placed {} supports and {} braces, {unsupported} points unreachable",
            supports.len(),
            braces.len()
        );
        progress.set_finished();

        GeneratedSupports {
            supports,
            braces,
            unsupported,
        }
    }
}

/// Returns the middle of the three points defining a support. The final point
/// (that touches the build plate) is just this returned point projected down.
pub fn route_support(
    mesh: &Mesh,
    bvh: &Bvh,
    radius: f32,
    position: Vector3<f32>,
) -> Option<Vector3<f32>> {
    let mut point = position;
    let mut momentum = Vector3::zeros();
    let beta = 0.9;

    // todo: try searching through angles instead of the gradient decent
    for _ in 0..100 {
        let closest = bvh.closest(mesh, point).unwrap();
        let grad = point - mesh.transform(&closest.position);

        momentum = beta * momentum + (1.0 - beta) * grad;
        point += momentum.xy().push(momentum.z.min(0.0)).normalize() * closest.t.min(1.0);

        if !intersect_cylinder(mesh, bvh, radius, (position, point))
            && !intersect_cylinder(mesh, bvh, radius, (point, point.xy().to_homogeneous()))
        {
            while point.z > 2.0 && !intersect_cylinder(mesh, bvh, radius, (position, point)) {
                point.z -= 1.0
            }

            return Some(point);
        }
    }

    None
}

pub(crate) fn intersect_cylinder(
    mesh: &Mesh,
    bvh: &Bvh,
    radius: f32,
    (start, end): (Vector3<f32>, Vector3<f32>),
) -> bool {
    let n = 4;

    let [u, v] = orthogonal_basis((end - start).normalize());
    for i in 0..n {
        let t = i as f32 / n as f32 * TAU;
        let offset = (u * t.cos() + v * t.sin()) * radius;

        if bvh
            .intersect_segment(mesh, start + offset, end + offset)
            .is_some()
        {
            return true;
        }
    }

    false
}

impl Default for PlacementConfig {
    fn default() -> Self {
        Self {
            max_angle: 45.0,
            spacing: 4.0,
            min_height: 0.3,
            bracing: true,
            brace_distance: 12.0,
        }
    }
}
