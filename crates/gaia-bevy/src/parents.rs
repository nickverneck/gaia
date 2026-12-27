//! Coarse coverage beyond the leaf budget. Replacement works per quadrant:
//! a loaded leaf hides just its own patch of the parent in the same update.
use super::*;
use std::io::Read as _;

#[derive(Default)]
pub(super) struct Parents {
    lookup: Vec<Option<usize>>,
    ready: BTreeMap<usize, Vec<Patch>>,
    jobs: BTreeMap<usize, Job<Preview>>,
    retry: BTreeMap<usize, f64>,
    material: Option<Handle<StandardMaterial>>,
    pub transferred: usize,
}
struct Preview {
    bytes: usize,
    parts: Vec<(usize, Geometry)>,
}
struct Patch {
    leaf: usize,
    entity: Entity,
    placement: Option<(Geo, bool)>,
    bytes: usize,
    triangles: usize,
}

fn decode(bytes: &[u8], members: Vec<(usize, gaia_core::Entry)>) -> Result<Preview, String> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(4 << 20)
        .read_to_end(&mut json)
        .map_err(|e| e.to_string())?;
    let parts: Vec<Vec<Option<f32>>> = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    if parts.len() != members.len() {
        return Err("parent membership mismatch".into());
    }
    let mut meshes = vec![];
    for ((id, e), heights) in members.into_iter().zip(parts) {
        let side = heights.len().isqrt();
        if !(5..=257).contains(&side)
            || side * side != heights.len()
            || !(side - 1).is_multiple_of(4)
            || heights.iter().flatten().any(|h| !h.is_finite())
        {
            return Err("bad preview grid".into());
        }
        // Temporary sparse render input only. Never goes into the query cache.
        let t = Tile {
            bounds: e.bounds,
            center: e.center,
            heights,
            cells: side - 1,
            features: vec![],
            datum: String::new(),
            source: String::new(),
        };
        let g = t.meshes(4).pop().ok_or("empty terrain preview")?;
        meshes.push((id, g));
    }
    Ok(Preview {
        bytes: bytes.len(),
        parts: meshes,
    })
}

impl Parents {
    pub fn init(&mut self, index: &Atlas) {
        self.lookup = vec![None; index.tiles.len()];
        for (group, members) in index.parents.iter().enumerate() {
            for &id in members {
                self.lookup[id] = Some(group)
            }
        }
    }
    pub fn parts(&self) -> usize {
        self.ready.values().map(Vec::len).sum()
    }
    pub fn pending(&self) -> usize {
        self.jobs.len()
    }
    pub fn resident(&self) -> (usize, usize) {
        let patches = self.ready.values().flatten();
        (
            patches.clone().count() * size_of::<Patch>(),
            patches.map(|p| p.bytes).sum(),
        )
    }
    pub fn triangles(&self) -> usize {
        self.ready.values().flatten().map(|p| p.triangles).sum()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Share the leaf stream's Bevy resources and admission budgets"
    )]
    pub fn update(
        &mut self,
        index: &Atlas,
        server: &AssetServer,
        config: &GaiaPlugin,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        observer: &Observer,
        priority: &[(usize, bool, f64)],
        loaded: &BTreeMap<usize, Chunk>,
        corrected: &BTreeSet<usize>,
        mut cpu: usize,
        mut gpu: usize,
        now: f64,
    ) {
        let mut groups = vec![];
        let mut visible = BTreeSet::new();
        for &(id, hidden, _) in priority {
            if hidden || loaded.contains_key(&id) || corrected.contains(&id) {
                continue;
            }
            let Some(key) = self.lookup[id] else { continue };
            if groups.len() < 16 && !groups.contains(&key) {
                groups.push(key)
            }
            visible.insert(id);
        }
        self.jobs.retain(|k, _| groups.contains(k));
        self.retry.retain(|_, t| *t > now);
        self.ready.retain(|k, items| {
            let fits = groups.contains(k)
                && items.len() * size_of::<Patch>() <= cpu
                && items.iter().map(|p| p.bytes).sum::<usize>() <= gpu;
            if fits {
                cpu -= items.len() * size_of::<Patch>();
                gpu -= items.iter().map(|p| p.bytes).sum::<usize>();
            } else {
                for p in items {
                    commands.entity(p.entity).despawn();
                }
                if groups.contains(k) {
                    self.retry.insert(*k, now + 5.);
                }
            }
            fits
        });
        for key in groups {
            if let Some(result) = self.jobs.get_mut(&key).and_then(check_ready) {
                self.jobs.remove(&key);
                let data = match result {
                    Ok(v) => v,
                    Err(err) => {
                        warn!("Preview {key}: {err}");
                        self.retry.insert(key, now + 10.);
                        continue;
                    }
                };
                self.transferred += data.bytes;
                let cost = |g: &Geometry| g.positions.len() * 24 + g.indices.len() * 4;
                let required = data.parts.iter().map(|(_, g)| cost(g)).sum::<usize>();
                let storage = data.parts.len() * size_of::<Patch>();
                if required > gpu || storage > cpu {
                    self.retry.insert(key, now + 5.);
                    continue;
                }
                gpu -= required;
                cpu -= storage;
                let material = self.material.get_or_insert_with(|| {
                    materials.add(StandardMaterial {
                        base_color: Color::srgb_u8(88, 110, 76),
                        perceptual_roughness: 0.91,
                        ..default()
                    })
                });
                let patches = data
                    .parts
                    .into_iter()
                    .map(|(leaf, g)| {
                        let bytes = cost(&g);
                        let triangles = g.indices.len() / 3;
                        let mesh = Mesh::new(
                            PrimitiveTopology::TriangleList,
                            RenderAssetUsages::RENDER_WORLD,
                        )
                        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, g.positions)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, g.normals)
                        .with_inserted_indices(Indices::U32(g.indices));
                        let entity = commands
                            .spawn((
                                Mesh3d(meshes.add(mesh)),
                                MeshMaterial3d(material.clone()),
                                NoFrustumCulling,
                            ))
                            .id();
                        Patch {
                            leaf,
                            entity,
                            bytes,
                            triangles,
                            placement: None,
                        }
                    })
                    .collect();
                self.ready.insert(key, patches);
            }
            if let Some(items) = self.ready.get_mut(&key) {
                for patch in items {
                    let show = visible.contains(&patch.leaf);
                    if patch.placement == Some((observer.origin, show)) {
                        continue;
                    }
                    patch.placement = Some((observer.origin, show));
                    let center = index.tiles[patch.leaf].center;
                    let transform = Transform::from_translation(Vec3::from_array(
                        center.local(observer.origin),
                    ))
                    .with_rotation(Quat::from_array(center.orientation(observer.origin)));
                    commands.entity(patch.entity).insert((
                        transform,
                        GlobalTransform::from(transform),
                        if show {
                            Visibility::Visible
                        } else {
                            Visibility::Hidden
                        },
                    ));
                }
            } else if self.jobs.is_empty() && !self.retry.contains_key(&key) {
                let path = format!("{}/parents/{key}.json.gz", config.directory);
                let members = index.parents[key]
                    .iter()
                    .map(|&i| (i, index.tiles[i].clone()))
                    .collect();
                let server = server.clone();
                self.jobs.insert(
                    key,
                    AsyncComputeTaskPool::get()
                        .spawn(async move { decode(&read(&server, &path).await?, members) }),
                );
            }
        }
    }
}
