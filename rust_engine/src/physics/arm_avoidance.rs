//! 手臂自动避让求解器（默认关闭，可在物理设置「防穿模与避让」中开启与微调）
//!
//! 工作机制：
//! 1. 仅用纯前向（Z 轴）外展角把 `左腕` / `右腕` 向外侧抬离躯干/裙摆，绝不扭曲 `腕捩` / `手捩`；
//! 2. 对每侧手臂做 **15 次采样并去除最大值与最小值后求平均**（trimmed mean）算出稳定避让角；
//! 3. 只要当前衣服/裙摆的晃动未真正碰到已避让位置的手臂，手臂保持稳态不动，不反复追随微颤；
//! 4. 叠加玩家在物理设置里调整的「避让距离偏移」滑条，最后交由完整骨骼树更新（确保扭转骨与子骨一致）。

use std::collections::HashSet;

use glam::{Mat4, Quat, Vec3};
use mmd::pmx::rigid_body::{RigidBody as PmxRigidBody, RigidBodyShape};

use super::inv_z;
use super::mmd_rigid_body::MmdRigidBodyData;
use crate::skeleton::BoneManager;

const SAMPLE_WINDOW: usize = 15;
const MAX_ABDUCTION_RAD: f32 = 0.72; // ~41°
const HOLD_RELEASE_DEADBAND_RAD: f32 = 0.03;

#[derive(Clone, Copy)]
struct ArmChainIndices {
    upper_arm: usize,
    elbow: usize,
    hand: Option<usize>,
    is_left: bool,
}

#[derive(Clone)]
struct BodyObstacle {
    bone_index: usize,
    shape: RigidBodyShape,
    size: [f32; 3],
    body_offset_matrix: Mat4,
}

struct ArmFilterState {
    samples: [f32; SAMPLE_WINDOW],
    sample_count: usize,
    sample_cursor: usize,
    settled_angle: f32,
}

impl ArmFilterState {
    fn new() -> Self {
        Self {
            samples: [0.0; SAMPLE_WINDOW],
            sample_count: 0,
            sample_cursor: 0,
            settled_angle: 0.0,
        }
    }

    fn reset(&mut self) {
        self.samples = [0.0; SAMPLE_WINDOW];
        self.sample_count = 0;
        self.sample_cursor = 0;
        self.settled_angle = 0.0;
    }

    fn push_and_trimmed_mean(&mut self, value: f32) -> f32 {
        let clamped = if value.is_finite() {
            value.clamp(0.0, MAX_ABDUCTION_RAD)
        } else {
            0.0
        };
        self.samples[self.sample_cursor] = clamped;
        self.sample_cursor = (self.sample_cursor + 1) % SAMPLE_WINDOW;
        if self.sample_count < SAMPLE_WINDOW {
            self.sample_count += 1;
        }
        trimmed_mean(&self.samples[..self.sample_count])
    }
}

pub struct ArmAvoidanceState {
    initialized: bool,
    left_arm: Option<ArmChainIndices>,
    right_arm: Option<ArmChainIndices>,
    obstacles: Vec<BodyObstacle>,
    filters: [ArmFilterState; 2],
}

impl ArmAvoidanceState {
    pub fn new() -> Self {
        Self {
            initialized: false,
            left_arm: None,
            right_arm: None,
            obstacles: Vec::new(),
            filters: [ArmFilterState::new(), ArmFilterState::new()],
        }
    }

    pub fn reset_smoothing(&mut self) {
        self.filters[0].reset();
        self.filters[1].reset();
    }

