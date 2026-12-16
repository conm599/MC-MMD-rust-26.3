//! MMD 物理世界管理器
//!
//! 移植自 babylon-mmd，使用 Bullet3 引擎。
//! 实现 commitBodyStates / syncBodies / stepSimulation / syncBones 全套流程。

use std::collections::HashSet;

use glam::{Mat3, Mat4, Quat, Vec3};

use mmd::pmx::joint::Joint as PmxJoint;
use mmd::pmx::rigid_body::RigidBody as PmxRigidBody;

use super::bullet_ffi::{self, BulletRigidBody, BulletShape, BulletWorld, RigidBodyInfo};
use super::config::{get_config, PhysicsConfig};
use super::mmd_joint::MmdJointData;
use super::mmd_rigid_body::{MmdRigidBodyData, PhysicsMode};

const BW_TAG_DYNAMIC: i32 = 0x01;
const BW_TAG_CLOTH: i32 = 0x02;
const BW_TAG_HEAD_ACC: i32 = 0x04;
const BW_TAG_PROXY_HEAD: i32 = 0x10;
const BW_TAG_PROXY_LEG: i32 = 0x20;
const BW_TAG_PROXY_TORSO: i32 = 0x40;

#[derive(Debug, Clone, Copy)]
enum ProxySegment {
    BoneToBone {
        bone_a: usize,
        bone_b: usize,
    },
    BoneUpOffset {
        bone_a: usize,
        up_len: f32,
    },
}

struct ProxyCollider {
    // Drop 顺序保证：body 先于 shape 先于 world
    body: BulletRigidBody,
    _shape: BulletShape,
    segment: ProxySegment,
    _tag: i32,
}

#[derive(Debug, Clone)]
struct DynamicBodyMeta {
    rb_idx: usize,
    radius: f32,
    half_len: f32,
    half_width: f32,
    bullet_half_extent: f32,
    is_cloth: bool,
    is_head_accessory: bool,
    rest_outward_pelvis: Vec3,
    rest_leg_min_dist: f32,
}

/// MMD 物理世界管理器（Bullet3 引擎）
///
/// 移植自 babylon-mmd，管理 Bullet3 世界、刚体、关节。
/// 物理在模型局部空间运行（Minecraft 仅绕 Y 轴旋转，重力方向不变）。
/// 流程：build_physics → init_proxy_colliders → 每帧 step_physics_with_bones → get_dynamic_bone_transforms
pub struct MMDPhysics {
    /// MMD 关节数据列表（Drop 顺序：约束先于刚体先于代理先于世界）
    joints: Vec<MmdJointData>,
    /// MMD 刚体数据列表
    pub rigid_bodies: Vec<MmdRigidBodyData>,
    /// 原生 Bullet 代理防穿模胶囊（躯干/头/大腿/小腿/脚掌）
    proxy_colliders: Vec<ProxyCollider>,
    /// Bullet3 物理世界
    world: BulletWorld,
    /// 物理 FPS
    fps: f32,
    /// 最大子步数
    max_substep_count: i32,

    // --- 预分配缓冲区（避免每帧堆分配） ---
    /// 动态刚体关联的骨骼索引集合（构建时计算一次）
    dynamic_bone_indices: HashSet<usize>,
    /// 动态骨骼变换结果缓冲区（复用内存）
    dynamic_bone_buf: Vec<(usize, Mat4)>,
    /// 子步插值用上一帧骨骼缓存与工作缓存（零每帧堆分配）
    prev_bone_transforms: Vec<Mat4>,
    interp_bone_transforms: Vec<Mat4>,
    leg_work_bone_transforms: Vec<Mat4>,

    /// 上一帧模型世界位置（用于计算移动速度实现惯性）
    prev_model_position: Option<Vec3>,

    // --- 静止防抖与休眠追踪（零每帧堆分配） ---
    prev_kinematic_positions: Vec<(usize, Vec3)>,
    prev_dynamic_transforms: Vec<Option<Mat4>>,
    last_world_speed_sq: f32,
    last_max_kin_delta_sq: f32,
    last_step_dt: f32,
    last_max_dyn_lin_sq: f32,
    last_max_dyn_ang_sq: f32,
    last_collision_pushed: bool,
    idle_settled_seconds: f32,
    re_settle_grace_seconds: f32,

    // --- 全局身体与裙腿防穿模缓存（零每帧堆分配） ---
    body_collision_initialized: bool,
    pelvis_bone_idx: Option<usize>,
    pelvis_rest_rot_inv: Mat3,
    torso_bone_indices: [Option<usize>; 5], // [pelvis, spine, chest, neck, head]
    leg_chains: [Option<(usize, usize, Option<usize>, Option<usize>, Mat3)>; 2],
    dynamic_body_meta: Vec<DynamicBodyMeta>,
    dynamic_rb_order: Vec<usize>,
    cloth_body_set: HashSet<usize>,
    last_soft_solver_enabled: bool,
    last_gravity_y: f32,
    last_effective_fps: f32,
    last_spring_baseline_offset: f32,
    last_kinematic_filter: bool,
    last_global_collision_enabled: bool,
    last_cloth_leg_collision_enabled: bool,
    joints_enabled: bool,
}

impl MMDPhysics {
    /// 创建新的物理世界（C++ OOM 时返回 None）
    pub fn new() -> Option<Self> {
        let config = get_config();
        let safe_fps = if config.physics_fps.is_finite() && config.physics_fps > 1.0 {
            config.physics_fps
        } else {
            60.0
        };
        let safe_gravity = if config.gravity_y.is_finite() {
            config.gravity_y
        } else {
            -98.0
        };
        let world = BulletWorld::new(0.0, safe_gravity, 0.0)?;
        world.set_collision_flags(
            config.kinematic_filter,
            config.global_collision_enabled,
            config.cloth_leg_collision_enabled,
        );
        Self::apply_solver_mode(&world, config.soft_solver_enabled, safe_fps);

        if config.debug_log {
            log::info!(
                "[Bullet3] 物理世界创建: FPS={}, 重力Y={}",
                safe_fps,
                safe_gravity
            );
        }

        Some(Self {
            joints: Vec::new(),
            rigid_bodies: Vec::new(),
            proxy_colliders: Vec::new(),
            world,
            fps: safe_fps,
            max_substep_count: config.max_substep_count.max(1),
            dynamic_bone_indices: HashSet::new(),
            dynamic_bone_buf: Vec::new(),
            prev_bone_transforms: Vec::new(),
            interp_bone_transforms: Vec::new(),
            leg_work_bone_transforms: Vec::new(),
            prev_model_position: None,
            prev_kinematic_positions: Vec::new(),
            prev_dynamic_transforms: Vec::new(),
            last_world_speed_sq: 0.0,
            last_max_kin_delta_sq: 0.0,
            last_step_dt: 1.0 / 60.0,
            last_max_dyn_lin_sq: 0.0,
            last_max_dyn_ang_sq: 0.0,
            last_collision_pushed: false,
            idle_settled_seconds: 0.0,
            re_settle_grace_seconds: 0.0,
            body_collision_initialized: false,
            pelvis_bone_idx: None,
            pelvis_rest_rot_inv: Mat3::IDENTITY,
            torso_bone_indices: [None; 5],
            leg_chains: [None, None],
            dynamic_body_meta: Vec::new(),
            dynamic_rb_order: Vec::new(),
            cloth_body_set: HashSet::new(),
            last_soft_solver_enabled: config.soft_solver_enabled,
            last_gravity_y: safe_gravity,
            last_effective_fps: safe_fps,
            last_spring_baseline_offset: config.spring_baseline_offset,
            last_kinematic_filter: config.kinematic_filter,
            last_global_collision_enabled: config.global_collision_enabled,
            last_cloth_leg_collision_enabled: config.cloth_leg_collision_enabled,
            joints_enabled: config.joints_enabled,
        })
    }

    /// 构建物理系统（移植自 babylon-mmd buildPhysics）
    ///
    /// 一次性创建所有刚体和关节，并添加到 Bullet3 世界。
    /// 先将对象存入 Vec（所有权转移），再添加到世界，保证 panic 安全。
    pub fn build_physics(
        &mut self,
        pmx_rigid_bodies: &[PmxRigidBody],
        pmx_joints: &[PmxJoint],
        bone_transforms: &[Mat4],
    ) {
        let config = get_config();

        // 预分配容量
        self.rigid_bodies.reserve(pmx_rigid_bodies.len());

        // 第一步：创建所有刚体并存入 Vec（还未加入世界）
        for pmx_rb in pmx_rigid_bodies {
            let bone_transform =
                if pmx_rb.bone_index >= 0 && (pmx_rb.bone_index as usize) < bone_transforms.len() {
                    Some(bone_transforms[pmx_rb.bone_index as usize])
                } else {
                    None
                };

            let mut rb_data = MmdRigidBodyData::from_pmx(pmx_rb, bone_transform);
            let shape = MmdRigidBodyData::create_shape(pmx_rb);
            let body = shape
                .as_ref()
                .and_then(|s| rb_data.create_rigid_body(pmx_rb, s));

            if shape.is_none() || body.is_none() {
                log::warn!("[Bullet3] 刚体 '{}' 创建失败，跳过", rb_data.name);
            }

            // 先转移所有权到 rb_data，再 push 到 Vec
            rb_data.bullet_body = body;
            rb_data.bullet_shape = shape;
            self.rigid_bodies.push(rb_data);
        }

        // 第二步：统一将已存储的刚体添加到世界
        // 此时所有权已在 self.rigid_bodies 中，panic 时 Drop 链会正确清理
        for rb_data in &self.rigid_bodies {
            if let Some(ref body) = rb_data.bullet_body {
                let group = 1i32 << (rb_data.group.min(15) as i32);
                let mask = rb_data.group_mask as i32;
                self.world.add_rigid_body(body, group, mask);
            }
        }

        // 第三步：创建关节并存入 Vec
        if config.joints_enabled {
            self.joints.reserve(pmx_joints.len());

            for pmx_joint in pmx_joints {
                let rb_a_idx = pmx_joint.rigid_body_a_index as usize;
                let rb_b_idx = pmx_joint.rigid_body_b_index as usize;

                if rb_a_idx >= self.rigid_bodies.len()
                    || rb_b_idx >= self.rigid_bodies.len()
                    || rb_a_idx == rb_b_idx
                {
                    continue;
                }

                let (rb_a_body, rb_b_body, rb_a_init, rb_b_init) = {
                    let rb_a = &self.rigid_bodies[rb_a_idx];
                    let rb_b = &self.rigid_bodies[rb_b_idx];
                    match (&rb_a.bullet_body, &rb_b.bullet_body) {
                        (Some(a), Some(b)) => {
                            (a, b, rb_a.initial_transform, rb_b.initial_transform)
                        }
                        _ => continue,
                    }
                };

                let joint_data = MmdJointData::from_pmx(
                    pmx_joint,
                    rb_a_body,
                    rb_b_body,
                    rb_a_init,
                    rb_b_init,
                    config.soft_solver_enabled,
                );

                // 先存入 Vec，再添加到世界
                self.joints.push(joint_data);
            }

            // 统一添加约束到世界
            for joint_data in &self.joints {
                if let Some(ref constraint) = joint_data.constraint {
                    self.world.add_constraint(constraint, true);
                }
            }
        }

        // 第四步：预计算动态骨骼索引集合（一次性，避免每帧重算）
        self.dynamic_bone_indices = self
            .rigid_bodies
            .iter()
            .filter(|rb| rb.physics_mode != PhysicsMode::FollowBone && rb.bone_index >= 0)
            .map(|rb| rb.bone_index as usize)
            .collect();

        // 预分配动态骨骼缓冲区
        self.dynamic_bone_buf
            .reserve(self.dynamic_bone_indices.len());

        self.world.set_collision_flags(
            config.kinematic_filter,
            config.global_collision_enabled,
            config.cloth_leg_collision_enabled,
        );
        self.last_kinematic_filter = config.kinematic_filter;
        self.last_global_collision_enabled = config.global_collision_enabled;
        self.last_cloth_leg_collision_enabled = config.cloth_leg_collision_enabled;
        self.joints_enabled = config.joints_enabled;
        let iters = Self::apply_solver_mode(&self.world, config.soft_solver_enabled, self.fps);
        for joint in &self.joints {
            joint.apply_step_damping(
                config.soft_solver_enabled,
                self.fps,
                iters,
                config.spring_baseline_offset,
            );
        }
        self.last_effective_fps = self.fps;
        self.last_soft_solver_enabled = config.soft_solver_enabled;
        self.last_spring_baseline_offset = config.spring_baseline_offset;

        // 先记录动态刚体元数据并预分配防抖/运动学缓存，稍后在 init_proxy_colliders 补全标签与代理碰撞体
        self.dynamic_body_meta.clear();
        self.dynamic_rb_order.clear();
        self.cloth_body_set.clear();
        self.prev_dynamic_transforms.resize(self.rigid_bodies.len(), None);
        self.prev_kinematic_positions.clear();
        for (idx, rb_data) in self.rigid_bodies.iter().enumerate() {
            if rb_data.physics_mode == PhysicsMode::FollowBone {
                self.prev_kinematic_positions
                    .push((idx, rb_data.initial_transform.w_axis.truncate()));
                continue;
            }
            if let Some(pmx_rb) = pmx_rigid_bodies.get(idx) {
                let radius = pmx_rb.size[0].max(pmx_rb.size[2]).clamp(0.16, 0.85);
                let half_len = pmx_rb.size[1].max(pmx_rb.size[0]).clamp(0.16, 1.60);
                let half_width = pmx_rb.size[0].clamp(0.10, 0.85);
                let bullet_half_extent = match pmx_rb.shape {
                    mmd::pmx::rigid_body::RigidBodyShape::Sphere => pmx_rb.size[0].max(0.05),
                    mmd::pmx::rigid_body::RigidBodyShape::Capsule => pmx_rb.size[0].max(0.05),
                    mmd::pmx::rigid_body::RigidBodyShape::Box => {
                        pmx_rb.size[0].min(pmx_rb.size[2]).max(0.05)
                    }
                };
                if let Some(ref body) = rb_data.bullet_body {
                    body.set_user_index(BW_TAG_DYNAMIC);
                }
                self.dynamic_body_meta.push(DynamicBodyMeta {
                    rb_idx: idx,
                    radius,
                    half_len,
                    half_width,
                    bullet_half_extent,
                    is_cloth: false,
                    is_head_accessory: false,
                    rest_outward_pelvis: Vec3::ZERO,
                    rest_leg_min_dist: f32::MAX,
                });
                self.dynamic_rb_order.push(idx);
            }
        }

        let (kinematic_count, dynamic_count, dynamic_bone_count) =
            self.rigid_bodies
                .iter()
                .fold((0, 0, 0), |(k, d, db), rb| match rb.physics_mode {
                    PhysicsMode::FollowBone => (k + 1, d, db),
                    PhysicsMode::Physics => (k, d + 1, db),
                    PhysicsMode::PhysicsWithBone => (k, d, db + 1),
                });

        log::info!(
            "Bullet3 物理构建完成: {} 刚体 ({}跟骨 + {}物理 + {}物理跟骨), {} 关节",
            self.rigid_bodies.len(),
            kinematic_count,
            dynamic_count,
            dynamic_bone_count,
            self.joints.len()
        );
    }

