// 负责 Morph 目录、权重和 VPD 应用入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_ApplyVpdMorph(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    filename: JString,
) -> jint {
    bridge_or("ApplyVpdMorph", -2, || {
        use crate::animation::VpdFile;

        let Ok(filename_str) = read_jstring_checked(&mut env, &filename, "ApplyVpdMorph") else {
            return Ok(-1);
        };

        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut model = model_arc.lock()?;

        match VpdFile::load(&filename_str) {
            Ok(vpd) => {
                let mut morph_count = 0i32;
                let mut bone_count = 0i32;

                // 1. 应用 Morph 表情
                for morph_data in &vpd.morphs {
                    if let Some(idx) = model.morph_manager.find_morph_by_name(&morph_data.name) {
                        model.morph_manager.set_morph_weight(idx, morph_data.weight);
                        morph_count += 1;
                    }
                }

                // 2. 设置 VPD 骨骼姿势覆盖（会在每帧动画评估后自动应用）
                model.clear_vpd_bone_overrides();
                for bone_data in &vpd.bones {
                    if let Some(idx) = model.bone_manager.find_bone_by_name(&bone_data.name) {
                        model.set_vpd_bone_override(idx, bone_data.translation, bone_data.rotation);
                        bone_count += 1;
                    }
                }

                // 返回编码值: 高16位骨骼数，低16位 Morph 数
                Ok(((bone_count & 0xFFFF) << 16) | (morph_count & 0xFFFF))
            }
            Err(_) => Ok(-1),
        }
    })
}

// 重置所有 Morph 权重和 VPD 骨骼姿势覆盖
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_ResetAllMorphs(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) {
    with_model_or("ResetAllMorphs", model, (), |m| {
        m.morph_manager.reset_all_weights();
        m.clear_vpd_bone_overrides();
        Ok(())
    });
}

// 获取 Morph 数量
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetMorphCount(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jlong {
    with_model_or("GetMorphCount", model, 0, |m| {
        Ok(m.morph_manager.morph_count() as jlong)
    })
}

// 获取 Morph 名称（通过索引）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetMorphName(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    index: jint,
) -> jstring {
    bridge_or("GetMorphName", ptr::null_mut(), || {
        let name = catch_bridge(|| {
            let idx = usize::try_from(index)
                .map_err(|_| BridgeError::InvalidData(format!("无效 Morph 索引: {index}")))?;
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let m = model_arc.lock()?;
            Ok(m.morph_manager.get_morph(idx).map(|morph| morph.name.clone()))
        })
        .ok()
        .flatten();
        Ok(jstring_from_str(&env, name.as_deref().unwrap_or("")))
    })
}

// 设置 Morph 权重（通过索引）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetMorphWeight(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    index: jint,
    weight: jfloat,
) {
    with_model_or("SetMorphWeight", model, (), |m| {
        let idx = usize::try_from(index)
            .map_err(|_| BridgeError::InvalidData(format!("无效 Morph 索引: {index}")))?;
        if weight.is_finite() {
            m.morph_manager.set_morph_weight(idx, weight);
        }
        Ok(())
    });
}
