//! TerraBake's independent Rust reader owns Parquet validation and decoding.
use anyhow::{Context, Result, ensure};
use proj4rs::{proj::Proj, transform::transform};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
    sync::atomic::AtomicBool,
};

fn main() -> Result<()> {
    let set = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("pass TerraBake set directory")?,
    );
    let meta: Value = serde_json::from_slice(&fs::read(set.join("set.json"))?)?;
    let system = &meta["system"];
    ensure!(
        system["projection"] == "transverse-mercator"
            && system["ellipsoid"] == "WGS84"
            && system["scale_factor"] == 1.0
    );
    let from = Proj::from_proj_string(&format!(
        "+proj=tmerc +ellps=WGS84 +k=1 +units=m +lat_0={} +lon_0={}",
        system["latitude_of_origin"], system["longitude_of_origin"]
    ))?;
    let to = Proj::from_proj_string("+proj=longlat +ellps=WGS84")?;
    let unit = meta["unit_m"].as_f64().context("unit")?;
    let mut paths = fs::read_dir(set.join("tiles"))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    let mut out = BufWriter::new(fs::File::create("raw/city.jsonl.tmp")?);
    let mut count = 0;
    for path in paths {
        let Some(prefix) = path.to_str().and_then(|s| s.strip_suffix(".city.parquet")) else {
            continue;
        };
        let text = fs::read_to_string(format!("{prefix}.ids.tsv"))?;
        let mut ids = BTreeMap::new();
        for line in text.lines().skip(1) {
            let mut f = line.splitn(3, '\t');
            ids.insert(
                (
                    f.next().context("layer")?,
                    f.next().context("index")?.parse::<usize>()?,
                ),
                f.next().context("id")?,
            );
        }
        let mut index = [0usize; 12];
        let selection = terrabake_reader::read_file(&path, 0b11_1111, &AtomicBool::new(false))?;
        ensure!(
            selection.header["system"] == *system && selection.header["unit_m"] == meta["unit_m"]
        );
        for row in selection.rows {
            let i = &mut index[row.layer as usize];
            let id = ids.get(&(row.name(), *i)).context("missing stable id")?;
            *i += 1;
            let project = |part: &terrabake_reader::Part| -> Result<Vec<[f64; 2]>> {
                let mut points = Vec::new();
                for [x, y] in &part.pts {
                    let mut p = (*x as f64 * unit, *y as f64 * unit, 0.);
                    transform(&from, &to, &mut p)?;
                    ensure!(p.0.is_finite() && p.1.is_finite());
                    points.push([p.0.to_degrees(), p.1.to_degrees()]);
                }
                Ok(points)
            };
            let mut parts = row.parts.iter().peekable();
            let mut offset = 0usize;
            while let Some(part) = parts.next() {
                ensure!(part.role == 0, "orphan hole");
                let points = project(part)?;
                let mut holes = vec![];
                while let Some(hole) = parts.next_if(|p| p.role == 1) {
                    holes.push(project(hole)?);
                }
                let mut emit = |kind: &str, path: &[[f64; 2]], elevations: &[i32]| -> Result<()> {
                    let feature = json!({"id":format!("overture:{id}"),"kind":kind,"name":"","points":path,
                        "holes":holes,"height":row.height as f64*0.1,"height_source":row.source,"offset_dm":elevations});
                    writeln!(out, "{feature}")?;
                    count += 1;
                    Ok(())
                };
                if row.layer != 2 {
                    let kind = match row.layer {
                        1 => "building",
                        3 | 4 => "water",
                        5 | 6 => "vegetation",
                        _ => continue,
                    };
                    emit(kind, &points, &[])?;
                    continue;
                }
                // Span ends are vertex indices, so adjacent runs share an endpoint.
                let road = row.road.as_ref().context("segment without attributes")?;
                let class = |i: usize| {
                    let active = |k| {
                        road.spans
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|s| s[0] == k && s[2] as usize <= i && i < s[3] as usize)
                    };
                    if active(2) {
                        "tunnel"
                    } else if active(1) {
                        "bridge"
                    } else if row.kind == 2 {
                        "rail"
                    } else {
                        "road"
                    }
                };
                let mut start = 0;
                while start + 1 < points.len() {
                    let kind = class(offset + start);
                    let mut end = start + 1;
                    while end + 1 < points.len() && class(offset + end) == kind {
                        end += 1;
                    }
                    let zs = if row.zs.is_empty() {
                        &[][..]
                    } else {
                        &row.zs[offset + start..=offset + end]
                    };
                    emit(kind, &points[start..=end], zs)?;
                    start = end;
                }
                offset += points.len();
            }
        }
    }
    ensure!(count > 0);
    out.flush()?;
    let notice = fs::read_to_string(set.join("NOTICE.txt"))?;
    let attribution = notice
        .split_once("Credit line over every tile:\n")
        .context("attribution")?
        .1
        .lines()
        .next()
        .context("credits")?;
    let acquired = std::env::args()
        .nth(2)
        .context("pass acquisition date YYYY-MM-DD")?;
    let source = json!({"id":"terrabake","url":"https://overturemaps.org/","attribution":attribution,"acquired":acquired,"version":meta["city"]["release"],"license":"ODbL 1.0","restrictions":"Provide ODbL database, attribution, NOTICE.txt and set.json. See upstream for individual layer credits.","crs":"WGS84 Transverse Mercator reprojected to EPSG:4326","datum":"heights relative to ground","resolution":format!("{unit} m coordinate quantization, variable accuracy"),"coverage":format!("Honolulu centered at {}",meta["anchor"])});
    fs::write("raw/city-source.json", serde_json::to_vec_pretty(&source)?)?;
    for name in ["NOTICE.txt", "set.json"] {
        fs::copy(set.join(name), format!("raw/{name}"))?;
    }
    fs::rename("raw/city.jsonl.tmp", "raw/city.jsonl")?;
    println!("{count} feature parts");
    Ok(())
}
