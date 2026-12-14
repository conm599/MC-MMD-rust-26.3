//! 死亡布娃娃 —— 实体死亡后用 Bullet3 物理接管身体主骨骼
//!
//! 移植自 ragdoll-lab.html（参数见 ragdoll-params.md）：
//! 16 段解剖学刚体 + 6DOF 关节（限位从 SPH/HINGE_LIMITS 换算），
//! 独立 Bullet3 世界，跑在**模型局部 PMX 单位空间**（与 MMDPhysics 同约定：
//! 骨骼右手 / 物理左手，边界用矩阵级 inv_z 转换）。步进后把刚体位姿回写到
//! 骨骼全局矩阵，蒙皮自动跟随（CPU/GPU 同源），渲染侧零改动。
//!
//! 与 MMD 物理的关系：布娃娃在 tick 中先步进并回写身体骨骼，
//! 随后 MMD 物理（头发/衣物/配饰）照常运行 —— 它们的 FollowBone 刚体
//! 读到的就是布娃娃驱动后的姿势，因此自动挂在新身体姿态上。

pub mod spec;

use glam::{Mat4, Vec3};

use crate::physics::bullet_ffi::{
    BulletConstraint, BulletRigidBody, BulletShape, BulletWorld, RigidBodyInfo,
    BT_CONSTRAINT_STOP_CFM, BT_CONSTRAINT_STOP_ERP,
};
use crate::physics::inv_z;
use crate::skeleton::BoneManager;

use spec::{
    auto_fit_legs, build_spec, compute_model_basis_rh, count_dominant_vertices, match_mmd_bones,
    measure_radii, BODY_COUNT, UNIT_TO_M,
};

/// 布娃娃参数（JNI RagdollEnable 传入，缺省值 = lab 手感）
#[derive(Debug, Clone)]
pub struct RagdollParams {
    /// 模型局部地面高度（单位；0 = 模型原点即脚底）
    pub ground_local_y: f32,
    /// 死亡初速度（模型局部 Bullet 空间，单位/秒；JNI 层从世界速度换算）
    pub initial_velocity: Vec3,
    /// 碰撞体厚度缩放（lab thickness）
    pub thickness: f32,
    /// 摩擦系数（lab 0.55）
    pub friction: f32,
    /// 恢复系数（lab 0.05~0.08）
    pub restitution: f32,
    /// 线性阻尼（lab 0.06）
    pub linear_damping: f32,
    /// 角阻尼（lab 0.35）
    pub angular_damping: f32,
    /// 重力 Y（模型单位/s²；默认 -9.81 m/s² ÷ 0.09 ≈ -109）
    pub gravity_y: f32,
    /// 关节限位强度（lab jointStrength 1.35；越大越硬）
    pub joint_strength: f32,
    /// 总质量 kg（lab bodyMass 50）
    pub total_mass_kg: f32,
    /// 手臂关节限位乘数（lab armLimit 0.8）
    pub arm_limit: f32,
    /// 一个模型单位对应多少米（= 0.09 × 用户模型缩放；JNI 层从 params[14] 传进来）。
    ///
    /// 只用于把"世界量纲"（速度上限、逃逸深度）换算到模型单位；
    /// 碰撞体尺寸用的是模型自身比例（radius_scale），与用户缩放无关。
    pub unit_to_m: f32,
    /// 随机倒地扰动种子（0 = 关闭随机；>0 = 施加随机倾倒方向与肢体微扰）
    pub random_seed: u32,
}

impl Default for RagdollParams {
    fn default() -> Self {
        Self {
            ground_local_y: 0.0,
            initial_velocity: Vec3::ZERO,
            thickness: 1.0,
            friction: 0.70,
            restitution: 0.04,
            linear_damping: 0.22,
            angular_damping: 0.55,
            gravity_y: -9.81 / UNIT_TO_M,
            joint_strength: 1.35,
            total_mass_kg: 50.0,
            arm_limit: 0.8,
            unit_to_m: UNIT_TO_M,
            random_seed: 0,
        }
    }
}

// 碰撞组（每具尸体独立 Bullet 世界；语义 = lab 外科手术式过滤：
// 身体段只与地面碰撞，腿段与地面 + 其他腿碰撞，自身其余段间无接触力）
const GROUP_GROUND: i32 = 1;
const GROUP_BODY: i32 = 4;
const GROUP_LEG: i32 = 4;
const MASK_GROUND: i32 = 0xFFFF;
/// 身体段：只与地面碰撞（防关节被自身接触力顶开，lab 实测全开拉伸 96mm）
const MASK_BODY: i32 = GROUP_GROUND;
/// 腿段：与地面 + 其他腿碰撞
const MASK_LEG: i32 = GROUP_GROUND | GROUP_LEG;

/// 单段刚体
///
/// # Drop 顺序安全
/// `bullet_body` 声明在 `shape` 之前（刚体内部引用形状指针）
struct RagdollBody {
    part_index: usize,
    bone_index: usize,
    /// 刚体位姿 → 骨骼全局矩阵的偏移（左手空间）：bone_left = body_pose * offset
    bone_offset: Mat4,
    /// 初始位姿（左手空间，逃逸兜底重置用）
    initial_transform: Mat4,
    #[allow(dead_code)]
    mass_kg: f32,
    is_leg: bool,
    bullet_body: Option<BulletRigidBody>,
    /// 生命周期占位：刚体内部引用形状指针，须比刚体后释放（字段声明顺序保证）
    #[allow(dead_code)]
    shape: Option<BulletShape>,
}

