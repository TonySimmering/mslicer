use std::collections::{HashMap, HashSet};

use nalgebra::Vector3;
use slicer::geometry::mesh::{HalfEdgeMesh, Mesh};

use crate::supports::auto::AutoPlacement;

/// Point set that rejects points too close to an existing one.
struct SpacedPoints {
    cell: f32,
    cells: HashMap<[i32; 3], Vec<Vector3<f32>>>,
}

impl SpacedPoints {
    fn new(cell: f32) -> Self {
        Self {
            cell,
            cells: HashMap::new(),
        }
    }

    /// Adds the point unless another one is closer than `min_distance`,
    /// which must not exceed the cell size.
    fn insert(&mut self, point: Vector3<f32>, min_distance: f32) -> bool {
        let key = point.map(|x| (x / self.cell).floor() as i32);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let neighbor = [key.x + dx, key.y + dy, key.z + dz];
                    let close = (self.cells.get(&neighbor).into_iter().flatten())
                        .any(|x| (x - point).magnitude() < min_distance);
                    if close {
                        return false;
                    }
                }
            }
        }

        self.cells
            .entry([key.x, key.y, key.z])
            .or_default()
            .push(point);
        true
    }
}

pub struct SupportPlacement {
    pub point: Vector3<f32>,
    pub normal: Vector3<f32>,
}

impl AutoPlacement {
    pub fn overhanging_faces(&self, mesh: &Mesh) -> Vec<(usize, Vector3<f32>)> {
        let max_angle = self.placement.max_angle.to_radians();
        let mut overhangs = Vec::new();

        for face in 0..mesh.face_count() {
            let normal = mesh.transform_normal(&mesh.normal(face));

            let angle = (-normal.z).acos();
            (angle <= max_angle).then(|| overhangs.push((face, normal)));
        }

        overhangs
    }

    /// Picks the points where supports touch the model: every local minimum
    /// plus an evenly spaced covering of all overhanging faces. Lower points
    /// are claimed first, since that is where each overhang starts printing.
    pub fn place_contacts(&self, mesh: &Mesh, half_edge: &HalfEdgeMesh) -> Vec<SupportPlacement> {
        let spacing = self.placement.spacing.max(0.25);
        let min_height = self.placement.min_height;
        let mut accepted = SpacedPoints::new(spacing);
        let mut out = Vec::new();

        // Local minima always get a support, they start as islands.
        for point in self.place_point_supports(mesh, half_edge) {
            if point.point.z >= min_height && accepted.insert(point.point, spacing * 0.5) {
                out.push(point);
            }
        }

        let mut faces = (self.overhanging_faces(mesh).into_iter())
            .map(|(face, normal)| (face, normal, mesh.face_verts(face)))
            .collect::<Vec<_>>();
        let lowest = |verts: &[Vector3<f32>; 3]| verts.iter().map(|x| x.z).fold(f32::MAX, f32::min);
        faces.sort_by(|a, b| lowest(&a.2).total_cmp(&lowest(&b.2)));

        let mut candidates = Vec::new();
        for (_face, normal, [a, b, c]) in faces {
            let normal = normal.normalize();
            if !normal.iter().all(|x| x.is_finite()) {
                continue;
            }

            // Grid of candidates over the triangle, including its corners and
            // edges, dense enough that no gap is wider than the spacing.
            let longest = (b - a)
                .magnitude()
                .max((c - a).magnitude())
                .max((c - b).magnitude());
            let steps = ((longest / (spacing * 0.5)).ceil() as usize).clamp(1, 64);

            candidates.clear();
            for i in 0..=steps {
                for j in 0..=(steps - i) {
                    let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
                    candidates.push(a + (b - a) * u + (c - a) * v);
                }
            }
            candidates.sort_by(|a, b| a.z.total_cmp(&b.z));

            for &point in candidates.iter() {
                if point.z >= min_height && accepted.insert(point, spacing) {
                    out.push(SupportPlacement { point, normal });
                }
            }
        }

        out
    }

    /// Find all points that are both lower than their surrounding points and have down facing normals
    pub fn place_point_supports(
        &self,
        mesh: &Mesh,
        half_edge: &HalfEdgeMesh,
    ) -> Vec<SupportPlacement> {
        let mut overhangs = Vec::new();
        let mut seen = HashSet::new();

        let vertices = mesh.vertices();
        for edge in 0..half_edge.half_edge_count() {
            let origin = half_edge.get_edge(edge as u32);
            if !seen.insert(origin.origin_vertex) {
                continue;
            }

            // Ignore points that are not on the bottom of the mesh
            let origin_normal = mesh.transform_normal(&mesh.normal(origin.face as usize));
            if origin_normal.z >= 0.0 {
                continue;
            }

            // Only add to overhangs if the original point is lower than all connected points by one layer
            let origin_pos = mesh.transform(&vertices[origin.origin_vertex as usize]);
            let neighbors = half_edge.connected_vertices(edge as u32);
            if (neighbors.iter()).all(|connected| {
                origin_pos.z < mesh.transform(&vertices[connected.vertex as usize]).z
            }) {
                let point = mesh.transform(&mesh.vertices()[origin.origin_vertex as usize]);
                let normal = (neighbors.iter())
                    .map(|x| mesh.transform_normal(&mesh.normal(x.face as usize)))
                    .sum::<Vector3<_>>()
                    .normalize();

                overhangs.push(SupportPlacement { point, normal });
            }
        }

        overhangs
    }
}
