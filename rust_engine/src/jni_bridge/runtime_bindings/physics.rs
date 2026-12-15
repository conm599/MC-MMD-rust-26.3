// 负责模型物理状态与全局物理配置入口。

// 启用/禁用物理
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsEnabled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    enabled: jboolean,
) {
    with_model_or("SetPhysicsEnabled", model, (), |m| {
        m.set_physics_enabled(enabled != 0);
        Ok(())
    });
}

// 设置全局物理配置（Bullet3，实时调整）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsConfig(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
    gravity_y: jfloat,
    physics_fps: jfloat,
    max_substep_count: jint,
    inertia_strength: jfloat,
    max_linear_velocity: jfloat,
    max_angular_velocity: jfloat,
    joints_enabled: jboolean,
    kinematic_filter: jboolean,
    debug_log: jboolean,
) {
    bridge_or("SetPhysicsConfig", (), || {
        use crate::physics::config::{get_config, set_config, PhysicsConfig};

        let safe_fps = if physics_fps.is_finite() && physics_fps > 1.0 {
            physics_fps
        } else {
            60.0
        };
        let safe_gravity = if gravity_y.is_finite() {
            gravity_y
        } else {
            -98.0
        };
        let safe_substeps = max_substep_count.max(1);

        let safe_inertia = if inertia_strength.is_finite() {
            inertia_strength
        } else {
            0.0
        };

        let config = PhysicsConfig {
            enabled: enabled != 0,
            gravity_y: safe_gravity,
            physics_fps: safe_fps,
            max_substep_count: safe_substeps,
            inertia_strength: safe_inertia,
            max_linear_velocity: if max_linear_velocity.is_finite() && max_linear_velocity > 0.0 {
                max_linear_velocity
            } else {
                20.0
            },
            max_angular_velocity: if max_angular_velocity.is_finite() && max_angular_velocity > 0.0
            {
                max_angular_velocity
            } else {
                20.0
            },
            joints_enabled: joints_enabled != 0,
            kinematic_filter: kinematic_filter != 0,
            debug_log: debug_log != 0,
            arm_avoidance_enabled: get_config().arm_avoidance_enabled,
            arm_avoidance_distance: get_config().arm_avoidance_distance,
            cloth_leg_collision_enabled: get_config().cloth_leg_collision_enabled,
            idle_stabilize_enabled: get_config().idle_stabilize_enabled,
            global_collision_enabled: get_config().global_collision_enabled,
            soft_solver_enabled: get_config().soft_solver_enabled,
            spring_baseline_offset: get_config().spring_baseline_offset,
        };

        set_config(config);

        if debug_log != 0 {
            log::info!(
                "[Bullet3 物理配置] 重力={}, FPS={}, 惯性={}",
                safe_gravity,
                safe_fps,
                safe_inertia
            );
        }
        Ok(())
    });
}

// 启用/禁用手臂自动避让（默认关闭）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsArmAvoidanceEnabled(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    bridge_or("SetPhysicsArmAvoidanceEnabled", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.arm_avoidance_enabled = enabled != 0;
        set_config(config);
        Ok(())
    });
}

// 启用/禁用衣物与裙摆防腿穿模（默认关闭）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsClothLegCollisionEnabled(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    bridge_or("SetPhysicsClothLegCollisionEnabled", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.cloth_leg_collision_enabled = enabled != 0;
        set_config(config);
        Ok(())
    });
}

// 启用/禁用静止物理防抖稳定（默认开启）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsIdleStabilizeEnabled(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    bridge_or("SetPhysicsIdleStabilizeEnabled", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.idle_stabilize_enabled = enabled != 0;
        set_config(config);
        Ok(())
    });
}

// 启用/禁用身体组件全局防穿模（默认开启）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsGlobalCollisionEnabled(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    bridge_or("SetPhysicsGlobalCollisionEnabled", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.global_collision_enabled = enabled != 0;
        set_config(config);
        Ok(())
    });
}

// 切换物理求解器模式（false=标准兼容求解器，true=柔顺消抖求解器）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsSoftSolverEnabled(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    bridge_or("SetPhysicsSoftSolverEnabled", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.soft_solver_enabled = enabled != 0;
        set_config(config);
        Ok(())
    });
}

// 设置手臂避让额外距离偏移
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsArmAvoidanceDistance(
    _env: JNIEnv,
    _class: JClass,
    distance: jfloat,
) {
    bridge_or("SetPhysicsArmAvoidanceDistance", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.arm_avoidance_distance = if distance.is_finite() {
            distance.clamp(-0.35, 0.80)
        } else {
            0.12
        };
        set_config(config);
        Ok(())
    });
}

