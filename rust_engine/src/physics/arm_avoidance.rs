//! 手臂自动避让求解器（默认关闭，可在物理设置中开启）
//!
//! 当动画驱动的手臂/手掌贴近或穿入躯干、骨盆、裙摆等刚体碰撞体时，
//! 沿着远离身体中心线与刚体表面的方向平滑外摆上臂（及必要时前臂），缓解穿模。

use std::collections::HashSet;

use glam::{Mat4, Quat, Vec3};
use mmd::pmx::rigid_body::{RigidBody as PmxRigidBody, RigidBodyShape};

use super::inv_z;
use super::mmd_rigid_body::MmdRigidBodyData;
use crate::skeleton::BoneManager;

const ARM_SAFETY_RADIUS: f32 = 0.45;
const MAX_ARM_DEFLECTION_RAD: f32 = 1.05; // ~60°
const SOLVER_ITERATIONS: usize = 3;

#[derive(Clone, Copy)]
struct ArmChainIndices {
    upper_arm: usize,
    elbow: usize,
    hand: Option<usize>,
    palm_extension: f32,
    is_left: bool,
}

#[derive(Clone)]
struct BodyObstacle {
    bone_index: usize,
    shape: RigidBodyShape,
    size: [f32; 3],
    body_offset_matrix: Mat4,
}

pub struct ArmAvoidanceState {
    initialized: bool,
    left_arm: Option<ArmChainIndices>,
    right_arm: Option<ArmChainIndices>,
    spine_bone: Option<usize>,
    obstacles: Vec<BodyObstacle>,
    prev_upper_delta: [Quat; 2],
}

impl ArmAvoidanceState {
    pub fn new() -> Self {
        Self {
            initialized: false,
            left_arm: None,
            right_arm: None,
            spine_bone: None,
            obstacles: Vec::new(),
            prev_upper_delta: [Quat::IDENTITY, Quat::IDENTITY],
        }
    }

    pub fn reset_smoothing(&mut self) {
        self.prev_upper_delta = [Quat::IDENTITY, Quat::IDENTITY];
    }

    pub fn solve(
        &mut self,
        bone_manager: &mut BoneManager,
        pmx_rigid_bodies: &[PmxRigidBody],
        enabled: bool,
        elapsed: f32,
    ) {
        if !enabled {
            self.reset_smoothing();
            return;
        }
        if !self.initialized {
            self.initialize(bone_manager, pmx_rigid_bodies);
        }
        if self.obstacles.is_empty() {
            return;
        }

        let spine_center_x = self
            .spine_bone
            .map(|idx| bone_manager.get_global_transform(idx).w_axis.truncate().x)
            .unwrap_or(0.0);

        let dt = if elapsed.is_finite() {
            elapsed.clamp(0.001, 0.1)
        } else {
            0.016
        };
        let smooth_alpha = 1.0 - (-18.0 * dt).exp();

        if let Some(arm) = self.left_arm {
            self.solve_single_arm(bone_manager, arm, 0, spine_center_x, smooth_alpha);
        }
        if let Some(arm) = self.right_arm {
            self.solve_single_arm(bone_manager, arm, 1, spine_center_x, smooth_alpha);
        }
    }

