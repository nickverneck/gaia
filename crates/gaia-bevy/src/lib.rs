//! Stream a compiled Gaia package through Bevy's platform asset reader.
//! Add after DefaultPlugins. The host positions the observer and camera.
use bevy::{
    asset::{RenderAssetUsages, io::AssetSourceId},
    camera::{
        primitives::{Frustum, Sphere},
        visibility::NoFrustumCulling,
    },
    mesh::Indices,
    prelude::*,
    render::render_resource::PrimitiveTopology,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use gaia_core::{Geo, Geometry, Kind, Tile, World as Atlas};
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Resource, Clone)]
pub struct GaiaPlugin {
    pub directory: String,
    pub max_tiles: usize,
    pub cpu_bytes: usize,
    pub gpu_bytes: usize,
}
impl Default for GaiaPlugin {
    fn default() -> Self {
        Self {
            directory: "world".into(),
            max_tiles: 64,
            cpu_bytes: 64 << 20,
            gpu_bytes: 96 << 20,
        }
    }
}
impl Plugin for GaiaPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.clone())
            .init_resource::<Terrain>()
            .add_systems(Startup, load_index)
            .add_systems(Update, finish_index)
            .add_systems(
                PostUpdate,
                stream
                    .after(bevy::camera::visibility::VisibilitySystems::UpdateFrusta)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            );
    }
}

#[derive(Resource)]
pub struct Observer {
    pub position: Geo,
    /// Tangent plane at local sea reference. Set by the host on rebase.
    pub origin: Geo,
    pub debug_lod: bool,
}

struct Chunk {
    tile: Arc<Tile>,
    entities: Vec<Entity>,
    step: usize,
    cpu: usize,
    gpu: usize,
    triangles: usize,
    debug: bool,
    placement: Option<(Geo, bool)>,
}
struct Prepared {
    issued: f64,
    transferred: usize,
    fallback: bool,
    tile: Arc<Tile>,
    meshes: Vec<Geometry>,
    step: usize,
}

type Job<T> = Task<Result<T, String>>;
#[derive(Resource, Default)]
pub struct Terrain {
    loading: Option<Job<Atlas>>,
    atlas: Option<Atlas>,
    spatial: gaia_core::SpatialIndex,
    pub requests: u64,
    pub cache_hits: u64,
    pub evictions: u64,
    pub loads: u64,
    /// Request to completion observed by the main schedule, including frame quantization.
    pub load_seconds: f64,
    pub max_load_seconds: f64,
    loaded: BTreeMap<usize, Chunk>,
    jobs: BTreeMap<usize, Job<Prepared>>,
    retry: BTreeMap<usize, f64>,
    pub bytes_read: usize,
    pub rebakes: usize,
    pub failures: usize,
    pub fallbacks: usize,
}
impl Terrain {
    pub fn world(&self) -> Option<&Atlas> {
        self.atlas.as_ref()
    }
    pub fn sample(&self, p: Geo) -> Option<f64> {
        self.loaded.values().find_map(|c| c.tile.sample(p))
    }
    /// Geographic conditions at a water level in the package's vertical datum.
    /// Missing tiles, unknown samples and a datum mismatch return None.
    pub fn boundary(&self, p: Geo, level: f64, datum: &str) -> Option<gaia_core::Boundary> {
        self.loaded
            .values()
            .find_map(|c| c.tile.boundary(p, level, datum))
    }
    pub fn tile_count(&self) -> usize {
        self.loaded.len()
    }
    pub fn in_flight(&self) -> usize {
        self.jobs.len()
    }
    pub fn triangles(&self) -> usize {
        self.loaded.values().map(|c| c.triangles).sum()
    }
    pub fn resident(&self) -> (usize, usize) {
        self.loaded
            .values()
            .fold((0, 0), |(cpu, gpu), c| (cpu + c.cpu, gpu + c.gpu))
    }
}

async fn read(server: &AssetServer, path: &str) -> Result<Vec<u8>, String> {
    let source = server
        .get_source(AssetSourceId::Default)
        .map_err(|e| e.to_string())?;
    let mut reader = source
        .reader()
        .read(Path::new(path))
        .await
        .map_err(|e| format!("{path}: {e}"))?;
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}
async fn fetch_tile(server: &AssetServer, path: &str) -> Result<(Arc<Tile>, usize), String> {
    let bytes = read(server, path).await?;
    let tile = Tile::decode(&bytes)?;
    Ok((Arc::new(tile), bytes.len()))
}