    /// 同步运动学刚体位置（babylon-mmd syncBodies）
    ///
    /// 在每帧物理步进前调用。将 FollowBone 模式的刚体位置
    /// 同步为骨骼变换推导的物理空间（左手）变换。
    pub fn sync_bodies(&self, bone_transforms: &[Mat4]) {
        for rb_data in &self.rigid_bodies {
            if rb_data.physics_mode != PhysicsMode::FollowBone {
                continue;
            }
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                // 骨骼(右手) → inv_z → 左手，再计算刚体位置
                let bone_left = super::inv_z(bone_transforms[bone_idx as usize]);
                let body_matrix = rb_data.compute_body_matrix(bone_left);
                body.set_transform(body_matrix);
            }
        }
    }

    /// 同步运动学刚体并传递模型移动速度（实现惯性）
    ///
    /// 原理：物理在模型局部空间运行，角色世界移动对物理不可见。
    /// 第一步：同步 FollowBone 刚体到骨骼位置。
    /// 第二步：计算模型世界速度，转换到物理空间后取反，
    ///        对动态刚体施加 F = m * (-v_local) / dt，
    ///        产生与移动方向相反的惯性力（头发/裙子自然后拽）。
    pub fn sync_bodies_with_model_velocity(
        &mut self,
        bone_transforms: &[Mat4],
        delta_time: f32,
        model_transform: Mat4,
        config: &PhysicsConfig,
    ) {
        let dt = if delta_time.is_finite() {
            delta_time.clamp(0.001, 0.1)
        } else {
            0.016
        };
        let curr_pos = model_transform.w_axis.truncate();
        if !curr_pos.is_finite() {
            self.last_world_speed_sq = 0.0;
            self.last_max_kin_delta_sq = self.sync_bodies_tracking_delta(bone_transforms);
            return;
        }

        // 计算模型世界速度
        let model_velocity = if let Some(prev_pos) = self.prev_model_position {
            (curr_pos - prev_pos) / dt
        } else {
            Vec3::ZERO
        };
        self.prev_model_position = Some(curr_pos);
        self.last_world_speed_sq = model_velocity.length_squared();

        // 第一步：同步运动学刚体位置并按 60Hz 等效步长追踪运动学位移幅度
        let raw_kin_delta_sq = self.sync_bodies_tracking_delta(bone_transforms);
        self.last_step_dt = dt;
        self.last_max_kin_delta_sq = normalize_kin_delta_sq_to_60hz(raw_kin_delta_sq, dt);

        if !config.idle_stabilize_enabled
            || self.last_world_speed_sq >= 0.002
            || self.last_max_kin_delta_sq >= 0.000025
        {
            self.idle_settled_seconds = 0.0;
        }

        // 第二步：给动态刚体施加惯性力
        self.apply_inertia_forces(model_velocity, dt, model_transform, config);
    }

    fn apply_inertia_forces(
        &self,
        model_velocity: Vec3,
        dt: f32,
        model_transform: Mat4,
        config: &PhysicsConfig,
    ) {
        if config.inertia_strength > 0.0 && model_velocity.length_squared() > 1e-8 {
            // 钳制世界速度（20 blocks/s 覆盖疾跑+速度药水，超出视为传送）
            let speed_sq = model_velocity.length_squared();
            let max_speed = 20.0_f32;
            let world_vel = if speed_sq > max_speed * max_speed {
                model_velocity * (max_speed / speed_sq.sqrt())
            } else {
                model_velocity
            };

            // 世界速度 → 模型局部空间（R^T * v_world）
            let rot_inv = Mat3::from_mat4(model_transform).transpose();
            let local_vel = rot_inv * world_vel;

            // 模型局部空间惯性（Z-flip 坐标系中 Z 方向需取反）
            let inertia_vel = Vec3::new(
                -local_vel.x * config.inertia_strength,
                -local_vel.y * config.inertia_strength,
                local_vel.z * config.inertia_strength,
            );

            // 最大加速度 = max_linear_velocity * physics_fps
            let max_accel = config.max_linear_velocity * self.fps;

            for (rb_idx, rb_data) in self.rigid_bodies.iter().enumerate() {
                if rb_data.physics_mode == PhysicsMode::FollowBone {
                    continue;
                }
                if let Some(ref body) = rb_data.bullet_body {
                    let mass = body.get_mass();
                    if mass > 0.0 {
                        let effective_vel = if self.cloth_body_set.contains(&rb_idx) {
                            let h_scale = if config.cloth_leg_collision_enabled {
                                0.25
                            } else if config.global_collision_enabled {
                                0.72
                            } else {
                                1.0
                            };
                            let up_scale = if config.global_collision_enabled {
                                0.60
                            } else {
                                1.0
                            };
                            let vy = if inertia_vel.y > 0.0 {
                                inertia_vel.y * up_scale
                            } else {
                                inertia_vel.y
                            };
                            Vec3::new(inertia_vel.x * h_scale, vy, inertia_vel.z * h_scale)
                        } else {
                            inertia_vel
                        };
                        let mut force = effective_vel * mass / dt;
                        let max_force = max_accel * mass;
                        let force_sq = force.length_squared();
                        if force_sq > max_force * max_force {
                            force *= max_force / force_sq.sqrt();
                        }
                        body.apply_central_force(force.x, force.y, force.z);
                    }
                }
            }
        }
    }

    fn sync_kinematic_only(&self, bone_transforms: &[Mat4]) {
        for rb_data in &self.rigid_bodies {
            if rb_data.physics_mode != PhysicsMode::FollowBone {
                continue;
            }
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                let bone_left = super::inv_z(bone_transforms[bone_idx as usize]);
                let body_matrix = rb_data.compute_body_matrix(bone_left);
                body.set_transform(body_matrix);
            }
        }
    }

    fn sync_proxy_colliders(&self, bone_transforms: &[Mat4]) {
        for proxy in &self.proxy_colliders {
            if let Some(mat) = compute_proxy_transform(proxy.segment, bone_transforms) {
                proxy.body.set_transform(mat);
            }
        }
    }

    fn sync_bodies_tracking_delta(&mut self, bone_transforms: &[Mat4]) -> f32 {
        let mut max_delta_sq = 0.0_f32;
        for (rb_idx, prev_pos) in &mut self.prev_kinematic_positions {
            let Some(rb_data) = self.rigid_bodies.get(*rb_idx) else {
                continue;
            };
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                let bone_left = super::inv_z(bone_transforms[bone_idx as usize]);
                let body_matrix = rb_data.compute_body_matrix(bone_left);
                let new_pos = body_matrix.w_axis.truncate();
                if new_pos.is_finite() {
                    let d_sq = (new_pos - *prev_pos).length_squared();
                    if d_sq > max_delta_sq {
                        max_delta_sq = d_sq;
                    }
                    *prev_pos = new_pos;
                }
                body.set_transform(body_matrix);
            }
        }
        max_delta_sq
    }

    /// 步进物理模拟（Bullet3 stepSimulation）+ 速度钳制 + 静止防抖稳定
    ///
    /// Bullet3 没有内置全局速度限制，需在每步后手动截断超速刚体，
    /// 防止卡顿帧或极端力导致的物理爆炸；完全静止且稳定后自动跳过子步休眠省电。
    pub fn joints_enabled(&self) -> bool {
        self.joints_enabled
    }

    pub fn step_simulation(&mut self, delta_time: f32, config: &PhysicsConfig) {
        if !delta_time.is_finite() || delta_time <= 0.0 {
            return;
        }
        let safe_fps = if config.physics_fps.is_finite() {
            config.physics_fps.clamp(1.0, 240.0)
        } else {
            60.0
        };
        let safe_gravity = if config.gravity_y.is_finite() {
            config.gravity_y
        } else {
            -98.0
        };
        self.max_substep_count = config.max_substep_count.max(1);

        let gravity_changed = (safe_gravity - self.last_gravity_y).abs() > 1.0e-4;
        if gravity_changed {
            self.world.set_gravity(0.0, safe_gravity, 0.0);
            self.last_gravity_y = safe_gravity;
            self.idle_settled_seconds = 0.0;
        }

        self.sync_collision_filter_if_needed(config);

        let fps_changed = (safe_fps - self.fps).abs() > 0.5;
        let solver_changed = config.soft_solver_enabled != self.last_soft_solver_enabled;
        let baseline_changed =
            (config.spring_baseline_offset - self.last_spring_baseline_offset).abs() > 0.1;
        if solver_changed || fps_changed || baseline_changed {
            self.fps = safe_fps;
            self.last_effective_fps = safe_fps;
            self.last_spring_baseline_offset = config.spring_baseline_offset;
            let iters = Self::apply_solver_mode(&self.world, config.soft_solver_enabled, safe_fps);
            for joint in &self.joints {
                if solver_changed {
                    joint.apply_solver_mode(config.soft_solver_enabled);
                }
                joint.apply_step_damping(
                    config.soft_solver_enabled,
                    safe_fps,
                    iters,
                    config.spring_baseline_offset,
                );
            }
            if solver_changed {
                self.last_soft_solver_enabled = config.soft_solver_enabled;
            }
            if baseline_changed || solver_changed {
                self.re_settle_grace_seconds = 0.60;
                for rb_data in &self.rigid_bodies {
                    if rb_data.physics_mode != PhysicsMode::FollowBone {
                        if let Some(ref body) = rb_data.bullet_body {
                            body.force_activation_state(super::bullet_ffi::DISABLE_DEACTIVATION);
                        }
                    }
                }
            }
            self.idle_settled_seconds = 0.0;
        }
        if config.idle_stabilize_enabled && self.idle_settled_seconds >= 0.25 {
            return;
        }

        let dt = delta_time.clamp(0.001, 0.1);
        self.last_step_dt = dt;
        let fixed_dt = 1.0 / self.fps.max(1.0);
        self.world
            .step(dt, self.max_substep_count.max(1), fixed_dt);

        self.clamp_velocities_and_update_idle(dt, config);
    }

    /// 新一代统一物理步进：
    /// - 代理胶囊碰撞直接在 Bullet 世界内与 6DOF 关节联合求解（彻底消除帧末 set_transform 硬投影扯断关节的问题）；
    /// - 多子步帧对运动学骨骼与代理胶囊做线性/球面插值，避免低帧率时大腿/躯干瞬移劈穿裙摆；
    /// - 静止阻尼与休眠按真实 `dt` 归一化，30 / 60 / 120 FPS 手感一致。
    pub fn step_physics_with_bones(
        &mut self,
        bone_transforms: &[Mat4],
        bone_manager: &crate::skeleton::BoneManager,
        delta_time: f32,
        model_transform: Mat4,
        config: &PhysicsConfig,
    ) {
        if !delta_time.is_finite() || delta_time <= 0.0 {
            return;
        }
        if !self.body_collision_initialized {
            self.init_proxy_colliders(bone_manager, bone_transforms);
        }

        let dt = delta_time.clamp(0.001, 0.1);
        self.last_step_dt = dt;
        let safe_fps = if config.physics_fps.is_finite() {
            config.physics_fps.clamp(15.0, 240.0)
        } else {
            60.0
        };
        let safe_max_substeps = config.max_substep_count.max(1);
        let safe_gravity = if config.gravity_y.is_finite() {
            config.gravity_y
        } else {
            -98.0
        };
        self.fps = safe_fps;
        self.max_substep_count = safe_max_substeps;

        if (safe_gravity - self.last_gravity_y).abs() > 1.0e-4 {
            self.world.set_gravity(0.0, safe_gravity, 0.0);
            self.last_gravity_y = safe_gravity;
            self.idle_settled_seconds = 0.0;
        }
        self.sync_collision_filter_if_needed(config);

        let substeps = compute_substeps_with_hysteresis(dt, safe_fps, safe_max_substeps);
        let sub_dt = dt / (substeps as f32);
        let effective_fps = (1.0 / sub_dt).clamp(15.0, 240.0);

        // 注意：必须在静止休眠早退之前同步求解器模式、帧率与蓬松度基准偏移，
        // 否则玩家站立不动进设置调整滑块后，物理引擎不会从静止状态唤醒刷新。
        let solver_changed = config.soft_solver_enabled != self.last_soft_solver_enabled;
        let baseline_changed =
            (config.spring_baseline_offset - self.last_spring_baseline_offset).abs() > 0.1;
        let fps_drift_threshold = (self.last_effective_fps * 0.08).max(2.0);
        if solver_changed
            || baseline_changed
            || (effective_fps - self.last_effective_fps).abs() > fps_drift_threshold
        {
            self.last_effective_fps = effective_fps;
            self.last_spring_baseline_offset = config.spring_baseline_offset;
            let iters =
                Self::apply_solver_mode(&self.world, config.soft_solver_enabled, effective_fps);
            for joint in &self.joints {
                if solver_changed {
                    joint.apply_solver_mode(config.soft_solver_enabled);
                }
                joint.apply_step_damping(
                    config.soft_solver_enabled,
                    effective_fps,
                    iters,
                    config.spring_baseline_offset,
                );
            }
            if solver_changed {
                self.last_soft_solver_enabled = config.soft_solver_enabled;
            }
            if baseline_changed || solver_changed {
                self.idle_settled_seconds = 0.0;
                self.re_settle_grace_seconds = 0.60;
                for rb_data in &self.rigid_bodies {
                    if rb_data.physics_mode != PhysicsMode::FollowBone {
                        if let Some(ref body) = rb_data.bullet_body {
                            body.force_activation_state(super::bullet_ffi::DISABLE_DEACTIVATION);
                        }
                    }
                }
            }
        }

        let curr_pos = model_transform.w_axis.truncate();
        let model_velocity = if curr_pos.is_finite() {
            let v = if let Some(prev_pos) = self.prev_model_position {
                (curr_pos - prev_pos) / dt
            } else {
                Vec3::ZERO
            };
            self.prev_model_position = Some(curr_pos);
            self.last_world_speed_sq = v.length_squared();
            v
        } else {
            self.last_world_speed_sq = 0.0;
            Vec3::ZERO
        };

        let raw_kin_delta_sq = self.measure_kinematic_delta(bone_transforms);
        self.last_max_kin_delta_sq = normalize_kin_delta_sq_to_60hz(raw_kin_delta_sq, dt);

        if !config.idle_stabilize_enabled
            || self.last_world_speed_sq >= 0.002
            || self.last_max_kin_delta_sq >= 0.000025
        {
            self.idle_settled_seconds = 0.0;
        }

        if config.idle_stabilize_enabled && self.idle_settled_seconds >= 0.25 {
            self.prev_bone_transforms.clear();
            self.prev_bone_transforms.extend_from_slice(bone_transforms);
            return;
        }

        let can_interpolate =
            substeps > 1 && self.prev_bone_transforms.len() == bone_transforms.len();
        if can_interpolate {
            self.interp_bone_transforms
                .resize(bone_transforms.len(), Mat4::IDENTITY);
        }

        for s in 1..=substeps {
            let step_pose: &[Mat4] = if can_interpolate && s < substeps {
                let alpha = (s as f32) / (substeps as f32);
                interpolate_bone_transforms(
                    &self.prev_bone_transforms,
                    bone_transforms,
                    alpha,
                    &mut self.interp_bone_transforms,
                );
                &self.interp_bone_transforms
            } else {
                bone_transforms
            };
            self.sync_kinematic_only(step_pose);
            self.sync_proxy_colliders(step_pose);
            self.apply_inertia_forces(model_velocity, dt, model_transform, config);
            // max_substeps = 0：Bullet 按精确 sub_dt 步进单步，无局部累加器丢步/残余力积攒
            self.world.step(sub_dt, 0, sub_dt);
        }

        self.resolve_leg_cloth_collisions(bone_transforms, bone_manager, config);
        self.clamp_velocities_and_update_idle(dt, config);
        self.prev_bone_transforms.clear();
        self.prev_bone_transforms.extend_from_slice(bone_transforms);
    }

    fn sync_collision_filter_if_needed(&mut self, config: &PhysicsConfig) {
        if config.kinematic_filter != self.last_kinematic_filter
            || config.global_collision_enabled != self.last_global_collision_enabled
            || config.cloth_leg_collision_enabled != self.last_cloth_leg_collision_enabled
        {
            self.world.set_collision_flags(
                config.kinematic_filter,
                config.global_collision_enabled,
                config.cloth_leg_collision_enabled,
            );
            self.last_kinematic_filter = config.kinematic_filter;
            self.last_global_collision_enabled = config.global_collision_enabled;
            self.last_cloth_leg_collision_enabled = config.cloth_leg_collision_enabled;
            self.idle_settled_seconds = 0.0;
        }
    }

    fn measure_kinematic_delta(&mut self, bone_transforms: &[Mat4]) -> f32 {
        let mut max_delta_sq = 0.0_f32;
        for (rb_idx, prev_pos) in &mut self.prev_kinematic_positions {
            let Some(rb_data) = self.rigid_bodies.get(*rb_idx) else {
                continue;
            };
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            let bone_left = super::inv_z(bone_transforms[bone_idx as usize]);
            let body_matrix = rb_data.compute_body_matrix(bone_left);
            let new_pos = body_matrix.w_axis.truncate();
            if new_pos.is_finite() {
                let d_sq = (new_pos - *prev_pos).length_squared();
                if d_sq > max_delta_sq {
                    max_delta_sq = d_sq;
                }
                *prev_pos = new_pos;
            }
        }
        max_delta_sq
    }

    fn clamp_velocities_and_update_idle(&mut self, dt: f32, config: &PhysicsConfig) {
        if self.re_settle_grace_seconds > 0.0 {
            self.re_settle_grace_seconds = (self.re_settle_grace_seconds - dt).max(0.0);
        }
        // 速度钳制与时间归一化静止消抖
        let max_lin = if config.max_linear_velocity.is_finite() && config.max_linear_velocity > 0.0
        {
            config.max_linear_velocity
        } else {
            20.0
        };
        let max_ang = if config.max_angular_velocity.is_finite() && config.max_angular_velocity > 0.0
        {
            config.max_angular_velocity
        } else {
            20.0
        };
        let max_lin_sq = max_lin * max_lin;
        let max_ang_sq = max_ang * max_ang;
        let is_low_motion = config.idle_stabilize_enabled
            && self.last_world_speed_sq < 0.002
            && self.last_max_kin_delta_sq < 0.0004;

        let mut max_dyn_lin_sq = 0.0_f32;
        let mut max_dyn_ang_sq = 0.0_f32;

        for rb_data in &self.rigid_bodies {
            if rb_data.physics_mode == PhysicsMode::FollowBone {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                let mut lin_vel = body.get_linear_velocity();
                let mut lin_sq = lin_vel.length_squared();
                if !lin_vel.is_finite() {
                    lin_vel = Vec3::ZERO;
                    lin_sq = 0.0;
                    body.set_linear_velocity(0.0, 0.0, 0.0);
                } else if lin_sq > max_lin_sq {
                    lin_vel *= max_lin / lin_sq.sqrt();
                    lin_sq = max_lin_sq;
                    body.set_linear_velocity(lin_vel.x, lin_vel.y, lin_vel.z);
                }

                let mut ang_vel = body.get_angular_velocity();
                let mut ang_sq = ang_vel.length_squared();
                if !ang_vel.is_finite() {
                    ang_vel = Vec3::ZERO;
                    ang_sq = 0.0;
                    body.set_angular_velocity(0.0, 0.0, 0.0);
                } else if ang_sq > max_ang_sq {
                    ang_vel *= max_ang / ang_sq.sqrt();
                    ang_sq = max_ang_sq;
                    body.set_angular_velocity(ang_vel.x, ang_vel.y, ang_vel.z);
                }

                if is_low_motion && self.re_settle_grace_seconds <= 0.0 {
                    // 静止或轻呼吸待机下抑制 6DOF 约束 ERP 残余微抖；衰减系数按 dt 归一化到 60Hz 基准
                    let (zero_lin_sq, zero_ang_sq, damp_lin_sq, damp_ang_sq, base_damp) =
                        if config.soft_solver_enabled {
                            (0.045, 0.035, 0.85, 0.65, 0.65_f32)
                        } else {
                            (0.025, 0.020, 0.64, 0.49, 0.72_f32)
                        };
                    let damp_factor = base_damp.powf((dt * 60.0).clamp(0.25, 3.0));
                    if lin_sq < zero_lin_sq && ang_sq < zero_ang_sq {
                        lin_vel = Vec3::ZERO;
                        ang_vel = Vec3::ZERO;
                        lin_sq = 0.0;
                        ang_sq = 0.0;
                        body.set_linear_velocity(0.0, 0.0, 0.0);
                        body.set_angular_velocity(0.0, 0.0, 0.0);
                    } else if lin_sq < damp_lin_sq && ang_sq < damp_ang_sq {
                        lin_vel *= damp_factor;
                        ang_vel *= damp_factor;
                        lin_sq *= damp_factor * damp_factor;
                        ang_sq *= damp_factor * damp_factor;
                        body.set_linear_velocity(lin_vel.x, lin_vel.y, lin_vel.z);
                        body.set_angular_velocity(ang_vel.x, ang_vel.y, ang_vel.z);
                    }
                }

                if lin_sq > max_dyn_lin_sq {
                    max_dyn_lin_sq = lin_sq;
                }
                if ang_sq > max_dyn_ang_sq {
                    max_dyn_ang_sq = ang_sq;
                }
            }
        }

        self.last_max_dyn_lin_sq = max_dyn_lin_sq;
        self.last_max_dyn_ang_sq = max_dyn_ang_sq;
        self.update_idle_settled_counter(dt, config);
    }

    /// 将动态刚体变换同步回骨骼（babylon-mmd syncBones）
    ///
    /// 从 Bullet3 读取左手空间变换，通过 inv_z 转回右手空间写入骨骼。
    pub fn sync_bones(&self, bone_transforms: &mut [Mat4]) {
        for rb_data in &self.rigid_bodies {
            if rb_data.physics_mode == PhysicsMode::FollowBone {
                continue;
            }
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                let rb_matrix = body.get_transform();
                if !rb_matrix.is_finite() {
                    continue;
                }
                let new_bone_left = match rb_data.physics_mode {
                    PhysicsMode::Physics => rb_data.compute_bone_matrix(rb_matrix),
                    PhysicsMode::PhysicsWithBone => {
                        // 骨骼位置(右手) → inv_z → 左手
                        let bone_right = bone_transforms[bone_idx as usize];
                        let pos_left = Vec3::new(
                            bone_right.w_axis.x,
                            bone_right.w_axis.y,
                            -bone_right.w_axis.z,
                        );
                        rb_data.compute_bone_matrix_rotation_only(rb_matrix, pos_left)
                    }
                    PhysicsMode::FollowBone => unreachable!(),
                };
                // 左手 → inv_z → 右手
                let bone_right = super::inv_z(new_bone_left);
                if bone_right.is_finite() {
                    bone_transforms[bone_idx as usize] = bone_right;
                }
            }
        }
    }

    /// 初始化物理（commitBodyStates 的初始版本）
    ///
    /// 在骨骼初始姿态确定后调用，将所有刚体设置到正确的初始位置（左手空间）。
    pub fn initialize(&mut self, bone_transforms: &[Mat4]) {
        self.prev_bone_transforms.clear();
        self.prev_bone_transforms.extend_from_slice(bone_transforms);
        for proxy in &self.proxy_colliders {
            if let Some(mat) = compute_proxy_transform(proxy.segment, bone_transforms) {
                proxy.body.set_transform(mat);
                proxy.body.set_linear_velocity(0.0, 0.0, 0.0);
                proxy.body.set_angular_velocity(0.0, 0.0, 0.0);
                proxy.body.clear_forces();
            }
        }
        for rb_data in &self.rigid_bodies {
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_transforms.len() {
                continue;
            }
            if let Some(ref body) = rb_data.bullet_body {
                // 骨骼(右手) → inv_z → 左手
                let bone_left = super::inv_z(bone_transforms[bone_idx as usize]);
                let body_matrix = rb_data.compute_body_matrix(bone_left);
                body.set_transform(body_matrix);
                body.set_linear_velocity(0.0, 0.0, 0.0);
                body.set_angular_velocity(0.0, 0.0, 0.0);
                body.clear_forces();
            }
        }
    }

    /// 重置物理系统
    pub fn reset(&mut self) {
        self.prev_model_position = None;
        self.prev_bone_transforms.clear();
        self.last_world_speed_sq = 0.0;
        self.last_max_kin_delta_sq = 0.0;
        self.last_step_dt = 1.0 / 60.0;
        self.last_max_dyn_lin_sq = 0.0;
        self.last_max_dyn_ang_sq = 0.0;
        self.last_collision_pushed = false;
        self.idle_settled_seconds = 0.0;
        self.prev_dynamic_transforms.fill(None);
        for (rb_idx, prev_pos) in &mut self.prev_kinematic_positions {
            if let Some(rb_data) = self.rigid_bodies.get(*rb_idx) {
                *prev_pos = rb_data.initial_transform.w_axis.truncate();
            }
        }
        for rb_data in &self.rigid_bodies {
            if let Some(ref body) = rb_data.bullet_body {
                body.set_transform(rb_data.initial_transform);
                body.set_linear_velocity(0.0, 0.0, 0.0);
                body.set_angular_velocity(0.0, 0.0, 0.0);
                body.clear_forces();
            }
        }
    }

    /// 设置重力
    pub fn set_gravity(&self, x: f32, y: f32, z: f32) {
        self.world.set_gravity(x, y, z);
    }

    pub fn rigid_body_count(&self) -> usize {
        self.rigid_bodies.len()
    }
    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    /// 按骨骼父子拓扑顺序将动态刚体变换同步回骨骼（复用内部缓冲区，零堆分配）
    ///
    /// 对 `PhysicsWithBone` 模式，结合已更新的父骨骼全局矩阵推导当前实时枢纽坐标，
    /// 解决子段裙摆在父段被推开后仍死死钉在原动画腿内坐标的穿模问题。
    pub fn get_dynamic_bone_transforms(
        &mut self,
        current_bone_transforms: &mut [Mat4],
        bone_manager: &crate::skeleton::BoneManager,
        config: &PhysicsConfig,
    ) -> &[(usize, Mat4)] {
        self.dynamic_bone_buf.clear();
        let is_low_motion = config.idle_stabilize_enabled
            && !self.last_collision_pushed
            && self.last_world_speed_sq < 0.002
            && self.last_max_kin_delta_sq < 0.0004;
        let settled_sleep = config.idle_stabilize_enabled && self.idle_settled_seconds >= 0.25;

        let order_len = self.dynamic_rb_order.len();
        for pos in 0..order_len {
            let rb_idx = self.dynamic_rb_order[pos];
            let Some(rb_data) = self.rigid_bodies.get(rb_idx) else {
                continue;
            };
            if rb_data.physics_mode == PhysicsMode::FollowBone {
                continue;
            }
            let bone_idx = rb_data.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= current_bone_transforms.len() {
                continue;
            }
            let b_idx = bone_idx as usize;
            let Some(ref body) = rb_data.bullet_body else {
                continue;
            };

            let mut rb_matrix = if settled_sleep {
                self.prev_dynamic_transforms
                    .get(rb_idx)
                    .and_then(|opt| *opt)
                    .unwrap_or_else(|| body.get_transform())
            } else {
                body.get_transform()
            };
            if !rb_matrix.is_finite() {
                continue;
            }

            if !settled_sleep && is_low_motion {
                if let Some(prev_mat) = self.prev_dynamic_transforms.get(rb_idx).and_then(|opt| *opt) {
                    let lin_sq = body.get_linear_velocity().length_squared();
                    let ang_sq = body.get_angular_velocity().length_squared();
                    if lin_sq < 0.04
                        && ang_sq < 0.03
                        && is_micro_delta(&prev_mat, &rb_matrix, self.last_step_dt)
                    {
                        rb_matrix = prev_mat;
                    }
                }
            }
            if rb_idx < self.prev_dynamic_transforms.len() {
                self.prev_dynamic_transforms[rb_idx] = Some(rb_matrix);
            }

            let new_bone_left = match rb_data.physics_mode {
                PhysicsMode::Physics => rb_data.compute_bone_matrix(rb_matrix),
                PhysicsMode::PhysicsWithBone => {
                    let pos_right = resolve_hierarchical_bone_origin(
                        b_idx,
                        current_bone_transforms,
                        bone_manager,
                    );
                    let pos_left = Vec3::new(pos_right.x, pos_right.y, -pos_right.z);
                    rb_data.compute_bone_matrix_rotation_only(rb_matrix, pos_left)
                }
                PhysicsMode::FollowBone => unreachable!(),
            };
            let bone_right = super::inv_z(new_bone_left);
            if bone_right.is_finite() {
                current_bone_transforms[b_idx] = bone_right;
                self.dynamic_bone_buf.push((b_idx, bone_right));
            }
        }
        &self.dynamic_bone_buf
    }

    /// 获取动态骨骼索引集合的引用（构建时已预计算，零分配）
    pub fn get_dynamic_bone_indices(&self) -> &HashSet<usize> {
        &self.dynamic_bone_indices
    }

    /// 在 `build_physics` 之后调用：标记动态刚体所属部位，并按模型真实静息骨架生成
    /// 经过间隙标定的 Bullet 原生运动学代理胶囊（躯干/头/大腿/小腿/脚掌）。
    ///
    /// 代理胶囊进入 Bullet 世界与 6DOF 关节同轮次求解，彻底消除帧末硬投影扯断关节导致的裙摆捏尖/鼓包。
    pub fn init_proxy_colliders(
        &mut self,
        bone_manager: &crate::skeleton::BoneManager,
        bone_transforms: &[Mat4],
    ) {
        if self.body_collision_initialized {
            return;
        }
        self.initialize_collision_metadata(bone_transforms, bone_manager);
        self.build_calibrated_proxy_colliders(bone_manager, bone_transforms);
    }

    fn update_idle_settled_counter(&mut self, dt: f32, config: &PhysicsConfig) {
        if config.idle_stabilize_enabled
            && !self.last_collision_pushed
            && self.last_world_speed_sq < 0.002
            && self.last_max_kin_delta_sq < 0.000025
            && self.last_max_dyn_lin_sq < 0.04
            && self.last_max_dyn_ang_sq < 0.03
        {
            self.idle_settled_seconds = (self.idle_settled_seconds + dt).min(10.0);
        } else {
            self.idle_settled_seconds = 0.0;
        }
    }

    /// 衣物/裙摆防腿穿模：在 Bullet 步进后做拓扑序铰链防穿模投影
    ///
    /// - 覆盖 大腿 + 小腿 + 脚掌（含无脚趾骨模型前推算）共 6 条胶囊；
    /// - 使用静止态间隙标定，静止穿裙绝不膨胀成气球；
    /// - 对裙片中缝受腿撞击时按骨盆外向引导推出（防止把相邻裙片向两侧掰开漏出膝盖）；
    /// - 对 `Physics` 与 `PhysicsWithBone` 统一绕父骨骼枢轴 `pivot` 圆弧摆动，不撕扯关节。
    fn resolve_leg_cloth_collisions(
        &mut self,
        bone_transforms: &[Mat4],
        bone_manager: &crate::skeleton::BoneManager,
        config: &PhysicsConfig,
    ) {
        self.last_collision_pushed = false;
        if !config.cloth_leg_collision_enabled {
            return;
        }

        let mut capsules: [Option<(Vec3, Vec3, f32)>; 6] = [None; 6];
        let mut cap_count = 0usize;
        for chain in self.leg_chains.iter().flatten() {
            let (Some(hip_mat), Some(knee_mat)) =
                (bone_transforms.get(chain.0), bone_transforms.get(chain.1))
            else {
                continue;
            };
            if !hip_mat.is_finite() || !knee_mat.is_finite() {
                continue;
            }
            let hip_rh = hip_mat.w_axis.truncate();
            let knee_rh = knee_mat.w_axis.truncate();
            let thigh_len = (knee_rh - hip_rh).length();
            if thigh_len < 0.2 {
                continue;
            }
            let leg_scale = (thigh_len / 4.2).clamp(0.4, 2.0);
            let hip_lh = Vec3::new(hip_rh.x, hip_rh.y, -hip_rh.z);
            let knee_lh = Vec3::new(knee_rh.x, knee_rh.y, -knee_rh.z);
            if cap_count < capsules.len() {
                capsules[cap_count] = Some((hip_lh, knee_lh, 0.82 * leg_scale));
                cap_count += 1;
            }

            if let Some(ankle_idx) = chain.2 {
                if let Some(ankle_mat) = bone_transforms.get(ankle_idx) {
                    if ankle_mat.is_finite() {
                        let ankle_rh = ankle_mat.w_axis.truncate();
                        let ankle_lh = Vec3::new(ankle_rh.x, ankle_rh.y, -ankle_rh.z);
                        if (ankle_lh - knee_lh).length_squared() > 0.04 && cap_count < capsules.len()
                        {
                            capsules[cap_count] = Some((knee_lh, ankle_lh, 0.72 * leg_scale));
                            cap_count += 1;
                        }
                        if cap_count < capsules.len() {
                            if let Some(toe_idx) = chain.3 {
                                if let Some(toe_mat) = bone_transforms.get(toe_idx) {
                                    if toe_mat.is_finite() {
                                        let toe_rh = toe_mat.w_axis.truncate();
                                        let toe_lh = Vec3::new(toe_rh.x, toe_rh.y, -toe_rh.z);
                                        if (toe_lh - ankle_lh).length_squared() > 0.02 {
                                            capsules[cap_count] =
                                                Some((ankle_lh, toe_lh, 0.54 * leg_scale));
                                            cap_count += 1;
                                        }
                                    }
                                }
                            } else {
                                let foot_len = 1.15 * leg_scale;
                                let dir_local_lh = Vec3::new(0.0, -0.18, -1.0).normalize();
                                let rot_lh = Mat3::from_mat4(super::inv_z(*ankle_mat)) * chain.4;
                                let dir_world_lh = (rot_lh * dir_local_lh).normalize_or_zero();
                                let toe_lh = ankle_lh + dir_world_lh * foot_len;
                                capsules[cap_count] = Some((ankle_lh, toe_lh, 0.54 * leg_scale));
                                cap_count += 1;
                            }
                        }
                    }
                }
            }
        }

        if cap_count == 0 || self.cloth_body_set.is_empty() {
            return;
        }

        self.leg_work_bone_transforms.clear();
        self.leg_work_bone_transforms.extend_from_slice(bone_transforms);

        let pelvis_rot_lh = self
            .pelvis_bone_idx
            .and_then(|idx| self.leg_work_bone_transforms.get(idx))
            .filter(|m| m.is_finite())
            .map(|m| Mat3::from_mat4(super::inv_z(*m)) * self.pelvis_rest_rot_inv)
            .unwrap_or(Mat3::IDENTITY);

        for pass in 0..2 {
            let mut pass_pushed = false;
            for meta in &self.dynamic_body_meta {
                if !meta.is_cloth {
                    continue;
                }
                let Some(rb_data) = self.rigid_bodies.get(meta.rb_idx) else {
                    continue;
                };
                let Some(ref body) = rb_data.bullet_body else {
                    continue;
                };
                let mut rb_mat = body.get_transform();
                if !rb_mat.is_finite() {
                    continue;
                }
                let bone_idx = rb_data.bone_index;
                let bone_pivot_lh =
                    if bone_idx >= 0 && (bone_idx as usize) < self.leg_work_bone_transforms.len() {
                        let b_idx = bone_idx as usize;
                        let origin_rh = resolve_hierarchical_bone_origin(
                            b_idx,
                            &self.leg_work_bone_transforms,
                            bone_manager,
                        );
                        if origin_rh.is_finite() {
                            Some(Vec3::new(origin_rh.x, origin_rh.y, -origin_rh.z))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                let expected_outward_lh = if meta.rest_outward_pelvis.length_squared() > 0.1 {
                    (pelvis_rot_lh * meta.rest_outward_pelvis).normalize_or_zero()
                } else {
                    Vec3::ZERO
                };

                let orig_pos = rb_mat.w_axis.truncate();
                let down_axis = -rb_mat.y_axis.truncate().normalize_or_zero();
                let side_axis = rb_mat.x_axis.truncate().normalize_or_zero();

                let mut sample_pts = [Vec3::ZERO; 6];
                sample_pts[0] = orig_pos;
                sample_pts[1] = orig_pos + down_axis * (0.40 * meta.half_len);
                sample_pts[2] = orig_pos + down_axis * (0.80 * meta.half_len);
                sample_pts[3] = orig_pos + down_axis * (1.18 * meta.half_len);
                let mut sample_count = 4usize;
                if meta.half_width > 0.22 && side_axis.length_squared() > 0.5 {
                    let mid_pt = orig_pos + down_axis * (0.75 * meta.half_len);
                    sample_pts[4] = mid_pt + side_axis * (0.42 * meta.half_width);
                    sample_pts[5] = mid_pt - side_axis * (0.42 * meta.half_width);
                    sample_count = 6;
                }

                let mut best_penetration = 0.0_f32;
                let mut best_pt = orig_pos;
                let mut best_delta = Vec3::ZERO;
                let mut best_normal = Vec3::ZERO;

                for &pt in sample_pts.iter().take(sample_count) {
                    let mut cur = pt;
                    for cap in capsules.iter().take(cap_count).flatten() {
                        let (a, b, cap_r) = *cap;
                        let min_dist = (cap_r + meta.radius * 0.58).min(meta.rest_leg_min_dist);
                        if min_dist <= 1e-4 {
                            continue;
                        }
                        let ab = b - a;
                        let ab_len_sq = ab.length_squared();
                        if ab_len_sq < 1e-6 {
                            continue;
                        }
                        let t = ((cur - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0);
                        let closest = a + ab * t;
                        let diff = cur - closest;
                        let dist_sq = diff.length_squared();

                        let flipped_side = should_flip_skirt_outward(
                            diff,
                            expected_outward_lh,
                            dist_sq,
                            min_dist,
                        );
                        if flipped_side {
                            let target = closest + expected_outward_lh * min_dist;
                            let step_delta = target - cur;
                            let pen = step_delta.length();
                            cur = target;
                            let total_delta = cur - pt;
                            if pen > best_penetration {
                                best_penetration = pen;
                                best_pt = pt;
                                best_delta = total_delta;
                                best_normal = expected_outward_lh;
                            }
                        } else if dist_sq < min_dist * min_dist {
                            let dist = dist_sq.sqrt();
                            let raw_n = if dist > 1e-5 {
                                diff / dist
                            } else if expected_outward_lh.length_squared() > 0.25 {
                                expected_outward_lh
                            } else if let Some(pivot) = bone_pivot_lh {
                                (pivot - closest).normalize_or_zero()
                            } else {
                                Vec3::new(cur.x.signum(), 0.0, 1.0).normalize_or_zero()
                            };
                            // 强外向引导：防止腿从两片裙条之间撞击时把裙片往左右两侧劈开（八字缝），
                            // 改为共同朝裙片自身的外法向抬起，并在非纯法向时按投影比补足推出量
                            let has_outward = expected_outward_lh.length_squared() > 0.25;
                            let n = if has_outward {
                                let dot = raw_n.dot(expected_outward_lh);
                                let downward = (-raw_n.y - 0.05).max(0.0);
                                let t = ((0.75 - dot).max(0.0) / 0.90 + downward * 1.1)
                                    .clamp(0.0, 1.0);
                                if t > 1e-4 {
                                    let out_w = 0.90 * t;
                                    (raw_n * (1.0 - out_w) + expected_outward_lh * out_w)
                                        .normalize_or_zero()
                                } else {
                                    raw_n
                                }
                            } else {
                                raw_n
                            };
                            let raw_pen = min_dist - dist;
                            let proj = raw_n.dot(n).max(0.45);
                            let pen = raw_pen / proj;
                            cur += n * pen;
                            let total_delta = cur - pt;
                            if pen > best_penetration {
                                best_penetration = pen;
                                best_pt = pt;
                                best_delta = total_delta;
                                best_normal = n;
                            }
                        }
                    }
                }

                let pushed_pos = orig_pos + best_delta;
                if best_penetration > 0.0 && pushed_pos.is_finite() {
                    self.last_collision_pushed = true;
                    pass_pushed = true;
                    let lever_min = (0.30 * meta.half_len).max(0.22);
                    let lever_min_sq = lever_min * lever_min;
                    let mut rotated = false;
                    if let Some(pivot) = bone_pivot_lh {
                        let v0 = best_pt - pivot;
                        let v1 = (best_pt + best_delta) - pivot;
                        if v0.length_squared() > lever_min_sq && v1.length_squared() > lever_min_sq {
                            let raw_rot = Quat::from_rotation_arc(v0.normalize(), v1.normalize());
                            let (axis, angle) = raw_rot.to_axis_angle();
                            // 单轮旋转上限控制在 0.48 rad（两轮累计约 55°），防止单帧暴力扭转把闭合裙环翻进欧拉万向节死锁区间
                            let clamped_angle = angle.min(0.48);
                            let rot_delta = if axis.is_finite() && clamped_angle > 1e-5 {
                                Quat::from_axis_angle(axis, clamped_angle)
                            } else {
                                Quat::IDENTITY
                            };
                            let (_, r, _) = rb_mat.to_scale_rotation_translation();
                            if r.length_squared() > 1e-6 {
                                let new_rot = (rot_delta * r.normalize()).normalize();
                                let new_pos = pivot + rot_delta * (orig_pos - pivot);
                                rb_mat = Mat4::from_rotation_translation(new_rot, new_pos);
                                rotated = true;
                            }
                        }
                    }
                    if !rotated {
                        rb_mat.w_axis = pushed_pos.extend(1.0);
                    }

                    if rb_mat.is_finite() {
                        body.set_transform(rb_mat);
                        if bone_idx >= 0
                            && (bone_idx as usize) < self.leg_work_bone_transforms.len()
                        {
                            let b_idx = bone_idx as usize;
                            let new_bone_left = match rb_data.physics_mode {
                                PhysicsMode::Physics => rb_data.compute_bone_matrix(rb_mat),
                                PhysicsMode::PhysicsWithBone => {
                                    let p_lh = bone_pivot_lh.unwrap_or(orig_pos);
                                    rb_data.compute_bone_matrix_rotation_only(rb_mat, p_lh)
                                }
                                PhysicsMode::FollowBone => unreachable!(),
                            };
                            let updated_right = super::inv_z(new_bone_left);
                            if updated_right.is_finite() {
                                self.leg_work_bone_transforms[b_idx] = updated_right;
                            }
                        }
                    }
                    if pass == 0 {
                        let vel = body.get_linear_velocity();
                        if vel.is_finite() && best_normal.length_squared() > 1e-6 {
                            let inward = vel.dot(best_normal);
                            if inward < 0.0 {
                                let corrected = vel - best_normal * (inward * 1.12);
                                body.set_linear_velocity(corrected.x, corrected.y, corrected.z);
                            }
                        }
                        let ang = body.get_angular_velocity();
                        if ang.is_finite() {
                            let ang_damp = 0.35_f32.powf((self.last_step_dt * 60.0).clamp(0.25, 2.0));
                            body.set_angular_velocity(ang.x * ang_damp, ang.y * ang_damp, ang.z * ang_damp);
                        }
                    }
                }
            }
            if !pass_pushed {
                break;
            }
        }
    }

    fn initialize_collision_metadata(
        &mut self,
        _bone_transforms: &[Mat4],
        bone_manager: &crate::skeleton::BoneManager,
    ) {
        self.body_collision_initialized = true;

        let pelvis_idx = find_any_bone(bone_manager, &["下半身", "腰", "hips", "Hips", "pelvis"]);
        let spine_idx = find_any_bone(bone_manager, &["上半身", "spine", "Spine"]);
        let chest_idx = find_any_bone(bone_manager, &["上半身2", "chest", "Chest", "upperChest"]);
        let neck_idx = find_any_bone(bone_manager, &["首", "neck", "Neck"]);
        let head_idx = find_any_bone(bone_manager, &["頭", "head", "Head"]);

        self.pelvis_bone_idx = pelvis_idx;
        self.torso_bone_indices = [pelvis_idx, spine_idx, chest_idx, neck_idx, head_idx];

        let pelvis_rest_mat_lh = pelvis_idx
            .and_then(|idx| bone_manager.get_bone(idx))
            .filter(|b| b.bind_global.is_finite())
            .map(|b| super::inv_z(b.bind_global))
            .unwrap_or(Mat4::IDENTITY);
        let pelvis_rest_inv = if pelvis_rest_mat_lh.determinant().abs() > 1e-6 {
            pelvis_rest_mat_lh.inverse()
        } else {
            Mat4::IDENTITY
        };
        self.pelvis_rest_rot_inv = Mat3::from_mat4(pelvis_rest_mat_lh).transpose();

        self.leg_chains[0] = find_leg_chain(
            bone_manager,
            &["左足", "leftUpperLeg", "LeftUpperLeg"],
            &["左ひざ", "左膝", "leftLowerLeg", "LeftLowerLeg"],
            &["左足首", "leftFoot", "LeftFoot"],
            &["左つま先", "左足先EX", "leftToes", "LeftToes"],
        );
        self.leg_chains[1] = find_leg_chain(
            bone_manager,
            &["右足", "rightUpperLeg", "RightUpperLeg"],
            &["右ひざ", "右膝", "rightLowerLeg", "RightLowerLeg"],
            &["右足首", "rightFoot", "RightFoot"],
            &["右つま先", "右足先EX", "rightToes", "RightToes"],
        );

        let rest_bone_lh = |idx: usize| -> Option<Vec3> {
            bone_manager.get_bone(idx).map(|b| {
                let p = b.initial_position;
                Vec3::new(p.x, p.y, -p.z)
            })
        };
        let mut rest_leg_capsules: [Option<(Vec3, Vec3, f32)>; 6] = [None; 6];
        let mut rest_leg_count = 0usize;
        for chain in self.leg_chains.iter().flatten() {
            let (Some(hip_lh), Some(knee_lh)) = (rest_bone_lh(chain.0), rest_bone_lh(chain.1)) else {
                continue;
            };
            let thigh_len = (knee_lh - hip_lh).length();
            if thigh_len < 0.2 {
                continue;
            }
            let leg_scale = (thigh_len / 4.2).clamp(0.4, 2.0);
            if rest_leg_count < rest_leg_capsules.len() {
                rest_leg_capsules[rest_leg_count] = Some((hip_lh, knee_lh, 0.80 * leg_scale));
                rest_leg_count += 1;
            }
            if let Some(ankle_idx) = chain.2 {
                if let Some(ankle_lh) = rest_bone_lh(ankle_idx) {
                    if (ankle_lh - knee_lh).length_squared() > 0.04
                        && rest_leg_count < rest_leg_capsules.len()
                    {
                        rest_leg_capsules[rest_leg_count] =
                            Some((knee_lh, ankle_lh, 0.60 * leg_scale));
                        rest_leg_count += 1;
                    }
                    if rest_leg_count < rest_leg_capsules.len() {
                        if let Some(toe_idx) = chain.3 {
                            if let Some(toe_lh) = rest_bone_lh(toe_idx) {
                                if (toe_lh - ankle_lh).length_squared() > 0.02 {
                                    rest_leg_capsules[rest_leg_count] =
                                        Some((ankle_lh, toe_lh, 0.40 * leg_scale));
                                    rest_leg_count += 1;
                                }
                            }
                        } else {
                            let foot_len = 0.95 * leg_scale;
                            let dir_world_lh = Vec3::new(0.0, -0.22, -1.0).normalize();
                            rest_leg_capsules[rest_leg_count] = Some((
                                ankle_lh,
                                ankle_lh + dir_world_lh * foot_len,
                                0.40 * leg_scale,
                            ));
                            rest_leg_count += 1;
                        }
                    }
                }
            }
        }

        let mut head_descendants = HashSet::new();
        if let Some(idx) = head_idx {
            head_descendants.extend(bone_manager.collect_descendants(idx));
        }
        let mut arm_descendants = HashSet::new();
        for arm_name in [
            "左肩",
            "左腕",
            "右肩",
            "右腕",
            "leftShoulder",
            "leftUpperArm",
            "rightShoulder",
            "rightUpperArm",
        ] {
            if let Some(idx) = bone_manager.find_bone_by_name(arm_name) {
                arm_descendants.extend(bone_manager.collect_descendants(idx));
            }
        }
        let mut lower_body_descendants = HashSet::new();
        for root_name in ["下半身", "腰", "hips", "Hips", "pelvis"] {
            if let Some(idx) = bone_manager.find_bone_by_name(root_name) {
                lower_body_descendants.extend(bone_manager.collect_descendants(idx));
            }
        }
        let mut leg_and_excluded_bones = HashSet::new();
        leg_and_excluded_bones.extend(&head_descendants);
        leg_and_excluded_bones.extend(&arm_descendants);
        for excl_name in ["左足", "右足", "leftUpperLeg", "rightUpperLeg"] {
            if let Some(idx) = bone_manager.find_bone_by_name(excl_name) {
                leg_and_excluded_bones.extend(bone_manager.collect_descendants(idx));
            }
        }

        for meta in &mut self.dynamic_body_meta {
            let Some(rb) = self.rigid_bodies.get(meta.rb_idx) else {
                continue;
            };
            let b_idx_opt = if rb.bone_index >= 0 {
                Some(rb.bone_index as usize)
            } else {
                None
            };
            let bone_name = b_idx_opt
                .and_then(|bi| bone_manager.get_bone(bi))
                .map(|b| b.name.as_str())
                .unwrap_or("");

            meta.is_head_accessory = b_idx_opt.is_some_and(|bi| head_descendants.contains(&bi))
                || is_head_or_hair_name(&rb.name)
                || is_head_or_hair_name(bone_name);

            let is_non_cloth = is_hair_or_non_cloth_name(&rb.name)
                || (!bone_name.is_empty() && is_hair_or_non_cloth_name(bone_name))
                || b_idx_opt.is_some_and(|bi| leg_and_excluded_bones.contains(&bi));

            meta.is_cloth = if is_non_cloth {
                false
            } else if is_cloth_or_skirt_name(&rb.name)
                || (!bone_name.is_empty() && is_cloth_or_skirt_name(bone_name))
            {
                true
            } else {
                b_idx_opt.is_some_and(|bi| lower_body_descendants.contains(&bi))
            };

            let init_pos_lh = rb.initial_transform.w_axis.truncate();
            let rel_pos = pelvis_rest_inv.transform_point3(init_pos_lh);
            let horiz = Vec3::new(rel_pos.x, 0.0, rel_pos.z);
            meta.rest_outward_pelvis = if horiz.length_squared() > 0.02 {
                horiz.normalize()
            } else {
                Vec3::ZERO
            };

            if meta.is_cloth && rest_leg_count > 0 {
                let down_axis = -rb.initial_transform.y_axis.truncate().normalize_or_zero();
                let side_axis = rb.initial_transform.x_axis.truncate().normalize_or_zero();
                let mut rest_pts = [Vec3::ZERO; 6];
                rest_pts[0] = init_pos_lh;
                rest_pts[1] = init_pos_lh + down_axis * (0.35 * meta.half_len);
                rest_pts[2] = init_pos_lh + down_axis * (0.70 * meta.half_len);
                rest_pts[3] = init_pos_lh + down_axis * meta.half_len;
                let mut rest_pt_count = 4usize;
                if meta.half_width > 0.22 && side_axis.length_squared() > 0.5 {
                    let mid_pt = init_pos_lh + down_axis * (0.65 * meta.half_len);
                    rest_pts[4] = mid_pt + side_axis * (0.42 * meta.half_width);
                    rest_pts[5] = mid_pt - side_axis * (0.42 * meta.half_width);
                    rest_pt_count = 6;
                }
                let mut min_dist = f32::MAX;
                let mut min_cap_r = 0.0f32;
                for cap in rest_leg_capsules.iter().take(rest_leg_count).flatten() {
                    let (a, b, cap_r) = *cap;
                    let ab = b - a;
                    let ab_len_sq = ab.length_squared();
                    if ab_len_sq < 1e-6 {
                        continue;
                    }
                    for &pt in rest_pts.iter().take(rest_pt_count) {
                        let t = ((pt - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0);
                        let d = pt.distance(a + ab * t);
                        if d < min_dist {
                            min_dist = d;
                            min_cap_r = cap_r;
                        }
                    }
                }
                if min_dist < f32::MAX * 0.5 {
                    let default_min = min_cap_r + meta.radius * 0.58;
                    meta.rest_leg_min_dist = if min_dist >= default_min {
                        f32::MAX
                    } else {
                        // 静止态靠近大腿不应把小腿/脚的防穿模距离压成 0，保留至少 0.78 倍胶囊半径底线
                        (min_dist * 0.94).max(min_cap_r * 0.78)
                    };
                }
            }

            if let Some(ref body) = rb.bullet_body {
                let mut tag = BW_TAG_DYNAMIC;
                if meta.is_cloth {
                    tag |= BW_TAG_CLOTH;
                }
                if meta.is_head_accessory {
                    tag |= BW_TAG_HEAD_ACC;
                }
                body.set_user_index(tag);
            }
        }

        let rigid_bodies = &self.rigid_bodies;
        self.dynamic_body_meta
            .sort_by_key(|meta| bone_depth_of(rigid_bodies, meta.rb_idx, bone_manager));
        self.dynamic_rb_order = self
            .dynamic_body_meta
            .iter()
            .map(|m| m.rb_idx)
            .collect();
        self.cloth_body_set = self
            .dynamic_body_meta
            .iter()
            .filter(|m| m.is_cloth)
            .map(|m| m.rb_idx)
            .collect();
    }

    fn build_calibrated_proxy_colliders(
        &mut self,
        bone_manager: &crate::skeleton::BoneManager,
        bone_transforms: &[Mat4],
    ) {
        let rest_bone_lh = |idx: usize| -> Option<Vec3> {
            bone_manager
                .get_bone(idx)
                .map(|b| {
                    let p = b.initial_position;
                    Vec3::new(p.x, p.y, -p.z)
                })
                .or_else(|| {
                    bone_transforms.get(idx).filter(|m| m.is_finite()).map(|m| {
                        let p = m.w_axis.truncate();
                        Vec3::new(p.x, p.y, -p.z)
                    })
                })
        };

        let mut body_scale = 1.0_f32;
        if let (Some(p_lh), Some(h_lh)) = (
            self.torso_bone_indices[0].and_then(&rest_bone_lh),
            self.torso_bone_indices[4].and_then(&rest_bone_lh),
        ) {
            let h = (h_lh - p_lh).length();
            if h > 0.5 {
                body_scale = (h / 7.2).clamp(0.45, 2.0);
            }
        }

        let mut specs: Vec<(Vec3, Vec3, f32, f32, ProxySegment, i32)> = Vec::with_capacity(12);

        // 1. 躯干/骨盆/胸/颈代理胶囊
        let torso_radii = [0.54 * body_scale, 0.60 * body_scale, 0.46 * body_scale];
        let mut torso_chain = [0usize; 4];
        let mut torso_len = 0usize;
        for idx_opt in self.torso_bone_indices.iter().take(4) {
            if let Some(idx) = *idx_opt {
                torso_chain[torso_len] = idx;
                torso_len += 1;
            }
        }
        for (i, pair) in torso_chain[..torso_len].windows(2).take(3).enumerate() {
            if let (Some(a), Some(b)) = (rest_bone_lh(pair[0]), rest_bone_lh(pair[1])) {
                if (b - a).length_squared() > 0.04 {
                    specs.push((
                        a,
                        b,
                        torso_radii[i.min(torso_radii.len() - 1)],
                        body_scale,
                        ProxySegment::BoneToBone {
                            bone_a: pair[0],
                            bone_b: pair[1],
                        },
                        BW_TAG_PROXY_TORSO,
                    ));
                }
            }
        }

        // 2. 头部代理胶囊（腿脚段交由拓扑枢纽铰链防穿模处理，避免圆柱把相邻裙片向两侧掰开漏出膝盖）
        if let Some(head_idx) = self.torso_bone_indices[4] {
            if let Some(h_lh) = rest_bone_lh(head_idx) {
                let up_len = 1.25 * body_scale;
                specs.push((
                    h_lh,
                    h_lh + Vec3::Y * up_len,
                    0.74 * body_scale,
                    body_scale,
                    ProxySegment::BoneUpOffset {
                        bone_a: head_idx,
                        up_len,
                    },
                    BW_TAG_PROXY_HEAD,
                ));
            }
        }

        // 对每条代理胶囊用真实静息态动态刚体做安全半径标定，避免静止态直接撑爆或微抖
        for (a_rest, b_rest, desired_r, scale, segment, tag) in specs {
            let seg_len = (b_rest - a_rest).length();
            if seg_len < 0.05 {
                continue;
            }
            let radius = self.calibrate_proxy_radius(a_rest, b_rest, desired_r, scale, tag);
            let Some(shape) = BulletShape::capsule(radius, seg_len) else {
                continue;
            };
            let init_mat = compute_proxy_transform(segment, bone_transforms)
                .unwrap_or_else(|| segment_transform_lh(a_rest, b_rest).unwrap_or(Mat4::IDENTITY));
            let info = RigidBodyInfo {
                mass: 0.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                friction: 0.08,
                restitution: 0.0,
                additional_damping: false,
                is_kinematic: true,
                disable_deactivation: true,
                no_contact_response: false,
                initial_transform: init_mat,
            };
            let Some(body) = BulletRigidBody::new(&info, &shape) else {
                continue;
            };
            body.set_user_index(tag);
            self.world.add_rigid_body(&body, 1, -1);
            self.proxy_colliders.push(ProxyCollider {
                body,
                _shape: shape,
                segment,
                _tag: tag,
            });
        }
    }

    fn calibrate_proxy_radius(
        &self,
        a_rest: Vec3,
        b_rest: Vec3,
        desired_r: f32,
        scale: f32,
        tag: i32,
    ) -> f32 {
        let ab = b_rest - a_rest;
        let ab_len_sq = ab.length_squared();
        if ab_len_sq < 1e-6 {
            return desired_r;
        }
        let mut safe_r = desired_r;
        for meta in &self.dynamic_body_meta {
            let relevant = match tag {
                BW_TAG_PROXY_HEAD => !meta.is_head_accessory,
                BW_TAG_PROXY_LEG => meta.is_cloth,
                BW_TAG_PROXY_TORSO => true,
                _ => false,
            };
            if !relevant {
                continue;
            }
            let Some(rb) = self.rigid_bodies.get(meta.rb_idx) else {
                continue;
            };
            let p = rb.initial_transform.w_axis.truncate();
            let t = ((p - a_rest).dot(ab) / ab_len_sq).clamp(0.0, 1.0);
            let dist = p.distance(a_rest + ab * t);
            let dyn_r = meta.bullet_half_extent.min(meta.radius);
            if dist > dyn_r + 0.04 * scale {
                let margin_r = (dist - dyn_r - 0.015).max(0.06 * scale);
                safe_r = safe_r.min(margin_r);
            }
        }
        safe_r.max(0.06 * scale)
    }

    fn apply_solver_mode(world: &BulletWorld, soft_solver: bool, physics_fps: f32) -> i32 {
        let clamped_fps = if physics_fps.is_finite() {
            physics_fps.clamp(15.0, 240.0)
        } else {
            60.0
        };
        let low_fps_ratio = (60.0 / clamped_fps).max(1.0);
        let high_fps_cfm_scale = (60.0 / clamped_fps).min(1.0);
        if soft_solver {
            let iters = ((24.0 * low_fps_ratio.powf(0.5)).round() as i32).max(24);
            world.set_solver_params(iters, 0.0005 * high_fps_cfm_scale, 0.15);
            iters
        } else {
            // 低物理帧率下按步长比补偿迭代次数；默认 16 次迭代搭配轻量 CFM 防止闭合裙环过约束卡死，
            // 高帧率下按 60/fps 同比收缩 CFM，避免 Bullet cfm *= invTimeStep 造成 120/240Hz 软化震荡
            let iters = ((16.0 * low_fps_ratio.powf(1.25)).round() as i32).max(16);
            world.set_solver_params(iters, 0.0002 * high_fps_cfm_scale, 0.18);
            iters
        }
    }

    /// 获取 C++ 侧存活对象计数（调试用）
    pub fn alloc_stats() -> bullet_ffi::BulletAllocStats {
        bullet_ffi::get_alloc_stats()
    }
}

impl Drop for MMDPhysics {
    fn drop(&mut self) {
        // Bullet3 要求：必须在 destroy 对象前先从世界中移除。
        // Rust 默认按声明顺序 drop 字段（joints → rigid_bodies → proxy_colliders → world），
        // 如果不先移除，bw_world_destroy 会访问已释放的指针导致崩溃。
        for joint in &self.joints {
            if let Some(ref constraint) = joint.constraint {
                self.world.remove_constraint(constraint);
            }
        }
        for rb in &self.rigid_bodies {
            if let Some(ref body) = rb.bullet_body {
                self.world.remove_rigid_body(body);
            }
        }
        for proxy in &self.proxy_colliders {
            self.world.remove_rigid_body(&proxy.body);
        }
        // 之后 Rust 自动 drop 各字段（约束/刚体/代理/世界），此时世界已为空，安全释放

        // 泄漏检测日志（仅在当前实例释放后检查全局计数）
        let stats = bullet_ffi::get_alloc_stats();
        if !stats.is_clean() {
            log::warn!(
                "[Bullet3] C++ 侧仍有存活对象: worlds={}, shapes={}, bodies={}, constraints={}, motionStates={}",
                stats.worlds, stats.shapes, stats.rigid_bodies,
                stats.constraints, stats.motion_states
            );
        }
    }
}

#[inline]
fn segment_transform_lh(a_lh: Vec3, b_lh: Vec3) -> Option<Mat4> {
    let diff = b_lh - a_lh;
    let len_sq = diff.length_squared();
    if len_sq < 1e-6 {
        return None;
    }
    let dir = diff / len_sq.sqrt();
    let center = (a_lh + b_lh) * 0.5;
    let rot = Quat::from_rotation_arc(Vec3::Y, dir);
    Some(Mat4::from_rotation_translation(rot, center))
}

#[inline]
fn compute_proxy_transform(segment: ProxySegment, bone_transforms: &[Mat4]) -> Option<Mat4> {
    match segment {
        ProxySegment::BoneToBone { bone_a, bone_b } => {
            let ma = bone_transforms.get(bone_a).filter(|m| m.is_finite())?;
            let mb = bone_transforms.get(bone_b).filter(|m| m.is_finite())?;
            let pa = ma.w_axis.truncate();
            let pb = mb.w_axis.truncate();
            segment_transform_lh(
                Vec3::new(pa.x, pa.y, -pa.z),
                Vec3::new(pb.x, pb.y, -pb.z),
            )
        }
        ProxySegment::BoneUpOffset { bone_a, up_len } => {
            let ma = bone_transforms.get(bone_a).filter(|m| m.is_finite())?;
            let pa_rh = ma.w_axis.truncate();
            let up_rh = ma.y_axis.truncate().normalize_or_zero();
            let pb_rh = pa_rh + up_rh * up_len;
            segment_transform_lh(
                Vec3::new(pa_rh.x, pa_rh.y, -pa_rh.z),
                Vec3::new(pb_rh.x, pb_rh.y, -pb_rh.z),
            )
        }
    }
}

fn interpolate_bone_transforms(prev: &[Mat4], curr: &[Mat4], alpha: f32, out: &mut [Mat4]) {
    let len = prev.len().min(curr.len()).min(out.len());
    for i in 0..len {
        let a = prev[i];
        let b = curr[i];
        if !a.is_finite() || !b.is_finite() {
            out[i] = b;
            continue;
        }
        let pos_a = a.w_axis.truncate();
        let pos_b = b.w_axis.truncate();
        let rot_a = Quat::from_mat4(&a);
        let rot_b = Quat::from_mat4(&b);
        if (pos_b - pos_a).length_squared() < 1e-8 && rot_a.dot(rot_b).abs() > 0.99999 {
            out[i] = b;
        } else {
            let pos = pos_a.lerp(pos_b, alpha);
            let rot = rot_a.slerp(rot_b, alpha);
            out[i] = Mat4::from_rotation_translation(rot, pos);
        }
    }
}

fn find_any_bone(bone_manager: &crate::skeleton::BoneManager, names: &[&str]) -> Option<usize> {
    names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name))
}

fn bone_depth_of(
    rigid_bodies: &[MmdRigidBodyData],
    rb_idx: usize,
    bone_manager: &crate::skeleton::BoneManager,
) -> usize {
    let mut depth = 0usize;
    if let Some(rb) = rigid_bodies.get(rb_idx) {
        let mut cur = rb.bone_index;
        let mut guard = 0usize;
        while cur >= 0 && guard < 64 {
            guard += 1;
            let Some(b) = bone_manager.get_bone(cur as usize) else {
                break;
            };
            depth += 1;
            cur = b.parent_index;
        }
    }
    depth
}

#[inline]
fn resolve_hierarchical_bone_origin(
    bone_idx: usize,
    bone_transforms: &[Mat4],
    bone_manager: &crate::skeleton::BoneManager,
) -> Vec3 {
    if let Some(bone) = bone_manager.get_bone(bone_idx) {
        let parent_idx = bone.parent_index;
        if parent_idx >= 0 && (parent_idx as usize) < bone_transforms.len() {
            let parent_global = bone_transforms[parent_idx as usize];
            if parent_global.is_finite() && bone.local_to_parent.is_finite() {
                return (parent_global * bone.local_to_parent).w_axis.truncate();
            }
        }
    }
    bone_transforms
        .get(bone_idx)
        .map(|m| m.w_axis.truncate())
        .unwrap_or(Vec3::ZERO)
}

#[inline]
fn compute_substeps_with_hysteresis(dt: f32, safe_fps: f32, max_substeps: i32) -> i32 {
    let ratio = dt * safe_fps;
    ((ratio - 0.15).ceil() as i32).clamp(1, max_substeps.max(1))
}

#[inline]
fn normalize_kin_delta_sq_to_60hz(raw_delta_sq: f32, dt: f32) -> f32 {
    let dt_scale = (dt * 60.0).clamp(0.25, 4.0);
    raw_delta_sq / (dt_scale * dt_scale)
}

#[inline]
fn is_micro_delta(a: &Mat4, b: &Mat4, dt: f32) -> bool {
    let scale = (dt * 60.0).clamp(0.25, 2.0);
    let max_pos = 0.003 * scale;
    let pos_diff_sq = (a.w_axis.truncate() - b.w_axis.truncate()).length_squared();
    if pos_diff_sq > max_pos * max_pos {
        return false;
    }
    let qa = Quat::from_mat4(a);
    let qb = Quat::from_mat4(b);
    let dot = qa.dot(qb).abs().clamp(0.0, 1.0);
    let max_angle = 0.0055 * scale;
    let min_dot = 1.0 - 0.5 * max_angle * max_angle;
    dot > min_dot
}

fn is_head_or_hair_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("髪")
        || lower.contains("hair")
        || lower.contains("頭")
        || lower.contains("head")
        || lower.contains("耳")
        || lower.contains("ear")
        || lower.contains("ツイン")
        || lower.contains("あほ毛")
}

