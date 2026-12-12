//! Model hollowing.
//!
//! The model is voxelized, a distance field to the outer surface is computed
//! and everything deeper than the wall thickness becomes the cavity. The
//! cavity surface is extracted with marching cubes and returned as a mesh that
//! the slicer treats as a subtractive volume, so the original outer surface
//! keeps its full detail. Drain holes are vertical cylinders from the lowest
//! points of each cavity to the outside.

use std::collections::{HashMap, VecDeque};

use common::progress::Progress;
use nalgebra::Vector3;
use rayon::{iter::ParallelIterator, slice::ParallelSliceMut};
use slicer::geometry::mesh::{Mesh, MeshBuilder};

use crate::reconstruct_mesh::marching_cubes::table::{EDGE_TABLE, TRIANGULATION_TABLE};

#[derive(Clone, Debug, PartialEq)]
pub struct HollowConfig {
    /// Wall thickness in mm.
    pub wall_thickness: f32,
    /// Number of drain holes per cavity.
    pub drain_holes: u32,
    /// Drain hole diameter in mm.
    pub drain_hole_diameter: f32,
    /// Cavities smaller than this (mm³) are left solid.
    pub min_cavity_volume: f32,
    /// Upper bound on the voxel grid size, trades accuracy for memory.
    pub max_voxels: usize,
}

impl Default for HollowConfig {
    fn default() -> Self {
        Self {
            wall_thickness: 2.0,
            drain_holes: 2,
            drain_hole_diameter: 3.0,
            min_cavity_volume: 100.0,
            max_voxels: 12_000_000,
        }
    }
}

/// A vertical drain hole in world space.
#[derive(Clone, Debug)]
pub struct DrainHole {
    pub top: Vector3<f32>,
    pub bottom: Vector3<f32>,
    pub radius: f32,
}

/// Result of hollowing a model, everything is in world space (mm).
pub struct Hollowed {
    pub vertices: Vec<Vector3<f32>>,
    pub faces: Vec<[u32; 3]>,
    pub holes: Vec<DrainHole>,

    /// Volume removed from the model in mm³.
    pub cavity_volume: f32,
    pub voxel_size: f32,
    /// A drain hole opens directly onto the build plate, lift the model.
    pub blocked_by_plate: bool,
}

impl Hollowed {
    /// The complete negative volume: the cavity surface plus a cylinder for
    /// every drain hole, in world space.
    pub fn negative_volume(&self, hole_precision: u32) -> (Vec<Vector3<f32>>, Vec<[u32; 3]>) {
        let mut builder = MeshBuilder::new();
        {
            let (vertices, faces) = builder.raw_mut();
            vertices.extend_from_slice(&self.vertices);
            faces.extend_from_slice(&self.faces);
        }

        for hole in &self.holes {
            let radii = (hole.radius, hole.radius);
            builder.add_cylinder((hole.bottom, hole.top), radii, hole_precision);
        }

        let (vertices, faces) = builder.raw_mut();
        (std::mem::take(vertices), std::mem::take(faces))
    }
}

const MIN_VOXEL_SIZE: f32 = 0.1;
const PADDING: usize = 2;
const INF: f32 = 1e20;

struct Grid {
    origin: Vector3<f32>,
    voxel: f32,
    size: [usize; 3],
}

impl Grid {
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.size[1] + y) * self.size[0] + x
    }

    fn coords(&self, index: usize) -> [usize; 3] {
        let [nx, ny, _] = self.size;
        [index % nx, (index / nx) % ny, index / (nx * ny)]
    }

    /// World position of a voxel center.
    fn center(&self, x: usize, y: usize, z: usize) -> Vector3<f32> {
        self.origin + Vector3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * self.voxel
    }

    fn len(&self) -> usize {
        self.size.iter().product()
    }
}

