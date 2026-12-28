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
#[cfg(any(target_arch = "wasm32", test))]
mod browser;
mod detail;
mod parents;
mod queue;
mod surface;
use bevy::render::{renderer::RenderDevice, settings::WgpuFeatures};
use gaia_core::{Geo, Geometry, Kind, MeshOptions, Shoreline, Tile, World as Atlas};

/// Soft per-update allowance for synchronous leaf decoding and mesh preparation.
/// An individual stage can overrun the allowance. Zero permits one stage per update.
/// Only the browser uses this setting. The host can change it while streaming.
#[cfg(target_arch = "wasm32")]
#[derive(Resource)]
pub struct BrowserBudget(pub std::time::Duration);

#[cfg(target_arch = "wasm32")]
impl Default for BrowserBudget {
    fn default() -> Self {
        Self(std::time::Duration::from_millis(5))
    }
}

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
        #[cfg(target_arch = "wasm32")]
        app.init_resource::<BrowserBudget>();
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
    details: detail::Details,
    ground: Option<Handle<StandardMaterial>>,
    shore: Arc<Shoreline>,
    tile: Arc<Tile>,
    entities: Vec<Entity>,
    step: usize,
    cpu: usize,
    gpu: usize,
    triangles: usize,
    debug: Option<bool>,
    placement: Option<(Geo, bool)>,
}
struct Prepared {
    shore: Arc<Shoreline>,
    photo: bool,
    vegetation: bool,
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
    queue: queue::LeafQueue,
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
    pub detail_failures: usize,
    pub fallbacks: usize,
}
impl Terrain {
    /// Leaf decode, largest individual decode and mesh/shore work since last update, in ms.
    #[cfg(target_arch = "wasm32")]
    pub fn browser_work_ms(&self) -> [f64; 3] {
        let w = self.queue.browser.work();
        [w.decode, w.largest_decode, w.mesh].map(|d| d.as_secs_f64() * 1000.)
    }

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
            .map(|c| c.entities.len() + usize::from(c.details.entity().is_some()))
            .sum::<usize>()
            + self.parents.parts()
    }
    pub fn tile_count(&self) -> usize {
        self.loaded.len()
    }
    pub fn in_flight(&self) -> usize {
        self.pending_terrain() + self.parents.pending() + self.pending_detail()
    }
    pub fn pending_terrain(&self) -> usize {
        self.jobs.len()
    }
    /// Includes queued optional work even before a request slot becomes free.
    pub fn pending_detail(&self) -> usize {
        self.loaded.values().map(|c| c.details.pending()).sum()
    }
    pub fn photo_count(&self) -> usize {
        self.loaded
            .values()
            .filter(|c| c.details.textured())
            .count()
    }
    pub fn triangles(&self) -> usize {
        self.loaded
            .values()
            .map(|c| c.triangles + c.details.triangles())
            .sum::<usize>()
            + self.parents.triangles()
    }
    pub fn resident(&self) -> (usize, usize) {
        self.loaded
            .values()
            .fold(self.parents.resident(), |(cpu, gpu), c| {
                let (mask, detail) = c.details.resident();
                (cpu + c.cpu + mask, gpu + c.gpu + detail)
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
    facade: bool,
    bytes: usize,
    triangles: usize,
}
impl From<Geometry> for Batch {
    fn from(g: Geometry) -> Self {
        Self::pack(
            g,
            cfg!(all(target_arch = "wasm32", feature = "shared-web-layout")),
        )
    }
}

impl Batch {
    fn pack(mut g: Geometry, shared_layout: bool) -> Self {
        // WebGL links a new PBR program for each combination of optional
        // attributes. Keep material intent separate from the shared layout.
        let facade = g.class == Kind::Building && !g.uv.is_empty();
        let count = g.positions.len();
        if shared_layout && g.uv.is_empty() && count > 0 {
            // These materials have no texture. Give the UV encoder a unit range.
            g.uv.resize(count, [0.; 2]);
            g.uv[0] = [1.; 2];
        }
        let triangles = g.indices.len() / 3;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, g.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, g.normals);
        mesh.compress_normals().expect("Gaia Float32x3 normals");
        if !g.uv.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, g.uv);
            if shared_layout {
                mesh.compress_uv0()
                    .expect("Gaia Float32x2 texture coordinates");
            }
        }
        if !g.color.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, g.color);
            mesh.quantize_colors(bevy::mesh::AttributeQuantization::Unorm8)
                .expect("Gaia Float32x4 colors");
        } else if shared_layout {
            // White leaves the material and imagery unchanged. Allocate packed
            // bytes directly, avoiding a temporary float color per vertex.
            let mut attr = Mesh::ATTRIBUTE_COLOR;
            attr.format = bevy::render::render_resource::VertexFormat::Unorm8x4;
            mesh.insert_attribute(
                attr,
                bevy::mesh::VertexAttributeValues::Unorm8x4(vec![[255; 4]; count]),
            );
        }
        mesh.insert_indices(Indices::U32(g.indices));
        mesh.compress_indices();
        let bytes = mesh.get_vertex_buffer_size() + mesh.get_index_buffer_bytes().unwrap().len();
        Self {
            mesh,
            class: g.class,
            facade,
            triangles,
            bytes,
        }
    }
}

