//! Minimal geographic explorer. The SDK owns stereo views and controller poses.
use bevy::{camera::visibility::NoFrustumCulling, mesh::VertexAttributeValues, prelude::*};
use bevy_wxr::{Tracking, XrRig};
use gaia_bevy::{GaiaPlugin, Observer, Terrain};
use gaia_core::Geo;
use okeanous::{Analytical, DVec2, Environment, Wave};
use okeanous_bevy::{Ocean, OceanPlugin, OceanUpdate};

fn viewer() -> GaiaPlugin {
    let mut config = GaiaPlugin::default();
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(dir) = std::env::var("GAIA_DIRECTORY") {
        config.directory = dir;
    }
    #[cfg(target_arch = "wasm32")]
    if js_sys::Reflect::get(&js_sys::global(), &"gaia_directory".into())
        .ok()
        .and_then(|v| v.as_string())
        .as_deref()
        == Some("southeast")
    {
        config.directory = "southeast".into();
    }
    let l = &mut config.layers;
    for (name, flag) in [
        ("imagery", &mut l.imagery),
        ("facades", &mut l.facades),
        ("vegetation", &mut l.vegetation),
        ("advanced", &mut l.advanced),
        ("maritime", &mut l.maritime),
        ("corrections", &mut l.corrections),
        ("compressed", &mut l.compressed),
    ] {
        #[cfg(not(target_arch = "wasm32"))]
        let value = std::env::var(format!("GAIA_{}", name.to_uppercase())).ok();
        #[cfg(target_arch = "wasm32")]
        let value = js_sys::Reflect::get(&js_sys::global(), &format!("gaia_{name}").into())
            .ok()
            .and_then(|v| v.as_string());
        if let Some(v) = value {
            *flag = v != "0";
        }
    }
    config
}

fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    let mut app = {
        let mut app = App::new();
        app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        present_mode: if std::env::var_os("GAIA_UNCAPPED").is_some() {
                            bevy::window::PresentMode::AutoNoVsync
                        } else {
                            default()
                        },
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: std::env::current_dir()
                        .unwrap()
                        .join("assets")
                        .to_string_lossy()
                        .into_owned(),
                    ..default()
                }),
            bevy_wxr::XrPlugin(bevy_wxr::Backend::Disabled),
        ));
        app
    };
    #[cfg(target_arch = "wasm32")]
    let mut app = bevy_wxr::app(bevy_wxr::Backend::Auto);
    app.insert_resource(Ocean {
        field: waves(DVec2::ZERO),
        seconds: 0.,
        cells: 144,
        diagnostic: 0,
    })
    .add_plugins((OceanPlugin, viewer()))
    .add_systems(Startup, light)
    .add_systems(PostStartup, extend_water)
    .add_systems(
        Update,
        (navigate.before(OceanUpdate), report.after(navigate)),
    );
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("GAIA_CAPTURE").is_some() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin)
            .add_systems(Update, capture);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("GAIA_TRAVERSE").is_some() {
        app.add_systems(Update, traverse.before(navigate));
    }
    #[cfg(target_arch = "wasm32")]
    app.add_systems(
        Update,
        |tracking: Res<Tracking>, mut budget: ResMut<gaia_bevy::BrowserBudget>| {
            budget.0 = std::time::Duration::from_millis(if tracking.immersive { 3 } else { 8 });
        },
    );
    app.run();
}

