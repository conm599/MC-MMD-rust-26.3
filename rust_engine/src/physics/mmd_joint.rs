//! MMD 关节（约束）封装
//!
//! 移植自 babylon-mmd 的关节构建逻辑。
//! 使用 Bullet3 btGeneric6DofSpringConstraint。

use glam::{Mat4, Quat, Vec3};

use mmd::pmx::joint::Joint as PmxJoint;

use super::bullet_ffi::{
    BulletConstraint, BulletRigidBody, BT_CONSTRAINT_STOP_CFM, BT_CONSTRAINT_STOP_ERP,
};

/// MMD 关节数据
pub struct MmdJointData {
    /// 关节名称
    pub name: String,
    /// 刚体 A 索引
    pub rigid_body_a_index: i32,
    /// 刚体 B 索引
    pub rigid_body_b_index: i32,
    /// 旋转弹簧刚度（切换求解器模式时用于判定是否启用旋转弹簧）
    pub rotation_spring: [f32; 3],
    /// 各旋转轴是否被静态锁死（rotation_min == rotation_max 且无旋转弹簧），锁死轴不应被蓬松度偏移软化
    pub angular_axis_locked: [bool; 3],
    /// Bullet3 约束
    pub constraint: Option<BulletConstraint>,
}

impl MmdJointData {
    /// 从 PMX 关节数据创建 Bullet3 6DOF 弹簧约束
    ///
    /// 移植自 babylon-mmd buildPhysics() 关节部分。
    /// 欧拉角使用 XYZ intrinsic（等价 saba btMatrix3x3::setEulerZYX）。
    pub fn from_pmx(
        pmx_joint: &PmxJoint,
        rb_a: &BulletRigidBody,
        rb_b: &BulletRigidBody,
        rb_a_initial_transform: Mat4,
        rb_b_initial_transform: Mat4,
        soft_solver: bool,
    ) -> Self {
        let position = Vec3::new(
            pmx_joint.position[0],
            pmx_joint.position[1],
            pmx_joint.position[2],
        );

        // XYZ intrinsic 欧拉角（与 saba btMatrix3x3::setEulerZYX 一致）
        let rotation = Quat::from_euler(
            glam::EulerRot::XYZ,
            pmx_joint.rotation[0], // X
            pmx_joint.rotation[1], // Y
            pmx_joint.rotation[2], // Z
        );

        let joint_transform = Mat4::from_rotation_translation(rotation, position);

        // frameA = rbA_initialTransform.inverse() * jointTransform
        // frameB = rbB_initialTransform.inverse() * jointTransform
        let inv_a = if rb_a_initial_transform.is_finite()
            && rb_a_initial_transform.determinant().abs() > 1e-8
        {
            rb_a_initial_transform.inverse()
        } else {
            Mat4::IDENTITY
        };
        let inv_b = if rb_b_initial_transform.is_finite()
            && rb_b_initial_transform.determinant().abs() > 1e-8
        {
            rb_b_initial_transform.inverse()
        } else {
            Mat4::IDENTITY
        };
        let frame_a = inv_a * joint_transform;
        let frame_b = inv_b * joint_transform;

        // 创建 Bullet3 6DOF 弹簧约束
        let constraint = BulletConstraint::new_6dof_spring(rb_a, rb_b, frame_a, frame_b, true);

        if let Some(ref c) = constraint {
            c.set_linear_lower_limit(
                pmx_joint.position_min[0],
                pmx_joint.position_min[1],
                pmx_joint.position_min[2],
            );
            c.set_linear_upper_limit(
                pmx_joint.position_max[0],
                pmx_joint.position_max[1],
                pmx_joint.position_max[2],
            );
            c.set_angular_lower_limit(
                pmx_joint.rotation_min[0],
                pmx_joint.rotation_min[1],
                pmx_joint.rotation_min[2],
            );
            c.set_angular_upper_limit(
                pmx_joint.rotation_max[0],
                pmx_joint.rotation_max[1],
                pmx_joint.rotation_max[2],
            );

            for i in 0..3 {
                let stiffness = pmx_joint.position_spring[i];
                if stiffness.abs() > 1e-6 {
                    c.set_stiffness(i as i32, stiffness);
                    c.enable_spring(i as i32, true);
                } else {
                    c.enable_spring(i as i32, false);
                }
            }
        }

        let angular_axis_locked = [
            (pmx_joint.rotation_max[0] - pmx_joint.rotation_min[0]).abs() < 1e-4
                && pmx_joint.rotation_spring[0].abs() < 1e-6,
            (pmx_joint.rotation_max[1] - pmx_joint.rotation_min[1]).abs() < 1e-4
                && pmx_joint.rotation_spring[1].abs() < 1e-6,
            (pmx_joint.rotation_max[2] - pmx_joint.rotation_min[2]).abs() < 1e-4
                && pmx_joint.rotation_spring[2].abs() < 1e-6,
        ];

        let joint = Self {
            name: pmx_joint.local_name.clone(),
            rigid_body_a_index: pmx_joint.rigid_body_a_index,
            rigid_body_b_index: pmx_joint.rigid_body_b_index,
            rotation_spring: pmx_joint.rotation_spring,
            angular_axis_locked,
            constraint,
        };
        joint.apply_solver_mode(soft_solver);
        joint
    }

