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
    fn load() -> Result<Self> {
        let mut d: Self = serde_json::from_slice(
            &fs::read("raw/dem.json").context("run uv run scripts/data.py")?,
        )?;
        d.data = fs::read("raw/dem.f32")?;
        ensure!(
            d.width * d.height * 4 == d.data.len() && d.datum == "MSL" && d.step > 0.,
            "invalid grid or unsupported datum"
        );
        Ok(d)
    }
    fn sample(&self, x: f64, y: f64) -> Option<f32> {
        let u = (x - self.west) / self.step;
        let v = (self.north - y) / self.step;
        if !(0.0..(self.width - 1) as f64).contains(&u)
            || !(0.0..(self.height - 1) as f64).contains(&v)
        {
            return None;
        }
        let i = u as usize + v as usize * self.width;
        let at =
            |k: usize| f32::from_le_bytes(self.data[k * 4..k * 4 + 4].try_into().unwrap()) as f64;
        let row = |k| at(k) * (1. - u.fract()) + at(k + 1) * u.fract();
        let h = row(i) * (1. - v.fract()) + row(i + self.width) * v.fract();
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
trait Profile {
    fn detail(&self, kind: Kind, anchor: Geo, height: f64) -> usize;
}
// Distance to water cells is a visibility proxy. Overestimate object size
// and keep terrain at every level so ridges never depend on this approximation.
struct Maritime {
    wet: Vec<Geo>,
}
impl Maritime {
    fn new(d: &Dem) -> Self {
        let mut wet = vec![];
        for i in -15795..-15775 {
            for j in 2125..2140 {
                for x in 0..4 {
                    for y in 0..4 {
                        let lon = (i as f64 + x as f64 / 4.) / 100.;
                        let lat = (j as f64 + y as f64 / 4.) / 100.;
                        if d.sample(lon, lat).is_some_and(|h| h < 0.) {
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
        let max_step = profile.detail(kind, path[0], height.unwrap_or(6.) as f64);
        let visuals = if matches!(
            kind,
            Kind::Building | Kind::Road | Kind::Bridge | Kind::Harbor
        ) {
            vec![Visual::ProceduralMesh]
        } else {
            vec![]
        };
        Ok(Some(Feature {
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
            max_step,
        }))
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

pub fn run(
    dir: &Path,
    terra: bool,
    center: Option<(f64, f64)>,
    radius: f64,
    n: usize,
) -> Result<()> {
    ensure!(
        [32, 64, 128, 256].contains(&n),
        "cells must be 32,64,128 or 256"
    );
    let d = Dem::load()?;
    let profile = Maritime::new(&d);
    fs::create_dir_all(dir)?;
    let mut sources: Vec<Source> = serde_json::from_slice(&fs::read("raw/sources.json")?)?;
    let mut rows: Vec<Raw> = serde_json::from_slice(&fs::read("raw/features.json")?)?;
    if terra {
        rows.retain(|r| r.kind == "pier" || r.kind == "coastline");
        let input =
            BufReader::new(fs::File::open("raw/city.jsonl").context("run gaia-import first")?);
        for line in input.lines() {
            rows.push(serde_json::from_str(&line?)?);
        }
        sources.push(serde_json::from_slice(&fs::read("raw/city-source.json")?)?);
        for name in ["NOTICE.txt", "set.json"] {
            fs::copy(format!("raw/{name}"), dir.join(name))?;
        }
    }
    let start = if let Some((lat, lon)) = center {
        Geo::new(lat, lon, 340.)
    } else {
        Geo::new(21.2822, -157.865, 340.)
    };
    ensure!(
        start.valid()
            && radius.is_finite()
            && radius > 0.
            && d.sample(start.lon, start.lat).is_some(),
        "center must be within acquired Honolulu coverage and radius positive"
    );
    let mut bins = BTreeMap::new();
    for x in -15795..-15775 {
        for y in 2125..2140 {
            let lon = (x as f64 + 0.5) / 100.;
            let lat = (y as f64 + 0.5) / 100.;
            let c = Geo::new(lat, lon, 0.);
            if center.is_some() && c.distance(start) > radius * 1000. + 800. {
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
        if x > -157.75 || y > 21.4 {
            continue;
        }
        let Some(t) = bins.get_mut(&(
            ((x * 100.).floor() as i32).min(-15776),
            ((y * 100.).floor() as i32).min(2139),
        )) else {
            continue;
        };
        let source = if row.id.starts_with("overture:") {
            "terrabake"
        } else {
            "features"
        };
        if let Some(feature) = row.feature(&d, &profile, source)? {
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
        tiles,
        start,
        sources,
        profile: "maritime".into(),
    };
    fs::write(dir.join("index.tmp"), serde_json::to_vec(&world)?)?;
    fs::rename(dir.join("index.tmp"), dir.join("index.json"))?;
    Ok(())
}