struct RagdollJoint {
    #[allow(dead_code)]
    parent_part: usize,
    #[allow(dead_code)]
    child_part: usize,
    constraint: Option<BulletConstraint>,
}

/// 布娃娃实例
pub struct MmdRagdoll {
    world: BulletWorld,
    bodies: Vec<RagdollBody>,
    /// part_index -> bodies 下标
    body_index_by_part: [Option<usize>; BODY_COUNT],
    joints: Vec<RagdollJoint>,
    ground: Option<BulletRigidBody>,
    #[allow(dead_code)]
    ground_shape: Option<BulletShape>,
    ground_y: f32,
    params: RagdollParams,
    /// 接管的骨骼索引集合（BoneSet 持久跳过用）
    ragdoll_bone_indices: std::collections::HashSet<usize>,
    fps: f32,
    max_substeps: i32,
}

impl MmdRagdoll {
    /// 从当前骨骼姿势构建布娃娃（模型局部空间）
    ///
    /// 调用时机：骨骼全局矩阵已是死亡姿势（本帧 update_node_animation(false) 之后）。
    pub fn new(model: &crate::model::MmdModel, params: RagdollParams) -> Option<Self> {
        let bones = &model.bone_manager;
        let bone_count = bones.bone_count();
        if bone_count == 0 {
            return None;
        }

        // 包围盒高度（模型单位）→ lab 参数缩放比（1.7m 标定）
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for v in &model.vertices {
            min_y = min_y.min(v.position.y);
            max_y = max_y.max(v.position.y);
        }
        let bbox_height = if max_y > min_y { max_y - min_y } else { 20.0 };
        let height_m = bbox_height * UNIT_TO_M;
        let radius_scale = (height_m / 1.7).max(0.25);

        // 1. 骨骼匹配（顶点主导权重 + 位置守卫）
        let vertex_counts = count_dominant_vertices(&model.weights, bone_count);
        let matched = match_mmd_bones(bones, &vertex_counts, bbox_height);

        // 2. 实测半径（缺顶点时 fallback 解剖学表，在 build_spec 内处理）
        let measured = if model.vertices.is_empty() {
            [0.0f32; BODY_COUNT]
        } else {
            measure_radii(bones, &matched, &model.vertices, &model.weights, radius_scale)
        };

        // 3. 构建规格 + 腿部重叠收缩
        let mut spec = build_spec(bones, &matched, radius_scale, &measured, params.arm_limit);
        auto_fit_legs(&mut spec, 0.45);

        let built_count = spec.iter().flatten().count();
        if built_count < 4 {
            log::warn!("[Ragdoll] 骨骼匹配不足（{}段），放弃布娃娃", built_count);
            return None;
        }

        // 4. 物理世界
        let mut p = params.clone();
        p.thickness = if p.thickness.is_finite() { p.thickness.max(0.1) } else { 1.0 };
        if !p.unit_to_m.is_finite() || p.unit_to_m <= 1e-6 {
            p.unit_to_m = UNIT_TO_M;
        }
        if !p.gravity_y.is_finite() {
            p.gravity_y = -9.81 / p.unit_to_m;
        }
        if !p.initial_velocity.is_finite() {
            p.initial_velocity = Vec3::ZERO;
        }
        let world = BulletWorld::new(0.0, p.gravity_y, 0.0)?;
        // 布娃娃使用运动学地面盒与动态尸体刚体碰撞，必须保持运动学过滤与 MMD 代理开关全部关闭
        world.set_collision_flags(false, false, false);

        // 5. 地面（运动学薄盒，可整体平移）
        let ground_half_y = 0.25;
        let ground_shape = BulletShape::r#box(160.0, ground_half_y, 160.0);
        let ground = ground_shape.as_ref().and_then(|shape| {
            let info = RigidBodyInfo {
                mass: 0.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                friction: 0.75,
                restitution: 0.0,
                additional_damping: false,
                is_kinematic: true,
                disable_deactivation: true,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(
                    0.0,
                    p.ground_local_y - ground_half_y,
                    0.0,
                )),
            };
            BulletRigidBody::new(&info, shape)
        });
        if let Some(ref g) = ground {
            world.add_rigid_body(g, GROUP_GROUND, MASK_GROUND);
        }

        // 6. 刚体（模型单位；body 原点 = 胶囊中心，旋转 = 胶囊方向）
        let mut bodies: Vec<RagdollBody> = Vec::with_capacity(BODY_COUNT);
        let mut body_index_by_part: [Option<usize>; BODY_COUNT] = [None; BODY_COUNT];
        for body_spec in spec.iter().flatten() {
            let shape = if let Some(box_h) = body_spec.box_half_extents {
                BulletShape::r#box(
                    box_h.x * p.thickness,
                    box_h.y * p.thickness,
                    box_h.z * p.thickness,
                )
            } else {
                BulletShape::capsule(
                    body_spec.capsule_radius * p.thickness,
                    (body_spec.capsule_half_height * 2.0).max(0.01),
                )
            };

