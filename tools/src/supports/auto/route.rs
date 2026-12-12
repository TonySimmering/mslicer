//! Routing of supports from their contact point down to the build plate and
//! cross bracing between the resulting columns.

use std::f32::consts::TAU;

use nalgebra::{Vector2, Vector3};
use slicer::geometry::{mesh::Mesh, partitioning::Bvh};

use crate::supports::auto::{Brace, detect::SupportPlacement, intersect_cylinder, route_support};

/// Shortest column segment, keeps the generated cylinders well formed.
const MIN_SEGMENT: f32 = 0.5;

/// Routes one support. Returns the contact point, the end of the tip and the
/// top of the vertical column, or `None` if the plate can't be reached.
pub fn route_contact(
    mesh: &Mesh,
    bvh: &Bvh,
    radius: f32,
    tip_length: f32,
    bed: Vector2<f32>,
    contact: &SupportPlacement,
) -> Option<[Vector3<f32>; 3]> {
    let down = -Vector3::z();
    let clear = |a: Vector3<f32>, b: Vector3<f32>| !intersect_cylinder(mesh, bvh, radius, (a, b));
    let on_bed = |p: &Vector3<f32>| p.x.abs() < bed.x && p.y.abs() < bed.y;

    // Tip directions to try: along the surface normal, halfway to vertical
    // and straight down.
    let normal = if contact.normal.iter().all(|x| x.is_finite()) && contact.normal.z < -0.1 {
        contact.normal.normalize()
    } else {
        down
    };
    let tips = [normal, (normal + down).normalize(), down];

    for (i, tip) in tips.iter().enumerate() {
        if i > 0 && (tip - tips[i - 1]).magnitude() < 1e-3 {
            continue;
        }

        // The tip itself is thin, only its center line is checked. Start
        // slightly off the surface so it doesn't hit the face it touches.
        let start = contact.point + tip * tip_length;
        if start.z < MIN_SEGMENT * 2.0
            || (bvh.intersect_segment(mesh, contact.point + tip * 0.05, start)).is_some()
        {
            continue;
        }

        // Straight down is the stiffest and shortest column.
        let below = start + down * MIN_SEGMENT;
        if on_bed(&start) && clear(start, start.xy().push(0.0)) {
            return Some([contact.point, start, below]);
        }

        // Otherwise lean out to the side until there is a clear drop.
        for length in [2.0, 4.0, 7.0, 11.0, 16.0, 22.0, 30.0] {
            for tilt in [25.0_f32, 45.0, 60.0] {
                let (sin, cos) = tilt.to_radians().sin_cos();
                for step in 0..12 {
                    let angle = step as f32 / 12.0 * TAU;
                    let direction = Vector3::new(angle.cos() * sin, angle.sin() * sin, -cos);
                    let mid = start + direction * length;

                    if mid.z > MIN_SEGMENT
                        && on_bed(&mid)
                        && clear(start, mid)
                        && clear(mid, mid.xy().push(0.0))
                    {
                        return Some([contact.point, start, mid]);
                    }
                }
            }
        }
    }

    // Last resort: follow the surface away from the model.
    let start = contact.point + normal * tip_length;
    route_support(mesh, bvh, radius, start)
        .filter(|mid| mid.iter().all(|x| x.is_finite()) && (mid - start).magnitude() > 1e-3)
        .map(|mid| [contact.point, start, mid])
}

/// Connects neighboring columns with zig-zag diagonal braces so tall
/// supports don't sway while printing.
pub fn brace_columns(
    mesh: &Mesh,
    bvh: &Bvh,
    radius: f32,
    max_distance: f32,
    supports: &[[Vector3<f32>; 3]],
) -> Vec<Brace> {
    const MIN_HEIGHT: f32 = 8.0;
    const MIN_DISTANCE: f32 = 1.5;
    const START_HEIGHT: f32 = 2.0;
    const MAX_NEIGHBORS: usize = 2;

    // Vertical part of each column: xy position and the height of its top.
    let columns = (supports.iter())
        .map(|x| (x[2].xy(), x[2].z))
        .collect::<Vec<_>>();

    let mut pairs = Vec::new();
    for (i, (pos, height)) in columns.iter().enumerate() {
        if *height < MIN_HEIGHT {
            continue;
        }

        let mut neighbors = (columns.iter().enumerate())
            .filter(|(j, (_, other))| *j != i && *other >= MIN_HEIGHT)
            .map(|(j, (other, _))| (j, (other - pos).magnitude()))
            .filter(|(_, dist)| (MIN_DISTANCE..=max_distance).contains(dist))
            .collect::<Vec<_>>();
        neighbors.sort_by(|a, b| a.1.total_cmp(&b.1));

        for (j, _) in neighbors.into_iter().take(MAX_NEIGHBORS) {
            let pair = (i.min(j), i.max(j));
            (!pairs.contains(&pair)).then(|| pairs.push(pair));
        }
    }

    let mut braces = Vec::new();
    for (a, b) in pairs {
        let ((pos_a, height_a), (pos_b, height_b)) = (columns[a], columns[b]);
        let top = height_a.min(height_b) - 1.0;
        // 45° braces, kept to a sensible length.
        let rise = (pos_b - pos_a).magnitude().clamp(3.0, 10.0);

        let mut height = START_HEIGHT;
        let mut flip = false;
        while height + rise <= top {
            let (from, to) = if flip { (pos_b, pos_a) } else { (pos_a, pos_b) };
            let points = [from.push(height), to.push(height + rise)];

            if !intersect_cylinder(mesh, bvh, radius, (points[0], points[1])) {
                braces.push(Brace {
                    supports: [a, b],
                    points,
                });
            }

            height += rise;
            flip = !flip;
        }
    }

    braces
}

