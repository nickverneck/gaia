use gaia_core::*;
use glam::{DVec3, Quat, Vec3};

#[test]
fn against_proj() {
    // pyproj EPSG:4979 -> EPSG:4978 (lat, lon, ellipsoidal h).
    for (p, xyz) in [
        (
            Geo::new(21.3069, -157.8583, 12.34),
            [-5506411.6400030935, -2240591.6470823525, 2303089.4931009137],
        ),
        (
            Geo::new(-89.99, 179.99, 350.),
            [-1117.0008593169034, 0.19495342940652446, -6357102.216768464],
        ),
        (
            Geo::new(37.7749, -122.4194, 0.),
            [-2706174.8466110784, -4261059.489296481, 3885725.490023605],
        ),
    ] {
        let e = DVec3::from(xyz);
        assert!(p.ecef().distance(e) < 1e-6);
        let q = Geo::from_ecef(e).unwrap();
        assert!(q.distance(p) < 1e-6 && (q.h - p.h).abs() < 1e-6);
    }
    assert!(Geo::from_ecef(DVec3::ZERO).is_none());
}
#[test]
fn round_trips_and_curvature() {
    for lat in [-90., -89.9999, -45., 0., 21., 89.999, 90.] {
        for lon in [-180., -179.999, 0., 120., 179.99, 180.] {
            for h in [-11000., 0., 10000., 35786000.] {
                let p = Geo::new(lat, lon, h);
                assert!((p.enu_frame().determinant() - 1.).abs() < 1e-12);
                assert!(p.ecef().distance(Geo::from_ecef(p.ecef()).unwrap().ecef()) < 1e-6);
            }
        }
    }
    let p = Geo::new(0., 179.99, 0.);
    let q = p.offset(10000., 0., 0.);
    assert!(q.lon < 0.);
    assert!((q.enu(p).z + 7.83928).abs() < 0.001);
    let bounds = Bounds {
        west: 179.,
        east: -179.,
        north: 1.,
        south: -1.,
    };
    assert_eq!(bounds.uv(Geo::new(0., 180., 0.)), Some([0.5, 0.5]));
    assert_eq!(bounds.uv(Geo::new(0., 0., 0.)), None);
}
#[test]
fn pacific_geodesic_with_rebases() {
    let sf = Geo::new(37.7749, -122.4194, 0.);
    let hon = Geo::new(21.3069, -157.8583, 0.);
    let az = (-108.09312513176327_f64).to_radians();
    let length = sf.distance(hon);
    assert!((length - 3857000.7810431216).abs() < 1e-5);
    let mut prev = sf;
    let mut worst = 0f32;
    for i in 1..=4000 {
        let d = length * i as f64 / 4000.;
        let next = sf.offset(az.sin() * d, az.cos() * d, 0.);
        assert!((prev.distance(next) - length / 4000.).abs() < 1e-5);
        let feature = next.offset(102., 312., 15.);
        let old = Vec3::from(feature.local(prev));
        let from_next = Quat::from_array(next.orientation(prev)) * Vec3::from(feature.local(next))
            + Vec3::from(next.local(prev));
        worst = worst.max(old.distance(from_next));
        prev = next;
    }
    println!(
        "worst local transform difference {worst} m, endpoint {} m",
        prev.distance(hon)
    );
    assert!(prev.distance(hon) < 1e-5 && worst < 0.0003);
}

