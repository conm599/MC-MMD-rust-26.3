//! 负责实现模型、动画、舞台、物理、Morph 与 VR 的集中 JNI 入口。
use jni::objects::{JByteBuffer, JClass, JFloatArray, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring};
use jni::JNIEnv;
use std::mem::align_of;
use std::ptr;
use std::sync::Arc;

use super::{
    catch_bridge, register_animation, register_model, AnimationHandle, BridgeError, BridgeResult,
    ModelHandle, NATIVE_RUNTIME,
};
use crate::animation::fbx_loader;
use crate::animation::{VmdAnimation, VmdFile};
use crate::model::{load_pmx, load_vrm, MmdModel};

const VERSION: &str = "v1.0.5";

fn bridge_or<T>(fn_name: &str, default: T, operation: impl FnOnce() -> BridgeResult<T>) -> T {
    match catch_bridge(operation) {
        Ok(value) => value,
        Err(BridgeError::InvalidHandle(_)) => default,
        Err(error) => {
            log::error!("{fn_name}: native bridge error: {error}");
            default
        }
    }
}

fn with_model_or<T>(
    fn_name: &str,
    raw_model: jlong,
    default: T,
    operation: impl FnOnce(&mut MmdModel) -> BridgeResult<T>,
) -> T {
    bridge_or(fn_name, default, || {
        let model = NATIVE_RUNTIME.model(ModelHandle::from_raw(raw_model)?)?;
        let mut guard = model.lock()?;
        operation(&mut guard)
    })
}

fn clear_pending_jni_exception(env: &JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

fn jstring_from_str(env: &JNIEnv, text: &str) -> jstring {
    match env.new_string(text) {
        Ok(s) => s.into_raw(),
        Err(error) => {
            log::error!("JNI new_string failed: {error}");
            clear_pending_jni_exception(env);
            ptr::null_mut()
        }
    }
}

fn read_jstring_checked(env: &mut JNIEnv, value: &JString, fn_name: &str) -> BridgeResult<String> {
    if value.is_null() {
        return Err(BridgeError::InvalidData(format!("{fn_name}: JString is null")));
    }
    env.get_string(value).map(Into::into).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("{fn_name}: get_string failed: {error}"))
    })
}

fn read_float_array_checked<const N: usize>(
    env: &JNIEnv,
    arr: &JFloatArray,
    fn_name: &str,
) -> BridgeResult<[f32; N]> {
    if arr.is_null() {
        return Err(BridgeError::InvalidData(format!("{fn_name}: float[] is null")));
    }
    let len = env.get_array_length(arr).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("{fn_name}: get_array_length failed: {error}"))
    })?;
    if len < N as jint {
        return Err(BridgeError::InvalidData(format!(
            "{fn_name}: float[] length {len} < {N}"
        )));
    }
    let mut buf = [0.0f32; N];
    env.get_float_array_region(arr, 0, &mut buf)
        .map_err(|error| {
            clear_pending_jni_exception(env);
            BridgeError::InvalidData(format!("{fn_name}: get_float_array_region failed: {error}"))
        })?;
    Ok(buf)
}

fn direct_buffer_mut<'a>(
    env: &JNIEnv,
    buffer: &JByteBuffer,
    required_bytes: usize,
    required_align: usize,
) -> BridgeResult<&'a mut [u8]> {
    if buffer.is_null() {
        return Err(BridgeError::NotDirectBuffer);
    }
    let dst = env.get_direct_buffer_address(buffer).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("get_direct_buffer_address failed: {error}"))
    })?;
    let capacity = env.get_direct_buffer_capacity(buffer).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("get_direct_buffer_capacity failed: {error}"))
    })?;
    if dst.is_null() {
        return Err(BridgeError::NotDirectBuffer);
    }
    if capacity < required_bytes {
        return Err(BridgeError::BufferTooSmall {
            required: required_bytes,
            actual: capacity,
        });
    }
    if required_align > 1 && !(dst as usize).is_multiple_of(required_align) {
        return Err(BridgeError::InvalidData(format!(
            "direct ByteBuffer address {:p} is not {}-byte aligned",
            dst, required_align
        )));
    }
    // SAFETY: Non-null direct ByteBuffer validated for capacity and alignment for this JNI call.
    Ok(unsafe { std::slice::from_raw_parts_mut(dst, required_bytes) })
}

// 获取版本号
include!("runtime_bindings/model.rs");
include!("runtime_bindings/animation.rs");
include!("runtime_bindings/model_control.rs");
include!("runtime_bindings/animation_layers.rs");
include!("runtime_bindings/physics.rs");
include!("runtime_bindings/material.rs");
include!("runtime_bindings/morph.rs");
include!("runtime_bindings/first_person.rs");
include!("runtime_bindings/vr.rs");