#[inline]
fn should_flip_skirt_outward(
    diff: Vec3,
    expected_outward_lh: Vec3,
    dist_sq: f32,
    min_dist: f32,
) -> bool {
    expected_outward_lh.length_squared() > 0.25
        && diff.dot(expected_outward_lh) < -0.12
        && dist_sq < min_dist * min_dist
}

fn find_leg_chain(
    bone_manager: &crate::skeleton::BoneManager,
    hip_names: &[&str],
    knee_names: &[&str],
    ankle_names: &[&str],
    toe_names: &[&str],
) -> Option<(usize, usize, Option<usize>, Option<usize>, Mat3)> {
    let hip = hip_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name))?;
    let knee = knee_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name))?;
    let ankle = ankle_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name));
    let toe = toe_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name));
    let ankle_rest_rot_inv = ankle
        .and_then(|idx| bone_manager.get_bone(idx))
        .filter(|b| b.bind_global.is_finite())
        .map(|b| Mat3::from_mat4(super::inv_z(b.bind_global)).transpose())
        .unwrap_or(Mat3::IDENTITY);
    Some((hip, knee, ankle, toe, ankle_rest_rot_inv))
}

fn is_hair_or_non_cloth_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("髪")
        || lower.contains("hair")
        || lower.contains("頭")
        || lower.contains("head")
        || lower.contains("耳")
        || lower.contains("ear")
        || lower.contains("尻尾")
        || lower.contains("tail")
        || lower.contains("胸")
        || lower.contains("乳")
        || lower.contains("bust")
        || lower.contains("袖")
        || lower.contains("arm")
        || lower.contains("腕")
        || lower.contains("手")
}

