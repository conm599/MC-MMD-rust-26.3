// 负责 VR 追踪数据、启停和 IK 参数入口。

#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetVRTrackingData(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    tracking_data: JFloatArray,
) {
    bridge_or("SetVRTrackingData", (), || {
        let buf = read_float_array_checked::<21>(&env, &tracking_data, "SetVRTrackingData")?;
        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut m = model_arc.lock()?;
        m.set_vr_tracking_data(&buf);
        Ok(())
    });
}

// 启用/禁用 VR 模式
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetVREnabled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) {
    with_model_or("SetVREnabled", model, (), |m| {
        m.set_vr_enabled(enabled != 0);
        Ok(())
    });
}

// 设置 VR IK 参数
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetVRIKParams(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    arm_ik_strength: jfloat,
) {
    with_model_or("SetVRIKParams", model, (), |m| {
        if arm_ik_strength.is_finite() {
            m.set_vr_ik_strength(arm_ik_strength);
        }
        Ok(())
    });
}