    /// 运行时切换求解器预设时同步更新关节弹簧与软限位参数（无需重载模型）
    pub fn apply_solver_mode(&self, soft_solver: bool) {
        let Some(ref c) = self.constraint else {
            return;
        };
        // 统一开启 frame offset 并初始化当前静态平衡点，避免大摆角欧拉分解分支锁死导致裙摆停步后无法回弹
        c.use_frame_offset(true);
        let stop_cfm = if soft_solver { 0.005 } else { 0.003 };
        for axis in 0..3 {
            c.set_param(BT_CONSTRAINT_STOP_ERP, 0.50, axis);
            c.set_param(BT_CONSTRAINT_STOP_CFM, stop_cfm, axis);
        }
        for rot_idx in 0..3 {
            let axis = (rot_idx + 3) as i32;
            let erp = if self.angular_axis_locked[rot_idx] {
                0.50
            } else {
                0.475
            };
            c.set_param(BT_CONSTRAINT_STOP_ERP, erp, axis);
            c.set_param(BT_CONSTRAINT_STOP_CFM, stop_cfm, axis);
        }
        for i in 0..3 {
            let stiffness = self.rotation_spring[i];
            if !soft_solver || stiffness.abs() > 1e-6 {
                c.set_stiffness(i as i32 + 3, stiffness);
                c.enable_spring(i as i32 + 3, true);
            } else {
                c.enable_spring(i as i32 + 3, false);
            }
        }
        c.set_equilibrium_point();
    }

    /// 按当前真实物理步长、迭代次数与用户自定义的蓬松度基准偏移归一化 Bullet 6DOF 限位 ERP 与弹簧阻尼：
    /// 1. Bullet `btGeneric6DofConstraint` 的限位恢复速率 `k = fps * m_stopERP`，归一化后锁定在
    ///    `(60 + baseline_offset)` 基准，覆盖占绝大多数 `rotation_spring == 0` 的裙摆/衣袖关节；
    /// 2. 同时归一化 `m_springDamping`，使 `velFactor = fps * m_springDamping / numIterations`
    ///    对带弹簧的关节同样与帧率无关。
    pub fn apply_step_damping(
        &self,
        soft_solver: bool,
        effective_fps: f32,
        solver_iterations: i32,
        baseline_offset: f32,
    ) {
        let Some(ref c) = self.constraint else {
            return;
        };
        let locked_erp = compute_locked_stop_erp(effective_fps);
        let normalized_erp = compute_normalized_stop_erp(effective_fps, baseline_offset);
        let normalized_stop_cfm = compute_normalized_stop_cfm(soft_solver, effective_fps);
        let normalized_damping = compute_normalized_step_damping(
            soft_solver,
            effective_fps,
            solver_iterations,
            baseline_offset,
        );
        // 线性轴 (0..2) 负责把裙摆/衣袖锚点牢牢挂在身体上，必须保持高刚性而不受蓬松度偏移软化；
        // 仅可摆动角度轴 (3..5) 跟随蓬松度基准偏移缩放，被作者静态锁死 (min == max) 的结构轴同样保持锁紧。
        // STOP_CFM 按 60Hz 以上步长同比缩放，抵消 Bullet 内部 cfm *= invTimeStep 导致的 120/240Hz 软化抖动。
        for axis in 0..3 {
            c.set_param(BT_CONSTRAINT_STOP_ERP, locked_erp, axis);
            c.set_param(BT_CONSTRAINT_STOP_CFM, normalized_stop_cfm, axis);
            c.set_damping(axis, normalized_damping);
        }
        for rot_idx in 0..3 {
            let axis = (rot_idx + 3) as i32;
            let erp = if self.angular_axis_locked[rot_idx] {
                locked_erp
            } else {
                normalized_erp
            };
            c.set_param(BT_CONSTRAINT_STOP_ERP, erp, axis);
            c.set_param(BT_CONSTRAINT_STOP_CFM, normalized_stop_cfm, axis);
            c.set_damping(axis, normalized_damping);
        }
    }
}

pub(crate) fn compute_locked_stop_erp(effective_fps: f32) -> f32 {
    let safe_fps = effective_fps.clamp(15.0, 240.0);
    (0.50_f32 * 60.0_f32 / safe_fps).clamp(0.12, 0.95)
}

