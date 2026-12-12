//! 负责集中管理 native 对象生命周期，并缩短 registry 锁的持有时间。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use once_cell::sync::Lazy;

use crate::animation::fbx_loader::FbxCache;
use crate::animation::VmdAnimation;
use crate::model::MmdModel;
use crate::texture::Texture;

use super::{AnimationHandle, BridgeError, BridgeResult, ModelHandle, TextureHandle};

pub static NATIVE_RUNTIME: Lazy<NativeRuntime> = Lazy::new(NativeRuntime::new);

pub(crate) struct NativeRuntime {
    next_handle: AtomicU64,
    state: RwLock<RuntimeState>,
}

#[derive(Default)]
struct RuntimeState {
    models: HashMap<ModelHandle, Arc<Mutex<MmdModel>>>,
    animations: HashMap<AnimationHandle, Arc<VmdAnimation>>,
    textures: HashMap<TextureHandle, Arc<Texture>>,
    fbx_cache: HashMap<String, Arc<FbxCache>>,
}

impl NativeRuntime {
    pub(crate) fn new() -> Self {
        Self {
            next_handle: AtomicU64::new(1),
            state: RwLock::new(RuntimeState::default()),
        }
    }

    pub(crate) fn register_model(&self, model: MmdModel) -> BridgeResult<ModelHandle> {
        let handle = ModelHandle::new(self.allocate_handle()?)?;
        self.state
            .write()?
            .models
            .insert(handle, Arc::new(Mutex::new(model)));
        Ok(handle)
    }

    pub(crate) fn model(&self, handle: ModelHandle) -> BridgeResult<Arc<Mutex<MmdModel>>> {
        self.state
            .read()?
            .models
            .get(&handle)
            .cloned()
            .ok_or_else(|| BridgeError::InvalidHandle(handle.raw()))
    }

    pub(crate) fn remove_model(&self, handle: ModelHandle) -> BridgeResult<bool> {
        Ok(self.state.write()?.models.remove(&handle).is_some())
    }

    pub(crate) fn register_animation(
        &self,
        animation: VmdAnimation,
    ) -> BridgeResult<AnimationHandle> {
        let handle = AnimationHandle::new(self.allocate_handle()?)?;
        self.state
            .write()?
            .animations
            .insert(handle, Arc::new(animation));
        Ok(handle)
    }

    pub(crate) fn animation(&self, handle: AnimationHandle) -> BridgeResult<Arc<VmdAnimation>> {
        self.state
            .read()?
            .animations
            .get(&handle)
            .cloned()
            .ok_or_else(|| BridgeError::InvalidHandle(handle.raw()))
    }

    pub(crate) fn replace_animation(
        &self,
        handle: AnimationHandle,
        animation: Arc<VmdAnimation>,
    ) -> BridgeResult<()> {
        let previous = self.state.write()?.animations.insert(handle, animation);
        if previous.is_none() {
            return Err(BridgeError::InvalidHandle(handle.raw()));
        }
        Ok(())
    }

    pub(crate) fn remove_animation(&self, handle: AnimationHandle) -> BridgeResult<bool> {
        Ok(self.state.write()?.animations.remove(&handle).is_some())
    }

    pub(crate) fn register_texture(&self, texture: Texture) -> BridgeResult<TextureHandle> {
        let handle = TextureHandle::new(self.allocate_handle()?)?;
        self.state
            .write()?
            .textures
            .insert(handle, Arc::new(texture));
        Ok(handle)
    }

    pub(crate) fn texture(&self, handle: TextureHandle) -> BridgeResult<Arc<Texture>> {
        self.state
            .read()?
            .textures
            .get(&handle)
            .cloned()
            .ok_or_else(|| BridgeError::InvalidHandle(handle.raw()))
    }

    pub(crate) fn remove_texture(&self, handle: TextureHandle) -> BridgeResult<bool> {
        Ok(self.state.write()?.textures.remove(&handle).is_some())
    }

    pub(crate) fn fbx(&self, path: &str) -> BridgeResult<Option<Arc<FbxCache>>> {
        Ok(self.state.read()?.fbx_cache.get(path).cloned())
    }

    pub(crate) fn cache_fbx(&self, path: String, cache: Arc<FbxCache>) -> BridgeResult<()> {
        self.state.write()?.fbx_cache.insert(path, cache);
        Ok(())
    }

    fn allocate_handle(&self) -> BridgeResult<u64> {
        self.next_handle
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current <= i64::MAX as u64).then_some(current + 1)
            })
            .map_err(|_| BridgeError::SizeOverflow)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use crate::model::MmdModel;

    use super::NativeRuntime;

    #[test]
    fn model_lookup_should_release_registry_lock_before_model_lock() {
        let runtime = NativeRuntime::new();
        let handle = runtime
            .register_model(MmdModel::new())
            .expect("model should register");
        let model = runtime.model(handle).expect("model should exist");

        runtime.remove_model(handle).expect("model should delete");

        assert!(runtime.model(handle).is_err());
        assert!(model.lock().is_ok());
    }

    #[test]
    fn model_lookup_should_reject_unknown_typed_handle() {
        let runtime = NativeRuntime::new();
        let handle = super::ModelHandle::from_raw(999).expect("positive handle should parse");

        assert!(runtime.model(handle).is_err());
    }

    #[test]
    fn concurrent_delete_should_not_invalidate_existing_lease() {
        let runtime = Arc::new(NativeRuntime::new());
        let handle = runtime
            .register_model(MmdModel::new())
            .expect("model should register");
        let lease = runtime.model(handle).expect("model should exist");
        let deleting_runtime = Arc::clone(&runtime);

        thread::spawn(move || deleting_runtime.remove_model(handle))
            .join()
            .expect("delete thread should finish")
            .expect("delete should succeed");

        assert!(lease.lock().is_ok());
        assert!(runtime.model(handle).is_err());
    }
}
