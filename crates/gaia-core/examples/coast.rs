//! Check actual triangles, independent of the renderer, across a compiled region.
use gaia_core::{MeshOptions, Tile, World};
use std::{collections::HashSet, fs, path::PathBuf};
fn main() -> Result<(), String> {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "assets/world".into()),
    );
    let read = |file: &str| fs::read(dir.join(file)).map_err(|e| e.to_string());
    let index = World::decode(&read("index.json")?)?;
    let mut expected = 0;
    let mut kept = [0; 4];
    let mut triangles = [0; 4];
    for tile in &index.tiles {
        let t = Tile::decode(&read(&format!("fallback/{}.json.gz", tile.id))?)?;
        let n = t.cells;
        let mut crossings = vec![];
        for (i, h) in t.heights.iter().enumerate() {
            let Some(z) = h else { continue };
            for j in [i + 1, i + n + 1] {
                if j == i + 1 && i % (n + 1) == n {
                    continue;
                }
                if let Some(Some(other)) = t.heights.get(j)
                    && (*z < 0.) != (*other < 0.)
                {
                    crossings.push((i, j))
                }
            }
        }
        expected += crossings.len();
        for (test, (step, coastal)) in [(2, false), (2, true), (4, false), (4, true)]
            .into_iter()
            .enumerate()
        {
            let geometry = t.render_meshes(
                step,
                MeshOptions {
                    coastal,
                    drape: true,
                    ..Default::default()
                },
            );
            for g in geometry {
                triangles[test] += g.indices.len() / 3;
                if crossings.is_empty() {
                    continue;
                }
                let mut edges = HashSet::new();
                let coord = |x: f32| ((x * 260. - 2.) * n as f32 / 256.).round() as usize;
                for face in g.indices.as_chunks::<3>().0 {
                    let [a, b, c] = face.map(|k| {
                        let [u, v] = g.uv[k as usize];
                        coord(u) + (n + 1) * coord(v)
                    });
                    for (x, y) in [(a, b), (b, c), (c, a)] {
                        edges.insert((x.min(y), x.max(y)));
                    }
                }
                kept[test] += crossings.iter().filter(|p| edges.contains(*p)).count();
            }
        }
    }
    println!(
        "{} tiles, {expected} fine wet/dry grid edges including common borders",
        index.tiles.len()
    );
    println!("step 2 plain/refined, step 4 plain/refined: {kept:?} edges, {triangles:?} triangles");
    assert_eq!((kept[1], kept[3]), (expected, expected));
    Ok(())
}
