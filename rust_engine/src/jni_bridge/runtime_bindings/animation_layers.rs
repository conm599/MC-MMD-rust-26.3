// 负责动画层播放、过渡、权重、骨骼掩码与定位入口。

// 跳转到指定帧
// layer: 动画层ID（0-3）
// frame: 目标帧号
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SeekLayer(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
    frame: jfloat,
) {
    with_model_or("SeekLayer", model, (), |m| {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        m.seek_layer(layer_id, frame);
        Ok(())
    });
}

// 带过渡地切换指定层的动画（姿态缓存过渡）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_TransitionLayerTo(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
    animation: jlong,
    transition_time: jfloat,
) {
    bridge_or("TransitionLayerTo", (), || {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        let anim = if animation != 0 {
            Some(NATIVE_RUNTIME.animation(AnimationHandle::from_raw(animation)?)?)
        } else {
            None
        };
        let model = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut model = model.lock()?;
        model.transition_layer_to(layer_id, anim, transition_time);
        Ok(())
    });
}

// 检测层动画是否播放完毕（非循环动画到达末帧）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_IsLayerAnimationFinished(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
) -> jboolean {
    with_model_or("IsLayerAnimationFinished", model, 1, |m| {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        Ok(u8::from(m.is_layer_finished(layer_id)))
    })
}

// 设置层骨骼遮罩（按根骨骼名，仅影响该骨骼及其子孙）
// bone_name 为 null 时清除遮罩
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetLayerBoneMask(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
    bone_name: JString,
) -> jboolean {
    bridge_or("SetLayerBoneMask", 0, || {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        let name_opt = if bone_name.is_null() {
            None
        } else {
            Some(read_jstring_checked(&mut env, &bone_name, "SetLayerBoneMask")?)
        };
        let model = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut model = model.lock()?;
        Ok(u8::from(model.set_layer_bone_mask_by_name(layer_id, name_opt.as_deref())))
    })
}

// 设置层骨骼排除集（按根骨骼名，该骨骼及其子孙不受动画影响）
// bone_name 为 null 时清除排除
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetLayerBoneExclude(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
    bone_name: JString,
) -> jboolean {
    bridge_or("SetLayerBoneExclude", 0, || {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        let name_opt = if bone_name.is_null() {
            None
        } else {
            Some(read_jstring_checked(
                &mut env,
                &bone_name,
                "SetLayerBoneExclude",
            )?)
        };
        let model = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut model = model.lock()?;
        Ok(u8::from(
            model.set_layer_bone_exclude_by_name(layer_id, name_opt.as_deref()),
        ))
    })
}

// 设置动画层是否循环播放
// loop_play: true=循环，false=播放到尾帧后停留
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetLayerLoop(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    layer: jlong,
    loop_play: jboolean,
) {
    with_model_or("SetLayerLoop", model, (), |m| {
        let layer_id = usize::try_from(layer)
            .map_err(|_| BridgeError::InvalidData(format!("无效动画层索引: {layer}")))?;
        m.set_layer_loop(layer_id, loop_play != 0);
        Ok(())
    });
}