/// Hollows a mesh using its current transform. Returns `None` if the model
/// is too thin for a cavity with the requested wall thickness.
pub fn hollow(mesh: &Mesh, config: &HollowConfig, progress: &Progress) -> Option<Hollowed> {
    progress.set_total(6);
    let triangles = (0..mesh.face_count())
        .map(|i| mesh.face_verts(i))
        .collect::<Vec<_>>();

    let (mut min, mut max) = (Vector3::repeat(f32::MAX), Vector3::repeat(f32::MIN));
    for vert in triangles.iter().flatten() {
        min = min.inf(vert);
        max = max.sup(vert);
    }

    let extent = max - min;
    if triangles.is_empty() || extent.iter().any(|x| !x.is_finite() || *x <= 0.0) {
        return None;
    }

    // Pick the smallest voxel size that fits in the voxel budget.
    let volume = extent.x * extent.y * extent.z;
    let voxel = (volume / config.max_voxels as f32)
        .cbrt()
        .max(MIN_VOXEL_SIZE);
    let grid = Grid {
        origin: min - Vector3::repeat(PADDING as f32 * voxel),
        voxel,
        size: [extent.x, extent.y, extent.z].map(|x| (x / voxel).ceil() as usize + PADDING * 2),
    };

    let solid = voxelize(&triangles, &grid);
    progress.add_complete(1);

    let mut field = distance_field(&solid, &grid);
    progress.add_complete(1);

    // Signed so that positive values are inside the cavity. Distances are
    // measured between voxel centers, the real surface is about half a voxel
    // closer.
    field.par_chunks_mut(4096).for_each(|chunk| {
        for value in chunk {
            *value = value.sqrt() * voxel - 0.5 * voxel - config.wall_thickness;
            // Keeps marching cubes away from degenerate triangles.
            (*value == 0.0).then(|| *value = -1e-6);
        }
    });

    let components = cavity_components(&field, &grid);
    progress.add_complete(1);

    let voxel_volume = voxel.powi(3);
    let mut kept = Vec::new();
    for component in components {
        if component.len() as f32 * voxel_volume < config.min_cavity_volume {
            component.iter().for_each(|&i| field[i as usize] = -voxel);
        } else {
            kept.push(component);
        }
    }

    if kept.is_empty() {
        progress.set_finished();
        return None;
    }
    progress.add_complete(1);

    let (vertices, faces) = marching_cubes(&field, &grid);
    progress.add_complete(1);

    let mut holes = Vec::new();
    let mut blocked_by_plate = false;
    for component in kept.iter() {
        for hole in drain_holes(component, &field, &solid, &grid, config) {
            blocked_by_plate |= hole.bottom.z + 1.0 < voxel;
            holes.push(hole);
        }
    }

    progress.set_finished();
    Some(Hollowed {
        vertices,
        faces,
        holes,
        cavity_volume: kept.iter().map(Vec::len).sum::<usize>() as f32 * voxel_volume,
        voxel_size: voxel,
        blocked_by_plate,
    })
}