fn load_index(server: Res<AssetServer>, config: Res<GaiaPlugin>, mut terrain: ResMut<Terrain>) {
    let server = server.clone();
    let path = format!("{}/index.json", config.directory);
    terrain.loading = Some(
        AsyncComputeTaskPool::get()
            .spawn(async move { Atlas::decode(&read(&server, &path).await?) }),
    );
}
fn finish_index(mut commands: Commands, mut terrain: ResMut<Terrain>) {
    let Some(result) = terrain.loading.as_mut().and_then(check_ready) else {
        return;
    };
    terrain.loading = None;
    match result {
        Ok(index) => {
            let p = index.start;
            commands.insert_resource(Observer {
                position: p,
                origin: Geo::new(p.lat, p.lon, 0.),
                debug_lod: false,
            });
            terrain.spatial = gaia_core::SpatialIndex::new(&index.tiles);
            terrain.atlas = Some(index);
        }
        Err(error) => {
            terrain.failures += 1;
            error!("Gaia index: {error}");
        }
    }
}

fn palette(kind: Kind, debug: bool, step: usize) -> Color {
    let rgb = match kind {
        Kind::Terrain if debug => match step {
            1 => [73, 178, 136],
            2 => [235, 179, 71],
            _ => [197, 99, 89],
        },
        Kind::Terrain => [130, 154, 89],
        Kind::Building => [220, 209, 184],
        Kind::Road => [75, 78, 86],
        Kind::Bridge => [181, 153, 111],
        Kind::Harbor => [164, 154, 140],
        Kind::Vegetation => [64, 110, 64],
        _ => [190, 175, 149],
    };
    Color::srgb_u8(rgb[0], rgb[1], rgb[2])
}

fn upload(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    data: Prepared,
    debug: bool,
) -> Chunk {
    let mut chunk = Chunk {
        entities: Vec::new(),
        placement: None,
        step: data.step,
        cpu: data.tile.resident_bytes(),
        tile: data.tile,
        gpu: 0,
        triangles: 0,
        debug,
    };
    for g in data.meshes {
        if g.indices.is_empty() || g.class == Kind::Water {
            continue;
        }
        chunk.gpu += g.positions.len() * 24 + g.indices.len() * 4;
        chunk.triangles += g.indices.len() / 3;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, g.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, g.normals);
        mesh.insert_indices(Indices::U32(g.indices));
        let material = StandardMaterial {
            base_color: palette(g.class, debug, data.step),
            perceptual_roughness: 0.91,
            ..default()
        };
        // The SDK's reverse-Z XR projection uses a 1 km CPU far plane.
        // Perform the sphere test for both eyes ourselves without that limit.
        chunk.entities.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(materials.add(material)),
                    NoFrustumCulling,
                ))
                .id(),
        );
    }
    chunk
}

fn remove(commands: &mut Commands, loaded: &mut BTreeMap<usize, Chunk>, id: usize) {
    if let Some(c) = loaded.remove(&id) {
        for entity in c.entities {
            commands.entity(entity).despawn();
        }
    }
}