fn fixture() -> Tile {
    Tile {
        bounds: Bounds {
            west: 0.,
            east: 0.01,
            north: 0.01,
            south: 0.,
        },
        center: Geo::new(0.005, 0.005, 0.),
        cells: 8,
        heights: (0..81).map(|i| Some((i % 9) as f32 - 4.)).collect(),
        datum: "MSL".into(),
        source: "test".into(),
        features: vec![Feature {
            id: "test:1".into(),
            source: "test".into(),
            kind: Kind::Building,
            name: String::new(),
            path: vec![
                Geo::new(0.004, 0.005, 0.),
                Geo::new(0.005, 0.005, 0.),
                Geo::new(0.005, 0.006, 0.),
            ],
            height: Some(5.),
            height_source: "test".into(),
            holes: vec![],
            offset_dm: vec![],
            roof: vec![0, 1, 2],
            visuals: vec![Visual::ProceduralMesh],
            max_step: 1,
        }],
    }
}
#[test]
fn sampled_boundary_is_datum_aware() {
    let mut t = fixture();
    let p = Geo::new(0.005, 0.003125, 0.);
    let b = t.boundary(p, 0., "MSL").unwrap();
    assert!(b.wet && (b.depth - 1.5).abs() < 1e-8);
    assert!((b.nearest_shore_m.unwrap() - 208.72).abs() < 0.1);
    assert!((b.slope_enu.unwrap()[0] - 1. / b.spacing_m[0]).abs() < 1e-6);
    assert!(t.boundary(p, 0., "MLLW").is_none());
    assert_eq!(t.sample(Geo::new(0., 0.01, 0.)), Some(4.));
    assert_eq!(t.sample(Geo::new(-1., 0., 0.)), None);
    t.heights[38] = None;
    assert_eq!(t.sample(p), None);
}
#[test]
fn all_lods_share_every_border_vertex_and_physical_query() {
    let t = fixture();
    let p = Geo::new(0.005, 0.003125, 0.);
    let reference = t.sample(p);
    let fine = t.meshes(1);
    assert_eq!(fine.len(), 2);
    for step in [2, 4] {
        let coarse = t.meshes(step);
        assert_eq!(coarse.len(), 1);
        assert!(coarse[0].normals.iter().all(|n| n[1] > 0.99));
        for v in &fine[0].positions {
            if v[0].abs() > 550. || v[2].abs() > 550. {
                assert!(coarse[0].positions.contains(v));
            }
        }
        assert_eq!(t.sample(p), reference);
        assert_eq!(t.features[0].id, "test:1");
    }
}
#[test]
fn horizon_and_lod_hysteresis() {
    let t = fixture();
    let mut e = Entry {
        id: "test".into(),
        bounds: t.bounds,
        center: t.center,
        top: 1.,
        error: 4.,
        bytes: 1,
        radius: 800.,
    };
    let sea = t.center.offset(30000., 0., 2.);
    assert!(!e.visible(sea));
    e.top = 800.;
    assert!(e.visible(sea));
    let p = t.center.offset(1800., 0., 0.);
    assert_eq!(e.lod(p, 1, 900.), 1);
    assert_eq!(e.lod(p, 2, 900.), 2);
    assert_eq!(e.lod(sea, 1, 900.), 4);
    assert_eq!(e.lod(e.center, 4, 900.), 1);
}

#[test]
fn hierarchy_matches_flat_culling_across_dateline() {
    let entries: Vec<_> = (-80..=80)
        .map(|x| {
            let center = Geo::new(75., 180. + x as f64 * 0.01, 0.);
            Entry {
                center,
                bounds: fixture().bounds,
                error: 1.,
                id: x.to_string(),
                top: (x * x % 37) as f64,
                radius: 200.,
                bytes: 40,
            }
        })
        .collect();
    let tree = SpatialIndex::new(&entries);
    for eye in [Geo::new(75., 179.96, 1.), Geo::new(75., -179.89, 10.)] {
        let mut actual = vec![];
        let frustum = |p: [f32; 3], r: f32| p[0] + r >= 0.;
        tree.visit(eye, eye, frustum, |i, visible, _| actual.push((i, visible)));
        actual.sort();
        let expected: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let visible = frustum(e.center.local(eye), e.radius as f32);
                (e.visible(eye)
                    && (visible || e.center.ecef().distance(eye.ecef()) <= 2.5 * e.radius))
                    .then_some((i, visible))
            })
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn photo_uv_and_stable_facade_leave_source_geometry_intact() {
    let t = fixture();
    let opt = MeshOptions {
        drape: true,
        facades: true,
        show_all: true,
        ..Default::default()
    };
    let rendered = t.render_meshes(1, opt);
    let base = t.meshes(1);
    let ground = &rendered[0];
    assert_eq!(ground.positions, base[0].positions);
    for (x, y) in [(0, 0), (8, 0), (8, 8), (0, 8)] {
        let geo = Geo::new(0.01 - y as f64 / 800., x as f64 / 800., x as f64 - 4.);
        let i = ground
            .positions
            .iter()
            .position(|v| *v == geo.local(t.center))
            .unwrap();
        assert_eq!(ground.uv[i], [x, y].map(|j| (2. + 32. * j as f32) / 260.));
    }
    let walls = &rendered[1];
    assert_eq!(walls.positions, base[1].positions);
    assert_eq!(walls.indices, base[1].indices);
    assert_eq!(walls.positions.len(), walls.uv.len());
    assert_eq!(walls.color.len(), walls.uv.len());
    assert_eq!(walls.color, t.render_meshes(4, opt)[1].color);
}

