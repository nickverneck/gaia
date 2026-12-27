//! Short-range shoreline queries on the physical grid, independent of visual LOD.
use crate::{Boundary, Geo, Tile};
use glam::DVec3;

impl Boundary {
    /// Positive on the wet side, negative on the dry side. This describes the
    /// elevation contour, not clearance from piers or other obstacles.
    pub fn signed_shore_m(self) -> Option<f64> {
        self.nearest_shore_m.map(|d| if self.wet { d } else { -d })
    }
}

/// Marching-squares segments at a fixed level in the source tile's datum.
/// Keep one alongside each immutable physical tile. Rebuild after corrections
/// and drop when evicting the tile. Tiles with no contour retain constant storage.
#[derive(Debug)]
pub struct Shoreline {
    level: f64,
    spacing: [f64; 2],
    min: DVec3,
    max: DVec3,
    segments: Vec<[DVec3; 2]>,
}

impl Shoreline {
    /// Build once on a decoded tile. Skip cells with any unknown corner.
    pub fn new(tile: &Tile, level: f64) -> Self {
        let first = tile.node(0, 0, 0.);
        let mut out = Self {
            level,
            spacing: [
                first.distance(tile.node(1, 0, 0.)),
                first.distance(tile.node(0, 1, 0.)),
            ],
            min: DVec3::INFINITY,
            max: DVec3::NEG_INFINITY,
            segments: Vec::new(),
        };
        let stride = tile.cells + 1;
        for y in 0..tile.cells {
            for x in 0..tile.cells {
                let i = y * stride + x;
                let h = &tile.heights;
                let [Some(a), Some(b), Some(c), Some(d)] =
                    [h[i], h[i + 1], h[i + stride + 1], h[i + stride]]
                else {
                    continue;
                };
                let z = [a, b, c, d].map(|v| v as f64 - level);
                if z.iter().all(|v| *v < 0.) || z.iter().all(|v| *v >= 0.) {
                    continue;
                }

                // Clockwise from NW. Interpolate through the antimeridian in ECEF.
                let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
                let mut cuts = [DVec3::ZERO; 4];
                let mut n = 0;
                for j in 0..4 {
                    let k = (j + 1) % 4;
                    if (z[j] < 0.) != (z[k] < 0.) {
                        let node = |(u, v)| tile.node(u, v, 0.).ecef();
                        let q = node(corners[j]).lerp(node(corners[k]), z[j] / (z[j] - z[k]));
                        out.min = out.min.min(q);
                        out.max = out.max.max(q);
                        cuts[n] = q;
                        n += 1;
                    }
                }
                let [a, b, c, d] = cuts;
                if n == 2 {
                    out.segments.push([a, b]);
                } else if n == 4 {
                    // Asymptotic decider for a bilinear saddle. At exactly
                    // zero the level set consists of two intersecting lines.
                    let det = z[0] * z[2] - z[1] * z[3];
                    out.segments.extend(if det > 0. {
                        [[a, b], [c, d]]
                    } else if det < 0. {
                        [[a, d], [b, c]]
                    } else {
                        [[a, c], [b, d]]
                    });
                }
            }
        }
        out
    }

    pub fn resident_bytes(&self) -> usize {
        size_of::<Self>() + self.segments.capacity() * size_of::<[DVec3; 2]>()
    }

    fn nearest_squared(&self, p: DVec3, mut best: f64) -> f64 {
        if self.segments.is_empty() || p.distance_squared(p.clamp(self.min, self.max)) >= best {
            return best;
        }
        for &[a, b] in &self.segments {
            let v = b - a;
            let len2 = v.length_squared();
            let t = if len2 == 0. {
                0.
            } else {
                ((p - a).dot(v) / len2).clamp(0., 1.)
            };
            best = best.min(p.distance_squared(a + t * v));
        }
        best
    }

