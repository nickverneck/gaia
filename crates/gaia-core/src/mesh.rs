use super::*;
use glam::{Vec3, Vec3Swizzles};
use std::collections::BTreeMap;

/// Visual choices never alter the source tile or its water-depth queries.
#[derive(Clone, Copy, Default)]
pub struct MeshOptions {
    pub drape: bool,
    pub facades: bool,
    pub coastal: bool,
    pub show_all: bool,
}

pub struct Geometry {
    pub uv: Vec<[f32; 2]>,
    pub color: Vec<[f32; 4]>,
    pub class: Kind,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}
impl Geometry {
    fn new(class: Kind) -> Self {
        Self {
            class,
            uv: vec![],
            color: vec![],
            positions: vec![],
            normals: vec![],
            indices: vec![],
        }
    }
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        let i = self.positions.len() as u32;
        self.positions
            .extend([a, b, c, d].map(Into::<[f32; 3]>::into));
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    fn finish(mut self) -> Self {
        let mut normals = vec![Vec3::ZERO; self.positions.len()];
        for t in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(self.positions[i as usize]));
            let n = (b - a).cross(c - a);
            for &i in t {
                normals[i as usize] += n;
            }
        }
        self.normals = normals
            .into_iter()
            .map(|v| v.try_normalize().unwrap_or(Vec3::Y).to_array())
            .collect();
        self
    }
}

