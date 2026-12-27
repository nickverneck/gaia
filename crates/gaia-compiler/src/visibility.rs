//! Conservative visual LOD estimates for small coastal regions. No geometry is removed.
use super::{Dem, Profile, StagedRegion};
use anyhow::{Result, ensure};
use gaia_core::{Feature, Geo, Kind};

/// Same terrain LOD policy as the viewer, with all vector features at every step.
pub struct Conventional;
impl Profile for Conventional {
    fn name(&self) -> &str {
        "conventional"
    }
    fn detail(&self, _: Kind, _: Geo, _: f64) -> usize {
        4
    }
}

// DEM blocks are ~55 m across at Honolulu. Wet candidates include every nonpositive
// sample and every gap. A one-sample halo covers bilinear interpolation support.
const BLOCK: usize = 16;
const HALO: f64 = 1. / BLOCK as f64;
const FOCAL_PX: f64 = 900.;

pub struct Visibility {
    name: String,
    eye: f64,
    west: f64,
    north: f64,
    degrees: f64,
    metres: f64,
    width: usize,
    floor: Vec<f32>,
    wet_rows: Vec<(usize, Vec<usize>)>,
}

impl Visibility {
    pub fn new(region: &StagedRegion, observer_height: f64) -> Result<Self> {
        Self::from_dem(&region.dem, observer_height)
    }

    fn from_dem(d: &Dem, eye: f64) -> Result<Self> {
        ensure!(eye.is_finite() && eye >= 0., "invalid observer height");
        let lat = d
            .north
            .abs()
            .max((d.north - d.height as f64 * d.step).abs());
        ensure!(
            lat <= 60. && d.width.max(d.height) as f64 * d.step <= 0.5,
            "visibility needs a regional DEM within ±60° latitude and 0.5° span, use conventional elsewhere"
        );
        let degrees = d.step * BLOCK as f64;
        // Use the smaller of the two regional scales on both axes. This intentionally
        // underestimates distance so that screen size and horizon tests err high.
        let metres = 110_000. * lat.to_radians().cos() * degrees;
        let width = d.width.div_ceil(BLOCK);
        let mut floor = vec![f32::INFINITY; width * d.height.div_ceil(BLOCK)];
        for (y, row) in d.data.chunks_exact(4 * d.width).enumerate() {
            for (x, block) in row.chunks(4 * BLOCK).enumerate() {
                let h = &mut floor[(y / BLOCK) * width + x];
                for &sample in block.as_chunks::<4>().0 {
                    let z = f32::from_le_bytes(sample);
                    *h = if z.is_finite() {
                        h.min(z)
                    } else {
                        f32::NEG_INFINITY
                    };
                }
            }
        }
        let wet_rows = floor
            .chunks_exact(width)
            .enumerate()
            .filter_map(|(y, row)| {
                let wet: Vec<_> = row
                    .iter()
                    .enumerate()
                    .filter_map(|(x, &z)| (z <= 0.).then_some(x))
                    .collect();
                (!wet.is_empty()).then_some((y, wet))
            })
            .collect();
        Ok(Self {
            name: format!("visibility ({eye} m MSL)"),
            eye,
            west: d.west,
            north: d.north,
            degrees,
            metres,
            width,
            floor,
            wet_rows,
        })
    }

    // Require terrain to clear an entire cross-section of the ray bundle plus a
    // margin. Interpolating MSL heights overestimates chord height, so curvature
    // cannot make this test more aggressive.
    fn blocked(&self, target: [f64; 2], extent: f64, top: f64, water: [f64; 2]) -> bool {
        for t in [0.5, 0.25, 0.75] {
            let z = (1. - t) * top + t * self.eye + 3.;
            // Add 20 m horizontal tolerance for the local projection and resampling.
            let r = (1. - t) * extent + t * (0.5 + HALO) + HALO + 20. / self.metres;
            let [x, y] = std::array::from_fn(|i| (1. - t) * target[i] + t * water[i]);
            if x < r
                || y < r
                || x + r >= self.width as f64
                || y + r >= (self.floor.len() / self.width) as f64
            {
                continue;
            }
            if ((y - r) as usize..=(y + r) as usize).all(|j| {
                self.floor[j * self.width + (x - r) as usize..=j * self.width + (x + r) as usize]
                    .iter()
                    .all(|&h| h as f64 > z)
            }) {
                return true;
            }
        }
        false
    }

