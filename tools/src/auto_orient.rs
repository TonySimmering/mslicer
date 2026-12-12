//! Automatic model orientation for resin printing.
//!
//! Candidate "down" directions are sampled over the sphere and scored by how
//! much surface would need supports, how large the layer cross-sections are
//! and how tall the print gets. The best direction is refined locally and
//! returned as Euler angles compatible with `Mesh::set_rotation`.

use std::f32::consts::{PI, TAU};

use common::progress::Progress;
use nalgebra::{Rotation3, Vector3};
use slicer::geometry::mesh::MeshInner;

#[derive(Clone, Debug)]
pub struct OrientConfig {
    /// Faces whose normal is within this many degrees of straight down count
    /// as overhangs that need supports.
    pub overhang_angle: f32,
    /// Weight of the supported (overhanging) area.
    pub overhang_weight: f32,
    /// Weight of the area projected onto the build plate, a proxy for the
    /// layer cross-section and therefore peel forces.
    pub cross_section_weight: f32,
    /// Weight of the print height.
    pub height_weight: f32,
    /// Number of directions sampled over the sphere.
    pub samples: usize,
}

impl Default for OrientConfig {
    fn default() -> Self {
        Self {
            overhang_angle: 45.0,
            overhang_weight: 1.0,
            cross_section_weight: 0.6,
            height_weight: 0.25,
            samples: 800,
        }
    }
}

/// Area weighted summary of the mesh used to score orientations quickly.
struct Summary {
    /// Unit normal and area of each non-empty normal bin.
    normals: Vec<(Vector3<f32>, f32)>,
    /// Subset of the mesh vertices, used for the height term.
    points: Vec<Vector3<f32>>,
    total_area: f32,
    diagonal: f32,
}

const LAT_BINS: usize = 64;
const LON_BINS: usize = 128;
const MAX_POINTS: usize = 20_000;

impl Summary {
    fn new(mesh: &MeshInner) -> Option<Self> {
        let verts = &mesh.vertices;
        let mut bins = vec![(Vector3::<f32>::zeros(), 0.0_f32); LAT_BINS * LON_BINS];
        let mut total_area = 0.0;

        for face in mesh.faces.iter() {
            let [a, b, c] = face.map(|x| verts[x as usize]);
            let cross = (c - b).cross(&(a - b));
            let len = cross.magnitude();
            if !len.is_finite() || len <= f32::EPSILON {
                continue;
            }

            let (normal, area) = (cross / len, len / 2.0);
            let lat = ((normal.z.clamp(-1.0, 1.0).acos() / PI) * LAT_BINS as f32) as usize;
            let lon = ((normal.y.atan2(normal.x) + PI) / TAU * LON_BINS as f32) as usize;
            let bin = &mut bins[lat.min(LAT_BINS - 1) * LON_BINS + lon.min(LON_BINS - 1)];
            bin.0 += normal * area;
            bin.1 += area;
            total_area += area;
        }

        if total_area <= 0.0 || verts.is_empty() {
            return None;
        }

        let normals = (bins.into_iter())
            .filter(|(sum, area)| *area > 0.0 && sum.magnitude() > 0.0)
            .map(|(sum, area)| (sum.normalize(), area))
            .collect();

        let stride = verts.len().div_ceil(MAX_POINTS).max(1);
        let points = verts.iter().step_by(stride).copied().collect::<Vec<_>>();

        let (mut min, mut max) = (points[0], points[0]);
        for point in &points {
            min = min.inf(point);
            max = max.sup(point);
        }

        Some(Self {
            normals,
            points,
            total_area,
            diagonal: (max - min).magnitude().max(f32::EPSILON),
        })
    }

    /// Lower is better. `down` must be a unit vector in mesh space.
    fn score(&self, config: &OrientConfig, down: &Vector3<f32>) -> f32 {
        let threshold = config.overhang_angle.to_radians().cos();

        let (mut overhang, mut projected) = (0.0, 0.0);
        for (normal, area) in &self.normals {
            let facing = normal.dot(down);
            projected += area * facing.abs();
            if facing > threshold {
                overhang += area * (facing - threshold) / (1.0 - threshold);
            }
        }

        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for point in &self.points {
            let height = -point.dot(down);
            low = low.min(height);
            high = high.max(height);
        }

        config.overhang_weight * overhang / self.total_area
            + config.cross_section_weight * projected / self.total_area
            + config.height_weight * (high - low) / self.diagonal
    }
}