impl Tile {
    /// Mesh LOD is independent of the full-resolution query grid.
    pub fn meshes(&self, step: usize) -> Vec<Geometry> {
        self.render_meshes(step, MeshOptions::default())
    }
    pub fn render_meshes(&self, step: usize, options: MeshOptions) -> Vec<Geometry> {
        let n = self.cells;
        let step = if [1, 2, 4].contains(&step) && n.is_multiple_of(step) {
            step
        } else {
            1
        };
        let frame = LocalFrame::new(self.center);
        // Exact WGS84 evaluation, with trigonometry once per row and column.
        let rows: Vec<_> = (0..=n)
            .map(|y| Latitude::new(self.node(0, y, 0.).lat))
            .collect();
        let columns: Vec<_> = (0..=n)
            .map(|x| self.node(x, 0, 0.).lon.to_radians().sin_cos())
            .collect();
        let mut ground = Geometry::new(Kind::Terrain);
        let mut lookup = vec![u32::MAX; self.heights.len()];
        let mut vertex = |x: usize, y: usize| -> Option<u32> {
            let i = y * (n + 1) + x;
            if lookup[i] == u32::MAX {
                let h = self.heights[i]?;
                lookup[i] = ground.positions.len() as u32;
                if options.drape {
                    ground
                        .uv
                        .push([x, y].map(|i| (2. + 256. * i as f32 / n as f32) / 260.));
                }
                ground
                    .positions
                    .push(frame.local(rows[y].ecef(columns[x], h as f64)));
            }
            Some(lookup[i])
        };
        // Keep the complete wet/dry contour, including narrow channels with
        // equal-sign coarse corners. Treat holes identically to prevent bridging.
        let side = n / step;
        let mut fine = vec![false; side * side];
        if options.coastal && step > 1 && self.datum == "MSL" {
            for (i, flag) in fine.iter_mut().enumerate() {
                let x = i % side * step;
                let y = i / side * step;
                let mut mask = 0u8;
                for j in y..=y + step {
                    for h in &self.heights[j * (n + 1) + x..=j * (n + 1) + x + step] {
                        mask |= match h {
                            None => 3,
                            Some(h) if *h < 0. => 1,
                            _ => 2,
                        };
                    }
                }
                *flag = mask == 3;
            }
        }
        for y in (0..n).step_by(step) {
            for x in (0..n).step_by(step) {
                let r = x + step;
                let b = y + step;
                let i = y / step * side + x / step;
                if fine[i] {
                    for j in y..b {
                        for k in x..r {
                            if let (Some(a), Some(b), Some(c), Some(d)) = (
                                vertex(k, j),
                                vertex(k, j + 1),
                                vertex(k + 1, j + 1),
                                vertex(k + 1, j),
                            ) {
                                ground.indices.extend([a, b, c, a, c, d]);
                            }
                        }
                    }
                    continue;
                }
                // A fan uses every fine edge node on both sides of a transition.
                let split = [
                    x == 0 || fine[i - 1],
                    b == n || fine[i + side],
                    r == n || fine[i + 1],
                    y == 0 || fine[i - side],
                ];
                if step > 1 && split.contains(&true) {
                    let Some(m) = vertex(x + step / 2, y + step / 2) else {
                        continue;
                    };
                    for (outer, a, z) in [
                        (split[0], (x, y), (x, b)),
                        (split[1], (x, b), (r, b)),
                        (split[2], (r, b), (r, y)),
                        (split[3], (r, y), (x, y)),
                    ] {
                        let count = if outer { step } else { 1 };
                        let mut last = vertex(a.0, a.1);
                        for j in 1..=count {
                            let f = |u, v| (u * (count - j) + v * j) / count;
                            let next = vertex(f(a.0, z.0), f(a.1, z.1));
                            if let (Some(i), Some(k)) = (last, next) {
                                ground.indices.extend([m, i, k]);
                            }
                            last = next;
                        }
                    }
                } else if let (Some(a), Some(b), Some(c), Some(d)) =
                    (vertex(x, y), vertex(x, b), vertex(r, b), vertex(r, y))
                {
                    ground.indices.extend([a, b, c, a, c, d]);
                }
            }
        }
        let mut batches = BTreeMap::new();
        let mut path = Vec::new();
        for f in &self.features {
            if (!options.show_all && step > f.max_step) || f.path.len() < 2 || f.kind == Kind::Water
            {
                continue;
            }
            let g = batches
                .entry(f.kind)
                .or_insert_with(|| Geometry::new(f.kind));
            path.clear();
            path.extend(f.path.iter().map(|p| Vec3::from(frame.local(p.ecef()))));
            match f.kind {
                Kind::Building => {
                    // Stable across cuts, streams, LOD transitions and process runs.
                    let hash =
                        f.id.bytes()
                            .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
                    let paint = [
                        [0.84, 0.79, 0.68, 1.],
                        [0.69, 0.73, 0.75, 1.],
                        [0.93, 0.88, 0.82, 1.],
                        [0.74, 0.62, 0.54, 1.],
                        [0.85, 0.85, 0.83, 1.],
                        [0.66, 0.74, 0.73, 1.],
                    ][hash as usize % 6];
                    let top = path.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max)
                        + f.height.unwrap_or(6.);
                    let base = g.positions.len() as u32;
                    let roof = |p: Vec3| Vec3::new(p.x, top, p.z);
                    g.positions.extend(path.iter().map(|&p| roof(p).to_array()));
                    if options.facades {
                        let gray = 0.32 + 0.05 * ((hash >> 8) % 10) as f32;
                        g.uv.resize(g.positions.len(), [0.05, 0.065]);
                        g.color
                            .resize(g.positions.len(), [gray, gray * 0.97, gray * 0.94, 1.]);
                    }
                    for t in f.roof.as_chunks::<3>().0 {
                        let [a, b, c] = [t[0], t[1], t[2]].map(|i| path[i as usize]);
                        let mut tri = [base + t[0], base + t[1], base + t[2]];
                        if (b - a).cross(c - a).y < 0. {
                            tri.swap(1, 2)
                        }
                        g.indices.extend(tri);
                    }
                    let mut start = 0;
                    for end in f.holes.iter().copied().chain(std::iter::once(path.len())) {
                        let ring = &path[start..end];
                        let reverse = ring
                            .iter()
                            .zip(ring.iter().cycle().skip(1))
                            .map(|(a, b)| a.cross(*b).y)
                            .sum::<f32>()
                            < 0.;
                        for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                            let (a, b) = if reverse != (start != 0) {
                                (b, a)
                            } else {
                                (a, b)
                            };
                            g.quad(a - Vec3::Y, b - Vec3::Y, roof(b), roof(a));
                            if options.facades {
                                let bays = ((b - a).xz().length() / 3.0).round().max(1.) * 0.5;
                                let floor = 3.0 + ((hash >> 12) % 6) as f32 * 0.1;
                                g.uv.extend([
                                    [0., (top - a.y + 1.) / floor],
                                    [bays, (top - b.y + 1.) / floor],
                                    [bays, 0.],
                                    [0., 0.],
                                ]);
                                g.color.extend([paint; 4]);
                            }
                        }
                        start = end;
                    }
                }
                Kind::Road | Kind::Bridge | Kind::Harbor => {
                    let (half, lift) = match f.kind {
                        Kind::Road => (3., 0.35),
                        Kind::Bridge => (4., 5.),
                        _ => (2., 1.5),
                    };
                    for (i, pair) in path.windows(2).enumerate() {
                        let mut a = pair[0];
                        let mut b = pair[1];
                        for (j, p) in [(i, &mut a), (i + 1, &mut b)] {
                            p.y = if f.kind == Kind::Road {
                                p.y + lift + f.offset_dm.get(j).copied().unwrap_or(0) as f32 * 0.1
                            } else {
                                p.y.max(0.)
                                    + f.offset_dm
                                        .get(j)
                                        .map_or(lift, |v| (*v as f32 * 0.1).max(0.35))
                            };
                        }
                        let side = (b - a).cross(Vec3::Y).normalize_or_zero() * half;
                        g.quad(a + side, b + side, b - side, a - side);
                    }
                }
                _ => {}
            }
        }
        std::iter::once(ground)
            .chain(batches.into_values())
            .filter(|g| !g.indices.is_empty())
            .map(Geometry::finish)
            .collect()
    }
}