/// Recompute priority in the current observer frame. An off-screen margin
/// prefetches nearby neighbors, but visible tiles always come first.
#[expect(
    clippy::too_many_arguments,
    reason = "Bevy injects separate ECS resources and camera queries"
)]
fn stream(
    mut commands: Commands,
    server: Res<AssetServer>,
    config: Res<GaiaPlugin>,
    time: Res<Time<Real>>,
    observer: Option<Res<Observer>>,
    mut terrain: ResMut<Terrain>,
    eyes: Query<(&Camera, &Frustum), With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Terrain {
        atlas,
        spatial,
        requests,
        cache_hits,
        evictions,
        loads,
        load_seconds,
        max_load_seconds,
        loaded,
        jobs,
        retry,
        bytes_read,
        rebakes,
        failures,
        fallbacks,
        ..
    } = &mut *terrain;
    let (Some(index), Some(observer)) = (atlas, observer) else {
        return;
    };
    let mut priority = Vec::new();
    let mut pixels = 0.;
    for (cam, _) in &eyes {
        if cam.is_active {
            pixels = f64::max(
                pixels,
                cam.physical_viewport_size().map_or(540, |v| v.y) as f64
                    * cam.clip_from_view().y_axis.y as f64
                    * 0.5,
            );
        }
    }
    let mut head = observer.position;
    head.h += 1.6;
    spatial.visit(
        head,
        observer.origin,
        |center, radius| {
            let sphere = Sphere {
                center: Vec3::from(center).into(),
                radius,
            };
            eyes.iter()
                .any(|(c, f)| c.is_active && f.intersects_sphere(&sphere, false))
        },
        |id, visible, distance| priority.push((id, !visible, distance)),
    );
    priority.sort_unstable_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
    priority.truncate(config.max_tiles);
    // Dropping the Bevy task cancels further processing. A fetch already
    // submitted to the browser may still complete at the transport layer.
    jobs.retain(|k, _| priority.iter().any(|p| p.0 == *k));
    retry.retain(|_, until| *until > time.elapsed_secs_f64());
    let mut cpu = 0;
    let mut gpu = 0;
    let mut admitted = Vec::new();
    for (id, hidden, _) in priority {
        let e = &index.tiles[id];
        *requests += 1;
        *cache_hits += u64::from(loaded.contains_key(&id));
        if let Some(result) = jobs.get_mut(&id).and_then(check_ready) {
            jobs.remove(&id);
            match result {
                Ok(data) => {
                    if loaded.contains_key(&id) {
                        *rebakes += 1
                    } else {
                        *bytes_read += data.transferred;
                        let seconds = time.elapsed_secs_f64() - data.issued;
                        *loads += 1;
                        *load_seconds += seconds;
                        *max_load_seconds = max_load_seconds.max(seconds);
                        *fallbacks += usize::from(data.fallback);
                    }
                    remove(&mut commands, loaded, id);
                    loaded.insert(
                        id,
                        upload(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            data,
                            observer.debug_lod,
                        ),
                    );
                }
                Err(err) => {
                    *failures += 1;
                    warn!("{}: {err}", e.id);
                    retry.insert(id, time.elapsed_secs_f64() + 10.);
                }
            }
        }
        let old = loaded.get_mut(&id);
        if let Some(chunk) = old {
            if cpu + chunk.cpu > config.cpu_bytes || gpu + chunk.gpu > config.gpu_bytes {
                // Avoid repeated requests until the working set changes.
                retry.insert(id, time.elapsed_secs_f64() + 5.);
                continue;
            }
            cpu += chunk.cpu;
            gpu += chunk.gpu;
            admitted.push(id);
            if chunk.placement != Some((observer.origin, hidden)) {
                chunk.placement = Some((observer.origin, hidden));
                let transform =
                    Transform::from_translation(Vec3::from_array(e.center.local(observer.origin)))
                        .with_rotation(Quat::from_array(e.center.orientation(observer.origin)));
                for &entity in &chunk.entities {
                    commands.entity(entity).insert((
                        transform,
                        GlobalTransform::from(transform),
                        if hidden {
                            Visibility::Hidden
                        } else {
                            Visibility::Visible
                        },
                    ));
                }
            }
        }
        let old = loaded.get(&id);
        let step = e.lod(observer.position, old.map_or(1, |c| c.step), pixels);
        if jobs.len() >= if cfg!(target_arch = "wasm32") { 1 } else { 3 }
            || jobs.contains_key(&id)
            || retry.contains_key(&id)
            || old.is_some_and(|c| c.step == step && c.debug == observer.debug_lod)
        {
            continue;
        }
        let cache = old.map(|c| c.tile.clone());
        let server = server.clone();
        let path = format!("{}/{}.json.gz", config.directory, e.id);
        let backup = format!("{}/fallback/{}.json.gz", config.directory, e.id);
        let issued = time.elapsed_secs_f64();
        jobs.insert(
            id,
            AsyncComputeTaskPool::get().spawn(async move {
                let ((tile, transferred), fallback) = match cache {
                    Some(tile) => ((tile, 0), false),
                    None => match fetch_tile(&server, &path).await {
                        Ok(file) => (file, false),
                        Err(error) => {
                            let file = fetch_tile(&server, &backup)
                                .await
                                .map_err(|err| format!("{error}, fallback: {err}"))?;
                            warn!("{path}: {error}, using terrain-only backup");
                            (file, true)
                        }
                    },
                };
                Ok(Prepared {
                    issued,
                    transferred,
                    fallback,
                    meshes: tile.meshes(step),
                    tile,
                    step,
                })
            }),
        );
    }
    let expired: Vec<_> = loaded
        .keys()
        .copied()
        .filter(|id| !admitted.contains(id))
        .collect();
    *evictions += expired.len() as u64;
    for id in expired {
        remove(&mut commands, loaded, id)
    }
}