            // 刚体初始位姿：把基于 T-pose 的偏移按当前死亡骨骼旋转增量对齐后再 inv_z 到左手空间
            let bone_pos_rh = body_spec.bone_bind.w_axis.truncate();
            let col_pos_rh = body_spec.anim_delta_rot * body_spec.col_pos;
            let col_rot_rh = (body_spec.anim_delta_rot * body_spec.col_rot).normalize();
            let body0_rh = Mat4::from_rotation_translation(col_rot_rh, bone_pos_rh + col_pos_rh);
            let body0 = inv_z(body0_rh);

            // 骨骼回写偏移：bone_left_new = body_pose_left * offset
            let bone_left = inv_z(body_spec.bone_bind);
            let body0_inv = if body0.is_finite() && body0.determinant().abs() > 1e-8 {
                body0.inverse()
            } else {
                Mat4::IDENTITY
            };
            let bone_offset = body0_inv * bone_left;

            let mass = body_spec.mass_kg * (p.total_mass_kg / 50.0);
            let info = RigidBodyInfo {
                mass,
                linear_damping: p.linear_damping,
                angular_damping: p.angular_damping,
                friction: p.friction,
                restitution: p.restitution,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: true,
                no_contact_response: false,
                initial_transform: body0,
            };

            let bullet_body = shape.as_ref().and_then(|s| BulletRigidBody::new(&info, s));