#[cfg(test)]
mod test {
    use common::{progress::Progress, units::Milimeters};
    use slicer::geometry::mesh::{HalfEdgeMesh, MeshBuilder};

    use super::*;
    use crate::supports::{
        auto::{AutoPlacement, GeneratedSupports, PlacementConfig},
        mesh::SupportPreset,
    };

    fn add_cuboid(builder: &mut MeshBuilder, min: Vector3<f32>, max: Vector3<f32>) {
        let base = builder.next_idx();
        for i in 0..8_u32 {
            let pick = |bit: u32, axis: usize| {
                if (i >> bit) & 1 == 1 {
                    max[axis]
                } else {
                    min[axis]
                }
            };
            builder.add_vertex(Vector3::new(pick(0, 0), pick(1, 1), pick(2, 2)));
        }
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            let quad = quad.map(|x| x + base);
            builder.add_face([quad[0], quad[1], quad[2]]);
            builder.add_face([quad[0], quad[2], quad[3]]);
        }
    }

    fn generate(mesh: &Mesh) -> (GeneratedSupports, Bvh) {
        let bvh = Bvh::build(mesh.inner(), Progress::new());
        let half_edge = HalfEdgeMesh::build_from_mesh(mesh.inner());
        let generator = AutoPlacement::new(
            PlacementConfig::default(),
            SupportPreset::default(),
            Vector3::new(150.0, 80.0, 160.0).map(Milimeters::new),
        );

        let result = generator.generate_supports(mesh, &half_edge, &bvh, &Progress::new());
        (result, bvh)
    }

    fn assert_valid(mesh: &Mesh, bvh: &Bvh, result: &GeneratedSupports) {
        for [contact, start, mid] in &result.supports {
            for point in [contact, start, mid] {
                assert!(point.iter().all(|x| x.is_finite()));
            }
            assert!((start - mid).magnitude() > 1e-3);
            assert!(mid.z > 0.0 && mid.z <= start.z + 1e-3);

            // The column and its angled section don't pass through the model.
            assert!(bvh.intersect_segment(mesh, *start, *mid).is_none());
            assert!(
                bvh.intersect_segment(mesh, *mid, mid.xy().push(0.0))
                    .is_none()
            );
        }

        for brace in &result.braces {
            assert!(brace.supports.iter().all(|x| *x < result.supports.len()));
            let [a, b] = brace.points;
            assert!(bvh.intersect_segment(mesh, a, b).is_none());
        }
    }

    /// A floating plate: the whole underside needs evenly spaced supports.
    #[test]
    fn plate_is_covered() {
        let mut builder = MeshBuilder::new();
        add_cuboid(
            &mut builder,
            Vector3::new(-15.0, -15.0, 20.0),
            Vector3::new(15.0, 15.0, 22.0),
        );
        let mesh = builder.build();

        let (result, bvh) = generate(&mesh);
        assert_valid(&mesh, &bvh, &result);
        assert_eq!(result.unsupported, 0);

        // Every point of the underside is close to a support.
        let spacing = PlacementConfig::default().spacing;
        for i in 0..=30 {
            for j in 0..=30 {
                let point = Vector3::new(-15.0 + i as f32, -15.0 + j as f32, 20.0);
                let nearest = (result.supports.iter())
                    .map(|x| (x[0] - point).magnitude())
                    .fold(f32::MAX, f32::min);
                assert!(
                    nearest <= spacing,
                    "{point:?} is {nearest} mm from a support"
                );
            }
        }

        // Evenly spaced: no two contact points closer than half the spacing.
        for (i, a) in result.supports.iter().enumerate() {
            for b in result.supports.iter().skip(i + 1) {
                assert!((a[0] - b[0]).magnitude() >= spacing * 0.5 - 1e-3);
            }
        }

        // Only the underside is supported, with tall braced columns.
        assert!(result.supports.iter().all(|x| (x[0].z - 20.0).abs() < 1e-3));
        assert!(!result.braces.is_empty());
    }

    /// A plate above a wider base: supports have to lean out around the base
    /// or be reported as unreachable, never pass through it.
    #[test]
    fn obstacle_below() {
        let mut builder = MeshBuilder::new();
        add_cuboid(
            &mut builder,
            Vector3::new(-10.0, -10.0, 0.0),
            Vector3::new(10.0, 10.0, 5.0),
        );
        add_cuboid(
            &mut builder,
            Vector3::new(-2.0, -2.0, 5.0),
            Vector3::new(2.0, 2.0, 20.0),
        );
        add_cuboid(
            &mut builder,
            Vector3::new(-8.0, -8.0, 20.0),
            Vector3::new(8.0, 8.0, 22.0),
        );
        let mesh = builder.build();

        let (result, bvh) = generate(&mesh);
        assert_valid(&mesh, &bvh, &result);
        assert!(!result.supports.is_empty());

        // Columns land outside the base.
        for [_, _, mid] in &result.supports {
            assert!(mid.x.abs() > 10.0 || mid.y.abs() > 10.0, "{mid:?}");
        }
    }
}