    fn step(&self, kind: Kind, path: &[Geo], height: f64) -> usize {
        if !matches!(kind, Kind::Building | Kind::Road)
            || height >= 35.
            || self.wet_rows.is_empty()
            || path.is_empty()
        {
            return 4;
        }
        let (mut x0, mut y0, mut x1, mut y1, mut base) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for p in path {
            let x = (p.lon - self.west) / self.degrees;
            let y = (self.north - p.lat) / self.degrees;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            base = base.max(p.h);
        }
        let (x, y) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let extent = (x1 - x0).max(y1 - y0) * 0.5 + 4. / self.metres;
        // A large footprint may remain legible even if the vertical detail is small.
        if kind == Kind::Building && extent * self.metres >= 35. {
            return 4;
        }
        let top = base + height;
        let horizon = |z: f64| (z.max(0.) * (13_000_000. + z.max(0.))).sqrt();
        let visible_m = horizon(self.eye) + horizon(top);
        let detail = FOCAL_PX * height;
        let reach = |pixels: f64| visible_m.min((detail / pixels).max(450.)) / self.metres;
        let (middle, far) = (reach(5.), reach(12.));
        let pad = extent + 0.5 + HALO;
        let mut best = 1;
        for (j, row) in &self.wet_rows {
            let wy = *j as f64 + 0.5;
            let dy = ((wy - y).abs() - pad).max(0.);
            let limit = if best == 1 { middle } else { far };
            if dy > limit {
                continue;
            }
            let start = row.partition_point(|&i| (i as f64 + 0.5) < x - pad - limit);
            for &i in &row[start..] {
                let wx = i as f64 + 0.5;
                let limit = if best == 1 { middle } else { far };
                if wx > x + pad + limit {
                    break;
                }
                let dx = ((wx - x).abs() - pad).max(0.);
                let d2 = dx * dx + dy * dy;
                if d2 > limit * limit {
                    continue;
                }
                if d2 * self.metres * self.metres <= 450. * 450. {
                    return 4;
                }
                if self.blocked([x, y], extent, top, [wx, wy]) {
                    continue;
                }
                if d2 <= far * far {
                    return 4;
                }
                best = 2;
            }
        }
        best
    }
}

impl Profile for Visibility {
    fn name(&self) -> &str {
        &self.name
    }
    fn detail(&self, kind: Kind, anchor: Geo, height: f64) -> usize {
        self.step(kind, &[anchor], height)
    }
    fn feature_detail(&self, f: &Feature) -> usize {
        if f.offset_dm.iter().any(|&v| v != 0) {
            return 4;
        }
        self.step(f.kind, &f.path, f.height.unwrap_or(6.) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Roughly 1 km from the wet edge. A continuous north-south ridge may hide it.
    fn scene(ridge: f32, eye: f64) -> Visibility {
        let dem = Dem {
            west: 0.,
            north: 0.004,
            step: 0.00003,
            width: 400,
            height: 256,
            datum: "MSL".into(),
            data: (0..400 * 256)
                .flat_map(|i| {
                    match i % 400 {
                        0..=15 => -1f32,
                        96..=223 => ridge,
                        _ => 2.,
                    }
                    .to_le_bytes()
                })
                .collect(),
        };
        Visibility::from_dem(&dem, eye).unwrap()
    }

    #[test]
    fn occlusion_requires_a_full_barrier_and_respects_observer_height() {
        let p = Geo::new(0., 0.009, 2.);
        let grade = |ridge, eye| scene(ridge, eye).detail(Kind::Building, p, 10.);
        assert_eq!(grade(2., 5.), 2);
        assert_eq!(grade(40., 5.), 1);
        assert_eq!(grade(40., 200.), 2);
        assert_eq!(grade(f32::NAN, 5.), 4);
    }

    #[test]
    fn tall_wide_and_coastal_features_retain_their_detail() {
        let p = Geo::new(0., 0.009, 2.);
        let v = scene(40., 5.);
        assert_eq!(v.detail(Kind::Building, p, 40.), 4);
        assert_eq!(v.step(Kind::Building, &[p, Geo::new(0., 0.008, 2.)], 3.), 4);
        assert_eq!(v.detail(Kind::Building, Geo::new(0., 0.001, 2.), 3.), 4);
        assert_eq!(v.detail(Kind::Building, Geo::new(0., 0.009, 200.), 10.), 2);
        assert_eq!(v.detail(Kind::Landmark, p, 1.), 4);
        assert_eq!(v.detail(Kind::Bridge, p, 1.), 4);
        assert_eq!(v.step(Kind::Road, &[p, Geo::new(0., 0., 1.)], 1.), 4);
        assert_eq!(Conventional.detail(Kind::Building, p, 1.), 4);
    }
}