pub(crate) fn compute_normalized_stop_cfm(soft_solver: bool, effective_fps: f32) -> f32 {
    let base_cfm = if soft_solver { 0.005_f32 } else { 0.003_f32 };
    let safe_fps = effective_fps.clamp(15.0, 240.0);
    let high_fps_scale = (60.0_f32 / safe_fps).min(1.0);
    (base_cfm * high_fps_scale).clamp(0.0005, 0.01)
}

pub(crate) fn compute_normalized_stop_erp(effective_fps: f32, baseline_offset: f32) -> f32 {
    let safe_offset = if baseline_offset.is_finite() {
        baseline_offset.clamp(-45.0, 60.0)
    } else {
        0.0
    };
    let safe_fps = effective_fps.clamp(15.0, 240.0);
    (0.475_f32 * (60.0_f32 + safe_offset) / safe_fps).clamp(0.04, 0.98)
}

pub(crate) fn compute_normalized_step_damping(
    soft_solver: bool,
    effective_fps: f32,
    solver_iterations: i32,
    baseline_offset: f32,
) -> f32 {
    let base_vel_factor = if soft_solver { 2.5_f32 } else { 6.0_f32 };
    let safe_offset = if baseline_offset.is_finite() {
        baseline_offset.clamp(-45.0, 60.0)
    } else {
        0.0
    };
    let target_vel_factor = base_vel_factor * ((60.0_f32 + safe_offset) / 60.0_f32);
    let safe_fps = effective_fps.clamp(15.0, 240.0);
    let safe_iters = solver_iterations.max(1) as f32;
    (target_vel_factor * safe_iters / safe_fps).clamp(0.02, 24.0)
}

#[cfg(test)]
mod tests {
    use super::{
        compute_locked_stop_erp, compute_normalized_step_damping, compute_normalized_stop_cfm,
        compute_normalized_stop_erp,
    };

    #[test]
    fn baseline_offset_scales_spring_stiffness_consistently_across_fps() {
        let d_droop = compute_normalized_step_damping(false, 60.0, 10, -30.0);
        let d_default = compute_normalized_step_damping(false, 60.0, 10, 0.0);
        let d_fluffy = compute_normalized_step_damping(false, 60.0, 10, 60.0);
        assert!((d_droop - 0.5).abs() < 1e-5);
        assert!((d_default - 1.0).abs() < 1e-5);
        assert!((d_fluffy - 2.0).abs() < 1e-5);

        // 即使自定义偏移到 -30（偏垂），30 FPS 与 120 FPS 的等效 velFactor 仍锁定在同一基准
        let vf_30 = 30.0 * compute_normalized_step_damping(false, 30.0, 28, -30.0) / 28.0;
        let vf_120 = 120.0 * compute_normalized_step_damping(false, 120.0, 10, -30.0) / 10.0;
        assert!((vf_30 - 3.0).abs() < 1e-4);
        assert!((vf_120 - 3.0).abs() < 1e-4);

        // STOP_ERP 同步覆盖无弹簧限位关节：30 / 60 / 120 FPS 下等效恢复速率 k = fps * stop_erp 保持恒定
        let k_30 = 30.0 * compute_normalized_stop_erp(30.0, -30.0);
        let k_60 = 60.0 * compute_normalized_stop_erp(60.0, -30.0);
        let k_120 = 120.0 * compute_normalized_stop_erp(120.0, -30.0);
        assert!((k_30 - k_60).abs() < 1e-4);
        assert!((k_60 - k_120).abs() < 1e-4);
        assert!(compute_normalized_stop_erp(60.0, -45.0) < compute_normalized_stop_erp(60.0, 0.0));
        assert!(compute_normalized_stop_erp(60.0, 60.0) > compute_normalized_stop_erp(60.0, 0.0));

        // 线性锚点与静态锁死轴不随蓬松度偏移软化，并在 60 / 120 / 240 FPS 下保持恒定等效刚性
        assert!((compute_locked_stop_erp(30.0) - 0.95).abs() < 1e-4);
        let lock_60 = 60.0 * compute_locked_stop_erp(60.0);
        let lock_120 = 120.0 * compute_locked_stop_erp(120.0);
        let lock_240 = 240.0 * compute_locked_stop_erp(240.0);
        assert!((lock_60 - 30.0).abs() < 1e-4);
        assert!((lock_120 - 30.0).abs() < 1e-4);
        assert!((lock_240 - 30.0).abs() < 1e-4);

        // 60/120/240 Hz 下等效约束柔度 cfm * fps 保持一致，避免高频软化抖动
        let cfm_60 = 60.0 * compute_normalized_stop_cfm(false, 60.0);
        let cfm_120 = 120.0 * compute_normalized_stop_cfm(false, 120.0);
        let cfm_240 = 240.0 * compute_normalized_stop_cfm(false, 240.0);
        assert!((cfm_60 - cfm_120).abs() < 1e-4);
        assert!((cfm_120 - cfm_240).abs() < 1e-4);
    }
}