            body_index_by_part[body_spec.part_index] = Some(bodies.len());
            bodies.push(RagdollBody {
                part_index: body_spec.part_index,
                bone_index: body_spec.bone_index,
                bone_offset,
                initial_transform: body0,
                mass_kg: mass,
                is_leg: body_spec.is_leg,
                bullet_body,
                shape,
            });
        }

        // 统一加入世界（所有权已入 Vec，panic 安全）
        for b in &bodies {
            if let Some(ref body) = b.bullet_body {
                let (group, mask) = if b.is_leg {
                    (GROUP_LEG, MASK_LEG)
                } else {
                    (GROUP_BODY, MASK_BODY)
                };
                world.add_rigid_body(body, group, mask);
            }
        }

        // 7. 关节（6DOF；帧 = 各刚体当前位姿逆 × 关节世界位姿）
        let mut joints: Vec<RagdollJoint> = Vec::with_capacity(BODY_COUNT);
        for (ci, child_spec) in spec.iter().enumerate() {
            let Some(child) = child_spec else { continue };
            let (Some(parent_part), Some(js)) = (child.parent, child.joint_spec.as_ref()) else {
                continue;
            };
            let (Some(child_body_idx), Some(parent_body_idx)) = (
                body_index_by_part[ci],
                body_index_by_part[parent_part],
            ) else {
                continue;
            };
            let (Some(child_body), Some(parent_body)) = (
                bodies[child_body_idx].bullet_body.as_ref(),
                bodies[parent_body_idx].bullet_body.as_ref(),
            ) else {
                continue;
            };

            // 关节约束帧：分别挂在父/子骨当前死亡旋转下的解剖学参考帧，避免已弯曲肢体使限位偏移；
            // inv_z 对角镜像 S*R*S 会翻转 X/Y 旋转方向，所以限位角同步映射为 (-hi_x.. -lo_x, -hi_y.. -lo_y, lo_z..hi_z)
            let parent_spec = spec[parent_part].as_ref();
            let parent_delta_rot = parent_spec.map(|p| p.anim_delta_rot).unwrap_or(glam::Quat::IDENTITY);
            let anchor_rh = child.bone_bind.w_axis.truncate();
            let frame_world_a = inv_z(Mat4::from_rotation_translation(
                (parent_delta_rot * js.frame_rot).normalize(),
                anchor_rh,
            ));
            let frame_world_b = inv_z(Mat4::from_rotation_translation(
                (child.anim_delta_rot * js.frame_rot).normalize(),
                anchor_rh,
            ));
            let parent_t = parent_body.get_transform();
            let child_t = child_body.get_transform();
            if !parent_t.is_finite()
                || parent_t.determinant().abs() <= 1e-8
                || !child_t.is_finite()
                || child_t.determinant().abs() <= 1e-8
            {
                continue;
            }
            let frame_a = parent_t.inverse() * frame_world_a;
            let frame_b = child_t.inverse() * frame_world_b;

            let constraint =
                BulletConstraint::new_6dof_spring(parent_body, child_body, frame_a, frame_b, true);

            if let Some(ref c) = constraint {
                c.use_frame_offset(true);
                // 柔软度：ERP/CFM 从 jointStrength 推导（lab 1.35 → ERP≈0.34）
                let erp = (0.25 * p.joint_strength).clamp(0.1, 0.6);
                let cfm = (0.02 / p.joint_strength.max(0.1)).clamp(0.002, 0.05);
                for axis in 0..6 {
                    c.set_param(BT_CONSTRAINT_STOP_ERP, erp, axis);
                    c.set_param(BT_CONSTRAINT_STOP_CFM, cfm, axis);
                }

                // 线性全锁（锚点刚性），角度限位经 inv_z 正负对称映射，并夹紧 Y 轴在 ±82° 内防 Bullet XYZ 万向锁
                c.set_linear_lower_limit(-0.001, -0.001, -0.001);
                c.set_linear_upper_limit(0.001, 0.001, 0.001);
                let (bullet_lo, bullet_hi) = map_rh_limits_to_inv_z(js.ang_lower, js.ang_upper);
                c.set_angular_lower_limit(bullet_lo.x, bullet_lo.y, bullet_lo.z);
                c.set_angular_upper_limit(bullet_hi.x, bullet_hi.y, bullet_hi.z);

                // 不启用弹簧（柔软来自限位 ERP/CFM + 阻尼，弹簧会把姿势拽回绑定态）
                for i in 0..6 {
                    c.enable_spring(i, false);
                }

                world.add_constraint(c, true);
            }

            joints.push(RagdollJoint {
                parent_part,
                child_part: ci,
                constraint,
            });
        }

        // 8. 接管骨骼集合 = 实际成功创建 Bullet 刚体的驱动骨
        let mut ragdoll_bone_indices = std::collections::HashSet::new();
        for b in &bodies {
            if b.bullet_body.is_some() {
                ragdoll_bone_indices.insert(b.bone_index);
            }
        }

        // 9. 初速度 + 基于模型真实前方朝向的协同随机倾倒与肢体微扰
        let (side_rh, front_rh) = compute_model_basis_rh(bones, &matched);
        let front_lh = Vec3::new(front_rh.x, 0.0, -front_rh.z).normalize_or_zero();
        let side_lh = Vec3::new(side_rh.x, 0.0, -side_rh.z).normalize_or_zero();
        let base_vel = if p.random_seed != 0 {
            let (fall_dir, _) = resolve_corpse_fall_direction(p.random_seed, front_lh, side_lh);
            let horiz_sq = p.initial_velocity.x * p.initial_velocity.x
                + p.initial_velocity.z * p.initial_velocity.z;
            let moderate_limit = 3.5 / p.unit_to_m.max(1e-6);
            if fall_dir.dot(front_lh) > -0.25 && horiz_sq <= moderate_limit * moderate_limit {
                // 轻度受击击退不再压倒前扑/侧倒的随机倾覆方向；竖直坠落速度完整保留
                Vec3::new(
                    p.initial_velocity.x * 0.25,
                    p.initial_velocity.y,
                    p.initial_velocity.z * 0.25,
                )
            } else {
                p.initial_velocity
            }
        } else {
            p.initial_velocity
        };
        for b in &bodies {
            if let Some(ref body) = b.bullet_body {
                let (rand_lin, rand_ang) = compute_random_part_impulse(
                    b.part_index,
                    p.random_seed,
                    p.unit_to_m,
                    front_lh,
                    side_lh,
                );
                let v = base_vel + rand_lin;
                body.set_linear_velocity(v.x, v.y, v.z);
                if rand_ang.length_squared() > 0.0 {
                    body.set_angular_velocity(rand_ang.x, rand_ang.y, rand_ang.z);
                }
            }
        }

        log::info!(
            "[Ragdoll] 构建: {} 刚体 / {} 关节 / 身高 {:.1}u ({:.2}m) / 重力 {:.0}",
            bodies.len(),
            joints.len(),
            bbox_height,
            height_m,
            p.gravity_y
        );

        Some(Self {
            world,
            bodies,
            body_index_by_part,
            joints,
            ground,
            ground_shape,
            ground_y: p.ground_local_y,
            params: p,
            ragdoll_bone_indices,
            fps: 60.0,
            max_substeps: 5,
        })
    }

    /// 步进 + 回写骨骼（每帧调用，在 update_node_animation(false) 之前）
    pub fn step(&mut self, bones: &mut BoneManager, delta_time: f32) {
        let dt = if delta_time.is_finite() {
            delta_time.clamp(0.001, 0.1)
        } else {
            0.016
        };
        let fixed_dt = 1.0 / self.fps.max(1.0);
        self.world.step(dt, self.max_substeps.max(1), fixed_dt);

        // 速度钳制（防爆炸，同 MMDPhysics 惯例）
        // 上限是"世界 20 m/s"，换算到模型单位要除以实际单位换算
        // （= 0.09 × 用户模型缩放，JNI 层从 params[14] 传进来）。
        let unit_to_m = if self.params.unit_to_m.is_finite() && self.params.unit_to_m > 1e-6 {
            self.params.unit_to_m
        } else {
            UNIT_TO_M
        };
        let max_lin = 20.0 / unit_to_m;
        let max_ang = 25.0;
        let (max_lin_sq, max_ang_sq) = (max_lin * max_lin, max_ang * max_ang);
        for b in &self.bodies {
            if let Some(ref body) = b.bullet_body {
                let v = body.get_linear_velocity();
                let sq = v.length_squared();
                if !v.is_finite() {
                    body.set_linear_velocity(0.0, 0.0, 0.0);
                } else if sq > max_lin_sq {
                    let c = v * (max_lin / sq.sqrt());
                    body.set_linear_velocity(c.x, c.y, c.z);
                }
                let mut w = body.get_angular_velocity();
                let w_sq = w.length_squared();
                if !w.is_finite() {
                    w = Vec3::ZERO;
                    body.set_angular_velocity(0.0, 0.0, 0.0);
                } else if w_sq > max_ang_sq {
                    w *= max_ang / w_sq.sqrt();
                    body.set_angular_velocity(w.x, w.y, w.z);
                }

                // 倒地静置防微抖：消除极限角度接触约束在地面摩擦下的持续微震
                let cur_v = body.get_linear_velocity();
                let v_sq = cur_v.length_squared();
                let cur_w_sq = w.length_squared();
                if cur_v.is_finite() && cur_w_sq.is_finite() {
                    if v_sq < 0.08 && cur_w_sq < 0.08 {
                        body.set_linear_velocity(0.0, 0.0, 0.0);
                        body.set_angular_velocity(0.0, 0.0, 0.0);
                    } else if v_sq < 1.2 && cur_w_sq < 1.0 {
                        body.set_linear_velocity(cur_v.x * 0.85, cur_v.y * 0.85, cur_v.z * 0.85);
                        body.set_angular_velocity(w.x * 0.85, w.y * 0.85, w.z * 0.85);
                    }
                }
            }
        }

        // 逃逸兜底（lab rescueEscaped：y<floor 或 NaN → 重置到初始位姿）
        // 深度同样是"世界米"，换算到模型单位要用实际单位换算（1.5m / unit_to_m）。
        let rescue_y = self.ground_y - 1.5 / unit_to_m;
        for b in &self.bodies {
            let Some(ref body) = b.bullet_body else { continue };
            let t = body.get_transform();
            let pos = t.w_axis.truncate();
            if !t.is_finite()
                || !pos.is_finite()
                || pos.y < rescue_y
                || pos.x.abs() > 700.0
                || pos.z.abs() > 700.0
            {
                body.set_transform(b.initial_transform);
                body.set_linear_velocity(0.0, 0.0, 0.0);
                body.set_angular_velocity(0.0, 0.0, 0.0);
            }
        }

        // 回写：刚体 → 骨骼全局矩阵（父段先于子段，BODY_PARTS 顺序保证）
        for b in &self.bodies {
            if let Some(ref body) = b.bullet_body {
                let t = body.get_transform();
                if !t.is_finite() {
                    continue;
                }
                let bone_left = t * b.bone_offset;
                let bone_right = inv_z(bone_left);
                if bone_right.is_finite() {
                    bones.set_global_transform_physics(b.bone_index, bone_right);
                }
            }
        }
        // 从属骨（D骨/足先EX/手指/饰品）跟随新姿势
        bones.update_non_physics_children(&self.ragdoll_bone_indices);
    }

    /// 更新地面高度（模型局部单位）
    pub fn set_ground_y(&mut self, y: f32) {
        if (y - self.ground_y).abs() < 1e-4 {
            return;
        }
        self.ground_y = y;
        if let Some(ref g) = self.ground {
            let mut t = g.get_transform();
            t.w_axis.y = y - 0.25;
            g.set_transform(t);
            // 关键：强制刷新 Bullet broadphase/contact cache，并唤醒尸体刚体，
            // 防止地面下移后尸体偶发仍被旧接触对钉在原高度。
            self.world.refresh_rigid_body(g);
        }
    }

    /// 施加速度增量（模型局部 Bullet 空间，单位/秒）
    pub fn apply_velocity_delta(&mut self, delta: Vec3, upper_body_only: bool) {
        if !delta.is_finite() {
            return;
        }
        for b in &self.bodies {
            if upper_body_only && b.part_index > spec::UPPER_BODY_MAX_PART {
                continue;
            }
            if let Some(ref body) = b.bullet_body {
                let v = body.get_linear_velocity();
                if v.is_finite() {
                    body.set_linear_velocity(v.x + delta.x, v.y + delta.y, v.z + delta.z);
                }
            }
        }
    }

    pub fn params(&self) -> &RagdollParams {
        &self.params
    }

    /// 获取布娃娃当前身体中心点（优先骨盆 pelvis，其次胸部；右手模型局部坐标）
    pub fn center_local_pos(&self) -> Option<Vec3> {
        let pick = self
            .body_index_by_part[spec::PELVIS]
            .or(self.body_index_by_part[spec::CHEST])
            .and_then(|idx| self.bodies.get(idx))
            .or_else(|| self.bodies.first())?;
        let body = pick.bullet_body.as_ref()?;
        let pos_lh = body.get_position();
        if !pos_lh.is_finite() {
            return None;
        }
        Some(Vec3::new(pos_lh.x, pos_lh.y, -pos_lh.z))
    }

    /// 接管骨骼索引集合（BoneSet 持久跳过用）
    pub fn ragdoll_bone_indices(&self) -> &std::collections::HashSet<usize> {
        &self.ragdoll_bone_indices
    }

    /// 检查所有刚体是否均已静止落定，供管理器提前休眠冻结以节省多尸体场景 CPU
    pub fn is_settled(&self) -> bool {
        for b in &self.bodies {
            let Some(ref body) = b.bullet_body else {
                continue;
            };
            let v = body.get_linear_velocity();
            let w = body.get_angular_velocity();
            if !v.is_finite() || !w.is_finite() {
                continue;
            }
            if v.length_squared() >= 0.04 || w.length_squared() >= 0.04 {
                return false;
            }
        }
        true
    }

    /// 调试信息（JSON）
    pub fn debug_info(&self) -> String {
        let bodies: Vec<String> = self
            .bodies
            .iter()
            .map(|b| {
                let pos = b
                    .bullet_body
                    .as_ref()
                    .map(|bb| bb.get_position())
                    .unwrap_or(Vec3::ZERO);
                format!(
                    r#"{{"part": {}, "bone": {}, "mass": {:.2}, "pos": [{:.2},{:.2},{:.2}]}}"#,
                    b.part_index, b.bone_index, b.mass_kg, pos.x, pos.y, pos.z
                )
            })
            .collect();
        format!(
            r#"{{"active": true, "bodies": {}, "joints": {}, "ground_y": {:.2}, "detail": [{}]}}"#,
            self.bodies.len(),
            self.joints.len(),
            self.ground_y,
            bodies.join(",")
        )
    }
}