    fn initialize(&mut self, bone_manager: &BoneManager, pmx_rigid_bodies: &[PmxRigidBody]) {
        self.initialized = true;

        self.spine_bone = find_first_bone(bone_manager, &["上半身", "腰", "下半身", "spine", "hips"]);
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
        spine_center_x: f32,
        smooth_alpha: f32,
    ) {
        let mut total_world_delta = Quat::IDENTITY;
        let shoulder_pos = bone_manager.get_global_transform(arm.upper_arm).w_axis.truncate();
        if !shoulder_pos.is_finite() {
            return;
        }

        // 先尝试上一帧的平滑外摆量作为初值（若无碰撞则会逐步归零，保证柔和无跳变）
        for _ in 0..SOLVER_ITERATIONS {
            let mut best_push = Vec3::ZERO;
            let mut best_sample = Vec3::ZERO;
            let mut max_penetration = 0.0f32;

            let elbow_pos = bone_manager.get_global_transform(arm.elbow).w_axis.truncate();
            let wrist_pos = arm
                .hand
                .map(|h| bone_manager.get_global_transform(h).w_axis.truncate())
                .unwrap_or(elbow_pos);
            if !elbow_pos.is_finite() || !wrist_pos.is_finite() {
                break;
            }

            let forearm_dir = (wrist_pos - elbow_pos).normalize_or_zero();
            let palm_pos = wrist_pos + forearm_dir * arm.palm_extension;
            let forearm_mid = elbow_pos.lerp(wrist_pos, 0.5);
            let samples = [elbow_pos, forearm_mid, wrist_pos, palm_pos];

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

                for &sample_rh in &samples {
                    let sample_lh = Vec3::new(sample_rh.x, sample_rh.y, -sample_rh.z);
                    let local_pt = rb_left_inv.transform_point3(sample_lh);
                    if let Some((signed_dist, normal_local)) =
                        signed_distance_and_normal(obstacle.shape, obstacle.size, local_pt)
                    {
                        let penetration = ARM_SAFETY_RADIUS - signed_dist;
                        if penetration > max_penetration {
                            let normal_lh = rb_left_world.transform_vector3(normal_local);
                            let mut normal_rh =
                                Vec3::new(normal_lh.x, normal_lh.y, -normal_lh.z).normalize_or_zero();
                            if normal_rh.length_squared() < 1e-6 {
                                continue;
                            }
                            // 偏向躯干外侧推开，防止手臂向肚子里反向穿入
                            let outward_sign = if arm.is_left { 1.0 } else { -1.0 };
                            if (sample_rh.x - spine_center_x) * outward_sign < 0.0
                                || normal_rh.x * outward_sign < -0.15
                            {
                                normal_rh.x = outward_sign * normal_rh.x.abs().max(0.45);
                                normal_rh = normal_rh.normalize_or_zero();
                            }
                            max_penetration = penetration;
                            best_push = normal_rh * penetration;
                            best_sample = sample_rh;
                        }
                    }
                }
            }

            if max_penetration <= 1e-3 || best_push.length_squared() < 1e-8 {
                break;
            }

            let from_dir = (best_sample - shoulder_pos).normalize_or_zero();
            let to_dir = (best_sample + best_push - shoulder_pos).normalize_or_zero();
            if from_dir.length_squared() < 1e-6 || to_dir.length_squared() < 1e-6 {
                break;
            }
            let step_world = Quat::from_rotation_arc(from_dir, to_dir);
            let candidate = clamp_quat_angle(step_world * total_world_delta, MAX_ARM_DEFLECTION_RAD);
            let incremental = candidate * total_world_delta.inverse();
            total_world_delta = candidate;

            apply_world_rotation_delta_to_bone(bone_manager, arm.upper_arm, incremental);
            bone_manager.update_single_bone_global(arm.upper_arm);
        }