/// Marks every voxel whose center is inside the mesh, using the winding
/// number along z so overlapping shells are handled.
fn voxelize(triangles: &[[Vector3<f32>; 3]], grid: &Grid) -> Vec<bool> {
    // Sample slightly off the voxel centers so rays never run exactly along
    // triangle edges of axis aligned geometry.
    const JITTER: [f32; 2] = [1.3e-3, 2.9e-3];

    let [nx, ny, nz] = grid.size;
    let mut columns = vec![Vec::<(f32, i8)>::new(); nx * ny];
    let sample =
        |i: usize, axis: usize| grid.origin[axis] + (i as f32 + 0.5 + JITTER[axis]) * grid.voxel;
    let range = |low: f32, high: f32, axis: usize, count: usize| {
        let to_grid = |x: f32| (x - grid.origin[axis]) / grid.voxel - 0.5 - JITTER[axis];
        let start = to_grid(low).ceil().max(0.0) as usize;
        let end = (to_grid(high).floor().max(-1.0) as isize + 1).min(count as isize) as usize;
        start..end.max(start)
    };

    for [a, b, c] in triangles {
        let edge = |p: &Vector3<f32>, q: &Vector3<f32>, x: f32, y: f32| {
            (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x)
        };

        // Twice the signed area of the projection, sign matches the normal's z.
        let area = edge(a, b, c.x, c.y);
        if area.abs() < 1e-12 {
            continue;
        }
        // Moving up through a face with an upward normal leaves the solid.
        let sign = if area > 0.0 { -1 } else { 1 };

        let (low, high) = (a.inf(b).inf(c), a.sup(b).sup(c));
        for j in range(low.y, high.y, 1, ny) {
            let y = sample(j, 1);
            for i in range(low.x, high.x, 0, nx) {
                let x = sample(i, 0);
                let w0 = edge(b, c, x, y) / area;
                let w1 = edge(c, a, x, y) / area;
                let w2 = edge(a, b, x, y) / area;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    let z = w0 * a.z + w1 * b.z + w2 * c.z;
                    columns[j * nx + i].push((z, sign));
                }
            }
        }
    }

    let mut solid = vec![false; grid.len()];
    for (column, crossings) in columns.iter_mut().enumerate() {
        if crossings.is_empty() {
            continue;
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));

        let (mut winding, mut next) = (0_i32, 0);
        for z in 0..nz {
            let height = grid.origin.z + (z as f32 + 0.5) * grid.voxel;
            while next < crossings.len() && crossings[next].0 < height {
                winding += crossings[next].1 as i32;
                next += 1;
            }
            solid[z * nx * ny + column] = winding != 0;
        }
    }

    solid
}

/// Squared euclidean distance (in voxels) from every solid voxel to the
/// nearest empty one. Empty voxels are zero.
fn distance_field(solid: &[bool], grid: &Grid) -> Vec<f32> {
    let [nx, ny, nz] = grid.size;
    let mut field = (solid.iter())
        .map(|&x| if x { INF } else { 0.0 })
        .collect::<Vec<_>>();

    // x: rows are contiguous
    field.par_chunks_mut(nx).for_each(|row| {
        let mut scratch = Scratch::new(nx);
        let input = row.to_vec();
        scratch.transform(&input, row);
    });

    // y: one xz column of rows per z slab
    field.par_chunks_mut(nx * ny).for_each(|slab| {
        let mut scratch = Scratch::new(ny);
        let (mut input, mut output) = (vec![0.0; ny], vec![0.0; ny]);
        for x in 0..nx {
            (0..ny).for_each(|y| input[y] = slab[y * nx + x]);
            scratch.transform(&input, &mut output);
            (0..ny).for_each(|y| slab[y * nx + x] = output[y]);
        }
    });

    // z
    let mut scratch = Scratch::new(nz);
    let (mut input, mut output) = (vec![0.0; nz], vec![0.0; nz]);
    for column in 0..nx * ny {
        (0..nz).for_each(|z| input[z] = field[z * nx * ny + column]);
        scratch.transform(&input, &mut output);
        (0..nz).for_each(|z| field[z * nx * ny + column] = output[z]);
    }

    field
}

/// One dimensional squared distance transform, see Felzenszwalb &
/// Huttenlocher, "Distance Transforms of Sampled Functions".
struct Scratch {
    hull: Vec<usize>,
    bounds: Vec<f32>,
}

impl Scratch {
    fn new(len: usize) -> Self {
        Self {
            hull: vec![0; len],
            bounds: vec![0.0; len + 1],
        }
    }

    fn transform(&mut self, input: &[f32], output: &mut [f32]) {
        let (hull, bounds) = (&mut self.hull, &mut self.bounds);
        let intersect = |q: usize, p: usize| {
            ((input[q] + (q * q) as f32) - (input[p] + (p * p) as f32))
                / (2.0 * (q as f32 - p as f32))
        };

        let mut k = 0;
        hull[0] = 0;
        bounds[0] = -INF;
        bounds[1] = INF;

        for q in 1..input.len() {
            let mut s = intersect(q, hull[k]);
            while k > 0 && s <= bounds[k] {
                k -= 1;
                s = intersect(q, hull[k]);
            }

            k += 1;
            hull[k] = q;
            bounds[k] = s;
            bounds[k + 1] = INF;
        }

        k = 0;
        for (q, out) in output.iter_mut().enumerate() {
            while bounds[k + 1] < q as f32 {
                k += 1;
            }
            let delta = q as f32 - hull[k] as f32;
            *out = delta * delta + input[hull[k]];
        }
    }
}

