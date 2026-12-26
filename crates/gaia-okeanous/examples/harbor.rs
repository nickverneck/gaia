use gaia_core::{Geo, Tile, World};
use okeanous::{
    DVec2, Environment,
    coastal::{Edge, Grid},
};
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
    let initial = field.volume();
    let steps = field.advance(1.).map_err(|e| format!("{e:?}"))?;
    println!(
        "Honolulu harbor 400 cells, {} wet, {steps} solver steps, initial volume {initial:.3} m³, change {:.6} m³",
        field.columns().iter().filter(|c| c.depth > 0.).count(),
        field.volume() - initial
    );
    Ok(())
}
