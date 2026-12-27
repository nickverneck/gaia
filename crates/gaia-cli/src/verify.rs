use anyhow::{Context, Result, ensure};
use gaia_core::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Instant,
};

fn bytes(dir: &Path, e: &Entry) -> Result<Vec<u8>> {
    let b = fs::read(dir.join(format!("{}.json.gz", e.id)))?;
    ensure!(b.len() == e.bytes, "length mismatch {}", e.id);
    Ok(b)
}
pub fn load(dir: &Path, e: &Entry) -> Result<Tile> {
    Tile::decode(&bytes(dir, e)?).map_err(anyhow::Error::msg)
}

pub fn validate(dir: &Path, w: &World) -> Result<()> {
    let mut ids = BTreeSet::new();
    let mut features = BTreeSet::new();
    let mut histogram = BTreeMap::new();
    let mut edges = BTreeMap::new();
    let mut pairs = 0;
    let sources: BTreeSet<_> = w.sources.iter().map(|s| s.id.as_str()).collect();
    ensure!(!w.tiles.is_empty(), "empty package");
    for e in &w.tiles {
        ensure!(ids.insert(&e.id), "duplicate tile");
        let t = load(dir, e)?;
        ensure!(
            t.center == e.center
                && t.bounds == e.bounds
                && t.datum == "MSL"
                && sources.contains(t.source.as_str())
        );
        let file = dir.join("fallback").join(format!("{}.json.gz", e.id));
        let backup = Tile::decode(&fs::read(file)?).map_err(anyhow::Error::msg)?;
        ensure!(
            backup.features.is_empty()
                && backup.center == t.center
                && backup.heights == t.heights
                && backup.bounds == t.bounds
                && backup.datum == t.datum
                && backup.source == t.source,
            "fallback differs from primary terrain {}",
            e.id
        );
        for f in &t.features {
            features.insert(f.id.clone());
            ensure!(
                f.path.first().is_some_and(|p| e.bounds.uv(*p).is_some()),
                "owner mismatch {}",
                f.id
            );
            ensure!(
                f.path
                    .iter()
                    .all(|p| p.ecef().distance(e.center.ecef()) <= e.radius),
                "culling bound excludes {}",
                f.id
            );
            ensure!(!f.id.is_empty() && sources.contains(f.source.as_str()));
            *histogram.entry(f.kind).or_insert(0usize) += 1;
        }
        let b = t.bounds;
        let n = t.cells;
        let at = |x, y| t.heights[x + y * (n + 1)];
        for (a, b, vertical, edge) in [
            (
                b.west,
                b.south,
                true,
                (0..=n).map(|j| at(0, j)).collect::<Vec<_>>(),
            ),
            (b.east, b.south, true, (0..=n).map(|j| at(n, j)).collect()),
            (b.west, b.south, false, (0..=n).map(|i| at(i, n)).collect()),
            (b.west, b.north, false, (0..=n).map(|i| at(i, 0)).collect()),
        ] {
            if let Some(previous) = edges.insert((a.to_bits(), b.to_bits(), vertical), edge.clone())
            {
                ensure!(edge == previous, "seam at {}", e.id);
                pairs += 1;
            }
        }
        for (lat, lon, min, max) in [
            (21.25967593, -157.81171296, 205., 240.),
            (21.306, -157.870, -22., -5.),
            (21.296, -157.871, -22., -5.),
        ] {
            let p = Geo::new(lat, lon, 0.);
            if t.bounds.uv(p).is_some() {
                let h = t.sample(p).context("missing landmark")?;
                println!("{lat},{lon} {h:.3} m MSL");
                ensure!((min..max).contains(&h), "unexpected elevation");
            }
        }
    }
    println!("{} distinct feature IDs", features.len());
    let h = Geo::new(21.3069, -157.8583, 0.);
    let s = Geo::new(37.7749, -122.4194, 0.);
    ensure!((h.distance(s) - 3857000.7810431216).abs() < 1e-5);
    println!("{} tiles, {pairs} shared edges, {histogram:?}", ids.len());
    Ok(())
}
fn stats(label: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let p = |n: usize| times[(times.len() * n).div_ceil(100) - 1];
    println!(
        "{label} ms/tile median {:.4} p95 {:.4} p99 {:.4} max {:.4}",
        p(50),
        p(95),
        p(99),
        p(100)
    );
}
pub fn bench(dir: &Path, w: &World) -> Result<()> {
    ensure!(!w.tiles.is_empty());
    let mut io = vec![];
    let mut decode = vec![];
    let mut mesh = [vec![], vec![], vec![]];
    let mut resident = 0;
    let mut encoded = 0;
    let mut raw = 0;
    let mut gpu = [0; 3];
    let mut triangles = [0; 3];
    let mut draws = [0; 3];
    for e in &w.tiles {
        let now = Instant::now();
        let b = bytes(dir, e)?;
        io.push(now.elapsed().as_secs_f64() * 1000.);
        let now = Instant::now();
        let t = Tile::decode(&b).map_err(anyhow::Error::msg)?;
        decode.push(now.elapsed().as_secs_f64() * 1000.);
        resident += t.resident_bytes();
        encoded += b.len();
        raw += serde_json::to_vec(&t)?.len();
        for (i, level) in [1, 2, 4].into_iter().enumerate() {
            let now = Instant::now();
            let batches = t.meshes(level);
            mesh[i].push(now.elapsed().as_secs_f64() * 1000.);
            draws[i] += batches.len();
            for g in batches {
                gpu[i] += g.positions.len() * 24 + g.indices.len() * 4;
                triangles[i] += g.indices.len() / 3;
            }
        }
    }
    println!(
        "{} tiles, gzip {encoded}, JSON {raw}, decoded allocations {resident} bytes summed",
        w.tiles.len()
    );
    stats("file", io);
    stats("decode", decode);
    for (i, samples) in mesh.into_iter().enumerate() {
        stats(&format!("mesh step {}", 1 << i), samples);
        println!(
            "all tiles {} triangles, {} batches, {} vertex/index bytes",
            triangles[i], draws[i], gpu[i]
        );
    }
    Ok(())
}
