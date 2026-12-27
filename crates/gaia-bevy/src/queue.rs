//! Shared task entry points. Native workers can run independently. On the web
//! the same tasks must share a single event loop with the renderer.
use super::*;

pub const LEAF_SLOTS: usize = if cfg!(target_arch = "wasm32") { 5 } else { 3 };
pub const PREVIEW_SLOTS: usize = if cfg!(target_arch = "wasm32") { 2 } else { 1 };

#[derive(Clone, Default)]
pub(super) struct LeafQueue {
    #[cfg(target_arch = "wasm32")]
    pub browser: Arc<browser::Browser>,
}

impl LeafQueue {
    pub async fn fetch(
        &self,
        server: &AssetServer,
        path: &str,
    ) -> Result<(Arc<Tile>, usize), String> {
        let bytes = read(server, path).await?;
        #[cfg(target_arch = "wasm32")]
        let tile = self.browser.decode(&bytes).await?;
        #[cfg(not(target_arch = "wasm32"))]
        let tile = Tile::decode(&bytes)?;
        Ok((Arc::new(tile), bytes.len()))
    }

    pub async fn prepare(&self, build: impl FnOnce() -> Prepared) -> Prepared {
        #[cfg(target_arch = "wasm32")]
        return self.browser.run(browser::Stage::Mesh, build).await;
        #[cfg(not(target_arch = "wasm32"))]
        build()
    }

    pub async fn photo(
        &self,
        server: &AssetServer,
        path: &str,
        bc1: bool,
    ) -> (Option<Image>, usize) {
        #[cfg(target_arch = "wasm32")]
        let _permit = self.browser.images.acquire().await;
        surface::photo(server, path, bc1).await
    }

    pub async fn mask(&self, server: &AssetServer, path: &str) -> Option<Vec<u8>> {
        #[cfg(target_arch = "wasm32")]
        let _permit = self.browser.masks.acquire().await;
        read(server, path).await.ok()
    }
}