    /// 在动画评估与 `update_transforms(false)` 之后、物理步进之前执行：
    /// 返回是否修改了任意手臂骨骼（调用方据此再跑一次 `update_transforms(false)` 同步扭转/子骨）。
    pub fn solve(
        &mut self,
        bone_manager: &mut BoneManager,
        pmx_rigid_bodies: &[PmxRigidBody],
        enabled: bool,
        user_distance_offset: f32,
        elapsed: f32,
    ) -> bool {
        if !enabled {
            self.reset_smoothing();
            return false;
        }
        if !self.initialized {
            self.initialize(bone_manager, pmx_rigid_bodies);
        }
        if self.obstacles.is_empty() && user_distance_offset.abs() < 1e-4 {
            return false;
        }

        let safe_offset = if user_distance_offset.is_finite() {
            user_distance_offset.clamp(-0.35, 0.80)
        } else {
            0.0
        };
        let dt = if elapsed.is_finite() {
            elapsed.clamp(0.001, 0.1)
        } else {
            0.016
        };
        let smooth_alpha = 1.0 - (-10.0 * dt).exp();

        let mut modified = false;
        if let Some(arm) = self.left_arm {
            modified |= self.solve_single_arm(bone_manager, arm, 0, safe_offset, smooth_alpha);
        }
        if let Some(arm) = self.right_arm {
            modified |= self.solve_single_arm(bone_manager, arm, 1, safe_offset, smooth_alpha);
        }
        modified
    }

    fn initialize(&mut self, bone_manager: &BoneManager, pmx_rigid_bodies: &[PmxRigidBody]) {
        self.initialized = true;

        self.left_arm = build_arm_chain(
            bone_manager,
            &["左腕", "leftUpperArm", "LeftUpperArm"],
            &["左ひじ", "左肘", "leftLowerArm", "LeftLowerArm"],
            &["左手首", "leftHand", "LeftHand"],
            true,
        );
        self.right_arm = build_arm_chain(
            bone_manager,
            &["右腕", "rightUpperArm", "RightUpperArm"],
            &["右ひじ", "右肘", "rightLowerArm", "RightLowerArm"],
            &["右手首", "rightHand", "RightHand"],
            false,
        );

        let mut excluded_bones = HashSet::new();
        for root_name in [
            "頭",
            "head",
            "Head",
            "あたま",
            "左肩",
            "右肩",
            "左腕",
            "右腕",
            "leftShoulder",
            "rightShoulder",
            "leftUpperArm",
            "rightUpperArm",
        ] {
            if let Some(idx) = bone_manager.find_bone_by_name(root_name) {
                excluded_bones.extend(bone_manager.collect_descendants(idx));
            }
        }

        let neck_y = find_first_bone(bone_manager, &["首", "neck", "Neck", "頭", "head", "Head"])
            .and_then(|idx| bone_manager.get_bone(idx))
            .map(|b| b.initial_position.y)
            .unwrap_or(f32::INFINITY);

        self.obstacles.clear();
        for rb in pmx_rigid_bodies {
            let bone_idx = rb.bone_index;
            if bone_idx < 0 || (bone_idx as usize) >= bone_manager.bone_count() {
                continue;
            }
            let bone_usize = bone_idx as usize;
            if excluded_bones.contains(&bone_usize) || is_ignored_rigid_body_name(&rb.local_name) {
                continue;
            }
            if is_zero_volume(rb) {
                continue;
            }
            if let Some(bone) = bone_manager.get_bone(bone_usize) {
                if is_ignored_rigid_body_name(&bone.name) {
                    continue;
                }
                if bone.initial_position.y > neck_y + 0.5 && !is_torso_or_skirt_name(&bone.name) {
                    continue;
                }
                let init_global = Mat4::from_translation(bone.initial_position);
                let rb_data = MmdRigidBodyData::from_pmx(rb, Some(init_global));
                self.obstacles.push(BodyObstacle {
                    bone_index: bone_usize,
                    shape: rb.shape,
                    size: rb.size,
                    body_offset_matrix: rb_data.body_offset_matrix,
                });
            }
        }
    }

