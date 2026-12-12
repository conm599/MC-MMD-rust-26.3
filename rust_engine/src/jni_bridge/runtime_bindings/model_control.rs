// 负责模型变换、视线、眨眼与基础控制入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetGpuSkinningEnabled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) -> jboolean {
    with_model_or("SetGpuSkinningEnabled", model, false, |m| {
        Ok(m.set_gpu_skinning_enabled(enabled != 0))
    }) as jboolean
}

// 设置模型位置和朝向（简化版，用于惯性计算）
// pos_x, pos_y, pos_z: 模型位置（已缩放）
// yaw: 人物朝向角度（弧度）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetModelPositionAndYaw(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    pos_x: jfloat,
    pos_y: jfloat,
    pos_z: jfloat,
    yaw: jfloat,
) {
    with_model_or("SetModelPositionAndYaw", model, (), |m| {
        m.set_model_position_and_yaw(pos_x, pos_y, pos_z, yaw);
        Ok(())
    });
}

// 设置眼球最大转动角度
// max_angle: 最大角度（弧度），默认 0.35（约 20 度）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetEyeMaxAngle(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    max_angle: jfloat,
) {
    with_model_or("SetEyeMaxAngle", model, (), |m| {
        m.set_eye_max_angle(max_angle);
        Ok(())
    });
}

// 启用/禁用眼球追踪
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetEyeTrackingEnabled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) {
    with_model_or("SetEyeTrackingEnabled", model, (), |m| {
        m.set_eye_tracking_enabled(enabled != 0);
        Ok(())
    });
}

// 启用/禁用自动眨眼
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetAutoBlinkEnabled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) {
    with_model_or("SetAutoBlinkEnabled", model, (), |m| {
        m.set_auto_blink_enabled(enabled != 0);
        Ok(())
    });
}