impl Tile {
    /// Sparse illustrative canopy from a north-up 64² greenness mask. Use a
    /// nested subset at step 2 and rely on imagery alone in the distance.
    pub fn canopy(&self, ndvi: &[u8], step: usize) -> Option<Geometry> {
        if ndvi.len() != 4096 || !matches!(step, 1 | 2) || self.datum != "MSL" {
            return None;
        }
        let mut g = Geometry::new(Kind::Vegetation);
        let frame = LocalFrame::new(self.center);
        let mut state = (self.center.lat.to_bits() ^ self.center.lon.to_bits().rotate_left(13)) | 1;
        let mut random = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as u32
        };
        let b = self.bounds;
        // One candidate per 4x4 block. Skip weak greenness and isolated pixels.
        for y in (0..64).step_by(4) {
            for x in (0..64).step_by(4) {
                let seed = random();
                let u = x + 1 + (seed as usize & 1);
                let v = y + 1 + ((seed >> 1) as usize & 1);
                let i = v * 64 + u;
                if ndvi[i] < 163
                    || [i - 1, i + 1, i - 64, i + 64]
                        .iter()
                        .filter(|&&j| ndvi[j] >= 156)
                        .count()
                        < 2
                    || (step == 2 && seed & 12 != 0)
                {
                    continue;
                }
                let p = Geo::new(
                    b.north + (b.south - b.north) * (v as f64 + 0.5) / 64.,
                    b.west + (b.east - b.west).rem_euclid(360.) * (u as f64 + 0.5) / 64.,
                    0.,
                );
                let Some(h) = self.sample(p).filter(|h| *h > 0.5) else {
                    continue;
                };
                let base = Vec3::from(frame.local(Geo { h, ..p }.ecef()));
                let height = 6. + ((seed >> 8) % 60) as f32 * 0.1;
                let width = height * 0.43;
                let tint = 0.68 + ((seed >> 16) % 40) as f32 * 0.01;
                // Expand one common crown topology into a single batch per tile.
                let k = g.positions.len() as u32;
                for d in [Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z] {
                    g.positions
                        .push((base + d * width + Vec3::Y * height * 0.55).to_array());
                }
                g.positions.push((base + Vec3::Y * height).to_array());
                g.positions.push((base - Vec3::Y * 1.5).to_array());
                for a in 0..4 {
                    let b = (a + 1) % 4;
                    g.indices.extend([k + a, k + 4, k + b, k + a, k + b, k + 5]);
                }
                g.color.extend([[tint, tint, 0.75 * tint, 1.]; 6]);
            }
        }
        (!g.indices.is_empty()).then(|| g.finish())
    }
}
