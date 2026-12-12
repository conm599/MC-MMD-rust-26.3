// 负责材质可见性与材质目录查询入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_IsMaterialVisible(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    index: jint,
) -> jboolean {
    with_model_or("IsMaterialVisible", model, 1, |m| {
        let idx = usize::try_from(index)
            .map_err(|_| BridgeError::InvalidData(format!("无效材质索引: {index}")))?;
        Ok(u8::from(m.is_material_visible(idx)))
    })
}

// 设置材质可见性
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetMaterialVisible(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    index: jint,
    visible: jboolean,
) {
    with_model_or("SetMaterialVisible", model, (), |m| {
        let idx = usize::try_from(index)
            .map_err(|_| BridgeError::InvalidData(format!("无效材质索引: {index}")))?;
        m.set_material_visible(idx, visible != 0);
        Ok(())
    });
}

// 设置所有材质可见性
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetAllMaterialsVisible(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    visible: jboolean,
) {
    with_model_or("SetAllMaterialsVisible", model, (), |m| {
        m.set_all_materials_visible(visible != 0);
        Ok(())
    });
}

// 获取材质名称
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetMaterialName(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    index: jint,
) -> jstring {
    bridge_or("GetMaterialName", ptr::null_mut(), || {
        let name = catch_bridge(|| {
            let idx = usize::try_from(index)
                .map_err(|_| BridgeError::InvalidData(format!("无效材质索引: {index}")))?;
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let m = model_arc.lock()?;
            Ok(m.get_material_name(idx).map(str::to_owned))
        })
        .ok()
        .flatten();
        Ok(jstring_from_str(&env, name.as_deref().unwrap_or("")))
    })
}

// 获取骨骼数量
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetBoneCount(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jint {
    with_model_or("GetBoneCount", model, 0, |m| {
        Ok(m.bone_manager.bone_count() as jint)
    })
}
