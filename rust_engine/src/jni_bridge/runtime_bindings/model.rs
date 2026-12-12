// 负责模型加载、基础查询与 VRM 类型识别。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetVersion(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    bridge_or("GetVersion", ptr::null_mut(), || {
        Ok(jstring_from_str(&env, VERSION))
    })
}

// ============================================================================
// 模型相关函数
// ============================================================================

// 加载 PMX 模型
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_LoadModelPMX(
    mut env: JNIEnv,
    _class: JClass,
    filename: JString,
    _dir: JString,
    _layer_count: jlong,
) -> jlong {
    bridge_or("LoadModelPMX", 0, || {
        let filename_str = read_jstring_checked(&mut env, &filename, "LoadModelPMX")?;
        match load_pmx(&filename_str) {
            Ok(mut model) => {
                // 自动初始化物理系统
                if !model.rigid_bodies.is_empty() {
                    log::info!(
                        "模型包含 {} 个刚体, {} 个关节, 自动初始化物理",
                        model.rigid_bodies.len(),
                        model.joints.len()
                    );
                    model.init_physics();
                }
                Ok(register_model(model))
            }
            Err(e) => {
                log::error!("Failed to load PMX: {}", e);
                Ok(0)
            }
        }
    })
}

// 加载 PMD 模型（暂不支持）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_LoadModelPMD(
    _env: JNIEnv,
    _class: JClass,
    _filename: JString,
    _dir: JString,
    _layer_count: jlong,
) -> jlong {
    bridge_or("LoadModelPMD", 0, || {
        log::warn!("PMD format not supported yet");
        Ok(0)
    })
}

// 删除模型

// 更新模型
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_UpdateModel(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    delta_time: jfloat,
) {
    with_model_or("UpdateModel", model, (), |m| {
        // 更新动画（内部已包含物理更新）
        m.tick_animation(delta_time);
        Ok(())
    });
}

// ============================================================================
// 顶点数据函数
// ============================================================================

// 获取顶点数量
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetVertexCount(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jlong {
    with_model_or("GetVertexCount", model, 0, |m| Ok(m.vertex_count() as jlong))
}

// ============================================================================
// 索引数据函数
// ============================================================================

// 获取索引元素大小

// 获取索引数量
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetIndexCount(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jlong {
    with_model_or("GetIndexCount", model, 0, |m| Ok(m.index_count() as jlong))
}

// ============================================================================
// 材质相关函数
// ============================================================================

// 获取材质数量
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_GetMaterialCount(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jlong {
    with_model_or("GetMaterialCount", model, 0, |m| {
        Ok(m.material_count() as jlong)
    })
}

// layer: 动画层ID（0-3），0为基础层，1-3为叠加层
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_LoadModelVRM(
    mut env: JNIEnv,
    _class: JClass,
    filename: JString,
    _dir: JString,
    _layer_count: jlong,
) -> jlong {
    bridge_or("LoadModelVRM", 0, || {
        let filename_str = read_jstring_checked(&mut env, &filename, "LoadModelVRM")?;
        match load_vrm(&filename_str) {
            Ok(model) => Ok(register_model(model)),
            Err(e) => {
                log::error!("Failed to load VRM: {}", e);
                Ok(0)
            }
        }
    })
}

// 查询模型是否为 VRM 格式
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_IsVrmModel(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jboolean {
    with_model_or("IsVrmModel", model, 0, |m| {
        Ok(if m.is_vrm() { 1 } else { 0 })
    })
}
