//! Browser tasks share the renderer's thread. Allow HTTP reads to overlap,
//! but stop starting leaf CPU stages once the frame's allowance is spent.
use async_lock::Semaphore;
use bevy::platform::time::Instant;
use std::{sync::Mutex, time::Duration};

#[derive(Clone, Copy, Default)]
pub struct Work {
    pub decode: Duration,
    pub mesh: Duration,
    pub largest_decode: Duration,
}

#[derive(Default)]
struct Frame {
    work: Work,
    limit: Duration,
    paused: bool,
}

pub struct Browser {
    pub images: Semaphore,
    pub masks: Semaphore,
    cpu: Semaphore,
    frame: Mutex<Frame>,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            images: Semaphore::new(2),
            masks: Semaphore::new(2),
            cpu: Semaphore::new(1),
            frame: Mutex::default(),
        }
    }
}

impl Browser {
    pub fn work(&self) -> Work {
        self.frame.lock().unwrap().work
    }

    // Called once per viewer update, including XR. No independent animation timer.
    pub fn next_frame(&self, limit: Duration) {
        let prior = std::mem::replace(
            &mut *self.frame.lock().unwrap(),
            Frame {
                limit,
                ..Frame::default()
            },
        );
        if prior.paused {
            self.cpu.add_permits(1);
        }
    }

    /// The closure cannot suspend. A single expensive tile may exceed the limit,
    /// but the next stage will then wait for a fresh frame.
    pub async fn run<T>(&self, stage: Stage, f: impl FnOnce() -> T) -> T {
        let guard = self.cpu.acquire().await;
        let start = Instant::now();
        let output = f();
        let elapsed = start.elapsed();
        let mut frame = self.frame.lock().unwrap();
        let work = &mut frame.work;
        match stage {
            Stage::Decode => {
                work.decode += elapsed;
                work.largest_decode = work.largest_decode.max(elapsed);
            }
            Stage::Mesh => work.mesh += elapsed,
        }
        if work.decode + work.mesh >= frame.limit {
            frame.paused = true;
            guard.forget();
        }
        output
    }
}

pub enum Stage {
    Decode,
    Mesh,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(module = "/src/inflate.js")]
extern "C" {
    fn inflate(bytes: &[u8], limit: usize) -> js_sys::Promise;
}

#[cfg(target_arch = "wasm32")]
impl Browser {
    pub async fn decode(&self, bytes: &[u8]) -> Result<gaia_core::Tile, String> {
        use gaia_core::Tile;
        use wasm_bindgen::JsCast;
        let data = wasm_bindgen_futures::JsFuture::from(inflate(bytes, Tile::MAX_JSON_BYTES))
            .await
            .map_err(|error| format!("gzip: {error:?}"))?;
        self.run(Stage::Decode, || {
            if data.is_null() {
                Tile::decode(bytes)
            } else {
                let data = data
                    .dyn_into::<js_sys::Uint8Array>()
                    .map_err(|_| "invalid gzip result")?;
                Tile::decode_json(data.to_vec())
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::tasks::{block_on, futures_lite::future::poll_once};

    #[test]
    fn depleted_budget_resumes_once_and_skips_cancelled_stages() {
        let queue = Browser::default();
        queue.next_frame(Duration::ZERO);
        block_on(queue.run(Stage::Decode, || {}));
        assert_eq!(queue.cpu.available_permits(), 0);
        let spent = queue.work();
        assert_eq!(spent.largest_decode, spent.decode);

        // Dropping one blocked future must leave the next frame usable.
        assert!(block_on(poll_once(queue.run(Stage::Mesh, || panic!("cancelled")))).is_none());
        let mut waiting = std::pin::pin!(queue.run(Stage::Mesh, || 42));
        assert!(block_on(poll_once(waiting.as_mut())).is_none());
        queue.next_frame(Duration::from_secs(1));
        assert_eq!(block_on(poll_once(waiting.as_mut())), Some(42));
        queue.next_frame(Duration::ZERO);
        assert_eq!(queue.cpu.available_permits(), 1);
        assert_eq!(queue.work().mesh, Duration::ZERO);
    }

    #[test]
    fn blocked_optional_reads_do_not_consume_leaf_capacity() {
        let queue = Browser::default();
        let _images = [
            queue.images.try_acquire().unwrap(),
            queue.images.try_acquire().unwrap(),
        ];
        let _masks = [
            queue.masks.try_acquire().unwrap(),
            queue.masks.try_acquire().unwrap(),
        ];
        assert!(queue.images.try_acquire().is_none());
        assert!(queue.masks.try_acquire().is_none());
        assert!(queue.cpu.try_acquire().is_some());
    }
}
