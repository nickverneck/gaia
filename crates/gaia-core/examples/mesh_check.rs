//! Stream mesh attributes in package order to a digest tool for exact comparisons.
//! Keep this independent of the graphics adapter and GPU packing.
use gaia_core::{MeshOptions, Tile, World};
use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

fn main() -> io::Result<()> {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("Pass package directory"));
    if io::stdout().is_terminal() {
        return Err(io::Error::other("Pipe the binary output through sha256sum"));
    }
    let world = World::decode(&fs::read(dir.join("index.json"))?).map_err(io::Error::other)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut total = 0;
    let mut reserved = [0; 5];
    for entry in world.tiles {
        let tile = Tile::decode(&fs::read(dir.join(format!("{}.json.gz", entry.id)))?)
            .map_err(io::Error::other)?;
        total += tile.resident_bytes();
        reserved[0] += (tile.heights.capacity() - tile.heights.len()) * size_of::<Option<f32>>();
        reserved[1] +=
            (tile.features.capacity() - tile.features.len()) * size_of::<gaia_core::Feature>();
        for f in &tile.features {
            reserved[2] += (f.path.capacity() - f.path.len()) * size_of::<gaia_core::Geo>();
            reserved[3] += (f.roof.capacity() - f.roof.len()) * size_of::<u32>();
            reserved[4] +=
                (f.visuals.capacity() - f.visuals.len()) * size_of::<gaia_core::Visual>();
        }
        let mask = match fs::read(dir.join(format!("imagery/{}.ndvi.raw", entry.id))) {
            Ok(data) if data.len() == 4096 => Some(data),
            Ok(_) => return Err(io::Error::other(format!("invalid mask for {}", entry.id))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        for step in [1, 2, 4] {
            let options = MeshOptions {
                drape: true,
                facades: true,
                coastal: true,
                show_all: false,
            };
            let batches = tile.render_meshes(step, options);
            let canopy = mask.as_ref().and_then(|v| tile.canopy(v, step));
            writeln!(output, "{} {step} {}", entry.id, batches.len())?;
            for g in batches.into_iter().chain(canopy) {
                writeln!(
                    output,
                    "{:?} {} {} {} {} {}",
                    g.class,
                    g.positions.len(),
                    g.normals.len(),
                    g.uv.len(),
                    g.color.len(),
                    g.indices.len()
                )?;
                for v in g
                    .positions
                    .iter()
                    .flatten()
                    .chain(g.normals.iter().flatten())
                    .chain(g.uv.iter().flatten())
                    .chain(g.color.iter().flatten())
                {
                    output.write_all(&v.to_le_bytes())?;
                }
                for i in g.indices {
                    output.write_all(&i.to_le_bytes())?;
                }
            }
        }
    }
    eprintln!(
        "Decoded payload {total} bytes, unused heights/features/paths/roofs/visuals {reserved:?}"
    );
    output.flush()
}