// 设置物理蓬松度基准偏移（以 60 帧为 0 点，-45..=+60）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_SetPhysicsSpringBaselineOffset(
    _env: JNIEnv,
    _class: JClass,
    offset: jfloat,
) {
    bridge_or("SetPhysicsSpringBaselineOffset", (), || {
        use crate::physics::config::{get_config, set_config};

        let mut config = get_config();
        config.spring_baseline_offset = if offset.is_finite() {
            offset.clamp(-45.0, 60.0)
        } else {
            0.0
        };
        set_config(config);
        Ok(())
    });
}

// ============================================================================
// 死亡布娃娃
// ============================================================================

/// 布娃娃参数数组长度（RagdollEnable 的 params 约定：0..15 原参数 + 16 世界交互开关 + 17..19 世界相对原点）
const RAGDOLL_PARAMS_LEN: usize = 20;

fn read_dynamic_float_array(env: &JNIEnv, arr: &JFloatArray, fn_name: &str) -> BridgeResult<Vec<f32>> {
    if arr.is_null() {
        return Ok(Vec::new());
    }
    let len = env.get_array_length(arr).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("{fn_name}: get_array_length failed: {error}"))
    })?;
    if len <= 0 {
        return Ok(Vec::new());
    }
    let mut buf = vec![0.0f32; len as usize];
    env.get_float_array_region(arr, 0, &mut buf).map_err(|error| {
        clear_pending_jni_exception(env);
        BridgeError::InvalidData(format!("{fn_name}: get_float_array_region failed: {error}"))
    })?;
    Ok(buf)
}

/// 启用死亡布娃娃
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollEnable(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    params: JFloatArray,
) -> jboolean {
    bridge_or("RagdollEnable", 0, || {
        let buf = read_float_array_checked::<RAGDOLL_PARAMS_LEN>(&env, &params, "RagdollEnable")?;

        let mut p = crate::ragdoll::RagdollParams::default();
        if buf[0].is_finite() {
            p.ground_local_y = buf[0];
        }
        let yaw = if buf[4].is_finite() { buf[4] } else { 0.0 };
        // 世界速度 → 模型局部（R^T·v）→ Bullet 空间 Z 翻转 → 模型单位
        let scale = if buf[14].is_finite() && buf[14] > 1e-6 {
            buf[14]
        } else {
            0.09
        };
        // 把单位换算带给引擎：速度上限、逃逸深度这类"世界量纲"要按同一个换算折算到模型单位。
        p.unit_to_m = scale;
        let vx = if buf[1].is_finite() { buf[1] } else { 0.0 };
        let vy = if buf[2].is_finite() { buf[2] } else { 0.0 };
        let vz = if buf[3].is_finite() { buf[3] } else { 0.0 };
        let (cos_y, sin_y) = (yaw.cos(), yaw.sin());
        let lx = cos_y * vx + sin_y * vz;
        let lz = -sin_y * vx + cos_y * vz;
        p.initial_velocity = glam::Vec3::new(lx / scale, vy / scale, -lz / scale);
        if buf[5].is_finite() && buf[5] > 0.0 {
            p.thickness = buf[5];
        }
        if buf[6].is_finite() && buf[6] > 0.0 {
            p.friction = buf[6];
        }
        if buf[7].is_finite() && buf[7] > 0.0 {
            p.restitution = buf[7];
        }
        if buf[8].is_finite() && buf[8] > 0.0 {
            p.linear_damping = buf[8];
        }
        if buf[9].is_finite() && buf[9] > 0.0 {
            p.angular_damping = buf[9];
        }
        if buf[10].is_finite() && buf[10] < 0.0 {
            p.gravity_y = buf[10];
        }
        if buf[11].is_finite() && buf[11] > 0.0 {
            p.joint_strength = buf[11];
        }
        if buf[12].is_finite() && buf[12] > 0.0 {
            p.total_mass_kg = buf[12];
        }
        if buf[13].is_finite() && buf[13] > 0.0 {
            p.arm_limit = buf[13];
        }
        if buf[15].is_finite() && buf[15] > 0.0 {
            p.random_seed = (buf[15].round() as u32).max(1);
        }
        p.world_interaction_enabled = buf[16].is_finite() && buf[16] > 0.5;
        let ox = if buf[17].is_finite() { buf[17] } else { 0.0 };
        let oy = if buf[18].is_finite() { buf[18] } else { 0.0 };
        let oz = if buf[19].is_finite() { buf[19] } else { 0.0 };
        p.world_origin_rel = glam::Vec3::new(ox, oy, oz);
        p.yaw_radians = yaw;

        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut m = model_arc.lock()?;
        Ok(u8::from(m.enable_ragdoll(p)))
    })
}

