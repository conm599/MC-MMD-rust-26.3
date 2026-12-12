// 负责动画资源、舞台检查、相机轨与合并入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_ChangeModelAnim(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    anim: jlong,
    layer: jlong,
) {
    bridge_or("ChangeModelAnim", (), || {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        // 先读取动画并释放锁，避免同时持有模型与注册表双锁
        let anim_opt = if anim != 0 {
            Some(NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?)
        } else {
            None
        };
        let model = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut model = model.lock()?;
        model.set_layer_animation(layer_id, anim_opt);
        model.play_layer(layer_id);
        Ok(())
    });
}

// 重置物理
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_ResetModelPhysics(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) {
    with_model_or("ResetModelPhysics", model, (), |m| {
        m.reset_physics();
        Ok(())
    });
}

// 加载动画
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_LoadAnimation(
    mut env: JNIEnv,
    _class: JClass,
    model_handle: jlong,
    filename: JString,
) -> jlong {
    bridge_or("LoadAnimation", 0, || {
        let filename_str = read_jstring_checked(&mut env, &filename, "LoadAnimation")?;

        // 支持 "path.fbx#StackName" 语法选择指定 AnimationStack
        let (file_path, stack_name) = if let Some(pos) = filename_str.rfind('#') {
            let lower = filename_str[..pos].to_ascii_lowercase();
            if lower.ends_with(".fbx") {
                (&filename_str[..pos], Some(&filename_str[pos + 1..]))
            } else {
                (filename_str.as_str(), None)
            }
        } else {
            (filename_str.as_str(), None)
        };

        let lower = file_path.to_ascii_lowercase();
        let is_fbx = lower.ends_with(".fbx");

        // FBX 手臂校正需要模型骨骼位置，先提取后释放模型锁
        let arm_positions = if is_fbx && model_handle > 0 {
            if let Ok(model_arc) = ModelHandle::from_raw(model_handle)
                .and_then(|handle| NATIVE_RUNTIME.model(handle))
            {
                let model = model_arc.lock()?;
                let mut pos = std::collections::HashMap::new();
                for name in &[
                    "左肩",
                    "左腕",
                    "左ひじ",
                    "左手首",
                    "右肩",
                    "右腕",
                    "右ひじ",
                    "右手首",
                ] {
                    if let Some(idx) = model.bone_manager.find_bone_by_name(name) {
                        if let Some(bone) = model.bone_manager.get_bone(idx) {
                            pos.insert(name.to_string(), bone.initial_position);
                        }
                    }
                }
                pos
            } else {
                std::collections::HashMap::new()
            }
        } else {
            std::collections::HashMap::new()
        };

        let result = if is_fbx {
            // 使用 FBX 缓存避免重复解析大文件
            let cache = match NATIVE_RUNTIME.fbx(file_path)? {
                Some(c) => c,
                None => match fbx_loader::FbxCache::load(file_path) {
                    Ok(c) => {
                        let arc = Arc::new(c);
                        NATIVE_RUNTIME.cache_fbx(file_path.to_string(), arc.clone())?;
                        arc
                    }
                    Err(e) => {
                        log::error!("FBX 解析失败: {}", e);
                        return Ok(0);
                    }
                },
            };
            cache.load_animation(stack_name).map(|mut anim| {
                fbx_loader::apply_arm_retarget_correction_with_reference(
                    &mut anim,
                    &arm_positions,
                    Some(cache.arm_reference_dirs()),
                );
                register_animation(anim)
            })
        } else {
            VmdFile::load(file_path).map(|vmd| register_animation(VmdAnimation::from_vmd_file(vmd)))
        };

        match result {
            Ok(handle) => Ok(handle),
            Err(e) => {
                log::error!("Failed to load animation: {}", e);
                Ok(0)
            }
        }
    })
}

// 查询动画是否包含相机数据
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_HasCameraData(
    _env: JNIEnv,
    _class: JClass,
    anim: jlong,
) -> jboolean {
    bridge_or("HasCameraData", 0u8, || {
        let animation = NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?;
        Ok(u8::from(animation.has_camera()))
    })
}

// 获取动画最大帧数（包含相机轨道）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetAnimMaxFrame(
    _env: JNIEnv,
    _class: JClass,
    anim: jlong,
) -> jfloat {
    bridge_or("GetAnimMaxFrame", 0.0, || {
        let animation = NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?;
        Ok(animation.max_frame() as jfloat)
    })
}

// 获取相机变换数据，写入 ByteBuffer
// 布局: pos_x, pos_y, pos_z (3×f32) + rot_x, rot_y, rot_z (3×f32) + fov (f32) + is_perspective (i32) = 32 字节
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetCameraTransform(
    env: JNIEnv,
    _class: JClass,
    anim: jlong,
    frame: jfloat,
    buffer: JByteBuffer,
) {
    bridge_or("GetCameraTransform", (), || {
        let animation = NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?;
        let transform = animation.get_camera_transform(frame);
        let dst = direct_buffer_mut(&env, &buffer, 32, align_of::<f32>())?;
        // SAFETY: `direct_buffer_mut` validated non-null, capacity >= 32, and alignment for `f32`/`i32`.
        unsafe {
            let ptr = dst.as_mut_ptr() as *mut f32;
            *ptr.add(0) = transform.position.x;
            *ptr.add(1) = transform.position.y;
            *ptr.add(2) = transform.position.z;
            *ptr.add(3) = transform.rotation.x;
            *ptr.add(4) = transform.rotation.y;
            *ptr.add(5) = transform.rotation.z;
            *ptr.add(6) = transform.fov;
            let i_ptr = ptr.add(7) as *mut i32;
            *i_ptr = if transform.is_perspective { 1 } else { 0 };
        }
        Ok(())
    });
}

// 查询动画是否包含骨骼关键帧
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_HasBoneData(
    _env: JNIEnv,
    _class: JClass,
    anim: jlong,
) -> jboolean {
    bridge_or("HasBoneData", 0u8, || {
        let animation = NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?;
        Ok(u8::from(animation.has_bones()))
    })
}

// 查询动画是否包含表情关键帧
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_HasMorphData(
    _env: JNIEnv,
    _class: JClass,
    anim: jlong,
) -> jboolean {
    bridge_or("HasMorphData", 0u8, || {
        let animation = NATIVE_RUNTIME.animation(AnimationHandle::from_raw(anim)?)?;
        Ok(u8::from(animation.has_morphs()))
    })
}

// 将 source 动画的骨骼和 Morph 数据合并到 target 动画中
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_MergeAnimation(
    _env: JNIEnv,
    _class: JClass,
    target: jlong,
    source: jlong,
) {
    bridge_or("MergeAnimation", (), || {
        let target_handle = AnimationHandle::from_raw(target)?;
        let source_handle = AnimationHandle::from_raw(source)?;
        let target_arc = NATIVE_RUNTIME.animation(target_handle)?;
        let source_arc = NATIVE_RUNTIME.animation(source_handle)?;

        let mut merged = (*target_arc).clone();
        merged.merge(&source_arc);
        NATIVE_RUNTIME.replace_animation(target_handle, Arc::new(merged))
    });
}
