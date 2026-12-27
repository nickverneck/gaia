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
mod parents;
mod surface;
use bevy::render::{renderer::RenderDevice, settings::WgpuFeatures};
use gaia_core::{Geo, Geometry, Kind, MeshOptions, Shoreline, Tile, World as Atlas};

/// Select at startup. The application owns quality policy across SDKs.
#[derive(Clone, Copy, Debug)]
pub struct Layers {
    pub imagery: bool,
    pub facades: bool,
    pub vegetation: bool,
    pub maritime: bool,
    pub advanced: bool,
    pub corrections: bool,
    pub compressed: bool,
}
impl Default for Layers {
    fn default() -> Self {
        Self {
            imagery: true,
            facades: true,
            vegetation: true,
            maritime: true,
            advanced: true,
            corrections: false,
            compressed: true,
        }
    }
}
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

#[derive(Resource, Clone)]
pub struct GaiaPlugin {
    pub layers: Layers,
    pub directory: String,
    pub max_tiles: usize,
    pub cpu_bytes: usize,
    pub gpu_bytes: usize,
}
impl Default for GaiaPlugin {
    fn default() -> Self {
        Self {
            layers: Layers::default(),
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
    ndvi: Option<Arc<[u8]>>,
    shore: Arc<Shoreline>,
    photo: Option<(Handle<Image>, usize)>,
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
    ndvi: Option<Arc<[u8]>>,
    shore: Arc<Shoreline>,
    photo: Option<Image>,
    reused: Option<(Handle<Image>, usize)>,
    issued: f64,
    transferred: usize,
    fallback: bool,
    tile: Arc<Tile>,
    meshes: Vec<Batch>,
    step: usize,
}

type Job<T> = Task<Result<T, String>>;
#[derive(Resource, Default)]
pub struct Terrain {
    parents: parents::Parents,
    loading: Option<Job<(Atlas, BTreeSet<usize>)>>,
    corrected: BTreeSet<usize>,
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
    /// All resident parts with this stable ID, including visually suppressed parts.
    /// A feature spanning multiple tiles may be only partially loaded.
    pub fn feature_parts<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = &'a gaia_core::Feature> {
        self.loaded
            .values()
            .flat_map(|c| c.tile.features.iter())
            .filter(move |f| f.id == id)
    }
    pub fn sample(&self, p: Geo) -> Option<f64> {
        self.loaded.values().find_map(|c| c.tile.sample(p))
    }
    /// Geographic conditions at a water level in the package's vertical datum.
    /// Missing tiles, unknown samples and a datum mismatch return None.
    pub fn boundary(&self, p: Geo, level: f64, datum: &str) -> Option<gaia_core::Boundary> {
        Shoreline::boundary(
            self.loaded
                .values()
                .map(|c| (c.tile.as_ref(), c.shore.as_ref())),
            p,
            level,
            datum,
        )
    }
    pub fn resident_batches(&self) -> usize {
        self.loaded
            .values()
            .map(|c| c.entities.len())
            .sum::<usize>()
            + self.parents.parts()
    }
    pub fn tile_count(&self) -> usize {
        self.loaded.len()
    }
    pub fn in_flight(&self) -> usize {
        self.jobs.len() + self.parents.pending()
    }
    pub fn triangles(&self) -> usize {
        self.loaded.values().map(|c| c.triangles).sum::<usize>() + self.parents.triangles()
    }
    pub fn resident(&self) -> (usize, usize) {
        self.loaded
            .values()
            .fold(self.parents.resident(), |(cpu, gpu), c| {
                (cpu + c.cpu, gpu + c.gpu)
            })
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

fn merge(base: &[u8], overlay: Option<&[u8]>) -> Result<(Atlas, BTreeSet<usize>), String> {
    use sha2::{Digest, Sha256};
    let mut index = Atlas::decode(base)?;
    let mut changed = BTreeSet::new();
    if let Some(bytes) = overlay {
        let message: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if message["base_sha256"] != format!("{:x}", Sha256::digest(base)) {
            return Err("corrections refer to a different base index".into());
        }
        let overlay = Atlas::decode(bytes)?;
        for entry in overlay.tiles {
            let i = index
                .tiles
                .iter()
                .position(|t| t.id == entry.id)
                .ok_or("unknown correction tile")?;
            let t = &index.tiles[i];
            if !changed.insert(i) || t.center != entry.center || t.bounds != entry.bounds {
                return Err("duplicate or displaced correction tile".into());
            }
            index.tiles[i] = entry;
        }
        index.sources.extend(overlay.sources);
    }
    Ok((index, changed))
}

fn load_index(server: Res<AssetServer>, config: Res<GaiaPlugin>, mut terrain: ResMut<Terrain>) {
    let server = server.clone();
    let path = format!("{}/index.json", config.directory);
    let patch = config
        .layers
        .corrections
        .then(|| format!("{}/corrections/index.json", config.directory));
    terrain.loading = Some(AsyncComputeTaskPool::get().spawn(async move {
        let base = read(&server, &path).await?;
        let overlay = match patch {
            Some(name) => Some(read(&server, &name).await?),
            None => None,
        };
        merge(&base, overlay.as_deref())
    }));
}
fn finish_index(mut commands: Commands, mut terrain: ResMut<Terrain>) {
    let Some(result) = terrain.loading.as_mut().and_then(check_ready) else {
        return;
    };
    terrain.loading = None;
    match result {
        Ok((index, changed)) => {
            terrain.corrected = changed;
            terrain.parents.init(&index);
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

/// Keep positions unquantized across tile seams. Compress display attributes
/// and narrow indices in the same task that builds the geometry.
struct Batch {
    mesh: Mesh,
    class: Kind,
    bytes: usize,
    triangles: usize,
}
impl From<Geometry> for Batch {
    fn from(g: Geometry) -> Self {
        let count = g.positions.len();
        let triangles = g.indices.len() / 3;
        let bytes = count * 16
            + g.color.len() * 4
            + g.uv.len() * 8
            + g.indices.len() * if count <= 65535 { 2 } else { 4 };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, g.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, g.normals);
        mesh.compress_normals().expect("Gaia Float32x3 normals");
        if !g.uv.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, g.uv);
        }
        if !g.color.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, g.color);
            mesh.quantize_colors(bevy::mesh::AttributeQuantization::Unorm8)
                .expect("Gaia Float32x4 colors");
        }
        mesh.insert_indices(Indices::U32(g.indices));
        mesh.compress_indices();
        Self {
            mesh,
            class: g.class,
            triangles,
            bytes,
        }
    }
}

fn upload(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    facade: &Handle<Image>,
    data: Prepared,
    debug: bool,
) -> Chunk {
    let photo = data.reused.or_else(|| {
        data.photo.map(|image| {
            let cost = image.data.as_ref().map_or(0, Vec::len);
            (images.add(image), cost)
        })
    });
    let mut chunk = Chunk {
        gpu: photo.as_ref().map_or(0, |(_, n)| *n),
        photo,
        cpu: data.tile.resident_bytes()
            + data.shore.resident_bytes()
            + data.ndvi.as_ref().map_or(0, |v| v.len()),
        ndvi: data.ndvi,
        shore: data.shore,
        entities: Vec::new(),
        placement: None,
        step: data.step,
        tile: data.tile,
        triangles: 0,
        debug,
    };
    for g in data.meshes {
        chunk.gpu += g.bytes;
        chunk.triangles += g.triangles;
        let mesh = g.mesh;
        let texture = match g.class {
            Kind::Building if mesh.contains_attribute(Mesh::ATTRIBUTE_UV_0) => Some(facade.clone()),
            Kind::Terrain if !debug => chunk.photo.as_ref().map(|(h, _)| h.clone()),
            _ => None,
        };
        let material = StandardMaterial {
            base_color: if texture.is_some() {
                Color::WHITE
            } else {
                palette(g.class, debug, data.step)
            },
            base_color_texture: texture,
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
    mut images: ResMut<Assets<Image>>,
    mut facade: Local<Option<Handle<Image>>>,
    device: Res<RenderDevice>,
) {
    let Terrain {
        atlas,
        spatial,
        parents,
        corrected,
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
    let facade = facade.get_or_insert_with(|| images.add(surface::facade()));
    let source = index.sources.iter().find(|s| s.id == "naip");
    let layers = config.layers;
    let bc1 = layers.compressed
        && source.is_some_and(|s| s.bc1)
        && device
            .features()
            .contains(WgpuFeatures::TEXTURE_COMPRESSION_BC);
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
    let all = &priority;
    let priority = &all[..all.len().min(config.max_tiles)];
    // Dropping the Bevy task cancels further processing. A fetch already
    // submitted to the browser may still complete at the transport layer.
    jobs.retain(|k, _| priority.iter().any(|p| p.0 == *k));
    retry.retain(|_, until| *until > time.elapsed_secs_f64());
    let mut cpu = 0;
    let mut gpu = 0;
    let mut admitted = Vec::new();
    for &(id, hidden, _) in priority {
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
                            &mut images,
                            facade,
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
        if jobs.len() >= if cfg!(target_arch = "wasm32") { 2 } else { 3 }
            || jobs.contains_key(&id)
            || retry.contains_key(&id)
            || old.is_some_and(|c| c.step == step && c.debug == observer.debug_lod)
        {
            continue;
        }
        let cache = old.map(|c| (c.tile.clone(), c.shore.clone()));
        let reused = old.and_then(|c| c.photo.clone());
        let image_path = format!("{}/imagery/{}", config.directory, e.id);
        let mut ndvi = old.and_then(|c| c.ndvi.clone());
        let fetch_mask = source.is_some() && layers.vegetation && old.is_none();
        let fetch_photo = source.is_some() && layers.imagery && old.is_none();
        let server = server.clone();
        let dir = if corrected.contains(&id) {
            format!("{}/corrections", config.directory)
        } else {
            config.directory.clone()
        };
        let path = format!("{}/{}.json.gz", dir, e.id);
        let backup = format!("{}/fallback/{}.json.gz", dir, e.id);
        let issued = time.elapsed_secs_f64();
        jobs.insert(
            id,
            AsyncComputeTaskPool::get().spawn(async move {
                let ((tile, mut transferred), fallback, shore) = match cache {
                    Some((tile, shore)) => ((tile, 0), false, Some(shore)),
                    None => match fetch_tile(&server, &path).await {
                        Ok(file) => (file, false, None),
                        Err(error) => {
                            let file = fetch_tile(&server, &backup)
                                .await
                                .map_err(|err| format!("{error}, fallback: {err}"))?;
                            warn!("{path}: {error}, using terrain-only backup");
                            (file, true, None)
                        }
                    },
                };
                let shore = shore.unwrap_or_else(|| Arc::new(Shoreline::new(&tile, 0.)));
                // Overlap independent HTTP reads. The browser still executes decode
                // work on its main thread, so keep the job count small there.
                let (image, mask) = bevy::tasks::futures_lite::future::zip(
                    async {
                        if fetch_photo && tile.heights.iter().flatten().any(|h| *h >= 0.) {
                            surface::photo(&server, &image_path, bc1).await
                        } else {
                            (None, 0)
                        }
                    },
                    async {
                        if fetch_mask && tile.heights.iter().flatten().any(|h| *h > 0.5) {
                            read(&server, &format!("{image_path}.ndvi.raw")).await.ok()
                        } else {
                            None
                        }
                    },
                )
                .await;
                let (photo, n) = image;
                transferred += n;
                if let Some(bytes) = mask {
                    transferred += bytes.len();
                    if bytes.len() == 4096 {
                        ndvi = Some(Arc::from(bytes));
                    }
                }
                let options = MeshOptions {
                    drape: photo.is_some() || reused.is_some(),
                    facades: layers.facades,
                    coastal: layers.advanced,
                    show_all: !layers.maritime,
                };
                let mut meshes = tile.render_meshes(step, options);
                if let Some(g) = ndvi.as_ref().and_then(|v| tile.canopy(v, step)) {
                    meshes.push(g);
                }
                Ok(Prepared {
                    ndvi,
                    shore,
                    photo,
                    reused,
                    issued,
                    transferred,
                    fallback,
                    meshes: meshes.into_iter().map(Batch::from).collect(),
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

    if layers.advanced && !index.parents.is_empty() {
        let before = parents.transferred;
        parents.update(
            index,
            &server,
            &config,
            &mut commands,
            &mut meshes,
            &mut materials,
            &observer,
            all,
            loaded,
            corrected,
            config.cpu_bytes - cpu,
            config.gpu_bytes - gpu,
            time.elapsed_secs_f64(),
        );
        *bytes_read += parents.transferred - before;
    }
}
