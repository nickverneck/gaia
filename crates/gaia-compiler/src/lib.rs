//! Native regional compiler. Read staged, north-up WGS84 / MSL samples
//! and feature paths, then publish one world manifest and independent tiles.
mod visibility;
pub use visibility::{Conventional, Visibility};

use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::GzEncoder};
use gaia_core::*;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
};

#[derive(Deserialize)]
struct Dem {
    west: f64,
    north: f64,
    step: f64,
    width: usize,
    height: usize,
    datum: String,
    #[serde(skip)]
    data: Vec<u8>,
}
impl Dem {
    fn load(raw: &Path) -> Result<Self> {
        let mut d: Self = serde_json::from_slice(
            &fs::read(raw.join("dem.json")).context("run uv run scripts/data.py")?,
        )?;
        d.data = fs::read(raw.join("dem.f32"))?;
        ensure!(
            d.width >= 2
                && d.height >= 2
                && d.width.checked_mul(d.height).and_then(|n| n.checked_mul(4))
                    == Some(d.data.len())
                && d.datum == "MSL"
                && d.step > 0.,
            "invalid grid or unsupported datum"
        );
        Ok(d)
    }
    fn sample(&self, x: f64, y: f64) -> Option<f32> {
        let u = (x - self.west) / self.step;
        let v = (self.north - y) / self.step;
        if !(0.0..=(self.width - 1) as f64).contains(&u)
            || !(0.0..=(self.height - 1) as f64).contains(&v)
        {
            return None;
        }
        let x0 = (u as usize).min(self.width - 2);
        let y0 = (v as usize).min(self.height - 2);
        let i = x0 + y0 * self.width;
        let at =
            |k: usize| f32::from_le_bytes(self.data[k * 4..k * 4 + 4].try_into().unwrap()) as f64;
        // A missing neighbor with exactly zero weight has no influence.
        let mix = |a: f64, b: f64, t: f64| {
            if t == 0. {
                a
            } else if t == 1. {
                b
            } else {
                a * (1. - t) + b * t
            }
        };
        let row = |k| mix(at(k), at(k + 1), u - x0 as f64);
        let h = mix(row(i), row(i + self.width), v - y0 as f64);
        h.is_finite().then_some(h as f32)
    }
}
#[derive(Deserialize)]
struct Raw {
    id: String,
    kind: String,
    name: String,
    points: Vec<[f64; 2]>,
    height: f32,
    #[serde(default)]
    height_source: u8,
    #[serde(default)]
    holes: Vec<Vec<[f64; 2]>>,
    #[serde(default)]
    offset_dm: Vec<i32>,
    #[serde(default)]
    levels: String,
}
/// Only visual selection is profile-specific. Heights and identities are immutable.
pub trait Profile {
    fn name(&self) -> &str;
    /// Largest rendering step at which to show a feature (1, 2, or 4).
    fn detail(&self, kind: Kind, anchor: Geo, height: f64) -> usize;
    /// Profiles may use the full footprint and grade for visibility estimates.
    fn feature_detail(&self, feature: &Feature) -> usize {
        feature.path.first().map_or(4, |&p| {
            self.detail(feature.kind, p, feature.height.unwrap_or(6.) as f64)
        })
    }
}
// Distance to water cells is a visibility proxy. Overestimate object size
// and keep terrain at every level so ridges never depend on this approximation.
pub struct Maritime {
    wet: Vec<Geo>,
}
impl Maritime {
    pub fn new(d: &StagedRegion) -> Self {
        let mut wet = vec![];
        for i in d.west..d.east {
            for j in d.south..d.north {
                for x in 0..4 {
                    for y in 0..4 {
                        let lon = (i as f64 + x as f64 / 4.) / 100.;
                        let lat = (j as f64 + y as f64 / 4.) / 100.;
                        if d.dem.sample(lon, lat).is_some_and(|h| h < 0.) {
                            wet.push(Geo::new(lat, lon, 3.));
                        }
                    }
                }
            }
        }
        Self { wet }
    }
}
impl Profile for Maritime {
    fn name(&self) -> &str {
        "maritime"
    }
    fn detail(&self, kind: Kind, p: Geo, h: f64) -> usize {
        if matches!(
            kind,
            Kind::Harbor | Kind::Bridge | Kind::Water | Kind::Landmark
        ) || h >= 35.
        {
            return 4;
        }
        let dist = self
            .wet
            .iter()
            .map(|q| ((p.lat - q.lat) * 111000.).powi(2) + ((p.lon - q.lon) * 103000.).powi(2))
            .fold(f64::INFINITY, f64::min)
            .sqrt();
        let d = (dist - 210.).max(1.);
        let horizon = |h: f64| (12800000. * h.max(0.)).sqrt();
        if d > horizon(3.) + horizon(p.h + h) {
            return 1;
        }
        let pixels = 900. * h / d;
        if d < 600. || pixels >= 10. {
            4
        } else if d < 2000. || pixels >= 4. {
            2
        } else {
            1
        }
    }
}
impl Raw {
    fn feature(mut self, d: &Dem, profile: &impl Profile, source: &str) -> Result<Option<Feature>> {
        let kind = match self.kind.as_str() {
            "building" => Kind::Building,
            "road" => Kind::Road,
            "bridge" => Kind::Bridge,
            "pier" => Kind::Harbor,
            "water" | "coastline" => Kind::Water,
            "vegetation" => Kind::Vegetation,
            "landmark" => Kind::Landmark,
            _ => Kind::Other,
        };
        if kind == Kind::Building && self.points.first() == self.points.last() {
            self.points.pop();
        }
        if self.points.is_empty() || (kind == Kind::Building && self.points.len() < 3) {
            return Ok(None);
        }
        let mut holes = vec![];
        for mut ring in self.holes {
            if ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() >= 3 {
                holes.push(self.points.len());
                self.points.extend(ring);
            }
        }
        ensure!(
            self.offset_dm.is_empty() || self.offset_dm.len() == self.points.len(),
            "invalid grade"
        );
        let path: Option<Vec<_>> = self
            .points
            .iter()
            .map(|&[x, y]| d.sample(x, y).map(|z| Geo::new(y, x, z as f64)))
            .collect();
        let Some(path) = path else { return Ok(None) };
        let roof = if kind == Kind::Building {
            earcutr::earcut(self.points.as_flattened(), &holes, 2)?
                .into_iter()
                .map(|i| i as u32)
                .collect()
        } else {
            vec![]
        };
        let height = if self.height > 0. {
            Some(self.height)
        } else {
            self.levels
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.)
                .map(|v| v * 3.)
        };
        let height_source = match self.height_source {
            1 => "mapped",
            2 => "floors",
            3 => "class",
            4 => "fallback",
            _ if self.height > 0. => "mapped",
            _ if height.is_some() => "floors",
            _ => "unknown",
        }
        .into();
        let visuals = if matches!(
            kind,
            Kind::Building | Kind::Road | Kind::Bridge | Kind::Harbor
        ) {
            vec![Visual::ProceduralMesh]
        } else {
            vec![]
        };
        let mut feature = Feature {
            id: self.id,
            name: if kind == Kind::Other {
                self.kind
            } else {
                self.name
            },
            holes,
            offset_dm: self.offset_dm,
            kind,
            path,
            source: source.into(),
            height,
            height_source,
            roof,
            visuals,
            max_step: 4,
        };
        feature.max_step = profile.feature_detail(&feature);
        Ok(Some(feature))
    }
}