fn upload(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    facade: &Handle<Image>,
    data: Prepared,
    previous: Option<detail::Details>,
) -> Chunk {
    let mut chunk = Chunk {
        gpu: 0,
        details: previous.unwrap_or_else(|| detail::Details::new(data.photo, data.vegetation)),
        ground: None,
        cpu: data.tile.resident_bytes() + data.shore.resident_bytes(),
        shore: data.shore,
        entities: Vec::new(),
        placement: None,
        step: data.step,
        tile: data.tile,
        triangles: 0,
        debug: None,
    };
    for g in data.meshes {
        chunk.gpu += g.bytes;
        chunk.triangles += g.triangles;
        let mesh = g.mesh;
        let texture = g.facade.then(|| facade.clone());
        let material = StandardMaterial {
            base_color: if texture.is_some() {
                Color::WHITE
            } else {
                palette(g.class, false, data.step)
            },
            base_color_texture: texture,
            perceptual_roughness: 0.91,
            ..default()
        };
        let handle = materials.add(material);
        if g.class == Kind::Terrain {
            chunk.ground = Some(handle.clone());
        }
        // The SDK's reverse-Z XR projection uses a 1 km CPU far plane.
        // Perform the sphere test for both eyes ourselves without that limit.
        chunk.entities.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(handle),
                    NoFrustumCulling,
                ))
                .id(),
        );
    }
    chunk
}

