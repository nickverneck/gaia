//! Optional per-leaf work. A stalled texture cannot occupy a terrain or mask slot.
//! The leaf owns its requests, including through a mesh LOD replacement.
use super::*;

enum Request<T> {
    Queued,
    Active(Task<T>),
    Done,
}
impl<T: Send + 'static> Request<T> {
    fn new(enabled: bool) -> Self {
        if enabled { Self::Queued } else { Self::Done }
    }

    fn advance(&mut self, slots: &mut usize, start: impl FnOnce() -> Task<T>) -> Option<T> {
        match self {
            Self::Queued if *slots > 0 => {
                *slots -= 1;
                *self = Self::Active(start());
            }
            Self::Active(job) => {
                let value = check_ready(job)?;
                *self = Self::Done;
                *slots += 1;
                return Some(value);
            }
            _ => {}
        }
        None
    }
}

struct Canopy {
    entity: Entity,
    bytes: usize,
    triangles: usize,
}

pub(super) struct Details {
    image: Request<(Option<Image>, usize)>,
    mask: Request<Option<Vec<u8>>>,
    texture: Option<(Handle<Image>, usize)>,
    ndvi: Option<Vec<u8>>,
    canopy: Option<Canopy>,
    rebuild: bool,
}

impl Details {
    pub fn new(photo: bool, vegetation: bool) -> Self {
        Self {
            image: Request::new(photo),
            mask: Request::new(vegetation),
            texture: None,
            ndvi: None,
            canopy: None,
            rebuild: false,
        }
    }
    pub fn pending(&self) -> usize {
        usize::from(!matches!(self.image, Request::Done))
            + usize::from(!matches!(self.mask, Request::Done))
    }
    pub fn textured(&self) -> bool {
        self.texture.is_some()
    }
    pub fn entity(&self) -> Option<Entity> {
        self.canopy.as_ref().map(|c| c.entity)
    }
    pub fn triangles(&self) -> usize {
        self.canopy.as_ref().map_or(0, |c| c.triangles)
    }
    pub fn resident(&self) -> (usize, usize) {
        (
            self.ndvi.as_ref().map_or(0, Vec::len),
            self.texture.as_ref().map_or(0, |v| v.1) + self.canopy.as_ref().map_or(0, |c| c.bytes),
        )
    }
    pub fn detach(&mut self, commands: &mut Commands) {
        if let Some(c) = self.canopy.take() {
            commands.entity(c.entity).despawn();
        }
        self.rebuild = self.ndvi.is_some();
    }
}