fn is_cloth_or_skirt_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("スカート")
        || lower.contains("skirt")
        || lower.contains("ドレス")
        || lower.contains("dress")
        || lower.contains("裙")
        || lower.contains("服")
        || lower.contains("衣")
        || lower.contains("布")
        || lower.contains("マント")
        || lower.contains("cape")
        || lower.contains("coat")
        || lower.contains("cloak")
        || lower.contains("フリル")
        || lower.contains("裾")
        || lower.contains("前垂")
        || lower.contains("後ろ")
        || lower.contains("腰")
        || lower.contains("帯")
        || lower.contains("リボン")
        || lower.contains("ribbon")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{BoneLink, BoneManager};

    #[test]
    fn hierarchical_bone_origin_tracks_updated_parent_transform() {
        let mut bones = BoneManager::new();
        let mut root = BoneLink::new("腰".to_string());
        root.initial_position = Vec3::ZERO;

        let mut skirt0 = BoneLink::new("スカート前_0".to_string());
        skirt0.parent_index = 0;
        skirt0.initial_position = Vec3::new(0.0, 0.0, 1.0);

        let mut skirt1 = BoneLink::new("スカート前_1".to_string());
        skirt1.parent_index = 1;
        skirt1.initial_position = Vec3::new(0.0, -1.0, 1.0);

        bones.add_link(root);
        bones.add_link(skirt0);
        bones.add_link(skirt1);
        bones.build_hierarchy();

        let lifted = Mat4::from_rotation_translation(
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let transforms = vec![
            Mat4::IDENTITY,
            lifted,
            Mat4::from_translation(Vec3::new(0.0, -1.0, 1.0)),
        ];

        let origin = resolve_hierarchical_bone_origin(2, &transforms, &bones);
        assert!(
            (origin - Vec3::new(0.0, 0.0, 2.0)).length() < 1e-4,
            "子段裙摆枢纽应随抬起的父骨骼前移，实际={:?}",
            origin
        );
    }

    #[test]
    fn micro_delta_detects_tiny_shimmer_and_real_swing() {
        let a = Mat4::IDENTITY;
        let tiny = Mat4::from_rotation_translation(
            Quat::from_rotation_x(0.002),
            Vec3::new(0.001, 0.0, 0.0),
        );
        let gentle_120hz = Mat4::from_rotation_translation(
            Quat::from_rotation_x(0.0035),
            Vec3::new(0.002, 0.0, 0.0),
        );
        let swing = Mat4::from_rotation_x(0.15);
        assert!(is_micro_delta(&a, &tiny, 1.0 / 60.0));
        assert!(!is_micro_delta(&a, &swing, 1.0 / 60.0));
        // 120 FPS 下按时间缩窄容差，正常的缓速回落摆动不会被渲染帧死锁住
        assert!(!is_micro_delta(&a, &gentle_120hz, 1.0 / 120.0));
    }

    #[test]
    fn high_fps_120_substeps_hysteresis_and_kin_normalization() {
        // 120 FPS 伴随 ±10% 帧时间波动时，不应触发 substeps=2 翻倍跳到 240 Hz
        assert_eq!(compute_substeps_with_hysteresis(1.0 / 120.0, 120.0, 5), 1);
        assert_eq!(compute_substeps_with_hysteresis(0.0091, 120.0, 5), 1);
        // 60 FPS 渲染配合 120 FPS 物理应稳稳分拆为 2 子步
        assert_eq!(compute_substeps_with_hysteresis(1.0 / 60.0, 120.0, 5), 2);
        // 同一移动速度在 60 FPS 与 120 FPS 下的归一化位移平方一致
        let speed = 1.0_f32;
        let d60 = (speed / 60.0) * (speed / 60.0);
        let d120 = (speed / 120.0) * (speed / 120.0);
        assert!(
            (normalize_kin_delta_sq_to_60hz(d60, 1.0 / 60.0)
                - normalize_kin_delta_sq_to_60hz(d120, 1.0 / 120.0))
                .abs()
                < 1e-6
        );
    }

    static TEST_CONFIG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn proxy_colliders_include_foot_and_block_cloth_without_deforming_rest_pose() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_cfg = crate::physics::config::get_config();
        let mut cfg = saved_cfg.clone();
        cfg.enabled = true;
        cfg.gravity_y = -98.0;
        cfg.physics_fps = 60.0;
        cfg.max_substep_count = 5;
        cfg.joints_enabled = true;
        cfg.kinematic_filter = true;
        cfg.global_collision_enabled = true;
        cfg.cloth_leg_collision_enabled = true;
        cfg.idle_stabilize_enabled = false;
        crate::physics::config::set_config(cfg.clone());

        let mut bones = BoneManager::new();
        let specs = [
            ("下半身", -1, Vec3::new(0.0, 10.0, 0.0)),
            ("上半身", 0, Vec3::new(0.0, 12.0, 0.0)),
            ("頭", 1, Vec3::new(0.0, 16.0, 0.0)),
            ("左足", 0, Vec3::new(1.0, 9.5, 0.0)),
            ("左ひざ", 3, Vec3::new(1.0, 5.5, 0.0)),
            ("左足首", 4, Vec3::new(1.0, 1.5, 0.0)),
            ("左つま先", 5, Vec3::new(1.0, 0.8, 1.0)),
            ("スカート前", 0, Vec3::new(1.0, 7.5, 0.9)),
        ];
        let mut bone_transforms = Vec::with_capacity(specs.len());
        for (name, parent, pos) in specs {
            let mut b = BoneLink::new(name.to_string());
            b.parent_index = parent;
            b.initial_position = pos;
            bones.add_link(b);
            bone_transforms.push(Mat4::from_translation(pos));
        }
        bones.build_hierarchy();
        bones.update_transforms(false);

        let rbs = vec![
            mmd::pmx::rigid_body::RigidBody {
                local_name: "下半身".to_string(),
                universal_name: String::new(),
                bone_index: 0,
                group: 0,
                un_collision_group_flag: 0xFFFF,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
                size: [0.5, 0.5, 0.5],
                position: [0.0, 10.0, 0.0],
                rotation: [0.0, 0.0, 0.0],
                mass: 1.0,
                move_attenuation: 0.5,
                rotation_attenuation: 0.5,
                repulsion: 0.0,
                friction: 0.5,
                mode: mmd::pmx::rigid_body::RigidBodyMode::Static,
            },
            mmd::pmx::rigid_body::RigidBody {
                local_name: "スカート前".to_string(),
                universal_name: String::new(),
                bone_index: 7,
                group: 1,
                un_collision_group_flag: 0xFFFF,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
                size: [0.22, 0.22, 0.22],
                position: [1.0, 7.5, -0.9],
                rotation: [0.0, 0.0, 0.0],
                mass: 5.0,
                move_attenuation: 0.4,
                rotation_attenuation: 0.4,
                repulsion: 0.0,
                friction: 0.3,
                mode: mmd::pmx::rigid_body::RigidBodyMode::Dynamic,
            },
        ];
        let joints = vec![mmd::pmx::joint::Joint {
            local_name: "skirt_anchor".to_string(),
            universal_name: String::new(),
            type_: mmd::pmx::joint::JointType::Spring6DOF,
            rigid_body_a_index: 0,
            rigid_body_b_index: 1,
            position: [1.0, 9.5, -0.9],
            rotation: [0.0, 0.0, 0.0],
            position_min: [0.0, 0.0, 0.0],
            position_max: [0.0, 0.0, 0.0],
            rotation_min: [-1.4, -0.3, -0.3],
            rotation_max: [1.4, 0.3, 0.3],
            position_spring: [0.0, 0.0, 0.0],
            rotation_spring: [1.0, 1.0, 1.0],
        }];

        let mut physics = MMDPhysics::new().expect("create physics");
        physics.build_physics(&rbs, &joints, &bone_transforms);
        physics.init_proxy_colliders(&bones, &bone_transforms);
        physics.initialize(&bone_transforms);
        // 1 torso + 1 head inside Bullet (腿脚走拓扑铰链防穿模，不劈开裙片)
        assert_eq!(physics.proxy_colliders.len(), 2);

        // 让左大腿连续平滑地向前抬起 45° 顶起裙摆前片，验证枢轴铰链防腿穿模能把裙片自然顶向前方
        let hip_pos = Vec3::new(1.0, 9.5, 0.0);
        for frame in 1..=20 {
            let angle = -std::f32::consts::FRAC_PI_4 * ((frame as f32) / 12.0).min(1.0);
            let kick_rot = Quat::from_rotation_x(angle);
            let kick_mat = Mat4::from_rotation_translation(kick_rot, hip_pos);
            bone_transforms[3] = kick_mat;
            bone_transforms[4] = kick_mat * Mat4::from_translation(Vec3::new(0.0, -4.0, 0.0));
            bone_transforms[5] = kick_mat * Mat4::from_translation(Vec3::new(0.0, -8.0, 0.0));
            bone_transforms[6] = kick_mat * Mat4::from_translation(Vec3::new(0.0, -8.7, 1.0));
            physics.step_physics_with_bones(
                &bone_transforms,
                &bones,
                1.0 / 30.0,
                Mat4::IDENTITY,
                &cfg,
            );
        }
        let mut out_transforms = bone_transforms.clone();
        let _ = physics.get_dynamic_bone_transforms(&mut out_transforms, &bones, &cfg);
        assert!(
            out_transforms[7].w_axis.z > 1.2,
            "kicked leg should push front skirt forward (+Z in RH), got z={}",
            out_transforms[7].w_axis.z
        );

        crate::physics::config::set_config(saved_cfg);
    }

    #[test]
    fn test_low_physics_fps_dynamic_sync_and_solver_stability() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_cfg = crate::physics::config::get_config();
        let mut cfg = saved_cfg.clone();
        cfg.enabled = true;
        cfg.gravity_y = -98.0;
        cfg.physics_fps = 30.0;
        cfg.max_substep_count = 5;
        cfg.joints_enabled = true;
        cfg.idle_stabilize_enabled = false;
        cfg.soft_solver_enabled = false;
        crate::physics::config::set_config(cfg.clone());

        let chain_len = 13usize; // 1 root Static + 12 dynamic skirt links
        let step_y = 0.25f32;
        let mut bone_transforms = Vec::with_capacity(chain_len);
        let mut bone_manager = crate::skeleton::BoneManager::new();

        for i in 0..chain_len {
            let y = 10.0 - (i as f32) * step_y;
            bone_transforms.push(Mat4::from_translation(Vec3::new(0.0, y, 0.0)));
            let mut bone = crate::skeleton::BoneLink::new(format!("b_{i}"));
            bone.initial_position = Vec3::new(0.0, y, 0.0);
            bone.parent_index = if i == 0 { -1 } else { (i - 1) as i32 };
            bone_manager.add_bone(bone);
        }
        bone_manager.build_hierarchy();
        bone_manager.update_transforms(false);

        let pmx_rbs: Vec<mmd::pmx::rigid_body::RigidBody> = (0..chain_len)
            .map(|i| mmd::pmx::rigid_body::RigidBody {
                local_name: format!("rb_{i}"),
                universal_name: String::new(),
                bone_index: i as i32,
                group: 0,
                un_collision_group_flag: 0,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
                size: [0.1, 0.1, 0.1],
                position: [0.0, 10.0 - (i as f32) * step_y, 0.0],
                rotation: [0.0, 0.0, 0.0],
                mass: 40.0 - (i as f32) * 1.5,
                move_attenuation: 0.4,
                rotation_attenuation: 0.4,
                repulsion: 0.0,
                friction: 0.5,
                mode: if i == 0 {
                    mmd::pmx::rigid_body::RigidBodyMode::Static
                } else {
                    mmd::pmx::rigid_body::RigidBodyMode::Dynamic
                },
            })
            .collect();
        let pmx_joints: Vec<mmd::pmx::joint::Joint> = (0..(chain_len - 1))
            .map(|i| mmd::pmx::joint::Joint {
                local_name: format!("j_{i}"),
                universal_name: String::new(),
                type_: mmd::pmx::joint::JointType::Spring6DOF,
                rigid_body_a_index: i as i32,
                rigid_body_b_index: (i + 1) as i32,
                position: [0.0, 10.0 - ((i as f32) + 0.5) * step_y, 0.0],
                rotation: [0.0, 0.0, 0.0],
                position_min: [0.0, 0.0, 0.0],
                position_max: [0.0, 0.0, 0.0],
                rotation_min: [-0.2, -0.2, -0.2],
                rotation_max: [0.2, 0.2, 0.2],
                position_spring: [0.0, 0.0, 0.0],
                rotation_spring: [10.0, 10.0, 10.0],
            })
            .collect();

        let mut physics = MMDPhysics::new().expect("create MMDPhysics");
        physics.build_physics(&pmx_rbs, &pmx_joints, &bone_transforms);
        physics.initialize(&bone_transforms);
        assert!((physics.fps - 30.0).abs() < 1e-3);

        let initial_tail_y = bone_transforms[chain_len - 1].w_axis.y;
        for _ in 0..90 {
            physics.sync_bodies_with_model_velocity(
                &bone_transforms,
                1.0 / 60.0,
                Mat4::IDENTITY,
                &cfg,
            );
            physics.step_simulation(1.0 / 60.0, &cfg);
        }
        let mut out_transforms = bone_transforms.clone();
        let _ = physics.get_dynamic_bone_transforms(&mut out_transforms, &bone_manager, &cfg);
        let tail_dy_30 = out_transforms[chain_len - 1].w_axis.y - initial_tail_y;
        assert!(
            tail_dy_30 > -0.5,
            "12-link chain collapsed at 30 FPS: dy={tail_dy_30}"
        );

        // 动态修改 physics_fps、max_substep_count、gravity_y 必须实时同步
        cfg.physics_fps = 60.0;
        cfg.max_substep_count = 8;
        cfg.gravity_y = -49.0;
        physics.step_simulation(1.0 / 60.0, &cfg);
        assert!((physics.fps - 60.0).abs() < 1e-3);
        assert_eq!(physics.max_substep_count, 8);
        assert!((physics.last_gravity_y - (-49.0)).abs() < 1e-3);

        // 验证静止休眠（idle_settled_seconds >= 0.25）时修改 spring_baseline_offset 会立即唤醒物理
        cfg.idle_stabilize_enabled = true;
        physics.idle_settled_seconds = 1.0;
        cfg.spring_baseline_offset = -45.0;
        physics.step_physics_with_bones(&bone_transforms, &bone_manager, 1.0 / 60.0, Mat4::IDENTITY, &cfg);
        assert!(
            physics.idle_settled_seconds < 0.25,
            "修改 spring_baseline_offset 后应立即唤醒静止休眠物理，当前={}",
            physics.idle_settled_seconds
        );
        assert!((physics.last_spring_baseline_offset - (-45.0)).abs() < 1e-3);

        // 验证极端高重（mass=50）+ 静态锁死关节（pmin=pmax=0, rmin=rmax=0）在 -45 蓬松偏移下也不会垂直松脱
        let locked_rbs = vec![
            mmd::pmx::rigid_body::RigidBody {
                local_name: "torso".to_string(),
                universal_name: String::new(),
                bone_index: 0,
                group: 0,
                un_collision_group_flag: 0xFFFF,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
                size: [0.4, 0.4, 0.4],
                position: [0.0, 10.0, 0.0],
                rotation: [0.0, 0.0, 0.0],
                mass: 0.0,
                move_attenuation: 0.0,
                rotation_attenuation: 0.0,
                repulsion: 0.0,
                friction: 0.5,
                mode: mmd::pmx::rigid_body::RigidBodyMode::Static,
            },
            mmd::pmx::rigid_body::RigidBody {
                local_name: "locked_collar".to_string(),
                universal_name: String::new(),
                bone_index: 1,
                group: 1,
                un_collision_group_flag: 0xFFFF,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
                size: [0.25, 0.25, 0.25],
                position: [0.0, 8.5, -1.3],
                rotation: [0.0, 0.0, 0.0],
                mass: 50.0,
                move_attenuation: 0.9,
                rotation_attenuation: 0.9,
                repulsion: 0.0,
                friction: 0.3,
                mode: mmd::pmx::rigid_body::RigidBodyMode::Dynamic,
            },
        ];
        let locked_joints = vec![mmd::pmx::joint::Joint {
            local_name: "locked_anchor".to_string(),
            universal_name: String::new(),
            type_: mmd::pmx::joint::JointType::Spring6DOF,
            rigid_body_a_index: 0,
            rigid_body_b_index: 1,
            position: [0.0, 9.2, -1.3],
            rotation: [0.0, 0.0, 0.0],
            position_min: [0.0, 0.0, 0.0],
            position_max: [0.0, 0.0, 0.0],
            rotation_min: [0.0, 0.0, 0.0],
            rotation_max: [0.0, 0.0, 0.0],
            position_spring: [0.0, 0.0, 0.0],
            rotation_spring: [0.0, 0.0, 0.0],
        }];
        let locked_bt = vec![
            Mat4::from_translation(Vec3::new(0.0, 10.0, 0.0)),
            Mat4::from_translation(Vec3::new(0.0, 8.5, 1.3)),
        ];
        let mut locked_bm = BoneManager::new();
        for (name, p_idx, pos) in [
            ("下半身", -1, Vec3::new(0.0, 10.0, 0.0)),
            ("collar", 0, Vec3::new(0.0, 8.5, 1.3)),
        ] {
            let mut b = BoneLink::new(name.to_string());
            b.parent_index = p_idx;
            b.initial_position = pos;
            locked_bm.add_link(b);
        }
        locked_bm.build_hierarchy();
        locked_bm.update_transforms(false);
        let mut locked_ph = MMDPhysics::new().expect("create locked physics");
        locked_ph.build_physics(&locked_rbs, &locked_joints, &locked_bt);
        locked_ph.initialize(&locked_bt);
        cfg.soft_solver_enabled = false;
        cfg.idle_stabilize_enabled = false;
        cfg.spring_baseline_offset = -45.0;
        for _ in 0..60 {
            locked_ph.step_physics_with_bones(
                &locked_bt,
                &locked_bm,
                1.0 / 60.0,
                Mat4::IDENTITY,
                &cfg,
            );
        }
        let locked_y = locked_ph.rigid_bodies[1]
            .bullet_body
            .as_ref()
            .unwrap()
            .get_transform()
            .w_axis
            .y;
        assert!(
            (locked_y - 8.5).abs() < 0.08,
            "静态锁死锚点在 -45 偏移下不应垂直拉扯下垂，期望≈8.5，实测={locked_y}"
        );

        crate::physics::config::set_config(saved_cfg);
    }

    #[test]
    fn should_flip_skirt_outward_triggers_only_inside_min_dist() {
        let outward = Vec3::Z;
        assert!(should_flip_skirt_outward(
            Vec3::new(0.0, 0.0, -0.35),
            outward,
            0.35 * 0.35,
            0.8
        ));
        assert!(!should_flip_skirt_outward(
            Vec3::new(0.0, 0.0, -0.95),
            outward,
            0.95 * 0.95,
            0.8
        ));
        assert!(!should_flip_skirt_outward(
            Vec3::new(0.0, 0.0, 0.35),
            outward,
            0.35 * 0.35,
            0.8
        ));
    }

    #[test]
    fn closed_skirt_ring_recovers_after_leg_kick_without_spinlock() {
        let _guard = TEST_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_cfg = crate::physics::config::get_config();
        let mut cfg = saved_cfg.clone();
        cfg.enabled = true;
        cfg.gravity_y = -98.0;
        cfg.physics_fps = 60.0;
        cfg.max_substep_count = 5;
        cfg.joints_enabled = true;
        cfg.kinematic_filter = true;
        cfg.global_collision_enabled = true;
        cfg.cloth_leg_collision_enabled = true;
        cfg.idle_stabilize_enabled = true;
        cfg.soft_solver_enabled = false;
        cfg.spring_baseline_offset = 0.0;
        crate::physics::config::set_config(cfg.clone());

        // 构造带髋-膝骨链与闭合 4 片 2 层裙环的合成模型，模拟疾跑高抬腿顶开裙摆后急停回弹
        let mut bm = BoneManager::new();
        let bone_specs = [
            ("下半身", -1, Vec3::new(0.0, 10.0, 0.0)),
            ("左足", 0, Vec3::new(0.8, 9.5, 0.0)),
            ("左ひざ", 1, Vec3::new(0.8, 5.2, 0.0)),
            ("左足首", 2, Vec3::new(0.8, 1.0, 0.0)),
            ("右足", 0, Vec3::new(-0.8, 9.5, 0.0)),
            ("右ひざ", 4, Vec3::new(-0.8, 5.2, 0.0)),
            ("右足首", 5, Vec3::new(-0.8, 1.0, 0.0)),
            ("skirt_f_0", 0, Vec3::new(0.0, 9.2, 1.5)),
            ("skirt_f_1", 7, Vec3::new(0.0, 6.8, 1.8)),
            ("skirt_r_0", 0, Vec3::new(1.5, 9.2, 0.0)),
            ("skirt_r_1", 9, Vec3::new(1.8, 6.8, 0.0)),
            ("skirt_b_0", 0, Vec3::new(0.0, 9.2, -1.5)),
            ("skirt_b_1", 11, Vec3::new(0.0, 6.8, -1.8)),
            ("skirt_l_0", 0, Vec3::new(-1.5, 9.2, 0.0)),
            ("skirt_l_1", 13, Vec3::new(-1.8, 6.8, 0.0)),
        ];
        let mut bt = Vec::with_capacity(bone_specs.len());
        for (name, p_idx, pos) in bone_specs {
            let mut b = BoneLink::new(name.to_string());
            b.parent_index = p_idx;
            b.initial_position = pos;
            bm.add_link(b);
            bt.push(Mat4::from_translation(pos));
        }
        bm.build_hierarchy();
        bm.update_transforms(false);

        let mut rbs = Vec::new();
        rbs.push(mmd::pmx::rigid_body::RigidBody {
            local_name: "下半身".to_string(),
            universal_name: String::new(),
            bone_index: 0,
            group: 0,
            un_collision_group_flag: 0xFFFF,
            shape: mmd::pmx::rigid_body::RigidBodyShape::Sphere,
            size: [0.4, 0.4, 0.4],
            position: [0.0, 10.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            mass: 0.0,
            move_attenuation: 0.5,
            rotation_attenuation: 0.5,
            repulsion: 0.0,
            friction: 0.5,
            mode: mmd::pmx::rigid_body::RigidBodyMode::Static,
        });
        for &(pos_z, b_idx) in &[
            ([0.0_f32, 8.2, -1.6], 7i32),
            ([0.0, 5.8, -1.8], 8),
            ([1.6, 8.2, 0.0], 9),
            ([1.8, 5.8, 0.0], 10),
            ([0.0, 8.2, 1.6], 11),
            ([0.0, 5.8, 1.8], 12),
            ([-1.6, 8.2, 0.0], 13),
            ([-1.8, 5.8, 0.0], 14),
        ] {
            rbs.push(mmd::pmx::rigid_body::RigidBody {
                local_name: format!("Q_ring_{}", b_idx),
                universal_name: String::new(),
                bone_index: b_idx,
                group: 2,
                un_collision_group_flag: 0xFFFB,
                shape: mmd::pmx::rigid_body::RigidBodyShape::Capsule,
                size: [0.35, 1.4, 0.35],
                position: pos_z,
                rotation: [0.0, 0.0, 0.0],
                mass: 1.0,
                move_attenuation: 0.5,
                rotation_attenuation: 0.5,
                repulsion: 0.0,
                friction: 0.2,
                mode: mmd::pmx::rigid_body::RigidBodyMode::Dynamic,
            });
        }

        let mut joints = Vec::new();
        for &(parent_rb, child_rb, j_pos) in &[
            (0i32, 1i32, [0.0_f32, 9.3, -1.5]),
            (1, 2, [0.0, 6.9, -1.7]),
            (0, 3, [1.5, 9.3, 0.0]),
            (3, 4, [1.7, 6.9, 0.0]),
            (0, 5, [0.0, 9.3, 1.5]),
            (5, 6, [0.0, 6.9, 1.7]),
            (0, 7, [-1.5, 9.3, 0.0]),
            (7, 8, [-1.7, 6.9, 0.0]),
        ] {
            joints.push(mmd::pmx::joint::Joint {
                local_name: format!("Q_{}_{}", parent_rb, child_rb),
                universal_name: String::new(),
                type_: mmd::pmx::joint::JointType::Spring6DOF,
                rigid_body_a_index: parent_rb,
                rigid_body_b_index: child_rb,
                position: j_pos,
                rotation: [0.0, 0.0, 0.0],
                position_min: [0.0, 0.0, 0.0],
                position_max: [0.0, 0.0, 0.0],
                rotation_min: [-0.8, -0.4, -0.8],
                rotation_max: [0.8, 0.4, 0.8],
                position_spring: [0.0, 0.0, 0.0],
                rotation_spring: [0.0, 0.0, 0.0],
            });
        }
        // 横向闭合环约束（模拟 MMD Q横_* 关节）
        for &(a, b, pos) in &[
            (2i32, 4i32, [1.2_f32, 5.8, -1.2]),
            (4, 6, [1.2, 5.8, 1.2]),
            (6, 8, [-1.2, 5.8, 1.2]),
            (8, 2, [-1.2, 5.8, -1.2]),
        ] {
            joints.push(mmd::pmx::joint::Joint {
                local_name: format!("Q横_{}_{}", a, b),
                universal_name: String::new(),
                type_: mmd::pmx::joint::JointType::Spring6DOF,
                rigid_body_a_index: a,
                rigid_body_b_index: b,
                position: pos,
                rotation: [0.0, 0.0, 0.0],
                position_min: [-0.25, -0.25, -0.25],
                position_max: [0.25, 0.25, 0.25],
                rotation_min: [-0.6, -0.6, -0.6],
                rotation_max: [0.6, 0.6, 0.6],
                position_spring: [0.0, 0.0, 0.0],
                rotation_spring: [5.0, 5.0, 5.0],
            });
        }

        let mut ph = MMDPhysics::new().expect("create ring physics");
        ph.build_physics(&rbs, &joints, &bt);
        ph.initialize(&bt);
        for _ in 0..90 {
            ph.step_physics_with_bones(&bt, &bm, 1.0 / 60.0, Mat4::IDENTITY, &cfg);
        }
        let rest_pos: Vec<Vec3> = (1..=8)
            .map(|i| {
                ph.rigid_bodies[i]
                    .bullet_body
                    .as_ref()
                    .unwrap()
                    .get_transform()
                    .w_axis
                    .truncate()
            })
            .collect();

        // 模拟疾跑交替高抬腿 + 向前位移动作
        let mut pz = 0.0_f32;
        for f in 0..90 {
            let phase = (f as f32) * 0.25;
            let l_kick = phase.sin().max(0.0) * 1.05;
            let r_kick = (-phase.sin()).max(0.0) * 1.05;
            pz -= 0.12;
            let l_knee_pos = Vec3::new(0.8, 9.5 - 4.3 * l_kick.cos(), 4.3 * l_kick.sin());
            let r_knee_pos = Vec3::new(-0.8, 9.5 - 4.3 * r_kick.cos(), 4.3 * r_kick.sin());
            bt[2] = Mat4::from_rotation_translation(Quat::from_rotation_x(-l_kick), l_knee_pos);
            bt[3] = Mat4::from_translation(l_knee_pos + Vec3::new(0.0, -4.0, -0.6 * l_kick));
            bt[5] = Mat4::from_rotation_translation(Quat::from_rotation_x(-r_kick), r_knee_pos);
            bt[6] = Mat4::from_translation(r_knee_pos + Vec3::new(0.0, -4.0, -0.6 * r_kick));
            ph.step_physics_with_bones(
                &bt,
                &bm,
                1.0 / 60.0,
                Mat4::from_translation(Vec3::new(0.0, 0.0, pz)),
                &cfg,
            );
        }

        // 急停恢复站立待机：腿骨归位，运行 240 帧验证闭合裙环干净回弹且不发生旋转死锁
        bt[2] = Mat4::from_translation(Vec3::new(0.8, 5.2, 0.0));
        bt[3] = Mat4::from_translation(Vec3::new(0.8, 1.0, 0.0));
        bt[5] = Mat4::from_translation(Vec3::new(-0.8, 5.2, 0.0));
        bt[6] = Mat4::from_translation(Vec3::new(-0.8, 1.0, 0.0));
        for _ in 0..240 {
            ph.step_physics_with_bones(
                &bt,
                &bm,
                1.0 / 60.0,
                Mat4::from_translation(Vec3::new(0.0, 0.0, pz)),
                &cfg,
            );
        }
        let max_drift = (1..=8)
            .enumerate()
            .map(|(k, i)| {
                let p = ph.rigid_bodies[i]
                    .bullet_body
                    .as_ref()
                    .unwrap()
                    .get_transform()
                    .w_axis
                    .truncate();
                p.distance(rest_pos[k])
            })
            .fold(0.0_f32, f32::max);
        let max_ang_sq = (1..=8)
            .map(|i| {
                ph.rigid_bodies[i]
                    .bullet_body
                    .as_ref()
                    .unwrap()
                    .get_angular_velocity()
                    .length_squared()
            })
            .fold(0.0_f32, f32::max);

        assert!(
            max_drift < 0.25,
            "闭合裙环急停后应稳定回弹，实测最大漂移={max_drift}"
        );
        assert!(
            max_ang_sq < 1.0,
            "闭合裙环停步后不应残留高频打转死锁，实测 max_ang_sq={max_ang_sq}"
        );

        // 额外验证 120-120 FPS 伴随常见渲染帧时间微小波动时，裙环停步后稳定收敛且不残留高频微抖
        cfg.physics_fps = 120.0;
        crate::physics::config::set_config(cfg.clone());
        let mut ph120 = MMDPhysics::new().expect("create 120Hz ring physics");
        ph120.build_physics(&rbs, &joints, &bt);
        ph120.initialize(&bt);
        for f in 0..180 {
            let dt = if f % 2 == 0 { 0.0085 } else { 0.0081 };
            ph120.step_physics_with_bones(&bt, &bm, dt, Mat4::IDENTITY, &cfg);
        }
        let mut prev_positions: Vec<Vec3> = (1..=8)
            .map(|i| {
                ph120.rigid_bodies[i]
                    .bullet_body
                    .as_ref()
                    .unwrap()
                    .get_transform()
                    .w_axis
                    .truncate()
            })
            .collect();
        let mut max_frame_jitter = 0.0_f32;
        for f in 0..60 {
            let dt = if f % 2 == 0 { 0.0086 } else { 0.0080 };
            ph120.step_physics_with_bones(&bt, &bm, dt, Mat4::IDENTITY, &cfg);
            let mut out120 = bt.clone();
            let _ = ph120.get_dynamic_bone_transforms(&mut out120, &bm, &cfg);
            for (k, i) in (1..=8).enumerate() {
                let p = ph120.rigid_bodies[i]
                    .bullet_body
                    .as_ref()
                    .unwrap()
                    .get_transform()
                    .w_axis
                    .truncate();
                max_frame_jitter = max_frame_jitter.max(p.distance(prev_positions[k]));
                prev_positions[k] = p;
            }
        }
        assert!(
            max_frame_jitter < 0.005,
            "120 FPS 下静止后裙摆帧间位移抖动应收敛到极小值，实测={max_frame_jitter}"
        );

        crate::physics::config::set_config(saved_cfg);
    }
}