#[test]
fn fine_coastal_island_inside_one_coarse_cell_and_manifold_seams() {
    let mut tile = fixture();
    tile.heights.fill(Some(-2.));
    tile.heights[10] = Some(2.);
    let p = Geo::new(0.00875, 0.00125, 0.);
    let h = tile.sample(p).unwrap();
    let summit = Geo { h, ..p }.local(tile.center);
    assert!(!tile.meshes(4)[0].positions.contains(&summit));
    for step in [1, 2, 4] {
        let terrain = tile.render_meshes(
            step,
            MeshOptions {
                coastal: true,
                drape: true,
                ..Default::default()
            },
        );
        let g = &terrain[0];
        assert!(g.positions.contains(&summit));
        let mut edges = std::collections::BTreeMap::new();
        for &[a, b, c] in g.indices.as_chunks::<3>().0 {
            for (x, y) in [(a, b), (b, c), (c, a)] {
                *edges.entry((x.min(y), x.max(y))).or_insert(0) += 1;
            }
        }
        assert_eq!(edges.values().filter(|&&n| n == 1).count(), 32);
        assert!(edges.values().all(|&n| n <= 2));
        assert_eq!(tile.sample(p), Some(h));
    }
}

#[test]
fn canopy_is_nested_repeatable_and_excludes_water() {
    let mut t = fixture();
    assert!(t.canopy(&[0; 4096], 1).is_none());
    let mask = [180; 4096];
    let dense = t.canopy(&mask, 1).unwrap();
    assert_eq!(dense.positions, t.canopy(&mask, 1).unwrap().positions);
    let mid = t.canopy(&mask, 2).unwrap();
    assert!(mid.positions.len() < dense.positions.len());
    assert!(mid.positions.iter().all(|v| dense.positions.contains(v)));
    assert!(t.canopy(&mask, 4).is_none());
    t.heights.fill(Some(-1.));
    assert!(t.canopy(&mask, 1).is_none());
}

#[test]
fn cached_grid_projection_matches_pointwise_enu_across_dateline_and_poles() {
    for north in [90., 21.25, -89.5] {
        let mut tile = fixture();
        tile.features.clear();
        tile.center = Geo::new(north - 0.25, 180., 25.);
        tile.bounds = Bounds {
            north,
            south: north - 0.5,
            west: 179.75,
            east: -179.75,
        };
        tile.heights = (0..81).map(|i| Some(i as f32 * 10. - 315.)).collect();
        tile.heights[40] = None;
        for step in [1, 2, 4] {
            let meshes = tile.render_meshes(
                step,
                MeshOptions {
                    drape: true,
                    coastal: true,
                    ..Default::default()
                },
            );
            let ground = &meshes[0];
            assert_eq!(ground.positions.len(), ground.uv.len());
            assert!(!ground.positions.is_empty());
            for (&p, &uv) in ground.positions.iter().zip(&ground.uv) {
                let [x, y] = uv.map(|v| ((260. * v - 2.) / 32.).round() as usize);
                let h = tile.heights[9 * y + x].unwrap();
                let node = Geo::new(north - y as f64 / 16., 179.75 + x as f64 / 16., h as f64);
                let enu = node.enu(tile.center);
                assert_eq!(p, [enu.x as f32, enu.z as f32, -enu.y as f32]);
            }
        }
    }
}

#[test]
fn decoded_leaf_keeps_source_values_and_releases_array_slack() {
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    let mut source = fixture();
    source.heights[39] = None;
    source.features[0]
        .visuals
        .push(Visual::TexturedMesh("roof.glb".into()));
    let json = serde_json::to_vec(&source).unwrap();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&json).unwrap();
    let mut bytes = encoder.finish().unwrap();
    let tile = Tile::decode(&bytes).unwrap();
    let inflated = Tile::decode_json(json.clone()).unwrap();
    assert_eq!(serde_json::to_vec(&inflated).unwrap(), json);
    let mut invalid = source.clone();
    invalid.features[0].roof[0] = 300;
    assert!(Tile::decode_json(serde_json::to_vec(&invalid).unwrap()).is_err());
    assert_eq!(serde_json::to_vec(&tile).unwrap(), json);
    // Cloning vectors only copies the live elements.
    assert_eq!(tile.resident_bytes(), tile.clone().resident_bytes());
    bytes.pop();
    assert!(Tile::decode(&bytes).is_err());
}