fn remove(
    commands: &mut Commands,
    loaded: &mut BTreeMap<usize, Chunk>,
    id: usize,
) -> Option<detail::Details> {
    let mut c = loaded.remove(&id)?;
    for entity in c.entities {
        commands.entity(entity).despawn();
    }
    c.details.detach(commands);
    Some(c.details)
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
    #[cfg(target_arch = "wasm32")] budget: Res<BrowserBudget>,
) {
    let Terrain {
        queue,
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
        detail_failures,
        fallbacks,
        ..
    } = &mut *terrain;
    let (Some(index), Some(observer)) = (atlas, observer) else {
        return;
    };
    #[cfg(target_arch = "wasm32")]
    queue.browser.next_frame(budget.0);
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
    // Stagger the first material uploads. Filling the whole browser queue
    // immediately puts several first-use rendering costs on the same frame.
    let leaf_slots = if cfg!(target_arch = "wasm32") && *loads < 4 {
        2
    } else {
        queue::LEAF_SLOTS
    };
    for &(id, _, _) in priority {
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
                    let previous = remove(&mut commands, loaded, id);
                    loaded.insert(
                        id,
                        upload(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            facade,
                            data,
                            previous,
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
        }
        let old = loaded.get(&id);
        let step = e.lod(observer.position, old.map_or(1, |c| c.step), pixels);
        if jobs.len() >= leaf_slots
            || jobs.contains_key(&id)
            || retry.contains_key(&id)
            || old.is_some_and(|c| c.step == step)
        {
            continue;
        }
        let cache = old.map(|c| (c.tile.clone(), c.shore.clone()));
        let fetch_mask = source.is_some() && layers.vegetation;
        let fetch_photo = source.is_some() && layers.imagery;
        let server = server.clone();
        let dir = if corrected.contains(&id) {
            format!("{}/corrections", config.directory)
        } else {
            config.directory.clone()
        };
        let path = format!("{}/{}.json.gz", dir, e.id);
        let backup = format!("{}/fallback/{}.json.gz", dir, e.id);
        let issued = time.elapsed_secs_f64();
        let queue = queue.clone();
        jobs.insert(
            id,
            AsyncComputeTaskPool::get().spawn(async move {
                let ((tile, transferred), fallback, shore) = match cache {
                    Some((tile, shore)) => ((tile, 0), false, Some(shore)),
                    None => match queue.fetch(&server, &path).await {
                        Ok(file) => (file, false, None),
                        Err(error) => {
                            let file = queue
                                .fetch(&server, &backup)
                                .await
                                .map_err(|err| format!("{error}, fallback: {err}"))?;
                            warn!("{path}: {error}, using terrain-only backup");
                            (file, true, None)
                        }
                    },
                };
                let build = || {
                    let shore = shore.unwrap_or_else(|| Arc::new(Shoreline::new(&tile, 0.)));
                    let photo = fetch_photo && tile.heights.iter().flatten().any(|h| *h >= 0.);
                    let vegetation = fetch_mask && tile.heights.iter().flatten().any(|h| *h > 0.5);
                    let options = MeshOptions {
                        drape: photo,
                        facades: layers.facades,
                        coastal: layers.advanced,
                        show_all: !layers.maritime,
                    };
                    let meshes = tile.render_meshes(step, options);
                    Prepared {
                        shore,
                        photo,
                        vegetation,
                        issued,
                        transferred,
                        fallback,
                        meshes: meshes.into_iter().map(Batch::from).collect(),
                        tile,
                        step,
                    }
                };
                Ok(queue.prepare(build).await)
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
        remove(&mut commands, loaded, id);
    }

    let mut pass = detail::Pass::new(
        loaded,
        config.cpu_bytes - cpu,
        config.gpu_bytes - gpu,
        queue.clone(),
    );
    for &(id, hidden, _) in priority {
        let Some(chunk) = loaded.get_mut(&id) else {
            continue;
        };
        let e = &index.tiles[id];
        pass.update(
            chunk,
            &server,
            &config.directory,
            &e.id,
            bc1,
            observer.debug_lod,
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut images,
        );
        if chunk.placement != Some((observer.origin, hidden)) {
            chunk.placement = Some((observer.origin, hidden));
            let transform =
                Transform::from_translation(Vec3::from_array(e.center.local(observer.origin)))
                    .with_rotation(Quat::from_array(e.center.orientation(observer.origin)));
            for entity in chunk.entities.iter().copied().chain(chunk.details.entity()) {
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
    *bytes_read += pass.transferred;
    *detail_failures += pass.failures;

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
            pass.cpu,
            pass.gpu,
            time.elapsed_secs_f64(),
        );
        *bytes_read += parents.transferred - before;
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    fn triangle(class: Kind, textured: bool, colored: bool) -> Geometry {
        Geometry {
            class,
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]],
            normals: vec![[0., 1., 0.]; 3],
            indices: vec![0, 2, 1],
            uv: if textured {
                vec![[0., 0.], [0.25, 1.5], [12., 9.]]
            } else {
                vec![]
            },
            color: if colored {
                vec![[1., 0., 0., 1.]; 3]
            } else {
                vec![]
            },
        }
    }

    #[test]
    fn web_layout_preserves_material_intent_and_geometry() {
        for (kind, textured, colored) in [
            (Kind::Road, false, false),
            (Kind::Building, false, false),
            (Kind::Terrain, true, false),
            (Kind::Vegetation, false, true),
            (Kind::Building, true, true),
        ] {
            let compact = Batch::pack(triangle(kind, textured, colored), false);
            let web = Batch::pack(triangle(kind, textured, colored), true);
            assert_eq!(web.facade, kind == Kind::Building && textured);
            assert_eq!(web.facade, compact.facade);
            assert_eq!(web.bytes, 3 * 24 + 6);
            let stride = 16 + usize::from(textured) * 8 + usize::from(colored) * 4;
            assert_eq!(compact.bytes, 3 * stride + 6);
            assert_eq!(
                web.mesh.get_index_buffer_bytes(),
                compact.mesh.get_index_buffer_bytes()
            );
            for attr in [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL] {
                assert_eq!(web.mesh.attribute(attr), compact.mesh.attribute(attr));
            }
            let Some(VertexAttributeValues::Unorm8x4(colors)) =
                web.mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!("expected packed colors");
            };
            assert_eq!(
                *colors,
                [if colored { [255, 0, 0, 255] } else { [255; 4] }; 3]
            );
            let Some(VertexAttributeValues::Unorm16x2(uv)) =
                web.mesh.attribute(Mesh::ATTRIBUTE_UV_0)
            else {
                panic!("expected packed UVs");
            };
            let range = web.mesh.final_uv_ranges[0].unwrap();
            if textured {
                // Facades repeat beyond [0,1]. A clamped UV would lose entire floors.
                let extent = range.max - range.min;
                let decoded = range.min + extent * Vec2::from_array(uv[1].map(f32::from)) / 65535.;
                assert!(
                    (decoded - Vec2::new(0.25, 1.5))
                        .abs()
                        .cmple(extent / 65535.)
                        .all()
                );
                assert_eq!(range.max, Vec2::new(12., 9.));
            }
        }
    }
}