/// 冻结/解冻布娃娃（冻结 = 姿势保持 + 跳过步进）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSetFrozen(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    frozen: jboolean,
) {
    with_model_or("RagdollSetFrozen", model, (), |m| {
        m.set_ragdoll_frozen(frozen != 0);
        Ok(())
    });
}

/// 禁用并拆除布娃娃
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollDisable(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) {
    with_model_or("RagdollDisable", model, (), |m| {
        m.disable_ragdoll();
        Ok(())
    });
}

/// 设置布娃娃地面高度（模型局部单位）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSetGround(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    ground_local_y: jfloat,
) {
    with_model_or("RagdollSetGround", model, (), |m| {
        m.ragdoll_set_ground_y(ground_local_y);
        Ok(())
    });
}

/// 施加冲量（世界 m/s 速度增量，作用于全身或仅躯干+头）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollApplyVelocityDelta(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    vx: jfloat,
    vy: jfloat,
    vz: jfloat,
    yaw: jfloat,
    world_to_model_scale: jfloat,
    upper_body_only: jboolean,
) {
    with_model_or("RagdollApplyVelocityDelta", model, (), |m| {
        m.ragdoll_apply_world_velocity_delta(
            vx,
            vy,
            vz,
            yaw,
            world_to_model_scale,
            upper_body_only != 0,
        );
        Ok(())
    });
}

/// 布娃娃是否激活
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollIsActive(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jboolean {
    with_model_or("RagdollIsActive", model, 0, |m| {
        Ok(u8::from(m.is_ragdoll_active()))
    })
}

/// 布娃娃是否已倒地完全静止
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollIsSettled(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jboolean {
    with_model_or("RagdollIsSettled", model, 0, |m| {
        Ok(u8::from(m.is_ragdoll_settled()))
    })
}

/// 布娃娃调试信息（JSON）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollGetDebugInfo(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jstring {
    bridge_or("RagdollGetDebugInfo", ptr::null_mut(), || {
        let info = match catch_bridge(|| {
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let m = model_arc.lock()?;
            Ok(m.ragdoll_debug_info())
        }) {
            Ok(info) => info,
            Err(_) => String::from("{\"active\": false}"),
        };
        Ok(jstring_from_str(&env, &info))
    })
}

/// 获取布娃娃当前身体中心点（右手模型局部坐标，写入 out3）
#[no_mangle]
#[allow(unused_mut)]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollGetCenterOffset(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    out: JFloatArray,
) -> jboolean {
    bridge_or("RagdollGetCenterOffset", 0, || {
        if out.is_null() {
            return Ok(0);
        }
        let len = env.get_array_length(&out).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!("RagdollGetCenterOffset: get_array_length failed: {error}"))
        })?;
        if len < 3 {
            return Ok(0);
        }
        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let m = model_arc.lock()?;
        let Some(pos) = m.ragdoll_center_local_pos() else {
            return Ok(0);
        };
        let buf: [f32; 3] = [pos.x, pos.y, pos.z];
        env.set_float_array_region(&out, 0, &buf).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!(
                "RagdollGetCenterOffset: set_float_array_region failed: {error}"
            ))
        })?;
        Ok(1)
    })
}

/// 配置全局共享布娃娃世界（世界物理交互开关、低/中/高档位、兜底最低 Y）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedSetConfig(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
    tier: jint,
    min_world_y: jfloat,
) {
    bridge_or("RagdollSharedSetConfig", (), || {
        crate::ragdoll::shared_world::SharedRagdollWorld::set_config(
            enabled != 0,
            tier,
            min_world_y,
        );
        Ok(())
    });
}

/// 同步共享物理世界里的周围方块碰撞盒（[minX, minY, minZ, maxX, maxY, maxZ, ...]）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedSyncTerrain(
    env: JNIEnv,
    _class: JClass,
    aabbs: JFloatArray,
) {
    bridge_or("RagdollSharedSyncTerrain", (), || {
        let buf = read_dynamic_float_array(&env, &aabbs, "RagdollSharedSyncTerrain")?;
        crate::ragdoll::shared_world::SharedRagdollWorld::sync_terrain(&buf);
        Ok(())
    });
}