/// Evenly distributed unit vectors (Fibonacci sphere).
fn sphere_samples(count: usize) -> impl Iterator<Item = Vector3<f32>> {
    let golden = PI * (3.0 - 5.0_f32.sqrt());
    (0..count).map(move |i| {
        let z = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        let radius = (1.0 - z * z).max(0.0).sqrt();
        let theta = golden * i as f32;
        Vector3::new(theta.cos() * radius, theta.sin() * radius, z)
    })
}

/// Euler angles that rotate `down` (in mesh space) to face the build plate.
pub fn rotation_for_down(down: &Vector3<f32>) -> Vector3<f32> {
    let target = -Vector3::z();
    let rotation = Rotation3::rotation_between(down, &target)
        // Exactly opposite: flip around the x axis.
        .unwrap_or_else(|| Rotation3::from_axis_angle(&Vector3::x_axis(), PI));

    let (roll, pitch, yaw) = rotation.euler_angles();
    Vector3::new(roll, pitch, yaw)
}

/// Finds the direction (in mesh space) that should face the build plate.
/// Returns `None` for meshes without any surface area.
pub fn best_down_direction(
    mesh: &MeshInner,
    config: &OrientConfig,
    progress: &Progress,
) -> Option<Vector3<f32>> {
    let summary = Summary::new(mesh)?;
    let refine_steps = 6_u32;
    progress.set_total((config.samples as u64).max(1) + refine_steps as u64);

    let mut best = (-Vector3::z(), summary.score(config, &-Vector3::z()));
    for down in sphere_samples(config.samples.max(1)) {
        let score = summary.score(config, &down);
        if score < best.1 {
            best = (down, score);
        }
        progress.add_complete(1);
    }

    // Local refinement: probe a shrinking ring of directions around the best.
    let mut step = (4.0 * PI / config.samples.max(1) as f32).sqrt();
    for _ in 0..refine_steps {
        let axis = best.0;
        let helper = if axis.x.abs() < 0.9 {
            Vector3::x()
        } else {
            Vector3::y()
        };
        let u = axis.cross(&helper).normalize();
        let v = axis.cross(&u);

        for i in 0..8 {
            let angle = i as f32 / 8.0 * TAU;
            let down = (axis + (u * angle.cos() + v * angle.sin()) * step).normalize();
            let score = summary.score(config, &down);
            if score < best.1 {
                best = (down, score);
            }
        }

        step *= 0.5;
        progress.add_complete(1);
    }

    progress.set_finished();
    Some(best.0)
}

/// Returns the Euler angles of the best orientation for the mesh.
pub fn auto_orient(
    mesh: &MeshInner,
    config: &OrientConfig,
    progress: &Progress,
) -> Option<Vector3<f32>> {
    best_down_direction(mesh, config, progress).map(|down| rotation_for_down(&down))
}

#[cfg(test)]
mod test {
    use nalgebra::Matrix4;
    use slicer::geometry::mesh::MeshBuilder;

    use super::*;

    fn cuboid(size: Vector3<f32>) -> std::sync::Arc<MeshInner> {
        let mut builder = MeshBuilder::new();
        let corner = |i: u32| {
            Vector3::new(
                (i & 1) as f32 * size.x,
                ((i >> 1) & 1) as f32 * size.y,
                ((i >> 2) & 1) as f32 * size.z,
            )
        };
        (0..8).for_each(|i| {
            builder.add_vertex(corner(i));
        });
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            builder.add_face([quad[0], quad[1], quad[2]]);
            builder.add_face([quad[0], quad[2], quad[3]]);
        }
        builder.build().inner().clone()
    }

    #[test]
    fn rotation_maps_down_to_plate() {
        for down in sphere_samples(50).chain([Vector3::z(), -Vector3::z()]) {
            let rot = rotation_for_down(&down);
            let matrix = Matrix4::from_euler_angles(rot.x, rot.y, rot.z);
            let mapped = (matrix * down.to_homogeneous()).xyz();
            assert!((mapped + Vector3::z()).magnitude() < 1e-3, "{down:?}");
        }
    }

    #[test]
    fn flat_plate_is_not_printed_flat() {
        let mesh = cuboid(Vector3::new(40.0, 40.0, 2.0));
        let down = best_down_direction(&mesh, &OrientConfig::default(), &Progress::new()).unwrap();
        // The large faces have normals along z, they should end up tilted
        // away from the build plate.
        assert!(down.z.abs() < 0.8, "{down:?}");
    }

    #[test]
    fn empty_mesh() {
        let mesh = MeshBuilder::new().build();
        assert!(auto_orient(mesh.inner(), &OrientConfig::default(), &Progress::new()).is_none());
    }
}