/// Groups cavity voxels (positive field) into 6-connected components.
fn cavity_components(field: &[f32], grid: &Grid) -> Vec<Vec<u32>> {
    let [nx, ny, nz] = grid.size;
    let mut visited = vec![false; field.len()];
    let mut components = Vec::new();
    let mut queue = VecDeque::new();

    for start in 0..field.len() {
        if field[start] <= 0.0 || visited[start] {
            continue;
        }

        let mut component = Vec::new();
        visited[start] = true;
        queue.push_back(start);

        while let Some(index) = queue.pop_front() {
            component.push(index as u32);
            let [x, y, z] = grid.coords(index);

            let mut visit = |condition: bool, neighbor: usize| {
                if condition && field[neighbor] > 0.0 && !visited[neighbor] {
                    visited[neighbor] = true;
                    queue.push_back(neighbor);
                }
            };

            visit(x > 0, index.wrapping_sub(1));
            visit(x + 1 < nx, index + 1);
            visit(y > 0, index.wrapping_sub(nx));
            visit(y + 1 < ny, index + nx);
            visit(z > 0, index.wrapping_sub(nx * ny));
            visit(z + 1 < nz, index + nx * ny);
        }

        components.push(component);
    }

    components
}

#[rustfmt::skip]
const EDGE_CONNECTIONS: [(usize, usize); 12] = [
    (0, 1), (1, 2), (2, 3), (3, 0),
    (4, 5), (5, 6), (6, 7), (7, 4),
    (0, 4), (1, 5), (2, 6), (3, 7)
];

const GRID_POINTS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [1, 0, 1],
    [0, 0, 1],
    [0, 1, 0],
    [1, 1, 0],
    [1, 1, 1],
    [0, 1, 1],
];

/// Extracts the zero level set of the field as a closed triangle mesh.
fn marching_cubes(field: &[f32], grid: &Grid) -> (Vec<Vector3<f32>>, Vec<[u32; 3]>) {
    let [nx, ny, nz] = grid.size;
    let mut lookup = HashMap::<(u32, u32), u32>::new();
    let mut vertices = Vec::new();
    let mut faces = Vec::new();

    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let mut corners = [(0, 0.0); 8];
                let mut cube_index = 0;
                for (i, [dx, dy, dz]) in GRID_POINTS.iter().enumerate() {
                    let index = grid.index(x + dx, y + dy, z + dz);
                    corners[i] = (index, field[index]);
                    cube_index |= ((field[index] < 0.0) as usize) << i;
                }

                if EDGE_TABLE[cube_index] == 0 {
                    continue;
                }

                let mut vertex = |edge: u8| {
                    let (a, b) = EDGE_CONNECTIONS[edge as usize];
                    let (a, b) = (corners[a], corners[b]);
                    let key = (a.0.min(b.0) as u32, a.0.max(b.0) as u32);

                    *lookup.entry(key).or_insert_with(|| {
                        let [pa, pb] = [a.0, b.0].map(|i| {
                            let [x, y, z] = grid.coords(i);
                            grid.center(x, y, z)
                        });
                        let t = (a.1 / (a.1 - b.1)).clamp(0.0, 1.0);
                        vertices.push(pa + (pb - pa) * t);
                        vertices.len() as u32 - 1
                    })
                };

                for triangle in TRIANGULATION_TABLE[cube_index].chunks(3) {
                    let face = [
                        vertex(triangle[0]),
                        vertex(triangle[2]),
                        vertex(triangle[1]),
                    ];
                    if face[0] != face[1] && face[1] != face[2] && face[0] != face[2] {
                        faces.push(face);
                    }
                }
            }
        }
    }

    (vertices, faces)
}