/// 同步共享物理世界里的活体实体碰撞胶囊（每实体 8 float: [cx, cy, cz, r, hh, vx, vy, vz]）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedSyncEntities(
    env: JNIEnv,
    _class: JClass,
    entities: JFloatArray,
) {
    bridge_or("RagdollSharedSyncEntities", (), || {
        let buf = read_dynamic_float_array(&env, &entities, "RagdollSharedSyncEntities")?;
        crate::ragdoll::shared_world::SharedRagdollWorld::sync_entities(&buf);
        Ok(())
    });
}

/// 步进一次全局共享布娃娃世界（每渲染帧仅调用一次）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedStep(
    _env: JNIEnv,
    _class: JClass,
    delta_seconds: jfloat,
) {
    bridge_or("RagdollSharedStep", (), || {
        crate::ragdoll::shared_world::SharedRagdollWorld::step(delta_seconds);
        Ok(())
    });
}

/// 清空共享世界环境（方块与实体碰撞体）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedClear(
    _env: JNIEnv,
    _class: JClass,
) {
    bridge_or("RagdollSharedClear", (), || {
        crate::ragdoll::shared_world::SharedRagdollWorld::clear();
        Ok(())
    });
}

/// 检测共享世界里的冻结尸体是否被外力（碰撞/推挤/水流）唤醒
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedIsWoken(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
) -> jboolean {
    with_model_or("RagdollSharedIsWoken", model, 0, |m| {
        Ok(u8::from(m.is_ragdoll_shared_woken()))
    })
}

/// 导出布娃娃各部位的相对世界坐标（[part_index, wx, wy, wz, ...]），返回写入的部位数量
#[no_mangle]
#[allow(unused_mut)]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedProbeBodies(
    mut env: JNIEnv,
    _class: JClass,
    model: jlong,
    out_part_pos4: JFloatArray,
) -> jint {
    bridge_or("RagdollSharedProbeBodies", 0, || {
        if out_part_pos4.is_null() {
            return Ok(0);
        }
        let len = env.get_array_length(&out_part_pos4).map_err(|error| {
            clear_pending_jni_exception(&env);
            BridgeError::InvalidData(format!("RagdollSharedProbeBodies: get_array_length failed: {error}"))
        })?;
        if len < 4 {
            return Ok(0);
        }
        let mut tmp = vec![0.0f32; (len as usize).min(256)];
        let count = {
            let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
            let m = model_arc.lock()?;
            m.ragdoll_probe_world_bodies(&mut tmp)
        };
        if count > 0 {
            env.set_float_array_region(&out_part_pos4, 0, &tmp[..count * 4])
                .map_err(|error| {
                    clear_pending_jni_exception(&env);
                    BridgeError::InvalidData(format!(
                        "RagdollSharedProbeBodies: set_float_array_region failed: {error}"
                    ))
                })?;
        }
        Ok(count as jint)
    })
}

/// 批量施加逐部位世界速度增量（[part_index, dvx, dvy, dvz, ...]）
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedApplyImpulses(
    env: JNIEnv,
    _class: JClass,
    model: jlong,
    impulses4: JFloatArray,
) {
    bridge_or("RagdollSharedApplyImpulses", (), || {
        let buf = read_dynamic_float_array(&env, &impulses4, "RagdollSharedApplyImpulses")?;
        if buf.len() < 4 {
            return Ok(());
        }
        let model_arc = NATIVE_RUNTIME.model(ModelHandle::from_raw(model)?)?;
        let mut m = model_arc.lock()?;
        m.ragdoll_apply_world_body_impulses(&buf);
        Ok(())
    });
}

/// 对指定模型布娃娃施加世界空间爆炸冲击
#[no_mangle]
pub extern "system" fn Java_com_shiroha_mmdskin_bridge_NativeBindings_RagdollSharedApplyExplosion(
    _env: JNIEnv,
    _class: JClass,
    model: jlong,
    cx: jfloat,
    cy: jfloat,
    cz: jfloat,
    radius: jfloat,
    tier: jint,
) {
    with_model_or("RagdollSharedApplyExplosion", model, (), |m| {
        m.ragdoll_apply_world_explosion(cx, cy, cz, radius, tier);
        Ok(())
    });
}
