// 负责第一人称、骨骼快照、UV 与模型指标入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetFirstPersonMode(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) {
    with_model_or("SetFirstPersonMode", model, (), |m| {
        m.set_first_person_mode(enabled != 0);
        Ok(())
    });
}

// 第一人称诊断信息（供 Java 侧写日志排查，不影响渲染）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetFirstPersonInfo(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jstring {
    bridge_or("GetFirstPersonInfo", ptr::null_mut(), || {
        let info = catch_bridge(|| {
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let mut m = model_arc.lock()?;
            Ok(m.first_person_debug_info())
        })
        .unwrap_or_else(|_| "no-model".to_string());
        Ok(jstring_from_str(&env, &info))
    })
}

// 获取眼睛骨骼的当前动画位置（模型局部空间）
// 每帧调用，返回经过动画/物理更新后的实时 [x, y, z]
// 如果传入的 out 数组为 null 或长度 < 3 则不写入
#[no_mangle]
#[allow(unused_mut)]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetEyeBonePosition(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    out: JFloatArray,
) {
    bridge_or("GetEyeBonePosition", (), || {
        if out.is_null() {
            return Ok(());
        }
        let len = env.get_array_length(&out).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!("GetEyeBonePosition: get_array_length failed: {error}"))
        })?;
        if len < 3 {
            return Ok(());
        }
        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut m = model_arc.lock()?;
        let pos = m.get_eye_bone_animated_position();
        let buf: [f32; 3] = [pos.x, pos.y, pos.z];
        env.set_float_array_region(&out, 0, &buf).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!(
                "GetEyeBonePosition: set_float_array_region failed: {error}"
            ))
        })
    });
}

// 获取头部第一人称跟随相机实时位置与朝向（模型局部空间）
// out 至少需要 8 个 float：[posX, posY, posZ, qx, qy, qz, qw, valid(1.0/0.0)]
#[no_mangle]
#[allow(unused_mut)]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetHeadCameraPose(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    out: JFloatArray,
) {
    bridge_or("GetHeadCameraPose", (), || {
        if out.is_null() {
            return Ok(());
        }
        let len = env.get_array_length(&out).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!("GetHeadCameraPose: get_array_length failed: {error}"))
        })?;
        if len < 8 {
            return Ok(());
        }
        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut m = model_arc.lock()?;
        let (pos, rot, valid) = m.get_head_camera_pose();
        let buf: [f32; 8] = [
            pos[0],
            pos[1],
            pos[2],
            rot[0],
            rot[1],
            rot[2],
            rot[3],
            if valid { 1.0 } else { 0.0 },
        ];
        env.set_float_array_region(&out, 0, &buf).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!(
                "GetHeadCameraPose: set_float_array_region failed: {error}"
            ))
        })
    });
}

// 获取所有骨骼名称（JSON 数组格式）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetBoneNames(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jstring {
    bridge_or("GetBoneNames", ptr::null_mut(), || {
        let json = catch_bridge(|| {
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let m = model_arc.lock()?;
            let bone_count = m.bone_manager.bone_count();
            let mut names = Vec::with_capacity(bone_count);
            for i in 0..bone_count {
                if let Some(bone) = m.bone_manager.get_bone(i) {
                    names.push(format!("\"{}\"", bone.name.replace('"', "\\\"")));
                }
            }
            Ok(format!("[{}]", names.join(",")))
        })
        .unwrap_or_else(|_| "[]".to_string());
        Ok(jstring_from_str(&env, &json))
    })
}

// 复制所有骨骼的实时世界位置到 ByteBuffer
// 每个骨骼 3 个 float (x, y, z)，共 boneCount * 12 字节
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_CopyBonePositionsToBuffer(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    buffer: JByteBuffer,
) -> jint {
    with_model_or("CopyBonePositionsToBuffer", model, 0, |m| {
        let bone_count = m.bone_manager.bone_count();
        if bone_count == 0 {
            return Ok(0);
        }

        let bone_count_jint =
            jint::try_from(bone_count).map_err(|_| BridgeError::SizeOverflow)?;
        let float_count = bone_count
            .checked_mul(3)
            .ok_or(BridgeError::SizeOverflow)?;
        let byte_size = float_count
            .checked_mul(std::mem::size_of::<f32>())
            .ok_or(BridgeError::SizeOverflow)?;
        let dst = direct_buffer_mut(&env, &buffer, byte_size, align_of::<f32>())?;

        // SAFETY: `direct_buffer_mut` validated non-null, byte_size capacity, and f32 alignment.
        let dst_floats =
            unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut f32, float_count) };
        for i in 0..bone_count {
            if let Some(bone) = m.bone_manager.get_bone(i) {
                let pos = bone.position();
                dst_floats[i * 3] = pos.x;
                dst_floats[i * 3 + 1] = pos.y;
                dst_floats[i * 3 + 2] = pos.z;
            }
        }
        Ok(bone_count_jint)
    })
}

// 复制实时 UV 数据到 ByteBuffer（经过 UV Morph 变形后）
// 每个顶点 2 个 float (u, v)，共 vertexCount * 8 字节
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_CopyRealtimeUVsToBuffer(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    buffer: JByteBuffer,
) -> jint {
    with_model_or("CopyRealtimeUVsToBuffer", model, 0, |m| {
        let uv_raw = &m.update_uvs_raw;
        if uv_raw.is_empty() {
            return Ok(0);
        }

        let vertex_count = jint::try_from(uv_raw.len() / 2)
            .map_err(|_| BridgeError::SizeOverflow)?;
        let byte_size = uv_raw
            .len()
            .checked_mul(std::mem::size_of::<f32>())
            .ok_or(BridgeError::SizeOverflow)?;
        let dst = direct_buffer_mut(&env, &buffer, byte_size, 1)?;

        // SAFETY: `uv_raw` is valid for `byte_size` bytes and does not overlap with `dst`.
        unsafe {
            ptr::copy_nonoverlapping(uv_raw.as_ptr() as *const u8, dst.as_mut_ptr(), byte_size);
        }
        Ok(vertex_count)
    })
}

// ============================================================================
// 内存统计
// ============================================================================

// 获取模型在 Rust 堆上的内存占用（字节）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetModelMemoryUsage(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jlong {
    with_model_or("GetModelMemoryUsage", model, 0, |m| {
        Ok(m.memory_usage() as jlong)
    })
}