/// Places drain holes at the lowest points of a cavity, spaced apart so one
/// can let air in while the other drains.
fn drain_holes(
    component: &[u32],
    field: &[f32],
    solid: &[bool],
    grid: &Grid,
    config: &HollowConfig,
) -> Vec<DrainHole> {
    let radius = config.drain_hole_diameter / 2.0;
    let spacing = (config.drain_hole_diameter * 4.0).max(6.0) / grid.voxel;
    let reach = ((config.drain_hole_diameter + 1.0) / grid.voxel).ceil() as usize;

    let min_spacing = config.drain_hole_diameter * 2.0 / grid.voxel;

    let mut chosen = Vec::<[usize; 3]>::new();
    for _ in 0..config.drain_holes {
        // Lowest voxel that is far enough from the holes placed so far. In
        // small cavities the spacing is relaxed until something fits.
        let mut spacing = spacing;
        let allowed = loop {
            let allowed = (component.iter())
                .map(|&i| grid.coords(i as usize))
                .filter(|[x, y, _]| {
                    chosen.iter().all(|[cx, cy, _]| {
                        let (dx, dy) = (*x as f32 - *cx as f32, *y as f32 - *cy as f32);
                        (dx * dx + dy * dy).sqrt() >= spacing
                    })
                })
                .collect::<Vec<_>>();

            if !allowed.is_empty() || spacing <= min_spacing {
                break allowed;
            }
            spacing = (spacing / 2.0).max(min_spacing);
        };

        let Some(lowest) = allowed.iter().map(|x| x[2]).min() else {
            break;
        };

        // Of the voxels on the lowest level pick the one closest to their
        // center, which keeps the hole away from the cavity walls.
        let level = (allowed.into_iter())
            .filter(|x| x[2] == lowest)
            .collect::<Vec<_>>();
        let count = level.len() as f32;
        let center = level.iter().fold([0.0, 0.0], |acc, [x, y, _]| {
            [acc[0] + *x as f32 / count, acc[1] + *y as f32 / count]
        });
        let best = level.into_iter().min_by(|a, b| {
            let dist = |p: &[usize; 3]| {
                (p[0] as f32 - center[0]).powi(2) + (p[1] as f32 - center[1]).powi(2)
            };
            dist(a).total_cmp(&dist(b))
        });
        chosen.extend(best);
    }

    chosen
        .into_iter()
        .map(|[x, y, z]| {
            // Extend up while still inside the cavity so the hole opens into
            // it properly, without cutting through the ceiling.
            let mut top = z;
            while top + 1 < grid.size[2]
                && top - z < reach
                && field[grid.index(x, y, top + 1)] > 0.0
            {
                top += 1;
            }

            // Drill down until the outside of the model is reached.
            let mut bottom = z;
            while bottom > 0 && solid[grid.index(x, y, bottom)] {
                bottom -= 1;
            }

            DrainHole {
                top: grid.center(x, y, top),
                bottom: grid.center(x, y, bottom) - Vector3::z(),
                radius,
            }
        })
        .collect()
}

#[cfg(test)]
mod test {
    use common::{slice::SliceConfig, units::Milimeters};
    use nalgebra::Vector2;
    use slicer::{
        geometry::bounds::Bounds3D,
        slicer::{Slicer, SlicerModel},
    };

    use super::*;

    fn cuboid(size: Vector3<f32>) -> Mesh {
        let mut builder = MeshBuilder::new();
        for i in 0..8_u32 {
            builder.add_vertex(Vector3::new(
                (i & 1) as f32 * size.x,
                ((i >> 1) & 1) as f32 * size.y,
                ((i >> 2) & 1) as f32 * size.z,
            ));
        }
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
        builder.build()
    }