    fn solve_single_arm(
        &mut self,
        bone_manager: &mut BoneManager,
        arm: ArmChainIndices,
        slot: usize,
        user_distance_offset: f32,
        smooth_alpha: f32,
    ) -> bool {
        let shoulder_pos = bone_manager.get_global_transform(arm.upper_arm).w_axis.truncate();
        let elbow_pos = bone_manager.get_global_transform(arm.elbow).w_axis.truncate();
        let wrist_pos = arm
            .hand
            .map(|h| bone_manager.get_global_transform(h).w_axis.truncate())
            .unwrap_or(elbow_pos);
        if !shoulder_pos.is_finite() || !elbow_pos.is_finite() || !wrist_pos.is_finite() {
            return false;
        }

        let arm_len = (wrist_pos - shoulder_pos).length().max(1.0);
        let forearm_mid = elbow_pos.lerp(wrist_pos, 0.5);
        let hand_tip = wrist_pos + (wrist_pos - forearm_mid) * 0.55;
        let base_samples = [elbow_pos, forearm_mid, wrist_pos, hand_tip];

        // 1. 测量未偏转原始姿态下需要的外展角（提高基础贴身安全裕量 + 玩家微调，覆盖指尖边缘）
        let raw_required = self.measure_required_abduction(
            bone_manager,
            arm,
            shoulder_pos,
            arm_len,
            &base_samples,
            0.26 + user_distance_offset.max(0.0) * 0.45,
        );

        // 2. 15 次采样去除最大值和最小值后的平均值
        let trimmed_target = self.filters[slot].push_and_trimmed_mean(raw_required);

        // 3. 稳态保持检查：在当前已稳定的外展角 settled_angle 下，测试衣服摆动是否真的碰到了手。
        //    只要衣服晃动没有碰到已避让的手，手臂保持稳态不动，不随裙摆微颤乱抖！
        let current_settled = self.filters[slot].settled_angle;
        let touching_at_settled = self.is_touching_at_angle(
            bone_manager,
            arm,
            shoulder_pos,
            &base_samples,
            current_settled,
        );

        if touching_at_settled || trimmed_target > current_settled + HOLD_RELEASE_DEADBAND_RAD {
            let next = current_settled + (trimmed_target - current_settled) * smooth_alpha;
            self.filters[slot].settled_angle = next.clamp(0.0, MAX_ABDUCTION_RAD);
        } else if trimmed_target + HOLD_RELEASE_DEADBAND_RAD < current_settled && raw_required <= 1e-4 {
            // 若玩家动作张开手臂或远离，仅缓慢平滑回落，不因衣服轻微回弹立刻抖回
            let next = current_settled + (trimmed_target - current_settled) * (smooth_alpha * 0.25);
            self.filters[slot].settled_angle = if next < 0.01 { 0.0 } else { next };
        }

        // 4. 最终外展角 = 稳态自动避让角 + 玩家额外微调偏移（正值更远，负值贴近些）
        let final_angle = (self.filters[slot].settled_angle + user_distance_offset * 0.45)
            .clamp(0.0, MAX_ABDUCTION_RAD);
        if final_angle <= 1e-4 {
            return false;
        }

        // 绕模型局部 Z 轴（正前方轴）纯净外展：左手(x>0) 逆时针抬起(+angle)，右手(x<0) 顺时针抬起(-angle)
        let signed_angle = if arm.is_left { final_angle } else { -final_angle };
        let world_abduction = Quat::from_rotation_z(signed_angle);
        apply_pure_abduction_to_upper_arm(bone_manager, arm.upper_arm, world_abduction);
        true
    }

    fn measure_required_abduction(
        &self,
        bone_manager: &BoneManager,
        arm: ArmChainIndices,
        shoulder_pos: Vec3,
        arm_len: f32,
        samples: &[Vec3; 4],
        safety_margin: f32,
    ) -> f32 {
        let mut worst_penetration = 0.0f32;
        let mut worst_lever = arm_len;

        for obstacle in &self.obstacles {
            let bone_global = bone_manager.get_global_transform(obstacle.bone_index);
            if !bone_global.is_finite() {
                continue;
            }
            let rb_left_world = inv_z(bone_global) * obstacle.body_offset_matrix;
            if !rb_left_world.is_finite() || rb_left_world.determinant().abs() < 1e-8 {
                continue;
            }
            let rb_left_inv = rb_left_world.inverse();

            for &sample_rh in samples {
                let sample_lh = Vec3::new(sample_rh.x, sample_rh.y, -sample_rh.z);
                let local_pt = rb_left_inv.transform_point3(sample_lh);
                if let Some(signed_dist) =
                    signed_distance(obstacle.shape, obstacle.size, local_pt)
                {
                    let penetration = safety_margin - signed_dist;
                    if penetration > worst_penetration {
                        worst_penetration = penetration;
                        worst_lever = (sample_rh - shoulder_pos).length().max(0.5);
                    }
                }
            }
        }

        if worst_penetration <= 0.0 {
            return 0.0;
        }
        let _ = arm;
        (worst_penetration / worst_lever).atan().clamp(0.0, MAX_ABDUCTION_RAD)
    }