impl Drop for MmdRagdoll {
    fn drop(&mut self) {
        // Bullet3 要求：先从世界移除，再释放对象（与 MMDPhysics::drop 同约定）
        for j in &self.joints {
            if let Some(ref c) = j.constraint {
                self.world.remove_constraint(c);
            }
        }
        for b in &self.bodies {
            if let Some(ref body) = b.bullet_body {
                self.world.remove_rigid_body(body);
            }
        }
        if let Some(ref g) = self.ground {
            self.world.remove_rigid_body(g);
        }
    }
}

/// 将右手空间关节欧拉限位转换为 `inv_z` 左手约束帧限位，并限制 Y 轴在 ±82° 内避免 Bullet XYZ 万向锁。
///
/// 因为 `S * R_x(x) * R_y(y) * R_z(z) * S = R_x(-x) * R_y(-y) * R_z(+z)`，
/// X 与 Y 轴角度必须取反并交换上下限，Z 轴保持不变。
#[inline]
fn map_rh_limits_to_inv_z(ang_lower_rh: Vec3, ang_upper_rh: Vec3) -> (Vec3, Vec3) {
    const MAX_Y_RAD: f32 = 82.0 * std::f32::consts::PI / 180.0;
    let lo = Vec3::new(
        -ang_upper_rh.x,
        (-ang_upper_rh.y).clamp(-MAX_Y_RAD, MAX_Y_RAD),
        ang_lower_rh.z,
    );
    let hi = Vec3::new(
        -ang_lower_rh.x,
        (-ang_lower_rh.y).clamp(-MAX_Y_RAD, MAX_Y_RAD),
        ang_upper_rh.z,
    );
    (lo, hi)
}

