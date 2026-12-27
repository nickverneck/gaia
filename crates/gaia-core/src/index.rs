//! A deterministic, read-only bounding volume hierarchy. Build once per
//! manifest. ECEF avoids longitude wrap and lets observers share the tree.
use crate::{Entry, Geo};
use glam::DVec3;

#[derive(Debug)]
struct Node {
    center: DVec3,
    radius: f64,
    top: f64,
    // Interior nodes skip the whole subtree in one step when culled.
    end: usize,
    tile: Option<usize>,
}

#[derive(Default, Debug)]
pub struct SpatialIndex(Vec<Node>);

impl SpatialIndex {
    /// Returned tile indices refer to this exact ordering of entries.
    pub fn new(entries: &[Entry]) -> Self {
        let mut index = Self::default();
        let mut items: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (i, e.center.ecef()))
            .collect();
        if !items.is_empty() {
            index.split(entries, &mut items);
        }
        index
    }
    fn split(&mut self, entries: &[Entry], items: &mut [(usize, DVec3)]) {
        let mut lo = items[0].1;
        let mut hi = lo;
        let mut top = f64::NEG_INFINITY;
        for &(id, p) in items.iter() {
            lo = lo.min(p);
            hi = hi.max(p);
            top = top.max(entries[id].top);
        }
        let center = (lo + hi) * 0.5;
        let radius = items
            .iter()
            .map(|&(id, p)| p.distance(center) + entries[id].radius)
            .fold(0., f64::max);
        let slot = self.0.len();
        let leaf = items.len() == 1;
        self.0.push(Node {
            center,
            radius,
            top,
            end: 0,
            tile: leaf.then_some(items[0].0),
        });
        if !leaf {
            let axis = (hi - lo).max_position();
            let half = items.len() / 2;
            items.select_nth_unstable_by(half, |a, b| {
                a.1[axis].total_cmp(&b.1[axis]).then(a.0.cmp(&b.0))
            });
            let (a, b) = items.split_at_mut(half);
            self.split(entries, a);
            self.split(entries, b);
        }
        self.0[slot].end = self.0.len();
    }

    /// The sphere test should accept a volume intersecting any eye frustum.
    /// Its input is in east/up/south coordinates relative to the render origin.
    /// Always include nearby prefetch candidates. No per-query allocations.
    pub fn visit(
        &self,
        eye: Geo,
        origin: Geo,
        mut intersects: impl FnMut([f32; 3], f32) -> bool,
        mut emit: impl FnMut(usize, bool, f64),
    ) {
        let basis = origin.enu_frame().transpose();
        let pivot = origin.ecef();
        let observer = eye.ecef();
        let mut i = 0;
        while i < self.0.len() {
            let node = &self.0[i];
            let distance = observer.distance(node.center);
            if distance > node.radius + super::horizon(eye.h) + super::horizon(node.top) {
                i = node.end;
                continue;
            }
            let p = basis * (node.center - pivot);
            let visible = intersects([p.x as f32, p.z as f32, -p.y as f32], node.radius as f32);
            if !visible && distance > 2.5 * node.radius {
                i = node.end;
                continue;
            }
            if let Some(id) = node.tile {
                emit(id, visible, distance);
            }
            i += 1;
        }
    }
}