fn publish(dir: &Path, id: String, tile: &Tile) -> Result<Entry> {
    let mut encoder = GzEncoder::new(vec![], Compression::fast());
    encoder.write_all(&serde_json::to_vec(tile)?)?;
    let data = encoder.finish()?;
    let file = dir.join(format!("{id}.json.gz"));
    if fs::read(&file).ok().as_ref() != Some(&data) {
        let tmp = file.with_extension("part");
        fs::write(&tmp, &data)?;
        fs::rename(tmp, file)?;
    }
    let mut top = tile.heights.iter().flatten().copied().fold(0., f32::max) as f64;
    let mut radius = 800f64.hypot(
        tile.heights
            .iter()
            .flatten()
            .map(|h| h.abs() as f64)
            .fold(0., f64::max),
    );
    let origin = tile.center.ecef();
    for f in &tile.features {
        let height = f.height.unwrap_or(6.) as f64;
        for &p in &f.path {
            top = top.max(p.h + height);
            radius = radius.max(p.ecef().distance(origin) + height + 10.);
        }
    }
    Ok(Entry {
        id,
        center: tile.center,
        bounds: tile.bounds,
        error: 300. / tile.cells as f64,
        bytes: data.len(),
        top,
        radius,
    })
}

/// The first and last sample centers must enclose complete 0.01 degree cells.
pub struct StagedRegion {
    dem: Dem,
    raw: std::path::PathBuf,
    west: i32,
    east: i32,
    south: i32,
    north: i32,
}
pub enum Features {
    TerraBake,
    Osm,
}
pub struct Options {
    pub features: Features,
    pub start: Geo,
    pub radius_km: Option<f64>,
    pub cells: usize,
}
impl StagedRegion {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let raw = path.as_ref().to_owned();
        let dem = Dem::load(&raw)?;
        let west = (dem.west * 100.).ceil() as i32;
        let east = ((dem.west + dem.step * (dem.width - 1) as f64) * 100.).floor() as i32;
        let north = (dem.north * 100.).floor() as i32;
        let south = ((dem.north - dem.step * (dem.height - 1) as f64) * 100.).ceil() as i32;
        ensure!(
            west < east
                && south < north
                && west >= -18000
                && east <= 18000
                && south >= -9000
                && north <= 9000,
            "invalid or empty region"
        );
        Ok(Self {
            raw,
            dem,
            west,
            east,
            south,
            north,
        })
    }
    pub fn compile(&self, dir: &Path, profile: &impl Profile, options: Options) -> Result<()> {
        let raw = &self.raw;
        let n = options.cells;
        let start = options.start;
        let d = &self.dem;
        let terra = matches!(options.features, Features::TerraBake);
        ensure!(
            [32, 64, 128, 256].contains(&n),
            "cells must be 32,64,128 or 256"
        );

        fs::create_dir_all(dir)?;
        let mut sources: Vec<Source> =
            serde_json::from_slice(&fs::read(raw.join("sources.json"))?)?;
        let mut rows: Vec<Raw> = serde_json::from_slice(&fs::read(raw.join("features.json"))?)?;
        if terra {
            rows.retain(|r| r.kind == "pier" || r.kind == "coastline");
            let input = BufReader::new(
                fs::File::open(raw.join("city.jsonl")).context("run gaia-import first")?,
            );
            for line in input.lines() {
                rows.push(serde_json::from_str(&line?)?);
            }
            sources.push(serde_json::from_slice(&fs::read(
                raw.join("city-source.json"),
            )?)?);
            for name in ["NOTICE.txt", "set.json"] {
                fs::copy(raw.join(name), dir.join(name))?;
            }
        }
        ensure!(
            start.valid()
                && options.radius_km.is_none_or(|r| r.is_finite() && r > 0.)
                && (self.west as f64..=self.east as f64).contains(&(start.lon * 100.))
                && (self.south as f64..=self.north as f64).contains(&(start.lat * 100.))
                && d.sample(start.lon, start.lat).is_some(),
            "center must be within the staged region and radius positive"
        );
        let mut bins = BTreeMap::new();
        for x in self.west..self.east {
            for y in self.south..self.north {
                let lon = (x as f64 + 0.5) / 100.;
                let lat = (y as f64 + 0.5) / 100.;
                let c = Geo::new(lat, lon, 0.);
                if options
                    .radius_km
                    .is_some_and(|r| c.distance(start) > r * 1000. + 800.)
                {
                    continue;
                }
                let bounds = Bounds {
                    west: x as f64 / 100.,
                    south: y as f64 / 100.,
                    east: (x + 1) as f64 / 100.,
                    north: (y + 1) as f64 / 100.,
                };
                let mut heights = Vec::with_capacity((n + 1).pow(2));
                for j in 0..=n {
                    for i in 0..=n {
                        heights.push(d.sample(
                            (x as f64 + i as f64 / n as f64) / 100.,
                            (y as f64 + 1. - j as f64 / n as f64) / 100.,
                        ));
                    }
                }
                bins.insert(
                    (x, y),
                    Tile {
                        center: c,
                        bounds,
                        cells: n,
                        heights,
                        datum: d.datum.clone(),
                        source: "dem".into(),
                        features: vec![],
                    },
                );
            }
        }
        let mut count = 0;
        for row in rows {
            let Some(&[x, y]) = row.points.first() else {
                continue;
            };
            if x * 100. > self.east as f64 || y * 100. > self.north as f64 {
                continue;
            }
            let Some(t) = bins.get_mut(&(
                ((x * 100.).floor() as i32).min(self.east - 1),
                ((y * 100.).floor() as i32).min(self.north - 1),
            )) else {
                continue;
            };
            let source = if row.id.starts_with("overture:") {
                "terrabake"
            } else {
                "features"
            };
            if let Some(feature) = row.feature(d, profile, source)? {
                t.features.push(feature);
                count += 1;
            }
        }
        // A missing city payload still has full-resolution collision and common edges.
        let fallback = dir.join("fallback");
        fs::create_dir_all(&fallback)?;
        let tiles = bins
            .into_iter()
            .map(|((x, y), mut tile)| {
                let id = format!("d100_{x}_{y}");
                let features = std::mem::take(&mut tile.features);
                publish(&fallback, id.clone(), &tile)?;
                tile.features = features;
                publish(dir, id, &tile)
            })
            .collect::<Result<Vec<_>>>()?;
        println!(
            "{} tiles, {count} parts, {} compressed bytes",
            tiles.len(),
            tiles.iter().map(|t| t.bytes).sum::<usize>()
        );
        let world = World {
            parents: vec![],
            tiles,
            start,
            sources,
            profile: profile.name().into(),
        };
        fs::write(dir.join("index.tmp"), serde_json::to_vec(&world)?)?;
        fs::rename(dir.join("index.tmp"), dir.join("index.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raster_edges_and_missing_data() {
        let d = Dem {
            width: 2,
            height: 2,
            west: 0.,
            north: 1.,
            step: 1.,
            datum: "MSL".into(),
            data: [1f32, 2., f32::NAN, 4.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        };
        assert_eq!(d.sample(1., 0.), Some(4.));
        assert_eq!(d.sample(0., 1.), Some(1.));
        assert_eq!(d.sample(1., 0.5), Some(3.));
        assert_eq!(d.sample(0.5, 0.5), None);
        assert_eq!(d.sample(-0.1, 1.), None);
    }
    #[test]
    fn maritime_preserves_coastal_and_tall_assets() {
        let p = Geo::new(21.3, -157.86, 0.);
        let profile = Maritime { wet: vec![p] };
        let inland = p.offset(8000., 0., 50.);
        assert_eq!(profile.detail(Kind::Building, p, 3.), 4);
        assert_eq!(profile.detail(Kind::Building, inland, 3.), 1);
        assert_eq!(profile.detail(Kind::Building, inland, 60.), 4);
        assert_eq!(profile.detail(Kind::Bridge, inland, 3.), 4);
    }
    #[test]
    fn courtyard_excludes_roof_triangles() {
        let d = Dem {
            width: 2,
            height: 2,
            west: 0.,
            north: 1.,
            step: 1.,
            datum: "MSL".into(),
            data: vec![0; 16],
        };
        let raw:Raw=serde_json::from_str(r#"{"id":"fixture:1","kind":"building","height":4,"name":"","points":[[0,0],[1,0],[1,1],[0,1],[0,0]],"holes":[[[0.25,0.25],[0.75,0.25],[0.75,0.75],[0.25,0.75]]]}"#).unwrap();
        let f = raw
            .feature(&d, &Maritime { wet: vec![] }, "fixture")
            .unwrap()
            .unwrap();
        let area: f64 = f
            .roof
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| f.path[i as usize]);
                ((a.lon - c.lon) * (b.lat - c.lat) - (b.lon - c.lon) * (a.lat - c.lat)).abs() / 2.
            })
            .sum();
        assert_eq!(area, 0.75);
    }
}