pub(super) struct Pass {
    queue: queue::LeafQueue,
    images: usize,
    masks: usize,
    pub cpu: usize,
    pub gpu: usize,
    pub transferred: usize,
    pub failures: usize,
}
impl Pass {
    pub fn new(
        loaded: &BTreeMap<usize, Chunk>,
        cpu: usize,
        gpu: usize,
        queue: queue::LeafQueue,
    ) -> Self {
        let mut pass = Self {
            queue,
            images: queue::LEAF_SLOTS,
            masks: queue::LEAF_SLOTS,
            cpu,
            gpu,
            transferred: 0,
            failures: 0,
        };
        for c in loaded.values() {
            pass.images -= usize::from(matches!(c.details.image, Request::Active(_)));
            pass.masks -= usize::from(matches!(c.details.mask, Request::Active(_)));
        }
        pass
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Borrow stream resources for one admitted leaf"
    )]
    pub fn update(
        &mut self,
        chunk: &mut Chunk,
        server: &AssetServer,
        dir: &str,
        id: &str,
        bc1: bool,
        debug: bool,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) {
        let d = &mut chunk.details;
        let mut refresh = chunk.debug != Some(debug);
        if let Some((image, n)) = d.image.advance(&mut self.images, || {
            let path = format!("{dir}/imagery/{id}");
            let server = server.clone();
            let queue = self.queue.clone();
            AsyncComputeTaskPool::get().spawn(async move { queue.photo(&server, &path, bc1).await })
        }) {
            self.transferred += n;
            if let Some(image) = image {
                let cost = image.data.as_ref().map_or(0, Vec::len);
                if cost <= self.gpu {
                    d.texture = Some((images.add(image), cost));
                    refresh = true;
                }
            } else {
                self.failures += 1;
            }
        }
        // Always account in visible priority order after admitting all physical leaves.
        if let Some((_, n)) = d.texture.as_ref() {
            if *n > self.gpu {
                d.texture = None;
                refresh = true;
            } else {
                self.gpu -= n;
            }
        }
        if refresh {
            chunk.debug = Some(debug);
            if let Some(mut mat) = chunk.ground.as_ref().and_then(|h| materials.get_mut(h)) {
                mat.base_color_texture = d.texture.as_ref().filter(|_| !debug).map(|v| v.0.clone());
                mat.base_color = if mat.base_color_texture.is_some() {
                    Color::WHITE
                } else {
                    palette(Kind::Terrain, debug, chunk.step)
                };
            }
        }

        if let Some(bytes) = d.mask.advance(&mut self.masks, || {
            let path = format!("{dir}/imagery/{id}.ndvi.raw");
            let server = server.clone();
            let queue = self.queue.clone();
            AsyncComputeTaskPool::get().spawn(async move { queue.mask(&server, &path).await })
        }) {
            self.transferred += bytes.as_ref().map_or(0, Vec::len);
            d.ndvi = bytes.filter(|v| v.len() == 4096);
            self.failures += usize::from(d.ndvi.is_none());
            d.rebuild = d.ndvi.is_some();
        }
        if let Some(mask) = &d.ndvi {
            if mask.len() > self.cpu {
                d.ndvi = None;
                d.detach(commands);
                return;
            }
            self.cpu -= mask.len();
            // At most 256 candidates. Only regenerate on mask arrival or mesh replacement.
            if std::mem::take(&mut d.rebuild)
                && let Some(g) = chunk.tile.canopy(mask, chunk.step)
            {
                let batch = Batch::from(g);
                if batch.bytes <= self.gpu {
                    let entity = commands
                        .spawn((
                            Mesh3d(meshes.add(batch.mesh)),
                            MeshMaterial3d(materials.add(StandardMaterial {
                                base_color: palette(Kind::Vegetation, false, chunk.step),
                                perceptual_roughness: 0.91,
                                ..default()
                            })),
                            NoFrustumCulling,
                        ))
                        .id();
                    d.canopy = Some(Canopy {
                        entity,
                        bytes: batch.bytes,
                        triangles: batch.triangles,
                    });
                    chunk.placement = None;
                }
            }
        }
        if let Some(c) = &d.canopy {
            if c.bytes > self.gpu {
                d.detach(commands);
                d.rebuild = false;
            } else {
                self.gpu -= c.bytes;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_work_waits_for_capacity_and_returns_its_slot_once() {
        let mut slots = 0;
        let mut req = Request::<usize>::new(true);
        assert_eq!(req.advance(&mut slots, || panic!("no capacity")), None);
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(1).build();
        slots = 1;
        assert_eq!(req.advance(&mut slots, || pool.spawn(async { 42 })), None);
        assert_eq!(slots, 0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(result) = req.advance(&mut slots, || panic!("duplicate request")) {
                assert_eq!(result, 42);
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(req.advance(&mut slots, || panic!("already done")), None);
        assert_eq!(slots, 1);
    }

    #[test]
    fn budget_pressure_releases_visual_resources_without_losing_the_leaf() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        let server = app.world().resource::<AssetServer>().clone();
        let tile = Arc::new(Tile {
            bounds: gaia_core::Bounds {
                south: 21.30,
                north: 21.31,
                west: -157.87,
                east: -157.86,
            },
            center: Geo::new(21.305, -157.865, 0.),
            heights: vec![Some(3.); 81],
            cells: 8,
            features: vec![],
            datum: "MSL".into(),
            source: String::new(),
        });
        let mut materials = Assets::<StandardMaterial>::default();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut details = Details::new(false, false);
        details.texture = Some((Handle::default(), 500));
        details.ndvi = Some(vec![200; 4096]);
        details.rebuild = true;
        let mut terrain = Terrain::default();
        let mut commands = app.world_mut().commands();
        let prepared = Prepared {
            meshes: tile.meshes(1).into_iter().map(Batch::from).collect(),
            shore: Arc::new(Shoreline::new(&tile, 0.)),
            tile: tile.clone(),
            step: 1,
            photo: true,
            vegetation: true,
            issued: 0.,
            transferred: 0,
            fallback: false,
        };
        let chunk = upload(
            &mut commands,
            &mut meshes,
            &mut materials,
            &Handle::default(),
            prepared,
            Some(details),
        );
        let base = (chunk.cpu, chunk.gpu);
        let ground = chunk.ground.clone().unwrap();
        terrain.loaded.insert(0, chunk);
        for (cpu, gpu) in [(4096, 1 << 20), (0, 0)] {
            let mut pass = Pass::new(&terrain.loaded, cpu, gpu, terrain.queue.clone());
            pass.update(
                terrain.loaded.get_mut(&0).unwrap(),
                &server,
                "",
                "",
                false,
                false,
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut images,
            );
            assert_eq!(
                terrain.resident(),
                (base.0 + cpu - pass.cpu, base.1 + gpu - pass.gpu)
            );
            assert_eq!(terrain.sample(tile.center), Some(3.));
            assert_eq!(terrain.in_flight(), 0);
            assert_eq!(terrain.loaded[&0].details.entity().is_some(), gpu > 0);
            assert_eq!(
                materials.get(&ground).unwrap().base_color_texture.is_some(),
                gpu > 0
            );
        }
        assert_eq!(terrain.resident(), base);
    }
}
