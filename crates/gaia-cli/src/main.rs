use gaia_compiler::{Conventional, Features, Maritime, Options, StagedRegion, Visibility};
mod verify;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use gaia_core::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

#[derive(Parser)]
#[command(about = "Compile and explore the Honolulu reference region")]
struct App {
    #[arg(long,global=true,default_value="honolulu",value_parser=["honolulu"])]
    region: String,
    #[arg(long, global = true, default_value = "assets/world")]
    directory: PathBuf,
    #[command(subcommand)]
    command: Action,
}
#[derive(ValueEnum, Clone, Copy)]
enum Provider {
    Terrabake,
    Osm,
}
#[derive(ValueEnum, Clone, Copy)]
enum BakeProfile {
    Maritime,
    Conventional,
    Visibility,
}
#[derive(Subcommand)]
enum Action {
    Doctor,
    /// Compile cached acquisitions. Coordinate selection is clipped to coverage.
    Bake {
        #[arg(long, default_value = "terrabake", value_enum)]
        provider: Provider,
        #[arg(long, default_value = "maritime", value_enum)]
        profile: BakeProfile,
        /// Maximum observer height in metres above MSL for the visibility profile.
        #[arg(long, default_value_t = 5.)]
        observer_height: f64,
        #[arg(long, requires = "lon", allow_hyphen_values = true)]
        lat: Option<f64>,
        #[arg(long, requires = "lat", allow_hyphen_values = true)]
        lon: Option<f64>,
        #[arg(long, default_value_t = 10.)]
        radius_km: f64,
        #[arg(long, default_value_t = 64)]
        cells: usize,
    },
    Inspect,
    /// Inspect land, wet mask, slope, depth and nearest local shoreline.
    Sample {
        #[arg(long, allow_hyphen_values = true)]
        lat: f64,
        #[arg(long, allow_hyphen_values = true)]
        lon: f64,
    },
    Validate,
    Benchmark,
    Explore {
        #[arg(long)]
        webxr: bool,
    },
}
fn read(dir: &Path) -> Result<World> {
    World::decode(&fs::read(dir.join("index.json")).context("run gaia bake first")?)
        .map_err(anyhow::Error::msg)
}
fn main() -> Result<()> {
    let app = App::parse();
    let dir = &app.directory;
    match app.command {
        Action::Doctor => {
            for (tool, args) in [
                ("rustc", &["-V"][..]),
                ("wasm-bindgen", &["-V"]),
                ("rustup", &["target", "list", "--installed"]),
                ("uv", &["--version"]),
                ("chromium", &["--version"]),
                (
                    "nvidia-smi",
                    &[
                        "--query-gpu=name,memory.total,driver_version",
                        "--format=csv",
                    ],
                ),
            ] {
                match Command::new(tool).args(args).output() {
                    Ok(v) if v.status.success() => {
                        println!("{tool} {}", String::from_utf8_lossy(&v.stdout).trim())
                    }
                    _ => println!("{tool} unavailable"),
                }
            }
            for path in [
                "raw/dem.json",
                "raw/dem.f32",
                "raw/features.json",
                "raw/city.jsonl",
                "../okeanous",
                "../sdk",
                "../../gaia-research/TerraBake/reader",
            ] {
                println!("{path} {}", Path::new(path).exists());
            }
        }
        Action::Bake {
            provider,
            lat,
            lon,
            radius_km,
            cells,
            profile,
            observer_height,
        } => {
            let now = Instant::now();
            let region = StagedRegion::open("raw")?;
            let features = match provider {
                Provider::Terrabake => Features::TerraBake,
                Provider::Osm => Features::Osm,
            };
            let (y, x) = lat.zip(lon).unwrap_or((21.2822, -157.865));
            let options = Options {
                features,
                start: Geo::new(y, x, 340.),
                radius_km: lat.map(|_| radius_km),
                cells,
            };
            match profile {
                BakeProfile::Maritime => region.compile(dir, &Maritime::new(&region), options)?,
                BakeProfile::Conventional => region.compile(dir, &Conventional, options)?,
                BakeProfile::Visibility => {
                    let profile = Visibility::new(&region, observer_height)?;
                    region.compile(dir, &profile, options)?;
                }
            }
            println!("bake {:.3}s", now.elapsed().as_secs_f64());
        }
        Action::Inspect => {
            let w = read(dir)?;
            let first = w.tiles.first().context("empty index")?;
            let t = verify::load(dir, first)?;
            println!(
                "{} tiles, {} cells per edge, {} bytes, {} profile, start {:?}",
                w.tiles.len(),
                t.cells,
                w.tiles.iter().map(|t| t.bytes).sum::<usize>(),
                w.profile,
                w.start
            );
            println!(
                "bounds W S E N {:?}",
                w.tiles
                    .iter()
                    .fold([180f64, 90., -180., -90.], |[a, b, c, d], t| [
                        a.min(t.bounds.west),
                        b.min(t.bounds.south),
                        c.max(t.bounds.east),
                        d.max(t.bounds.north)
                    ])
            );
            println!("{}", serde_json::to_string_pretty(&w.sources)?)
        }
        Action::Sample { lat, lon } => {
            let w = read(dir)?;
            let p = Geo::new(lat, lon, 0.);
            let e = w
                .tiles
                .iter()
                .find(|t| t.bounds.uv(p).is_some())
                .context("outside package")?;
            println!(
                "{} MSL metres {:#?}",
                e.id,
                verify::load(dir, e)?
                    .boundary(p, 0., "MSL")
                    .context("no MSL data")?
            );
        }
        Action::Validate => verify::validate(dir, &read(dir)?)?,
        Action::Benchmark => verify::bench(dir, &read(dir)?)?,
        Action::Explore { webxr } => {
            ensure!(dir == Path::new("assets/world"), "viewer uses assets/world");
            read(dir)?;
            let status = if webxr {
                Command::new("scripts/web.sh").arg("serve").status()?
            } else {
                Command::new("cargo")
                    .args(["run", "--locked", "--release", "-p", "gaia-bevy"])
                    .status()?
            };
            ensure!(status.success(), "viewer failed");
        }
    }
    Ok(())
}