    fn is_touching_at_angle(
        &self,
        bone_manager: &BoneManager,
        arm: ArmChainIndices,
        shoulder_pos: Vec3,
        base_samples: &[Vec3; 4],
        angle: f32,
    ) -> bool {
        let signed_angle = if arm.is_left { angle } else { -angle };
        let rot = Quat::from_rotation_z(signed_angle);

        for obstacle in &self.obstacles {
            let bone_global = bone_manager.get_global_transform(obstacle.bone_index);
            if !bone_global.is_finite() {
                continue;
            }
            let rb_left_world = inv_z(bone_global) * obstacle.body_offset_matrix;
            if !rb_left_world.is_finite() || rb_left_world.determinant().abs() < 1e-8 {
                continue;
            }
            let rb_left_inv = rb_left_world.inverse();

            for &base_pt in base_samples {
                let rotated_rh = shoulder_pos + rot * (base_pt - shoulder_pos);
                let sample_lh = Vec3::new(rotated_rh.x, rotated_rh.y, -rotated_rh.z);
                let local_pt = rb_left_inv.transform_point3(sample_lh);
                if let Some(dist) = signed_distance(obstacle.shape, obstacle.size, local_pt) {
                    // 进入贴边 0.04 裕量内即视为碰触，在外侧晃动一律不惊动手臂
                    if dist < 0.04 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub fn trimmed_mean(slice: &[f32]) -> f32 {
    if slice.is_empty() {
        return 0.0;
    }
    if slice.len() <= 2 {
        let sum: f32 = slice.iter().copied().sum();
        return sum / slice.len() as f32;
    }
    let mut sorted = [0.0f32; SAMPLE_WINDOW];
    let n = slice.len().min(SAMPLE_WINDOW);
    sorted[..n].copy_from_slice(&slice[..n]);
    sorted[..n].sort_by(|a, b| a.total_cmp(b));
    let sum: f32 = sorted[1..n - 1].iter().copied().sum();
    sum / (n - 2) as f32
}

fn build_arm_chain(
    bone_manager: &BoneManager,
    upper_names: &[&str],
    elbow_names: &[&str],
    hand_names: &[&str],
    is_left: bool,
) -> Option<ArmChainIndices> {
    let upper_arm = find_first_bone(bone_manager, upper_names)?;
    let elbow = find_first_bone(bone_manager, elbow_names)?;
    let hand = find_first_bone(bone_manager, hand_names);
    Some(ArmChainIndices {
        upper_arm,
        elbow,
        hand,
        is_left,
    })
}

fn find_first_bone(bone_manager: &BoneManager, names: &[&str]) -> Option<usize> {
    for name in names {
        if let Some(idx) = bone_manager.find_bone_by_name(name) {
            return Some(idx);
        }
    }
    None
}

fn is_ignored_rigid_body_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("頭")
        || lower.contains("髪")
        || lower.contains("hair")
        || lower.contains("head")
        || lower.contains("腕")
        || lower.contains("ひじ")
        || lower.contains("手")
        || lower.contains("肩")
        || lower.contains("arm")
        || lower.contains("hand")
        || lower.contains("shoulder")
        || lower.contains("センター")
        || lower.contains("グルーブ")
        || lower.contains("全ての親")
}

fn is_torso_or_skirt_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("スカート")
        || lower.contains("skirt")
        || lower.contains("ドレス")
        || lower.contains("dress")
        || lower.contains("裙")
        || lower.contains("腰")
        || lower.contains("胸")
        || lower.contains("胴")
        || lower.contains("上半身")
        || lower.contains("下半身")
        || lower.contains("hip")
        || lower.contains("spine")
        || lower.contains("chest")
}

fn is_zero_volume(rb: &PmxRigidBody) -> bool {
    match rb.shape {
        RigidBodyShape::Sphere => rb.size[0] <= 1e-4,
        RigidBodyShape::Box => rb.size[0] <= 1e-4 || rb.size[1] <= 1e-4 || rb.size[2] <= 1e-4,
        RigidBodyShape::Capsule => rb.size[0] <= 1e-4 || rb.size[1] < 0.0,
    }
}

fn signed_distance(shape: RigidBodyShape, size: [f32; 3], local_pt: Vec3) -> Option<f32> {
    if !local_pt.is_finite() {
        return None;
    }
    match shape {
        RigidBodyShape::Sphere => Some(local_pt.length() - size[0].max(1e-4)),
        RigidBodyShape::Capsule => {
            let r = size[0].max(1e-4);
            let hh = (size[1] * 0.5).max(0.0);
            let clamped_y = local_pt.y.clamp(-hh, hh);
            let diff = local_pt - Vec3::new(0.0, clamped_y, 0.0);
            Some(diff.length() - r)
        }
        RigidBodyShape::Box => {
            let ext = Vec3::new(size[0].max(1e-4), size[1].max(1e-4), size[2].max(1e-4));
            let q = local_pt.clamp(-ext, ext);
            let diff = local_pt - q;
            let outside = diff.length();
            if outside > 1e-6 {
                Some(outside)
            } else {
                let dx = ext.x - local_pt.x.abs();
                let dy = ext.y - local_pt.y.abs();
                let dz = ext.z - local_pt.z.abs();
                Some(-dx.min(dy).min(dz))
            }
        }
    }
}

/// 在动画层刚算完且未进入物理步进前，往 `animation_rotate` 叠加干净的局部外展角。
/// 注意 `BoneLink::compute_local_transform` 计算的是 `p.inverse() * animation_rotate * p * rest_rotation`，
/// 因此这里先在父骨骼世界旋转下转回 `animation_rotate` 所在空间再左乘，保证骨骼与所有扭转/子骨绝不拉伸撕裂。
fn apply_pure_abduction_to_upper_arm(
    bone_manager: &mut BoneManager,
    bone_idx: usize,
    world_delta: Quat,
) {
    let Some(bone) = bone_manager.get_bone(bone_idx) else {
        return;
    };
    let parent_idx = bone.parent_index;
    let parent_rot = if parent_idx >= 0 && (parent_idx as usize) < bone_manager.bone_count() {
        let (_, r, _) = bone_manager
            .get_global_transform(parent_idx as usize)
            .to_scale_rotation_translation();
        if r.length_squared() > 1e-6 {
            r.normalize()
        } else {
            Quat::IDENTITY
        }
    } else {
        Quat::IDENTITY
    };
    let p = bone.parent_rest_rotation;
    // world_delta 作用于父骨骼空间后，等价于对 (p.inverse() * animation_rotate * p) 左乘 local_delta
    let local_delta = parent_rot.inverse() * world_delta * parent_rot;
    let anim_delta = p * local_delta * p.inverse();
    let combined = anim_delta * bone.animation_rotate;
    let safe_rot = if combined.length_squared() > 1e-6 {
        combined.normalize()
    } else {
        bone.animation_rotate
    };
    bone_manager.set_bone_rotation(bone_idx, safe_rot);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_mean_drops_min_and_max_across_15_samples() {
        let samples = [
            0.0, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.9,
        ];
        let avg = trimmed_mean(&samples);
        assert!((avg - 0.2).abs() < 1e-5);
    }

    #[test]
    fn default_physics_config_keeps_collision_features_disabled() {
        let cfg = super::super::config::PhysicsConfig::default();
        assert!(!cfg.arm_avoidance_enabled);
        assert!(!cfg.cloth_leg_collision_enabled);
    }
}