#[inline]
fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn next_unit_signed(state: &mut u64) -> f32 {
    let bits = (splitmix64_next(state) >> 40) as u32;
    (bits as f32 / ((1u32 << 24) - 1) as f32) * 2.0 - 1.0
}

#[inline]
fn next_unit_01(state: &mut u64) -> f32 {
    let bits = (splitmix64_next(state) >> 40) as u32;
    bits as f32 / ((1u32 << 24) - 1) as f32
}

/// 从种子算出整具尸体的随机水平倾倒方向（Bullet 左手空间）与倾覆角速度强度：
/// 刻意均衡覆盖 前扑(约38%) / 左右侧倒(约38%) / 后仰(约24%)，避免因人体足底与攻击击退天然偏后仰而永远朝后倒。
fn resolve_corpse_fall_direction(seed: u32, front_lh: Vec3, side_lh: Vec3) -> (Vec3, f32) {
    let f = if front_lh.length_squared() > 0.1 {
        Vec3::new(front_lh.x, 0.0, front_lh.z).normalize()
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    };
    let s = if side_lh.length_squared() > 0.1 {
        Vec3::new(side_lh.x, 0.0, side_lh.z).normalize()
    } else {
        Vec3::X
    };
    let mut rng = (seed as u64) ^ 0xA24B_AED4_963E_E407;
    let bucket = next_unit_01(&mut rng);
    let spread = next_unit_signed(&mut rng) * 0.48; // ~±27.5° 偏角
    let (base_dir, intensity) = if bucket < 0.38 {
        // 前扑（脸朝下/斜前栽倒）：给予更高倾覆强度越过脚尖前支点
        (f, 1.15 + next_unit_01(&mut rng) * 0.45)
    } else if bucket < 0.57 {
        // 左侧卧
        (s, 0.95 + next_unit_01(&mut rng) * 0.45)
    } else if bucket < 0.76 {
        // 右侧卧
        (-s, 0.95 + next_unit_01(&mut rng) * 0.45)
    } else {
        // 后仰
        (-f, 0.85 + next_unit_01(&mut rng) * 0.40)
    };
    let rot = glam::Quat::from_rotation_y(spread);
    let dir = (rot * base_dir).normalize_or_zero();
    (dir, intensity)
}

