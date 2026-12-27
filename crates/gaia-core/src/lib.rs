//! Engine-independent geographic package, queries and local geometry.
mod geo;
mod index;
mod mesh;
mod shore;
pub use geo::*;
pub use index::SpatialIndex;
pub use mesh::{Geometry, MeshOptions};
use serde::{Deserialize, Serialize};
pub use shore::Shoreline;
use std::io::Read;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub version: String,
    pub acquired: String,
    pub license: String,
    pub attribution: String,
    pub restrictions: String,
    pub coverage: String,
    pub resolution: String,
    pub crs: String,
    pub datum: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bc1: bool,
    #[serde(default)]
    pub horizontal_accuracy_m: Option<f64>,
    #[serde(default)]
    pub vertical_accuracy_m: Option<f64>,
}
/// Providers choose their own executor and cache. A local future need not be Send on WASM.
pub trait GeographicProvider {
    type Output;
    type Error;
    fn source(&self) -> &Source;
    fn layers(&self) -> &[Kind];
    fn acquire(&self, bounds: Bounds) -> impl Future<Output = Result<Self::Output, Self::Error>>;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct World {
    /// Optional groups of up to four leaf indices with a coarse visual preview.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<Vec<usize>>,
    pub tiles: Vec<Entry>,
    pub start: Geo,
    pub sources: Vec<Source>,
    pub profile: String,
}
impl World {
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let w: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut covered = vec![false; w.tiles.len()];
        if w.parents.iter().any(|g| {
            g.is_empty()
                || g.len() > 4
                || g.iter()
                    .any(|&i| i >= covered.len() || std::mem::replace(&mut covered[i], true))
        }) {
            return Err("invalid or duplicate preview membership".into());
        }
        if !w.start.valid()
            || w.tiles.iter().any(|e| {
                !e.center.valid()
                    || !e.bounds.valid()
                    || e.radius <= 0.
                    || e.error < 0.
                    || e.id.is_empty()
                    || !e
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
        {
            return Err("invalid world index".into());
        }
        Ok(w)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub center: Geo,
    pub radius: f64,
    pub error: f64,
    pub bytes: usize,
    pub top: f64,
    pub bounds: Bounds,
}
fn horizon(h: f64) -> f64 {
    (h.max(0.) * (12800000. + h.max(0.))).sqrt()
}
impl Entry {
    pub fn visible(&self, observer: Geo) -> bool {
        // Conservative tangent distance using an upper bound on WGS84 curvature radii.

        observer.ecef().distance(self.center.ecef())
            <= self.radius + horizon(observer.h) + horizon(self.top)
    }
    pub fn lod(&self, observer: Geo, previous: usize, pixels_per_radian: f64) -> usize {
        let s = self.error * pixels_per_radian
            / (observer.ecef().distance(self.center.ecef()) - self.radius).max(1.);
        if s > if previous == 1 { 3. } else { 4. } {
            1
        } else if s > if previous == 4 { 1.8 } else { 1.3 } {
            2
        } else {
            4
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Kind {
    Terrain,
    Building,
    Road,
    Bridge,
    Harbor,
    Vegetation,
    Landmark,
    Water,
    Other,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Visual {
    ProceduralMesh,
    TexturedMesh(String),
    Photogrammetry(String),
    GaussianSplat(String),
    NeuralRadianceField(String),
    Custom(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Feature {
    pub id: String,
    pub source: String,
    pub name: String,
    pub kind: Kind,
    /// Ground anchors. Ring closure is implicit for buildings.
    pub path: Vec<Geo>,
    pub height: Option<f32>,
    pub height_source: String,
    /// Interior ring start indices in path, for courtyards and water islands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<usize>,
    /// Source transport grade relative to local ground, in decimetres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offset_dm: Vec<i32>,
    pub roof: Vec<u32>,
    pub visuals: Vec<Visual>,
    pub max_step: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tile {
    pub center: Geo,
    pub bounds: Bounds,
    pub cells: usize,
    /// North-west first. Shared border nodes. None is never a depth of zero.
    pub heights: Vec<Option<f32>>,
    pub datum: String,
    pub source: String,
    pub features: Vec<Feature>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boundary {
    pub elevation: f64,
    pub depth: f64,
    pub wet: bool,
    pub slope_enu: Option<[f64; 2]>,
    pub nearest_shore_m: Option<f64>,
    pub spacing_m: [f64; 2],
}
impl Tile {
    pub const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut data = Vec::new();
        flate2::bufread::GzDecoder::new(bytes)
            .take(Self::MAX_JSON_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        Self::decode_json(data)
    }

    /// Use the same validation for a transport that already inflated the leaf.
    pub fn decode_json(data: Vec<u8>) -> Result<Self, String> {
        if data.len() > Self::MAX_JSON_BYTES {
            return Err("tile too large".into());
        }
        let mut t: Self = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if !(1..=1024).contains(&t.cells)
            || t.heights.len() != (t.cells + 1).pow(2)
            || !t.center.valid()
            || !t.bounds.valid()
            || t.heights.iter().flatten().any(|h| !h.is_finite())
            || t.features.iter().any(|f| {
                f.path.iter().any(|p| !p.valid())
                    || f.height.is_some_and(|h| !h.is_finite())
                    || (!f.offset_dm.is_empty() && f.offset_dm.len() != f.path.len())
                    || f.holes.iter().any(|&i| i == 0 || i >= f.path.len())
                    || f.holes.windows(2).any(|p| p[0] >= p[1])
                    || !f.roof.len().is_multiple_of(3)
                    || f.roof.iter().any(|i| *i as usize >= f.path.len())
            })
        {
            return Err("invalid tile".into());
        }
        // JSON arrays have no size hint. Drop the decode buffer before shrinking
        // their geometric spare capacity for long-lived, read-mostly leaves.
        drop(data);
        t.heights.shrink_to_fit();
        t.features.shrink_to_fit();
        for f in &mut t.features {
            f.path.shrink_to_fit();
            f.roof.shrink_to_fit();
            f.visuals.shrink_to_fit();
            f.holes.shrink_to_fit();
            f.offset_dm.shrink_to_fit();
        }
        Ok(t)
    }
    pub fn resident_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.heights.capacity() * std::mem::size_of::<Option<f32>>()
            + self.source.capacity()
            + self.datum.capacity()
            + self.features.capacity() * std::mem::size_of::<Feature>()
            + self
                .features
                .iter()
                .map(|f| {
                    f.id.capacity()
                        + f.source.capacity()
                        + f.name.capacity()
                        + f.height_source.capacity()
                        + f.path.capacity() * std::mem::size_of::<Geo>()
                        + f.roof.capacity() * 4
                        + f.holes.capacity() * std::mem::size_of::<usize>()
                        + f.offset_dm.capacity() * 4
                        + f.visuals.capacity() * std::mem::size_of::<Visual>()
                        + f.visuals
                            .iter()
                            .map(|v| match v {
                                Visual::ProceduralMesh => 0,
                                Visual::Custom(s)
                                | Visual::GaussianSplat(s)
                                | Visual::Photogrammetry(s)
                                | Visual::TexturedMesh(s)
                                | Visual::NeuralRadianceField(s) => s.capacity(),
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
    pub fn sample(&self, p: Geo) -> Option<f64> {
        let [u, v] = self.bounds.uv(p)?;
        let axis = |x: f64| {
            let a = x * self.cells as f64;
            let i = (a as usize).min(self.cells - 1);
            (i, a - i as f64)
        };
        let (x, dx) = axis(u);
        let (y, dy) = axis(v);
        let mut h = 0.;
        for (i, a) in [(x, 1. - dx), (x + 1, dx)] {
            for (j, b) in [(y, 1. - dy), (y + 1, dy)] {
                if a * b > 0. {
                    h += a * b * self.heights[j * (self.cells + 1) + i]? as f64;
                }
            }
        }
        Some(h)
    }
    /// Query against a level in the same datum. Shore distance is to the closest
    /// sampled wet/dry edge crossing in this tile only.
    pub fn boundary(&self, p: Geo, level: f64, datum: &str) -> Option<Boundary> {
        if datum != self.datum || !level.is_finite() {
            return None;
        }
        let elevation = self.sample(p)?;
        let dx = self.node(0, 0, 0.).distance(self.node(1, 0, 0.));
        let dy = self.node(0, 0, 0.).distance(self.node(0, 1, 0.));
        let slope_enu = (|| {
            Some([
                (self.sample(p.offset(dx, 0., 0.))? - self.sample(p.offset(-dx, 0., 0.))?)
                    / (2. * dx),
                (self.sample(p.offset(0., dy, 0.))? - self.sample(p.offset(0., -dy, 0.))?)
                    / (2. * dy),
            ])
        })();
        let mut best = f64::INFINITY;
        for y in 0..=self.cells {
            for x in 0..=self.cells {
                let i = y * (self.cells + 1) + x;
                let Some(a) = self.heights[i] else { continue };
                for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                    if nx > self.cells || ny > self.cells {
                        continue;
                    }
                    let Some(b) = self.heights[ny * (self.cells + 1) + nx] else {
                        continue;
                    };
                    if ((a as f64) < level) != ((b as f64) < level) {
                        let t = (level - a as f64) / (b as f64 - a as f64);
                        let q = self
                            .node(x, y, 0.)
                            .ecef()
                            .lerp(self.node(nx, ny, 0.).ecef(), t);
                        best = best.min(q.distance(Geo { h: 0., ..p }.ecef()));
                    }
                }
            }
        }
        Some(Boundary {
            elevation,
            wet: elevation < level,
            depth: (level - elevation).max(0.),
            slope_enu,
            nearest_shore_m: best.is_finite().then_some(best),
            spacing_m: [dx, dy],
        })
    }
    fn node(&self, x: usize, y: usize, h: f64) -> Geo {
        let b = self.bounds;
        Geo::new(
            b.north - (b.north - b.south) * y as f64 / self.cells as f64,
            b.west
                + if b.east > b.west {
                    b.east - b.west
                } else {
                    360. + b.east - b.west
                } * x as f64
                    / self.cells as f64,
            h,
        )
    }
}