fn waves(offset: DVec2) -> Analytical {
    let waves = [(13., 0.16, 1.2), (6., 0.06, 1.9), (3., 0.024, 0.4)].map(
        |(wavelength, amplitude, angle)| {
            let direction = DVec2::from_angle(angle);
            Wave {
                direction,
                wavelength,
                amplitude,
                chop: 0.55,
                phase: std::f64::consts::TAU * direction.dot(offset) / wavelength,
            }
        },
    );
    Analytical::new(Environment::default(), &waves).unwrap()
}
fn light(mut commands: Commands) {
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.85, 0.91, 1.),
        brightness: 650.,
        ..default()
    });
    commands.spawn((
        DirectionalLight {
            illuminance: 1750.,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(0.75, 1., 0.55).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

// At PostStartup only the two Okeanous meshes exist. Retain its dense
// central sampling and material, extend outer vertices and sky for scenery.
// Keep this compatibility shim confined to the example, not GaiaPlugin.
fn extend_water(
    mut commands: Commands,
    parts: Query<(Entity, &Mesh3d)>,
    cameras: Query<Entity, With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    for camera in &cameras {
        commands.entity(camera).insert(DistanceFog {
            color: Color::linear_rgb(0.68, 0.83, 0.89),
            falloff: FogFalloff::Linear {
                start: 500.,
                end: 8200.,
            },
            ..default()
        });
    }
    for (entity, handle) in &parts {
        let mut mesh = meshes.get_mut(&handle.0).unwrap();
        let Some(VertexAttributeValues::Float32x3(points)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        else {
            continue;
        };
        let sheet = points.iter().all(|p| p[1] == 0.);
        for p in points {
            if sheet {
                for i in [0, 2] {
                    let f = ((p[i].abs() - 75.) / 325.).max(0.);
                    p[i] += p[i].signum() * f * f * 18_000.;
                }
                p[1] = -(p[0] * p[0] + p[2] * p[2]) / 12_742_000.;
            } else {
                *p = p.map(|x| x * 50.);
            }
        }
        commands.entity(entity).insert(NoFrustumCulling);
    }
}

struct Flight {
    yaw: f32,
    pitch: f32,
    offset: DVec2,
    rebases: u32,
}
impl Default for Flight {
    fn default() -> Self {
        Self {
            yaw: -0.43,
            pitch: -0.25,
            offset: DVec2::ZERO,
            rebases: 0,
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_key(key: KeyCode) -> bool {
    let name = format!("{key:?}");
    js_sys::Reflect::get(&js_sys::global(), &"gaiaKeys".into())
        .ok()
        .and_then(|map| js_sys::Reflect::get(&map, &name.into()).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Bevy injects separate XR, ocean, terrain and input resources"
)]
fn navigate(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    tracking: Res<Tracking>,
    mut flight: Local<Flight>,
    observer: Option<ResMut<Observer>>,
    mut rig: Query<&mut Transform, With<XrRig>>,
    mut ocean: ResMut<Ocean>,
    terrain: Res<Terrain>,
) {
    ocean.seconds += time.delta_secs_f64();
    let Some(mut obs) = observer else { return };
    let pressed = |key| {
        #[cfg(target_arch = "wasm32")]
        if browser_key(key) {
            return true;
        }
        keys.pressed(key)
    };
    use KeyCode::*;
    let axis = |pos, neg| pressed(pos) as i32 as f32 - pressed(neg) as i32 as f32;
    let mut stick = Vec2::ZERO;
    let mut turn = Vec2::ZERO;
    for input in tracking.inputs.iter().filter(|i| i.tracked) {
        let v = Vec2::from_array(input.axes.thumbstick.to_array());
        if v.length() < 0.15 {
            continue;
        }
        if input.handedness == bevy_wxr::wxr::Handedness::Left {
            stick = v
        } else {
            turn = v
        }
    }
    let dt = time.delta_secs().min(0.1);
    flight.yaw += (axis(ArrowLeft, ArrowRight) - turn.x) * dt;
    flight.pitch = (flight.pitch + axis(ArrowUp, ArrowDown) * dt).clamp(-1.5, 1.5);
    if pressed(Digit1) {
        obs.position = terrain.world().unwrap().start;
        flight.yaw = -0.43;
        flight.pitch = -0.25;
    }
    if pressed(Digit2) {
        obs.position = Geo::new(21.293, -157.872, 85.);
        flight.yaw = -0.3;
        flight.pitch = -0.1;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let city = std::env::var_os("GAIA_CITY").is_some() && obs.is_added();
    #[cfg(target_arch = "wasm32")]
    let city = false;
    if pressed(Digit4) || city {
        obs.position = Geo::new(21.29015, -157.85055, 84.);
        flight.yaw = -0.26;
        flight.pitch = -0.09;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let east = std::env::var_os("GAIA_EAST").is_some() && obs.is_added();
    #[cfg(target_arch = "wasm32")]
    let east = false;
    if (pressed(Digit5) || east)
        && terrain
            .world()
            .unwrap()
            .tiles
            .iter()
            .any(|e| e.bounds.east > -157.68)
    {
        obs.position = Geo::new(21.261, -157.681, 415.);
        flight.yaw = 0.47;
        flight.pitch = -0.39;
    }
    if pressed(Digit3) {
        obs.position = Geo::new(21.266, -157.835, 230.);
        flight.yaw = -0.85;
        flight.pitch = -0.18;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let sea = std::env::var_os("GAIA_SEA").is_some() && obs.is_added();
    #[cfg(target_arch = "wasm32")]
    let sea = false;
    if pressed(Space) || sea {
        obs.position.h = 0.;
        flight.pitch = 0.;
    }
    obs.debug_lod = pressed(KeyL);
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("GAIA_LOD").is_some() {
        obs.debug_lod = true;
    }
    let yaw = Quat::from_rotation_y(flight.yaw);
    let movement = yaw
        * Vec3::new(
            axis(KeyD, KeyA) + stick.x,
            axis(KeyE, KeyQ) + turn.y,
            axis(KeyS, KeyW) - stick.y,
        );
    let delta = movement * dt * if pressed(ShiftLeft) { 500. } else { 55. };
    let mut p = obs.position;
    if delta.length_squared() > 0. {
        p = p.offset(delta.x as f64, -delta.z as f64, delta.y as f64);
        p.h = p.h.max(-1.);
        obs.position = p;
    }
    let here = p.local(obs.origin);
    if here[0].hypot(here[2]) > 128. {
        let next = Geo::new(p.lat, p.lon, 0.);
        let shift = next.enu(obs.origin);
        flight.offset += DVec2::new(shift.x, -shift.y);
        ocean.field = waves(flight.offset);
        obs.origin = next;
        flight.rebases += 1;
        #[cfg(target_arch = "wasm32")]
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &"gaiaRebases".into(),
            &flight.rebases.into(),
        );
    }
    for mut pose in &mut rig {
        pose.translation = Vec3::from_array(p.local(obs.origin));
        pose.rotation =
            yaw * Quat::from_rotation_x(if tracking.immersive { 0. } else { flight.pitch });
    }
}

fn report(
    terrain: Res<Terrain>,
    observer: Option<Res<Observer>>,
    mut windows: Query<&mut Window>,
    time: Res<Time<Real>>,
    mut next: Local<f64>,
    mut bottom: Local<String>,
    #[cfg(target_arch = "wasm32")] mut depth: Local<Option<f64>>,
) {
    let Some(obs) = observer else { return };
    if obs.is_added() {
        let credits = terrain
            .world()
            .unwrap()
            .sources
            .iter()
            .map(|s| {
                format!(
                    "{} • {} • acquired {}",
                    s.attribution, s.license, s.acquired
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        #[cfg(not(target_arch = "wasm32"))]
        println!("Simulation only. Do not use for navigation.\n{credits}");
        #[cfg(target_arch = "wasm32")]
        let _ = js_sys::Reflect::set(&js_sys::global(), &"gaiaCredits".into(), &credits.into());
    }
    #[cfg(target_arch = "wasm32")]
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &"gaiaIdle".into(),
        &(terrain.in_flight() == 0).into(),
    );
    let p = obs.position;
    if *next <= time.elapsed_secs_f64() {
        *next = time.elapsed_secs_f64() + 0.5;
        let boundary = terrain.boundary(p, 0., "MSL");
        #[cfg(target_arch = "wasm32")]
        {
            *depth = boundary.as_ref().map(|q| q.depth);
        }
        *bottom = boundary
            .map(|q| {
                if q.wet {
                    format!("depth {:.1} m", q.depth)
                } else {
                    format!("land {:.1} m", q.elevation)
                }
            })
            .unwrap_or_else(|| "MSL unknown".into());
    }
    #[cfg(target_arch = "wasm32")]
    {
        let stats = js_sys::Object::new();
        let [decode, largest, mesh] = terrain.browser_work_ms();
        let (cpu, gpu) = terrain.resident();
        let _ = js_sys::Reflect::set(&stats, &"depth".into(), &(*depth).into());
        for (key, value) in [
            ("cpuPayload", cpu as f64),
            ("gpuPayload", gpu as f64),
            ("batches", terrain.resident_batches() as f64),
            ("decodeMs", decode),
            ("largestDecodeMs", largest),
            ("meshMs", mesh),
            ("pendingTerrain", terrain.pending_terrain() as f64),
            ("pendingDetail", terrain.pending_detail() as f64),
            ("photos", terrain.photo_count() as f64),
            ("detailFailures", terrain.detail_failures as f64),
            ("loads", terrain.loads as f64),
        ] {
            let _ = js_sys::Reflect::set(&stats, &key.into(), &value.into());
        }
        let _ = js_sys::Reflect::set(&js_sys::global(), &"gaiaStream".into(), &stats);
    }
    let text = format!(
        "Gaia   {:.5}  {:.5}   {:.0} m    {} tiles    {} triangles    {}    {}    © OpenStreetMap contributors • NOAA",
        p.lat,
        p.lon,
        p.h,
        terrain.tile_count(),
        terrain.triangles(),
        bottom.as_str(),
        if obs.debug_lod { "LOD" } else { "" }
    );
    for mut window in &mut windows {
        if window.title != text {
            window.title = text.clone();
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = js_sys::Reflect::set(&js_sys::global(), &"gaiaStatus".into(), &text.into());
}

#[cfg(not(target_arch = "wasm32"))]
fn capture(
    mut commands: Commands,
    terrain: Res<Terrain>,
    mut frames: Local<Vec<f64>>,
    time: Res<Time<Real>>,
    mut exit: MessageWriter<AppExit>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
) {
    use bevy::render::view::screenshot::{Screenshot, save_to_disk};
    let Ok(path) = std::env::var("GAIA_CAPTURE") else {
        return;
    };
    if terrain.tile_count() == 0 || terrain.in_flight() > 0 {
        return;
    }
    frames.push(time.delta_secs_f64() * 1000.);
    if frames.len() == 60 {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    }
    if frames.len() == 200 {
        let sample = &mut frames[100..];
        sample.sort_by(f64::total_cmp);
        println!(
            "{} tiles {} bytes {} triangles {:?} CPU/GPU payload bytes, median/p95/p99 {:.2}/{:.2}/{:.2} ms",
            terrain.tile_count(),
            terrain.bytes_read,
            terrain.triangles(),
            terrain.resident(),
            sample[49],
            sample[94],
            sample[98]
        );
        println!("{} resident mesh batches", terrain.resident_batches());
        for diag in diagnostics
            .iter()
            .filter(|d| d.path().as_str().contains("elapsed_"))
        {
            if let Some(avg) = diag.average() {
                println!("{} average {avg:.4} ms", diag.path().as_str())
            }
        }
        exit.write(AppExit::Success);
    }
}

/// Fixed spatial step for comparing streaming runs. Frame rate is unconstrained
/// by this test. Wall-clock travel speed therefore depends on the GPU/host.
#[cfg(not(target_arch = "wasm32"))]
fn traverse(
    mut obs: Option<ResMut<Observer>>,
    terrain: Res<Terrain>,
    mut frames: Local<Vec<f64>>,
    time: Res<Time<Real>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(obs) = obs.as_mut() else { return };
    if frames.is_empty() {
        if terrain.in_flight() != 0 || terrain.tile_count() == 0 {
            return;
        }
        frames.reserve(361);
        frames.push(0.);
    } else {
        frames.push(time.delta_secs_f64() * 1000.);
    }
    if frames.len() <= 360 {
        obs.position = obs.position.offset(10., 0., 0.);
        return;
    }
    let samples = &mut frames[1..];
    samples.sort_by(f64::total_cmp);
    println!(
        "360 frames, 3600 m east, {:.6} {:.6}, median/p95/p99/max {:.3}/{:.3}/{:.3}/{:.3} ms",
        obs.position.lat, obs.position.lon, samples[179], samples[341], samples[356], samples[359]
    );
    println!(
        "Including initial fill: {} completed loads, {} evictions, {} LOD rebuilds, {} failures, {} fallback tiles, {} of {} requested tile-frames resident, {} bytes in {:.3}s, mean/max latency {:.3}/{:.3} ms",
        terrain.loads,
        terrain.evictions,
        terrain.rebakes,
        terrain.failures,
        terrain.fallbacks,
        terrain.cache_hits,
        terrain.requests,
        terrain.bytes_read,
        time.elapsed_secs_f64(),
        terrain.load_seconds * 1000. / terrain.loads.max(1) as f64,
        terrain.max_load_seconds * 1000.
    );
    exit.write(AppExit::Success);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocean_phase_survives_origin_shift() {
        let delta = DVec2::new(154., -104.);
        let here = DVec2::new(2.5, -0.75);
        let before = waves(DVec2::ZERO);
        let after = waves(delta);
        for t in [0., 0.25, 616.3] {
            let a = before.forward(here + delta, t);
            let b = after.forward(here, t);
            assert!((a.position.y - b.position.y).abs() < 1e-10);
            assert!(a.normal.distance(b.normal) < 1e-10);
        }
    }

    #[test]
    fn rebased_tile_transform_matches_direct_projection() {
        let old = Geo::new(21.2822, -157.865, 0.);
        let new = old.offset(152., -56., 0.);
        let tile = old.offset(1300., 600., 0.);
        let point = tile.offset(-500., -400., 300.);
        let transform = Transform::from_translation(Vec3::from_array(tile.local(new)))
            .with_rotation(Quat::from_array(tile.orientation(new)));
        let relative = transform.transform_point(Vec3::from_array(point.local(tile)));
        assert!(relative.distance(Vec3::from_array(point.local(new))) < 0.001);
    }
}