/// 根据随机种子为各身体部位生成协同全身倾覆线速度与角速度微扰，避免每次死亡姿势雷同或只往后仰。
/// `seed == 0` 时返回双零向量（确定性原味物理）。
fn compute_random_part_impulse(
    part_index: usize,
    seed: u32,
    unit_to_m: f32,
    front_lh: Vec3,
    side_lh: Vec3,
) -> (Vec3, Vec3) {
    if seed == 0 {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    let safe_scale = if unit_to_m.is_finite() && unit_to_m > 1e-6 {
        unit_to_m
    } else {
        UNIT_TO_M
    };
    let m_to_u = 1.0 / safe_scale;

    let (fall_dir, intensity) = resolve_corpse_fall_direction(seed, front_lh, side_lh);
    // 绕 Y × fall_dir 正转可让直立刚体向 fall_dir 方向翻倒（克服 angular_damping=0.55 与脚底支撑）
    let topple_axis = Vec3::Y.cross(fall_dir).normalize_or_zero();

    let mut body_rng = (seed as u64) ^ 0x517C_C1B7_2722_0A95;
    let fall_speed = (1.10 * intensity) * m_to_u;
    let topple_omega = 5.4 * intensity;
    let spine_twist = next_unit_signed(&mut body_rng) * 2.6;
    let is_forward_fall = fall_dir.dot(front_lh) > 0.25;

    let mut part_rng =
        (seed as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ ((part_index as u64 + 1) * 0x9E37_79B9);
    let leg_side = if side_lh.length_squared() > 0.1 {
        Vec3::new(side_lh.x, 0.0, side_lh.z).normalize()
    } else {
        Vec3::X
    };

    let (lin, ang) = match part_index {
        spec::PELVIS => (
            fall_dir * (fall_speed * 0.45) + Vec3::Y * (0.35 * intensity * m_to_u),
            topple_axis * (topple_omega * 0.85)
                + Vec3::new(
                    next_unit_signed(&mut part_rng) * 0.8,
                    spine_twist * 0.85,
                    next_unit_signed(&mut part_rng) * 0.8,
                ),
        ),
        spec::CHEST | spec::UPPER_CHEST => {
            let weight = if part_index == spec::CHEST { 1.15 } else { 1.50 };
            (
                fall_dir * (fall_speed * weight)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 0.28 * m_to_u,
                        next_unit_01(&mut part_rng) * 0.18 * m_to_u,
                        next_unit_signed(&mut part_rng) * 0.28 * m_to_u,
                    ),
                topple_axis * topple_omega
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 1.3,
                        spine_twist,
                        next_unit_signed(&mut part_rng) * 1.3,
                    ),
            )
        }
        spec::HEAD => (
            fall_dir * (fall_speed * 1.40)
                + Vec3::new(
                    next_unit_signed(&mut part_rng) * 0.35 * m_to_u,
                    0.0,
                    next_unit_signed(&mut part_rng) * 0.35 * m_to_u,
                ),
            topple_axis * (topple_omega * 0.90)
                + Vec3::new(
                    next_unit_signed(&mut part_rng) * 4.2,
                    next_unit_signed(&mut part_rng) * 4.0,
                    next_unit_signed(&mut part_rng) * 4.2,
                ),
        ),
        spec::L_UPPER_ARM
        | spec::R_UPPER_ARM
        | spec::L_LOWER_ARM
        | spec::R_LOWER_ARM
        | spec::L_HAND
        | spec::R_HAND => {
            let is_hand = part_index == spec::L_HAND || part_index == spec::R_HAND;
            let amp = if is_hand { 0.45 } else { 0.90 };
            let ang_amp = if is_hand { 4.8 } else { 6.8 };
            (
                fall_dir * (fall_speed * 0.95)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * amp * m_to_u,
                        next_unit_signed(&mut part_rng) * (amp * 0.45) * m_to_u,
                        next_unit_signed(&mut part_rng) * amp * m_to_u,
                    ),
                topple_axis * (topple_omega * 0.65)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * ang_amp,
                        next_unit_signed(&mut part_rng) * ang_amp,
                        next_unit_signed(&mut part_rng) * ang_amp,
                    ),
            )
        }
        spec::L_FOOT | spec::R_FOOT => {
            // 前扑时脚底略微向后打滑离地并同向翻转，避免高摩擦鞋底卡在地板把躯干弹回后仰
            let slip = if is_forward_fall { -0.55 } else { 0.15 };
            (
                fall_dir * (fall_speed * slip)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 0.25 * m_to_u,
                        if is_forward_fall { 0.45 * m_to_u } else { 0.0 },
                        next_unit_signed(&mut part_rng) * 0.25 * m_to_u,
                    ),
                topple_axis * (topple_omega * 0.70)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 2.5,
                        next_unit_signed(&mut part_rng) * 2.0,
                        next_unit_signed(&mut part_rng) * 2.5,
                    ),
            )
        }
        spec::L_LOWER_LEG | spec::R_LOWER_LEG => {
            // 小腿：前扑时配合自然向后屈膝，让膝盖先发软跪倒再扑向地面
            let knee_flex_omega = if is_forward_fall { 4.2 } else { 0.0 };
            (
                fall_dir * (fall_speed * 0.15)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 0.40 * m_to_u,
                        0.0,
                        next_unit_signed(&mut part_rng) * 0.40 * m_to_u,
                    ),
                topple_axis * (topple_omega * 0.55)
                    + leg_side * knee_flex_omega
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 3.8,
                        next_unit_signed(&mut part_rng) * 2.8,
                        next_unit_signed(&mut part_rng) * 3.8,
                    ),
            )
        }
        _ => {
            // 大腿：随骨盆同向翻转，并带不对称屈伸外展角速度
            (
                fall_dir * (fall_speed * 0.30)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 0.45 * m_to_u,
                        0.0,
                        next_unit_signed(&mut part_rng) * 0.45 * m_to_u,
                    ),
                topple_axis * (topple_omega * 0.75)
                    + Vec3::new(
                        next_unit_signed(&mut part_rng) * 4.2,
                        next_unit_signed(&mut part_rng) * 3.4,
                        next_unit_signed(&mut part_rng) * 4.2,
                    ),
            )
        }
    };
    (lin, ang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inv_z_limit_mapping_keeps_forward_thigh_and_prevents_backward_hyperextension() {
        const DEG: f32 = std::f32::consts::PI / 180.0;
        // 右手大腿限位：fwd=-105°, back=+28°, swing=±58°, twist=±40°
        let rh_lo = Vec3::new(-105.0 * DEG, -58.0 * DEG, -40.0 * DEG);
        let rh_hi = Vec3::new(28.0 * DEG, 58.0 * DEG, 40.0 * DEG);
        let (b_lo, b_hi) = map_rh_limits_to_inv_z(rh_lo, rh_hi);

        assert!((b_lo.x - (-28.0 * DEG)).abs() < 1e-5);
        assert!((b_hi.x - (105.0 * DEG)).abs() < 1e-5);
        assert!(b_lo.y.abs() <= 82.0 * DEG && b_hi.y.abs() <= 82.0 * DEG);
        assert!((b_lo.z - (-40.0 * DEG)).abs() < 1e-5);
    }

    #[test]
    fn random_pose_impulses_cover_forward_side_and_backward_falls() {
        let front_lh = Vec3::new(0.0, 0.0, -1.0);
        let side_lh = Vec3::X;
        assert_eq!(
            compute_random_part_impulse(spec::CHEST, 0, UNIT_TO_M, front_lh, side_lh),
            (Vec3::ZERO, Vec3::ZERO)
        );

        let mut forward_count = 0;
        let mut backward_count = 0;
        let mut side_count = 0;
        for seed in 1..=200 {
            let (lin, _) = compute_random_part_impulse(
                spec::UPPER_CHEST,
                seed * 977 + 13,
                UNIT_TO_M,
                front_lh,
                side_lh,
            );
            let fwd = lin.dot(front_lh);
            let sid = lin.dot(side_lh).abs();
            if fwd > 5.0 {
                forward_count += 1;
            } else if fwd < -5.0 {
                backward_count += 1;
            }
            if sid > 5.0 {
                side_count += 1;
            }
        }
        assert!(forward_count >= 40, "前扑样本过少: {forward_count}");
        assert!(backward_count >= 20, "后仰样本过少: {backward_count}");
        assert!(side_count >= 40, "侧倒样本过少: {side_count}");

        let (l_arm_lin, l_arm_ang) =
            compute_random_part_impulse(spec::L_UPPER_ARM, 424242, UNIT_TO_M, front_lh, side_lh);
        let (r_arm_lin, r_arm_ang) =
            compute_random_part_impulse(spec::R_UPPER_ARM, 424242, UNIT_TO_M, front_lh, side_lh);
        assert!((l_arm_lin - r_arm_lin).length() > 0.5);
        assert!((l_arm_ang - r_arm_ang).length() > 0.5);
    }

    #[test]
    fn kinematic_ground_blocks_dynamic_ragdoll_body_by_default() {
        let world = BulletWorld::new(0.0, -9.81 / UNIT_TO_M, 0.0).expect("BulletWorld 创建失败");
        let ground_half_y = 0.25f32;
        let ground_shape = BulletShape::r#box(160.0, ground_half_y, 160.0).unwrap();
        let ground_info = RigidBodyInfo {
            mass: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            friction: 0.75,
            restitution: 0.0,
            additional_damping: false,
            is_kinematic: true,
            disable_deactivation: true,
            no_contact_response: false,
            initial_transform: Mat4::from_translation(Vec3::new(0.0, -ground_half_y, 0.0)),
        };
        let ground = BulletRigidBody::new(&ground_info, &ground_shape).unwrap();
        world.add_rigid_body(&ground, GROUP_GROUND, MASK_GROUND);

        let radius = 0.5f32;
        let body_shape = BulletShape::capsule(radius, 1.0).unwrap();
        let body_info = RigidBodyInfo {
            mass: 5.0,
            linear_damping: 0.22,
            angular_damping: 0.55,
            friction: 0.70,
            restitution: 0.04,
            additional_damping: false,
            is_kinematic: false,
            disable_deactivation: true,
            no_contact_response: false,
            initial_transform: Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
        };
        let body = BulletRigidBody::new(&body_info, &body_shape).unwrap();
        world.add_rigid_body(&body, GROUP_BODY, MASK_BODY);

        for _ in 0..90 {
            world.step(1.0 / 60.0, 5, 1.0 / 60.0);
        }

        let final_y = body.get_position().y;
        assert!(
            final_y > 0.35,
            "动态刚体应被运动学地面托住而不能穿透下沉，当前 final_y={final_y}"
        );
    }
}