    #[test]
    fn cube_cavity() {
        let mut mesh = cuboid(Vector3::repeat(20.0));
        mesh.set_position(Vector3::new(5.0, -3.0, 4.0));

        let config = HollowConfig {
            max_voxels: 500_000,
            ..Default::default()
        };
        let result = hollow(&mesh, &config, &Progress::new()).unwrap();
        let voxel = result.voxel_size;

        // The cavity should be the cube inset by the wall thickness.
        let (mut min, mut max) = (Vector3::repeat(f32::MAX), Vector3::repeat(f32::MIN));
        for vert in &result.vertices {
            min = min.inf(vert);
            max = max.sup(vert);
        }
        let expected_min = Vector3::new(5.0, -3.0, 4.0) + Vector3::repeat(2.0);
        let expected_max = Vector3::new(5.0, -3.0, 4.0) + Vector3::repeat(18.0);
        assert!((min - expected_min).abs().max() < voxel * 1.5, "{min:?}");
        assert!((max - expected_max).abs().max() < voxel * 1.5, "{max:?}");

        let expected_volume = 16.0_f32.powi(3);
        assert!((result.cavity_volume - expected_volume).abs() / expected_volume < 0.2);

        // Closed surface: every edge is shared by exactly two faces.
        let mut edges = HashMap::<(u32, u32), u32>::new();
        for [a, b, c] in &result.faces {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((*a.min(b), *a.max(b))).or_default() += 1;
            }
        }
        assert!(!result.faces.is_empty());
        assert!(edges.values().all(|x| *x == 2));

        // Two holes that start in the cavity and end below the model.
        assert_eq!(result.holes.len(), 2);
        for hole in &result.holes {
            assert!(hole.top.z > 6.0 && hole.top.z < 22.0, "{hole:?}");
            assert!(hole.bottom.z < 4.0, "{hole:?}");
        }
        assert!(!result.blocked_by_plate);
    }

    /// Hollows a cube and slices it together with its negative volume.
    #[test]
    fn hollowed_cube_slices_hollow() {
        // 1 px = 1 mm so the mesh can be passed to the slicer directly.
        let mut mesh = cuboid(Vector3::repeat(20.0));
        mesh.set_position(Vector3::new(40.0, 40.0, 3.0));

        let config = HollowConfig {
            max_voxels: 500_000,
            ..Default::default()
        };
        let result = hollow(&mesh, &config, &Progress::new()).unwrap();
        let (vertices, faces) = result.negative_volume(32);
        let negative = Mesh::new(vertices, faces);

        let model = |mesh: Mesh, subtract| SlicerModel {
            bounds: Bounds3D::from_mesh(&mesh),
            mesh,
            exposure: 255,
            subtract,
        };
        let slice_config = SliceConfig {
            platform_resolution: Vector2::new(100, 100),
            slice_height: Milimeters::new(1.0),
            ..Default::default()
        };
        let slicer = Slicer::new(
            slice_config,
            vec![model(mesh, false), model(negative, true)],
        );
        let area = (slicer.slice_raster().iter())
            .map(|layer| {
                let runs = layer.data.iter().filter(|run| run.value > 0);
                runs.map(|run| run.length).sum::<u64>() as f32
            })
            .collect::<Vec<_>>();

        // Below the model: the drain holes stick out but nothing is printed.
        assert_eq!(area[1], 0.0);
        // Bottom wall: solid except for the two 3 mm drain holes.
        let holes = 2.0 * std::f32::consts::PI * 1.5 * 1.5;
        assert!((area[4] - (400.0 - holes)).abs() < 8.0, "{area:?}");
        // Middle: only the 2 mm walls remain.
        assert!((area[13] - (400.0 - 256.0)).abs() < 40.0, "{area:?}");
        // Top wall is solid.
        assert_eq!(area[22], 400.0);
    }

    #[test]
    fn thin_model_is_left_solid() {
        let mesh = cuboid(Vector3::new(30.0, 30.0, 3.0));
        assert!(hollow(&mesh, &HollowConfig::default(), &Progress::new()).is_none());
    }

    #[test]
    fn hole_on_plate_is_flagged() {
        let mesh = cuboid(Vector3::repeat(20.0));
        let config = HollowConfig {
            max_voxels: 500_000,
            ..Default::default()
        };
        let result = hollow(&mesh, &config, &Progress::new()).unwrap();
        assert!(result.blocked_by_plate);
    }
}
