//! File-backed TerraBake city reads. Includes open, validation and decoding.
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};
fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os().nth(1).expect("path to tiles");
    let mut paths = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<PathBuf>, _>>()?;
    paths.retain(|p| p.to_string_lossy().ends_with(".city.parquet"));
    paths.sort();
    anyhow::ensure!(!paths.is_empty(), "no city tiles");
    let cancel = AtomicBool::new(false);
    for (label, mask) in [("all", terrabake_reader::ALL), ("buildings", 1)] {
        let mut times = Vec::new();
        let mut rows = 0;
        for path in paths.iter().cycle().take(paths.len() * 6) {
            let before = Instant::now();
            let tile = terrabake_reader::read_file(path, mask, &cancel)?;
            times.push(before.elapsed().as_micros());
            rows += tile.rows.len();
        }
        times.drain(..paths.len()); // first pass primes the page cache
        times.sort_unstable();
        let p = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1];
        println!(
            "{label} rows/pass={} tiles={} median_us={} p95_us={} p99_us={} sum_us={}",
            rows / 6,
            times.len(),
            p(50),
            p(95),
            p(99),
            times.iter().sum::<u128>()
        );
    }
    Ok(())
}