        let smoothed = self.prev_upper_delta[slot].slerp(total_world_delta, smooth_alpha);
        self.prev_upper_delta[slot] = smoothed;
        // 若平滑角与最终迭代角存在差值，再补一次平滑收敛，避免静止刚体抖动
        let correction = smoothed * total_world_delta.inverse();
        if correction.angle_between(Quat::IDENTITY) > 1e-4 {
            apply_world_rotation_delta_to_bone(bone_manager, arm.upper_arm, correction);
            bone_manager.update_single_bone_global(arm.upper_arm);
        }
    }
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
    let palm_extension = hand
        .and_then(|h| {
            let e_pos = bone_manager.get_bone(elbow)?.initial_position;
            let h_pos = bone_manager.get_bone(h)?.initial_position;
            Some((h_pos - e_pos).length() * 0.35)
        })
        .unwrap_or(0.6);

    Some(ArmChainIndices {
        upper_arm,
        elbow,
        hand,
        palm_extension: palm_extension.clamp(0.2, 1.5),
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
}

fn is_torso_or_skirt_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("スカート")
        || lower.contains("skirt")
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

fn signed_distance_and_normal(
    shape: RigidBodyShape,
    size: [f32; 3],
    local_pt: Vec3,
) -> Option<(f32, Vec3)> {
    if !local_pt.is_finite() {
        return None;
    }
    match shape {
        RigidBodyShape::Sphere => {
            let r = size[0].max(1e-4);
            let len = local_pt.length();
            let normal = if len > 1e-6 {
                local_pt / len
            } else {
                Vec3::X
            };
            Some((len - r, normal))
        }
        RigidBodyShape::Capsule => {
            let r = size[0].max(1e-4);
            let hh = (size[1] * 0.5).max(0.0);
            let clamped_y = local_pt.y.clamp(-hh, hh);
            let axis_pt = Vec3::new(0.0, clamped_y, 0.0);
            let diff = local_pt - axis_pt;
            let len = diff.length();
            let normal = if len > 1e-6 {
                diff / len
            } else {
                Vec3::X
            };
            Some((len - r, normal))
        }
        RigidBodyShape::Box => {
            let ext = Vec3::new(size[0].max(1e-4), size[1].max(1e-4), size[2].max(1e-4));
            let q = local_pt.clamp(-ext, ext);
            let diff = local_pt - q;
            let outside_len = diff.length();
            if outside_len > 1e-6 {
                Some((outside_len, diff / outside_len))
            } else {
                // 在盒子内部：取距最近表面的法线推开
                let dx = ext.x - local_pt.x.abs();
                let dy = ext.y - local_pt.y.abs();
                let dz = ext.z - local_pt.z.abs();
                if dx <= dy && dx <= dz {
                    let sx = if local_pt.x >= 0.0 { 1.0 } else { -1.0 };
                    Some((-dx, Vec3::new(sx, 0.0, 0.0)))
                } else if dy <= dz {
                    let sy = if local_pt.y >= 0.0 { 1.0 } else { -1.0 };
                    Some((-dy, Vec3::new(0.0, sy, 0.0)))
                } else {
                    let sz = if local_pt.z >= 0.0 { 1.0 } else { -1.0 };
                    Some((-dz, Vec3::new(0.0, 0.0, sz)))
                }
            }
        }
    }
}

fn clamp_quat_angle(q: Quat, max_angle: f32) -> Quat {
    let normalized = if q.length_squared() > 1e-8 {
        let n = q.normalize();
        if n.w < 0.0 { -n } else { n }
    } else {
        return Quat::IDENTITY;
    };
    let (axis, angle) = normalized.to_axis_angle();
    if !angle.is_finite() || angle <= max_angle || axis.length_squared() < 1e-8 {
        normalized
    } else {
        Quat::from_axis_angle(axis.normalize(), max_angle)
    }
}

fn apply_world_rotation_delta_to_bone(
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
    let parent_rest = bone.parent_rest_rotation;
    let local_delta = parent_rest * parent_rot.inverse() * world_delta * parent_rot * parent_rest.inverse();
    let new_anim_rot = (local_delta * bone.animation_rotate).normalize();
    bone_manager.set_bone_rotation(bone_idx, new_anim_rot);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_distance_pushes_penetrating_point_out_of_capsule() {
        let res = signed_distance_and_normal(
            RigidBodyShape::Capsule,
            [1.0, 2.0, 0.0],
            Vec3::new(0.5, 0.2, 0.0),
        )
        .expect("finite point should yield distance");
        assert!(res.0 < 0.0);
        assert!((res.1 - Vec3::X).length() < 1e-4);
    }

    #[test]
    fn default_physics_config_keeps_arm_avoidance_disabled() {
        assert!(!super::super::config::PhysicsConfig::default().arm_avoidance_enabled);
    }
}
