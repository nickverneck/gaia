use super::*;
use glam::Vec3;
use std::collections::BTreeMap;

pub struct Geometry {
    pub class: Kind,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}
impl Geometry {
    fn new(class: Kind) -> Self {
        Self {
            class,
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
        let n = self.cells;
        let step = if [1, 2, 4].contains(&step) && n.is_multiple_of(step) {
            step
        } else {
            1
        };
        let mut ground = Geometry::new(Kind::Terrain);
        let mut lookup = vec![u32::MAX; self.heights.len()];
        let mut vertex = |x: usize, y: usize| -> Option<u32> {
            let i = y * (n + 1) + x;
            if lookup[i] == u32::MAX {
                let h = self.heights[i]?;
                lookup[i] = ground.positions.len() as u32;
                ground
                    .positions
                    .push(self.node(x, y, h as f64).local(self.center));
            }
            Some(lookup[i])
        };
        for y in (0..n).step_by(step) {
            for x in (0..n).step_by(step) {
                let r = x + step;
                let b = y + step;
                // Keep all four exterior edges at unit spacing for arbitrary neighbor LOD.
                if step > 1 && (x == 0 || r == n || y == 0 || b == n) {
                    let Some(m) = vertex(x + step / 2, y + step / 2) else {
                        continue;
                    };
                    for (outer, a, z) in [
                        (x == 0, (x, y), (x, b)),
                        (b == n, (x, b), (r, b)),
                        (r == n, (r, b), (r, y)),
                        (y == 0, (r, y), (x, y)),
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
        for f in &self.features {
            if step > f.max_step || f.path.len() < 2 || f.kind == Kind::Water {
                continue;
            }
            let g = batches
                .entry(f.kind)
                .or_insert_with(|| Geometry::new(f.kind));
            let path: Vec<Vec3> = f
                .path
                .iter()
                .map(|p| Vec3::from(p.local(self.center)))
                .collect();
            match f.kind {
                Kind::Building => {
                    let top = path.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max)
                        + f.height.unwrap_or(6.);
                    let base = g.positions.len() as u32;
                    let roof = |p: Vec3| Vec3::new(p.x, top, p.z);
                    g.positions.extend(path.iter().map(|&p| roof(p).to_array()));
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
