use gaia_core::{Boundary, Geo, Shoreline, Tile, World};
use okeanous::{
    DVec2, Environment,
    coastal::{Edge, Grid},
};
use std::{hint::black_box, time::Instant};
fn main() -> Result<(), String> {
    let read = |path: &str| std::fs::read(path).map_err(|e| e.to_string());
    let w = World::decode(&read("assets/world/index.json")?)?;
    let p = Geo::new(21.306, -157.870, 0.);
    let mut tiles = vec![];
    for e in &w.tiles {
        if p.distance(e.center) < e.radius + 300. {
            tiles.push(Tile::decode(&read(&format!(
                "assets/world/{}.json.gz",
                e.id
            ))?)?);
        }
    }
    let grid = Grid {
        size: [20, 20],
        spacing: 20.,
        origin: DVec2::splat(-200.),
        edges: [Edge::Wall; 2],
    };
    let mut field = gaia_okeanous::coastal(&tiles, p, "MSL", grid, Environment::default())
        .map_err(|e| format!("{e:?}"))?;
    if std::env::args().any(|arg| arg == "--benchmark") {
        benchmark(&tiles, p, &field);
    }
    let initial = field.volume();
    let steps = field.advance(1.).map_err(|e| format!("{e:?}"))?;
    println!(
        "Honolulu harbor 400 cells, {} wet, {steps} solver steps, initial volume {initial:.3} m³, change {:.6} m³",
        field.columns().iter().filter(|c| c.depth > 0.).count(),
        field.volume() - initial
    );
    Ok(())
}

/// Time the queries alone at the exact solver cell centers, excluding grid setup.
fn benchmark(tiles: &[Tile], origin: Geo, field: &okeanous::coastal::Coastal) {
    let grid = field.grid();
    let points: Vec<_> = (0..field.columns().len())
        .map(|k| {
            let xz = grid.center(k % grid.size[0], k / grid.size[0]);
            origin.offset(xz.x, -xz.y, 0.)
        })
        .collect();

    let start = Instant::now();
    let cache: Vec<_> = tiles.iter().map(|t| Shoreline::new(t, 0.)).collect();
    let build = start.elapsed();
    println!(
        "{} MSL contour caches, {} bytes, built in {build:?}",
        cache.len(),
        cache.iter().map(Shoreline::resident_bytes).sum::<usize>()
    );
    let baseline = |p| tiles.iter().find_map(|t| t.boundary(p, 0., "MSL")).unwrap();
    let indexed = |p| Shoreline::boundary(tiles.iter().zip(&cache), p, 0., "MSL").unwrap();

    let mut recovered = 0;
    for (&p, col) in points.iter().zip(field.columns()) {
        let b = baseline(p);
        let q = indexed(p);
        assert_eq!((q.depth, q.elevation, q.wet), (b.depth, b.elevation, b.wet));
        assert_eq!((q.depth, q.elevation), (col.depth, col.bed));
        assert!(q.signed_shore_m().is_some() && q.slope_enu.is_some());
        recovered += usize::from(b.slope_enu.is_none());
    }
    let measure = |query: &dyn Fn(Geo) -> Boundary| {
        let mut times = [0.; 21];
        for us in &mut times {
            let start = Instant::now();
            for &p in &points {
                black_box(query(black_box(p)));
            }
            *us = start.elapsed().as_secs_f64() * 1e6 / points.len() as f64;
        }
        times.sort_by(f64::total_cmp);
        times[10]
    };
    println!(
        "{} cells, identical depth and bed, {recovered} additional slopes. Median of 21 sweeps in µs/query, tile scan {:.3}, cached contours {:.3}",
        points.len(),
        measure(&baseline),
        measure(&indexed)
    );
}
