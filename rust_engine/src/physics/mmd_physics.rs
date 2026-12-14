//! MMD 物理世界管理器
//!
//! 移植自 babylon-mmd，使用 Bullet3 引擎。
//! 实现 commitBodyStates / syncBodies / stepSimulation / syncBones 全套流程。

use std::collections::HashSet;

use glam::{Mat3, Mat4, Quat, Vec3};

use mmd::pmx::joint::Joint as PmxJoint;
use mmd::pmx::rigid_body::RigidBody as PmxRigidBody;

use super::bullet_ffi::{self, BulletWorld};
use super::config::{get_config, PhysicsConfig};
use super::mmd_joint::MmdJointData;
use super::mmd_rigid_body::{MmdRigidBodyData, PhysicsMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapsuleKind {
    Torso,
    Head,
    Leg,
}

#[derive(Debug, Clone)]
struct DynamicBodyMeta {
    rb_idx: usize,
    radius: f32,
    half_len: f32,
    half_width: f32,
    is_cloth: bool,
    is_head_accessory: bool,
    rest_outward_pelvis: Vec3,
    /// 按部位存储静止态下安全碰撞半径上限：[Torso, Head]；
    /// 若作者原本就让前摆/袖摆/侧披风贴靠在躯干或头部边，避免固定半径在静止时硬顶导致往前推飞或震荡。
    rest_min_dist: [f32; 2],
}

/// MMD 物理世界管理器（Bullet3 引擎）
///
/// 移植自 babylon-mmd，管理 Bullet3 世界、刚体、关节。
/// 物理在模型局部空间运行（Minecraft 仅绕 Y 轴旋转，重力方向不变）。
/// 流程：build_physics → 每帧 [sync_bodies → stepSimulation → sync_bones]
pub struct MMDPhysics {
    /// MMD 关节数据列表（Drop 顺序：约束先于刚体先于世界）
    joints: Vec<MmdJointData>,
    /// MMD 刚体数据列表
    pub rigid_bodies: Vec<MmdRigidBodyData>,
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

    /// 上一帧模型世界位置（用于计算移动速度实现惯性）
    prev_model_position: Option<Vec3>,

    // --- 静止防抖与休眠追踪（零每帧堆分配） ---
    prev_kinematic_positions: Vec<(usize, Vec3)>,
    prev_dynamic_transforms: Vec<Option<Mat4>>,
    last_world_speed_sq: f32,
    last_max_kin_delta_sq: f32,
    last_max_dyn_lin_sq: f32,
    last_max_dyn_ang_sq: f32,
    last_collision_pushed: bool,
    idle_settled_frames: u32,

    // --- 全局身体与裙腿防穿模缓存（零每帧堆分配） ---
    body_collision_initialized: bool,
    pelvis_bone_idx: Option<usize>,
    pelvis_rest_rot_inv: Mat3,
    torso_bone_indices: [Option<usize>; 5], // [pelvis, spine, chest, neck, head]
    leg_chains: [Option<(usize, usize, Option<usize>)>; 2],
    dynamic_body_meta: Vec<DynamicBodyMeta>,
    dynamic_rb_order: Vec<usize>,
    cloth_body_set: HashSet<usize>,
    last_soft_solver_enabled: bool,
    last_gravity_y: f32,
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
            world,
            fps: safe_fps,
            max_substep_count: config.max_substep_count.max(1),
            dynamic_bone_indices: HashSet::new(),
            dynamic_bone_buf: Vec::new(),
            prev_model_position: None,
            prev_kinematic_positions: Vec::new(),
            prev_dynamic_transforms: Vec::new(),
            last_world_speed_sq: 0.0,
            last_max_kin_delta_sq: 0.0,
            last_max_dyn_lin_sq: 0.0,
            last_max_dyn_ang_sq: 0.0,
            last_collision_pushed: false,
            idle_settled_frames: 0,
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

        self.world.set_kinematic_filter(config.kinematic_filter);
        self.joints_enabled = config.joints_enabled;
        Self::apply_solver_mode(&self.world, config.soft_solver_enabled, self.fps);
        self.last_soft_solver_enabled = config.soft_solver_enabled;

        // 先记录动态刚体元数据并预分配防抖/运动学缓存，在首次防穿模求解时补全骨骼层级与部位识别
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
                self.dynamic_body_meta.push(DynamicBodyMeta {
                    rb_idx: idx,
                    radius,
                    half_len,
                    half_width,
                    is_cloth: false,
                    is_head_accessory: false,
                    rest_outward_pelvis: Vec3::ZERO,
                    rest_min_dist: [f32::MAX; 2],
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

        // 第一步：同步运动学刚体位置并追踪运动学位移幅度
        let max_kin_delta_sq = self.sync_bodies_tracking_delta(bone_transforms);
        self.last_max_kin_delta_sq = max_kin_delta_sq;

        if !config.idle_stabilize_enabled
            || self.last_world_speed_sq >= 0.002
            || max_kin_delta_sq >= 0.000025
        {
            self.idle_settled_frames = 0;
        }

        // 第二步：给动态刚体施加惯性力
        if config.inertia_strength > 0.0 && self.last_world_speed_sq > 1e-8 {
            // 钳制世界速度（20 blocks/s 覆盖疾跑+速度药水，超出视为传送）
            let speed_sq = self.last_world_speed_sq;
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
            // 确保单个物理子步内速度增量不超过 max_linear_velocity
            let max_accel = config.max_linear_velocity * self.fps;

            // F = m * v / dt，再钳制力大小防止衣服拉伸；
            // 开启防腿/全局穿模时抑制裙摆被风/下落惯性推穿身体或大腿的幅度
            for (rb_idx, rb_data) in self.rigid_bodies.iter().enumerate() {
                if rb_data.physics_mode == PhysicsMode::FollowBone {
                    continue;
                }
                if let Some(ref body) = rb_data.bullet_body {
                    let mass = body.get_mass();
                    if mass > 0.0 {
                        let effective_vel = if self.cloth_body_set.contains(&rb_idx) {
                            let h_scale = if config.cloth_leg_collision_enabled {
                                0.14
                            } else if config.global_collision_enabled {
                                0.70
                            } else {
                                1.0
                            };
                            let up_scale = if config.global_collision_enabled {
                                0.55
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
                        // 钳制力：限制加速度上限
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
            self.idle_settled_frames = 0;
        }

        let fps_changed = (safe_fps - self.fps).abs() > 0.5;
        let solver_changed = config.soft_solver_enabled != self.last_soft_solver_enabled;
        if solver_changed || fps_changed {
            self.fps = safe_fps;
            Self::apply_solver_mode(&self.world, config.soft_solver_enabled, safe_fps);
            if solver_changed {
                for joint in &self.joints {
                    joint.apply_solver_mode(config.soft_solver_enabled);
                }
                self.last_soft_solver_enabled = config.soft_solver_enabled;
            }
            self.idle_settled_frames = 0;
        }
        if config.idle_stabilize_enabled && self.idle_settled_frames >= 15 {
            return;
        }

        let dt = delta_time.clamp(0.001, 0.1);
        let fixed_dt = 1.0 / self.fps.max(1.0);
        self.world
            .step(dt, self.max_substep_count.max(1), fixed_dt);

        // 速度钳制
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

                if is_low_motion {
                    // 静止或轻呼吸待机下抑制 6DOF 约束 ERP 残余微抖，柔顺模式下适度加宽静止死区
                    let (zero_lin_sq, zero_ang_sq, damp_lin_sq, damp_ang_sq, damp_factor) =
                        if config.soft_solver_enabled {
                            (0.045, 0.035, 0.85, 0.65, 0.65)
                        } else {
                            (0.025, 0.020, 0.64, 0.49, 0.72)
                        };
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
        self.last_world_speed_sq = 0.0;
        self.last_max_kin_delta_sq = 0.0;
        self.last_max_dyn_lin_sq = 0.0;
        self.last_max_dyn_ang_sq = 0.0;
        self.last_collision_pushed = false;
        self.idle_settled_frames = 0;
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
        let settled_sleep = config.idle_stabilize_enabled && self.idle_settled_frames >= 15;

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
                    if lin_sq < 0.16 && ang_sq < 0.12 && is_micro_delta(&prev_mat, &rb_matrix) {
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

    /// 物理步进后：全局身体防穿模（躯干/胸/头/手臂）与裙摆防腿穿模联合投影
    ///
    /// - 拓扑排序父优先迭代，实时刷新动态子段骨骼枢纽位置；
    /// - 对裙摆记录静止期相对骨盆外向基准向量，高速奔跑穿透腿骨中线时直接推回外侧，避免左右翻面锁死；
    /// - 全局开启时同步用躯干/骨盆/胸/头/手臂胶囊抵开穿入体内与卡住不恢复的衣物或长发。
    pub fn resolve_body_and_cloth_collisions(
        &mut self,
        bone_transforms: &mut [Mat4],
        bone_manager: &crate::skeleton::BoneManager,
        config: &PhysicsConfig,
    ) {
        self.last_collision_pushed = false;
        if config.idle_stabilize_enabled && self.idle_settled_frames >= 15 {
            return;
        }

        if !self.body_collision_initialized {
            self.initialize_collision_metadata(bone_transforms, bone_manager);
        }

        if !config.global_collision_enabled && !config.cloth_leg_collision_enabled {
            self.update_idle_settled_counter(config);
            return;
        }

        let mut capsules: [Option<(Vec3, Vec3, f32, CapsuleKind)>; 14] = [None; 14];
        let mut cap_count = 0usize;

        // 估算身材比例，兼容萝莉矮体型与高体型模型
        let mut body_scale = 1.0_f32;
        if let (Some(pelvis_idx), Some(head_idx)) =
            (self.torso_bone_indices[0], self.torso_bone_indices[4])
        {
            if let (Some(pm), Some(hm)) =
                (bone_transforms.get(pelvis_idx), bone_transforms.get(head_idx))
            {
                if pm.is_finite() && hm.is_finite() {
                    let torso_h = (hm.w_axis.truncate() - pm.w_axis.truncate()).length();
                    if torso_h > 0.5 {
                        body_scale = (torso_h / 7.2).clamp(0.45, 2.0);
                    }
                }
            }
        }

        if config.global_collision_enabled {
            // 躯干/骨盆/胸/颈分段胶囊（收紧半径贴合真实躯干轮廓，避免在腹前制造隐形外推气球）
            let torso_radii = [0.56 * body_scale, 0.62 * body_scale, 0.48 * body_scale];
            let mut chain_bones = [0usize; 4];
            let mut chain_len = 0usize;
            for idx_opt in self.torso_bone_indices.iter().take(4) {
                if let Some(idx) = *idx_opt {
                    chain_bones[chain_len] = idx;
                    chain_len += 1;
                }
            }
            for pair in chain_bones[..chain_len].windows(2).take(3) {
                if cap_count >= capsules.len() {
                    break;
                }
                if let (Some(m0), Some(m1)) =
                    (bone_transforms.get(pair[0]), bone_transforms.get(pair[1]))
                {
                    if m0.is_finite() && m1.is_finite() {
                        let a_rh = m0.w_axis.truncate();
                        let b_rh = m1.w_axis.truncate();
                        if (b_rh - a_rh).length_squared() > 0.04 {
                            let idx_r = cap_count.min(torso_radii.len() - 1);
                            capsules[cap_count] = Some((
                                Vec3::new(a_rh.x, a_rh.y, -a_rh.z),
                                Vec3::new(b_rh.x, b_rh.y, -b_rh.z),
                                torso_radii[idx_r],
                                CapsuleKind::Torso,
                            ));
                            cap_count += 1;
                        }
                    }
                }
            }

            // 头部胶囊
            if let Some(head_idx) = self.torso_bone_indices[4] {
                if let Some(hm) = bone_transforms.get(head_idx) {
                    if hm.is_finite() && cap_count < capsules.len() {
                        let head_rh = hm.w_axis.truncate();
                        let up_rh = hm.y_axis.truncate().normalize_or_zero();
                        let top_rh = head_rh + up_rh * (1.25 * body_scale);
                        capsules[cap_count] = Some((
                            Vec3::new(head_rh.x, head_rh.y, -head_rh.z),
                            Vec3::new(top_rh.x, top_rh.y, -top_rh.z),
                            0.78 * body_scale,
                            CapsuleKind::Head,
                        ));
                        cap_count += 1;
                    }
                }
            }
        }

        if config.cloth_leg_collision_enabled {
            for chain in self.leg_chains.iter().flatten() {
                let Some(hip_mat) = bone_transforms.get(chain.0) else { continue; };
                let Some(knee_mat) = bone_transforms.get(chain.1) else { continue; };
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
                    capsules[cap_count] =
                        Some((hip_lh, knee_lh, 0.82 * leg_scale, CapsuleKind::Leg));
                    cap_count += 1;
                }

                if let Some(ankle_idx) = chain.2 {
                    if let Some(ankle_mat) = bone_transforms.get(ankle_idx) {
                        if ankle_mat.is_finite() && cap_count < capsules.len() {
                            let ankle_rh = ankle_mat.w_axis.truncate();
                            let ankle_lh = Vec3::new(ankle_rh.x, ankle_rh.y, -ankle_rh.z);
                            capsules[cap_count] =
                                Some((knee_lh, ankle_lh, 0.62 * leg_scale, CapsuleKind::Leg));
                            cap_count += 1;
                        }
                    }
                }
            }
        }

        if cap_count == 0 || self.dynamic_body_meta.is_empty() {
            self.update_idle_settled_counter(config);
            return;
        }

        let pelvis_rot_lh = self
            .pelvis_bone_idx
            .and_then(|idx| bone_transforms.get(idx))
            .filter(|m| m.is_finite())
            .map(|m| Mat3::from_mat4(super::inv_z(*m)) * self.pelvis_rest_rot_inv)
            .unwrap_or(Mat3::IDENTITY);

        // 多轮拓扑前向投影：无穿模首轮即提前退出，避免无谓循环；推开时同步更新子骨骼枢纽
        for pass in 0..3 {
            let mut pass_pushed = false;
            for meta in &self.dynamic_body_meta {
                if !config.global_collision_enabled && !meta.is_cloth {
                    continue;
                }
                let Some(rb_data) = self.rigid_bodies.get(meta.rb_idx) else { continue; };
                let Some(ref body) = rb_data.bullet_body else { continue; };
                let mut rb_mat = body.get_transform();
                if !rb_mat.is_finite() {
                    continue;
                }
                let bone_idx = rb_data.bone_index;
                let bone_pivot_lh = if bone_idx >= 0 && (bone_idx as usize) < bone_transforms.len() {
                    let b_idx = bone_idx as usize;
                    let origin_rh = if rb_data.physics_mode == PhysicsMode::PhysicsWithBone {
                        resolve_hierarchical_bone_origin(b_idx, bone_transforms, bone_manager)
                    } else {
                        bone_transforms[b_idx].w_axis.truncate()
                    };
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
                sample_pts[1] = orig_pos + down_axis * (0.35 * meta.half_len);
                sample_pts[2] = orig_pos + down_axis * (0.70 * meta.half_len);
                sample_pts[3] = orig_pos + down_axis * meta.half_len;
                let mut sample_count = 4usize;
                if meta.is_cloth && meta.half_width > 0.22 && side_axis.length_squared() > 0.5 {
                    let mid_pt = orig_pos + down_axis * (0.65 * meta.half_len);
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
                        let (a, b, cap_r, kind) = *cap;
                        let default_min_dist = cap_r + meta.radius * 0.58;
                        let min_dist = match kind {
                            CapsuleKind::Head => {
                                if meta.is_head_accessory || !config.global_collision_enabled {
                                    continue;
                                }
                                default_min_dist.min(meta.rest_min_dist[1])
                            }
                            CapsuleKind::Torso => {
                                if !config.global_collision_enabled {
                                    continue;
                                }
                                default_min_dist.min(meta.rest_min_dist[0])
                            }
                            CapsuleKind::Leg => {
                                if !(config.cloth_leg_collision_enabled && meta.is_cloth) {
                                    continue;
                                }
                                default_min_dist
                            }
                        };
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

                        // 仅在腿部胶囊且深度穿过腿心到对侧时直接推回外侧；
                        // 躯干不做跨中心线瞬移推飞，避免待机前倾时误把前裙摆/衣襟顶翘起来。
                        let flipped_side = meta.is_cloth
                            && kind == CapsuleKind::Leg
                            && should_flip_skirt_outward(diff, expected_outward_lh, dist_sq, min_dist);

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
                            let n = if dist > 1e-5 {
                                diff / dist
                            } else if expected_outward_lh.length_squared() > 0.25 {
                                expected_outward_lh
                            } else if let Some(pivot) = bone_pivot_lh {
                                (pivot - closest).normalize_or_zero()
                            } else {
                                Vec3::new(cur.x.signum(), 0.0, 1.0).normalize_or_zero()
                            };
                            let pen = min_dist - dist;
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
                    let lever_min = (0.35 * meta.half_len).max(0.28);
                    let lever_min_sq = lever_min * lever_min;
                    if let Some(pivot) = bone_pivot_lh {
                        let v0 = best_pt - pivot;
                        let v1 = (best_pt + best_delta) - pivot;
                        if v0.length_squared() > lever_min_sq && v1.length_squared() > lever_min_sq {
                            let raw_rot =
                                Quat::from_rotation_arc(v0.normalize(), v1.normalize());
                            let (axis, angle) = raw_rot.to_axis_angle();
                            let clamped_angle = angle.min(0.35);
                            let rot_delta = if axis.is_finite() && clamped_angle > 1e-5 {
                                Quat::from_axis_angle(axis, clamped_angle)
                            } else {
                                Quat::IDENTITY
                            };
                            let (_, r, _) = rb_mat.to_scale_rotation_translation();
                            if r.length_squared() > 1e-6 {
                                let new_rot = (rot_delta * r.normalize()).normalize();
                                let new_pos = if rb_data.physics_mode == PhysicsMode::PhysicsWithBone
                                {
                                    pivot + rot_delta * (orig_pos - pivot)
                                } else {
                                    orig_pos + best_delta
                                };
                                rb_mat = Mat4::from_rotation_translation(new_rot, new_pos);
                            } else {
                                rb_mat.w_axis = pushed_pos.extend(1.0);
                            }
                        } else {
                            rb_mat.w_axis = pushed_pos.extend(1.0);
                        }
                    } else {
                        rb_mat.w_axis = pushed_pos.extend(1.0);
                    }

                    if rb_mat.is_finite() {
                        body.set_transform(rb_mat);
                        // 实时刷新工作骨骼缓存，让子级裙摆片段在同一轮就拿到父级抬起后的正确枢纽位置
                        if bone_idx >= 0 && (bone_idx as usize) < bone_transforms.len() {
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
                                bone_transforms[b_idx] = updated_right;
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
                            body.set_angular_velocity(ang.x * 0.25, ang.y * 0.25, ang.z * 0.25);
                        }
                    }
                }
            }
            if !pass_pushed {
                break;
            }
        }

        self.update_idle_settled_counter(config);
    }

    fn update_idle_settled_counter(&mut self, config: &PhysicsConfig) {
        if config.idle_stabilize_enabled
            && !self.last_collision_pushed
            && self.last_world_speed_sq < 0.002
            && self.last_max_kin_delta_sq < 0.000025
            && self.last_max_dyn_lin_sq < 0.04
            && self.last_max_dyn_ang_sq < 0.03
        {
            self.idle_settled_frames = self.idle_settled_frames.saturating_add(1);
        } else {
            self.idle_settled_frames = 0;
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

        // 严格使用绑定静息全局矩阵（而非动画首帧姿态），避免角色首次进入即前倾/转身时锁死歪斜基准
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
        );
        self.leg_chains[1] = find_leg_chain(
            bone_manager,
            &["右足", "rightUpperLeg", "RightUpperLeg"],
            &["右ひざ", "右膝", "rightLowerLeg", "RightLowerLeg"],
            &["右足首", "rightFoot", "RightFoot"],
        );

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

        // 先按模型真实静止绑定位置算出身体躯干/头静止胶囊，标定每个刚体的静止安全裕量上限；
        // 使用与运行期完全相同的半径和采样点（含宽边左右翼点），保证静止时零误推。
        let mut rest_capsules: [Option<(Vec3, Vec3, f32, usize)>; 5] = [None; 5];
        let mut rest_cap_count = 0usize;
        let rest_bone_lh = |idx: usize| -> Option<Vec3> {
            bone_manager.get_bone(idx).map(|b| {
                let p = b.initial_position;
                Vec3::new(p.x, p.y, -p.z)
            })
        };
        let mut rest_scale = 1.0_f32;
        if let (Some(p_lh), Some(h_lh)) = (
            pelvis_idx.and_then(&rest_bone_lh),
            head_idx.and_then(&rest_bone_lh),
        ) {
            let h = (h_lh - p_lh).length();
            if h > 0.5 {
                rest_scale = (h / 7.2).clamp(0.45, 2.0);
            }
        }
        let torso_rest_radii = [0.56 * rest_scale, 0.62 * rest_scale, 0.48 * rest_scale];
        let mut rest_torso_chain = [0usize; 4];
        let mut rest_torso_len = 0usize;
        for idx_opt in self.torso_bone_indices.iter().take(4) {
            if let Some(idx) = *idx_opt {
                rest_torso_chain[rest_torso_len] = idx;
                rest_torso_len += 1;
            }
        }
        for pair in rest_torso_chain[..rest_torso_len].windows(2).take(3) {
            if let (Some(a), Some(b)) = (rest_bone_lh(pair[0]), rest_bone_lh(pair[1])) {
                if (b - a).length_squared() > 0.04 && rest_cap_count < rest_capsules.len() {
                    let r = torso_rest_radii[rest_cap_count.min(torso_rest_radii.len() - 1)];
                    rest_capsules[rest_cap_count] = Some((a, b, r, 0));
                    rest_cap_count += 1;
                }
            }
        }
        if let Some(h_lh) = head_idx.and_then(&rest_bone_lh) {
            if rest_cap_count < rest_capsules.len() {
                rest_capsules[rest_cap_count] =
                    Some((h_lh, h_lh + Vec3::Y * (1.25 * rest_scale), 0.78 * rest_scale, 1));
                rest_cap_count += 1;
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

            // 测量该刚体在作者原始静止姿态下（含左右宽边翼点）与躯干/头胶囊的最小距离，防止静止互殴或顶出前摆
            let down_axis = -rb.initial_transform.y_axis.truncate().normalize_or_zero();
            let side_axis = rb.initial_transform.x_axis.truncate().normalize_or_zero();
            let mut rest_pts = [Vec3::ZERO; 6];
            rest_pts[0] = init_pos_lh;
            rest_pts[1] = init_pos_lh + down_axis * (0.35 * meta.half_len);
            rest_pts[2] = init_pos_lh + down_axis * (0.70 * meta.half_len);
            rest_pts[3] = init_pos_lh + down_axis * meta.half_len;
            let mut rest_pt_count = 4usize;
            if meta.is_cloth && meta.half_width > 0.22 && side_axis.length_squared() > 0.5 {
                let mid_pt = init_pos_lh + down_axis * (0.65 * meta.half_len);
                rest_pts[4] = mid_pt + side_axis * (0.42 * meta.half_width);
                rest_pts[5] = mid_pt - side_axis * (0.42 * meta.half_width);
                rest_pt_count = 6;
            }
            let mut min_dists = [f32::MAX; 2];
            let mut min_cap_r = [0.0f32; 2];
            for cap in rest_capsules.iter().take(rest_cap_count).flatten() {
                let (a, b, cap_r, kind_idx) = *cap;
                let ab = b - a;
                let ab_len_sq = ab.length_squared();
                if ab_len_sq < 1e-6 {
                    continue;
                }
                for &pt in rest_pts.iter().take(rest_pt_count) {
                    let t = ((pt - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0);
                    let d = pt.distance(a + ab * t);
                    if d < min_dists[kind_idx] {
                        min_dists[kind_idx] = d;
                        min_cap_r[kind_idx] = cap_r;
                    }
                }
            }
            for kind_idx in 0..2 {
                meta.rest_min_dist[kind_idx] = compute_rest_clearance_limit(
                    min_dists[kind_idx],
                    min_cap_r[kind_idx],
                    meta.radius,
                );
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

    fn apply_solver_mode(world: &BulletWorld, soft_solver: bool, physics_fps: f32) {
        let clamped_fps = if physics_fps.is_finite() {
            physics_fps.clamp(15.0, 240.0)
        } else {
            60.0
        };
        let low_fps_ratio = (60.0 / clamped_fps).max(1.0);
        if soft_solver {
            let iters = ((24.0 * low_fps_ratio.powf(0.5)).round() as i32).max(24);
            world.set_solver_params(iters, 0.0005, 0.15);
        } else {
            // 低物理帧率（如 30 FPS，fixed_dt 翻倍）下仅 10 次迭代无法收敛 12 节以上长裙链，按步长比补偿迭代次数
            let iters = ((10.0 * low_fps_ratio.powf(1.5)).round() as i32).max(10);
            world.set_solver_params(iters, 0.0, 0.2);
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
        // Rust 默认按声明顺序 drop 字段（joints → rigid_bodies → world），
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
        // 之后 Rust 自动 drop 各字段（约束/刚体/世界），此时世界已为空，安全释放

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
fn is_micro_delta(a: &Mat4, b: &Mat4) -> bool {
    let pos_diff_sq = (a.w_axis.truncate() - b.w_axis.truncate()).length_squared();
    if pos_diff_sq > 0.003 * 0.003 {
        return false;
    }
    let qa = Quat::from_mat4(a);
    let qb = Quat::from_mat4(b);
    let dot = qa.dot(qb).abs().clamp(0.0, 1.0);
    dot > 0.999985 // ~0.0055 rad (~0.31 deg)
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
        && dist_sq < (min_dist * 1.35) * (min_dist * 1.35)
}

#[inline]
fn compute_rest_clearance_limit(rest_dist: f32, cap_r: f32, body_radius: f32) -> f32 {
    if !rest_dist.is_finite() || rest_dist >= f32::MAX * 0.5 {
        return f32::MAX;
    }
    let default_min = cap_r + body_radius * 0.58;
    if rest_dist >= default_min {
        default_min
    } else if rest_dist <= cap_r * 0.78 {
        // 静止态原本就贴绕在骨骼表面内的部件（如贴身衣襟/前裙顶/肩带），完全跳过该胶囊防抖互殴
        0.0
    } else {
        (rest_dist * 0.85).max(0.0)
    }
}

fn find_leg_chain(
    bone_manager: &crate::skeleton::BoneManager,
    hip_names: &[&str],
    knee_names: &[&str],
    ankle_names: &[&str],
) -> Option<(usize, usize, Option<usize>)> {
    let hip = hip_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name))?;
    let knee = knee_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name))?;
    let ankle = ankle_names
        .iter()
        .find_map(|name| bone_manager.find_bone_by_name(name));
    Some((hip, knee, ankle))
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
        let swing = Mat4::from_rotation_x(0.15);
        assert!(is_micro_delta(&a, &tiny));
        assert!(!is_micro_delta(&a, &swing));
    }

    #[test]
    fn rest_clearance_limit_prevents_rest_pose_arm_cloth_fighting() {
        // 静止本身就在胶囊表面内侧的袖摆/前襟/肩带 → 禁用该碰撞对（返回 0.0）
        assert_eq!(compute_rest_clearance_limit(0.28, 0.40, 0.30), 0.0);
        // 静止贴靠在边缘（比 default_min 近但未穿进中心）→ 上限缩到 rest_dist * 0.85，静止时不推、深穿才推
        let lim = compute_rest_clearance_limit(0.45, 0.40, 0.30);
        assert!((lim - 0.45 * 0.85).abs() < 1e-5);
        // 静止完全在外侧的裙摆/披风 → 保持完整 default_min
        let full = compute_rest_clearance_limit(1.20, 0.40, 0.30);
        assert!((full - (0.40 + 0.30 * 0.58)).abs() < 1e-5);
    }

    #[test]
    fn flip_helper_ignores_small_idle_offset_and_catches_deep_leg_inversion() {
        let outward = Vec3::new(0.0, 0.0, -1.0);
        let tiny_tilt = Vec3::new(0.0, 0.0, 0.08);
        assert!(!should_flip_skirt_outward(tiny_tilt, outward, 0.0064, 0.8));

        let inverted = Vec3::new(0.0, 0.0, 0.35);
        assert!(should_flip_skirt_outward(inverted, outward, 0.1225, 0.8));
    }

    #[test]
    fn test_low_physics_fps_dynamic_sync_and_solver_stability() {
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

        crate::physics::config::set_config(saved_cfg);
    }
}