    /// Pair each resident tile with its own cache. Nearest is the short-range
    /// ECEF chord distance to a *known* contour among the supplied tiles.
    /// Missing neighbors or holes can hide a closer shore. Slopes require
    /// samples one grid step in each direction. Depth uses the original
    /// bilinear elevations even at a different level (which retraces contours).
    pub fn boundary<'a>(
        tiles: impl Iterator<Item = (&'a Tile, &'a Self)> + Clone,
        p: Geo,
        level: f64,
        datum: &str,
    ) -> Option<Boundary> {
        if !level.is_finite() {
            return None;
        }
        let tiles = tiles.filter(|(t, _)| t.datum == datum);
        let sample = |q| {
            tiles
                .clone()
                .find_map(|(t, s)| Some((t.sample(q)?, s.spacing)))
        };
        let (elevation, [dx, dy]) = sample(p)?;
        let slope_enu = (|| {
            if dx < 1e-6 || dy < 1e-6 {
                return None;
            }
            let z = |e, n| Some(sample(p.offset(e, n, 0.))?.0);
            Some([
                (z(dx, 0.)? - z(-dx, 0.)?) / (2. * dx),
                (z(0., dy)? - z(0., -dy)?) / (2. * dy),
            ])
        })();
        let q = Geo { h: 0., ..p }.ecef();
        let best = tiles.fold(f64::INFINITY, |best, (t, s)| {
            if s.level == level {
                s.nearest_squared(q, best)
            } else {
                Self::new(t, level).nearest_squared(q, best)
            }
        });
        Some(Boundary {
            elevation,
            wet: elevation < level,
            depth: (level - elevation).max(0.),
            slope_enu,
            nearest_shore_m: best.is_finite().then(|| best.sqrt()),
            spacing_m: [dx, dy],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bounds;

    fn plane(west: f64, h: f32) -> Tile {
        let center = Geo::new(0., west + 0.001, 0.);
        Tile {
            center,
            bounds: Bounds {
                west,
                east: Geo::new(0., west + 0.002, 0.).lon,
                north: 0.001,
                south: -0.001,
            },
            cells: 2,
            heights: (0..9).map(|i| Some(h + (i % 3) as f32)).collect(),
            datum: "MSL".into(),
            source: "fixture".into(),
            features: vec![],
        }
    }

    #[test]
    fn seam_slope_contour_and_variable_level() {
        for west in [0., 179.998] {
            let a = plane(west, -2.5);
            let b = plane(a.bounds.east, -0.5);
            let sa = Shoreline::new(&a, 0.);
            let sb = Shoreline::new(&b, 0.);
            let tiles = [(&a, &sa), (&b, &sb)].into_iter();
            let p = Geo::new(0., b.bounds.west, 100.);
            let q = Shoreline::boundary(tiles.clone(), p, 0., "MSL").unwrap();
            assert_eq!(q.depth, 0.5);
            let slope = q.slope_enu.unwrap();
            assert!((slope[0] - 1. / q.spacing_m[0]).abs() < 1e-8 && slope[1].abs() < 1e-8);
            assert!((q.signed_shore_m().unwrap() - 55.6597).abs() < 0.001);
            let low = Shoreline::boundary(tiles.clone(), p, -1., "MSL").unwrap();
            assert!((low.signed_shore_m().unwrap() + 55.6597).abs() < 0.001);
            let mid = Geo::new(0.0005, a.bounds.east - 0.0002, 0.);
            let q = Shoreline::boundary(tiles.clone(), mid, 0., "MSL").unwrap();
            assert!((q.signed_shore_m().unwrap() - 77.9236).abs() < 0.001);
            assert!(Shoreline::boundary(tiles.clone(), p, 0., "LAT").is_none());
            let alone = Shoreline::boundary(tiles.take(1), p, 0., "MSL").unwrap();
            assert!(alone.slope_enu.is_none() && alone.nearest_shore_m.is_none());
        }
    }

    #[test]
    fn saddle_and_missing_data() {
        let mut t = plane(0., 0.);
        t.cells = 1;
        t.heights = vec![Some(-1.), Some(1.), Some(1.), Some(-1.)];
        let center = t.center.ecef();
        for scale in [1., 2., 0.5] {
            t.heights[0] = Some(-scale);
            let cache = Shoreline::new(&t, 0.);
            assert_eq!(cache.segments.len(), 2);
            let d = cache.nearest_squared(center, f64::INFINITY).sqrt();
            if scale == 1. {
                assert!(d < 0.01)
            } else {
                assert!(d > 50.)
            }
        }
        t.heights[0] = None;
        let s = Shoreline::new(&t, 0.);
        assert!(s.segments.is_empty());
        assert!(Shoreline::boundary([(&t, &s)].into_iter(), t.center, 0., "MSL").is_none());
    }
}
