//! Boundary conditions for Okeanous. The solver and surface field stay upstream.
use gaia_core::{Geo, Tile};
use okeanous::{
    Environment,
    coastal::{Coastal, Column, Grid},
};

#[derive(Debug)]
pub enum Error {
    MissingElevation(Geo),
    Ocean(okeanous::Error),
}

/// Initialize local control volumes in east/south order, rejecting holes and
/// mixed vertical datums. Supply the same height datum for env.level and bed.
/// origin.h does not offset the water level. Sample a small geodesic patch.
pub fn coastal(
    tiles: &[Tile],
    origin: Geo,
    datum: &str,
    grid: Grid,
    env: Environment,
) -> Result<Coastal, Error> {
    let mut missing = None;
    let field = Coastal::new(grid, env, |xz| {
        let p = origin.offset(xz.x, -xz.y, 0.);
        match tiles
            .iter()
            .filter(|t| t.datum == datum)
            .find_map(|t| t.sample(p))
        {
            Some(bed) => Column {
                bed,
                depth: (env.level - bed).max(0.),
                ..Default::default()
            },
            None => {
                missing.get_or_insert(p);
                Column::default()
            }
        }
    })
    .map_err(Error::Ocean)?;
    if let Some(p) = missing {
        return Err(Error::MissingElevation(p));
    }
    Ok(field)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gaia_core::Bounds;
    use okeanous::{DVec2, coastal::Edge};
    #[test]
    fn wet_dry_and_datum() {
        let origin = Geo::new(0., 0., 0.);
        let tile = Tile {
            center: origin,
            bounds: Bounds {
                west: -0.001,
                east: 0.001,
                north: 0.001,
                south: -0.001,
            },
            cells: 1,
            heights: vec![Some(-4.), Some(4.), Some(-4.), Some(4.)],
            source: "test".into(),
            datum: "MSL".into(),
            features: vec![],
        };
        let grid = Grid {
            size: [4, 4],
            spacing: 20.,
            origin: DVec2::splat(-40.),
            edges: [Edge::Wall; 2],
        };
        let build = |datum| {
            coastal(
                std::slice::from_ref(&tile),
                origin,
                datum,
                grid,
                Environment::default(),
            )
        };
        assert!(matches!(build("MLLW"), Err(Error::MissingElevation(_))));
        let mut ocean = build("MSL").unwrap();
        assert!(ocean.columns()[0].depth > 0.);
        assert_eq!(ocean.columns()[3].depth, 0.);
        let v = ocean.volume();
        ocean.advance(0.01).unwrap();
        assert!((v - ocean.volume()).abs() < 1e-6);
    }
}
