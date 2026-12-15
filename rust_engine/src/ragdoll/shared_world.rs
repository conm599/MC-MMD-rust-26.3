//! 全局共享布娃娃世界（世界空间米制、相对锚点坐标系）。
//!
//! 当「布娃娃世界物理交互」开启时，所有活动布娃娃共处同一个 BulletWorld，
//! 实现尸体间相互碰撞堆叠、3D 方块地形（含楼梯/台阶/沟槽，自动避开水体实体碰撞）、
//! 玩家/生物身体推挤，以及由 Java 侧按档位注入的水流浮力与爆炸冲击。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use glam::{Mat4, Vec3};

use crate::physics::bullet_ffi::{
    BulletRigidBody, BulletShape, BulletWorld, RigidBodyInfo,
};

pub const GROUP_WORLD: i32 = 1;
pub const GROUP_ENTITY: i32 = 2;
pub const GROUP_RAGDOLL_CORE: i32 = 4;
pub const GROUP_RAGDOLL_MINOR: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SharedRagdollTier {
    Low = 0,
    Medium = 1,
    High = 2,
}

impl SharedRagdollTier {
    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Low,
            2 => Self::High,
            _ => Self::Medium,
        }
    }

    pub fn solver_iterations(self) -> i32 {
        match self {
            Self::Low => 4,
            Self::Medium => 8,
            Self::High => 14,
        }
    }

    pub fn fixed_fps(self) -> f32 {
        match self {
            Self::Low => 60.0,
            Self::Medium => 60.0,
            Self::High => 90.0,
        }
    }

    pub fn max_substeps(self) -> i32 {
        match self {
            Self::Low => 2,
            Self::Medium => 3,
            Self::High => 5,
        }
    }
}

/// 静态地形碰撞盒（Drop 顺序：先从 world 移除刚体，再释放 rigid_body -> shape）。
struct StaticTerrainBox {
    body: BulletRigidBody,
    #[allow(dead_code)]
    shape: BulletShape,
}

/// 运动学实体碰撞胶囊（玩家 / 生物身体推挤用）。
struct KinematicEntityCapsule {
    radius: f32,
    half_height: f32,
    body: BulletRigidBody,
    #[allow(dead_code)]
    shape: BulletShape,
}

pub struct SharedRagdollWorldInner {
    pub world: BulletWorld,
    pub enabled: bool,
    pub tier: SharedRagdollTier,
    pub min_world_y: f32,
    next_slot: u16,
    bedrock_body: Option<StaticTerrainBox>,
    terrain_bodies: HashMap<[i32; 6], StaticTerrainBox>,
    last_bedrock_y: f32,
    entity_bodies: Vec<KinematicEntityCapsule>,
    solver_applied_tier: Option<SharedRagdollTier>,
    last_terrain_payload: Vec<f32>,
    scratch_desired_keys: HashSet<[i32; 6]>,
    scratch_desired_coords: Vec<([i32; 6], [f32; 6])>,
    scratch_removed_keys: Vec<[i32; 6]>,
}

impl SharedRagdollWorldInner {
    fn new() -> Option<Self> {
        let world = BulletWorld::new(0.0, -9.81, 0.0)?;
        world.set_collision_flags(false, false, false);
        world.set_solver_params(8, 0.0, 0.2);
        Some(Self {
            world,
            enabled: false,
            tier: SharedRagdollTier::Medium,
            min_world_y: -64.0,
            next_slot: 1,
            bedrock_body: None,
            terrain_bodies: HashMap::new(),
            last_bedrock_y: f32::NAN,
            entity_bodies: Vec::new(),
            solver_applied_tier: Some(SharedRagdollTier::Medium),
            last_terrain_payload: Vec::new(),
            scratch_desired_keys: HashSet::new(),
            scratch_desired_coords: Vec::new(),
            scratch_removed_keys: Vec::new(),
        })
    }

    pub fn alloc_corpse_slot(&mut self) -> u16 {
        let slot = self.next_slot.max(1);
        self.next_slot = if self.next_slot >= u16::MAX - 1 {
            1
        } else {
            self.next_slot + 1
        };
        slot
    }

    pub fn set_config(&mut self, enabled: bool, tier: SharedRagdollTier, min_world_y: f32) {
        self.enabled = enabled;
        self.tier = tier;
        if min_world_y.is_finite() {
            self.min_world_y = min_world_y;
        }
        if self.solver_applied_tier != Some(tier) {
            self.world.set_solver_params(tier.solver_iterations(), 0.0, 0.2);
            self.solver_applied_tier = Some(tier);
        }
        if !enabled {
            self.clear_environment();
        }
    }

    pub fn clear_environment(&mut self) {
        if let Some(bedrock) = self.bedrock_body.take() {
            self.world.remove_rigid_body(&bedrock.body);
        }
        for (_, tb) in self.terrain_bodies.drain() {
            self.world.remove_rigid_body(&tb.body);
        }
        self.last_bedrock_y = f32::NAN;
        for eb in self.entity_bodies.drain(..) {
            self.world.remove_rigid_body(&eb.body);
        }
        self.last_terrain_payload.clear();
        self.scratch_desired_keys.clear();
        self.scratch_desired_coords.clear();
        self.scratch_removed_keys.clear();
    }

    #[inline]
    fn quantize_aabb(chunk: &[f32]) -> Option<[i32; 6]> {
        for &v in chunk {
            if !v.is_finite() {
                return None;
            }
        }
        Some([
            (chunk[0] * 1000.0).round() as i32,
            (chunk[1] * 1000.0).round() as i32,
            (chunk[2] * 1000.0).round() as i32,
            (chunk[3] * 1000.0).round() as i32,
            (chunk[4] * 1000.0).round() as i32,
            (chunk[5] * 1000.0).round() as i32,
        ])
    }

    /// 同步活动布娃娃周围的方块碰撞盒（相同负载 O(n) 快速跳过 + 增量 diff + 仅移除时唤醒休眠刚体）。
    pub fn sync_terrain(&mut self, aabb_flat: &[f32]) {
        let valid_len = aabb_flat.len() - (aabb_flat.len() % 6);
        let slice = &aabb_flat[..valid_len];
        let bedrock_y = self.min_world_y - 1.0;
        let mask = GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR;
        let mut bedrock_updated = false;

        // 1. 兜底基岩地板仅在高度变化时重建（缩小 AABB 面积以减轻 broadphase/CCD 负担）
        if self.bedrock_body.is_none() || (self.last_bedrock_y - bedrock_y).abs() >= 1e-3 {
            if let Some(old_bedrock) = self.bedrock_body.take() {
                self.world.remove_rigid_body(&old_bedrock.body);
            }
            self.last_bedrock_y = bedrock_y;
            if let Some(shape) = BulletShape::r#box(256.0, 2.0, 256.0) {
                let info = RigidBodyInfo {
                    mass: 0.0,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    friction: 0.78,
                    restitution: 0.0,
                    additional_damping: false,
                    is_kinematic: false,
                    disable_deactivation: false,
                    no_contact_response: false,
                    initial_transform: Mat4::from_translation(Vec3::new(0.0, bedrock_y - 2.0, 0.0)),
                };
                if let Some(body) = BulletRigidBody::new(&info, &shape) {
                    self.world.add_rigid_body(&body, GROUP_WORLD, mask);
                    self.bedrock_body = Some(StaticTerrainBox { body, shape });
                    bedrock_updated = true;
                }
            }
        }

        if !bedrock_updated && slice == self.last_terrain_payload.as_slice() {
            return;
        }
        self.last_terrain_payload.clear();
        self.last_terrain_payload.extend_from_slice(slice);

        // 2. 复用缓存收集新方盒集合并做增量移除/插入（未变化方块不动，避免清空 Bullet 接触缓存）
        self.scratch_desired_keys.clear();
        self.scratch_desired_coords.clear();
        self.scratch_removed_keys.clear();
        let box_count = slice.len() / 6;
        if self.scratch_desired_coords.capacity() < box_count {
            self.scratch_desired_coords
                .reserve(box_count - self.scratch_desired_coords.len());
        }
        for chunk in slice.chunks_exact(6) {
            let Some(key) = Self::quantize_aabb(chunk) else {
                continue;
            };
            if self.scratch_desired_keys.insert(key) {
                self.scratch_desired_coords.push((
                    key,
                    [chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5]],
                ));
            }
        }

        for key in self.terrain_bodies.keys() {
            if !self.scratch_desired_keys.contains(key) {
                self.scratch_removed_keys.push(*key);
            }
        }
        let removed_any = !self.scratch_removed_keys.is_empty();
        if removed_any {
            for key in self.scratch_removed_keys.drain(..) {
                if let Some(tb) = self.terrain_bodies.remove(&key) {
                    self.world.remove_rigid_body(&tb.body);
                }
            }
        }

        for idx in 0..self.scratch_desired_coords.len() {
            let (key, c) = self.scratch_desired_coords[idx];
            if self.terrain_bodies.contains_key(&key) {
                continue;
            }
            let hx = ((c[3] - c[0]) * 0.5).max(0.01);
            let hy = ((c[4] - c[1]) * 0.5).max(0.01);
            let hz = ((c[5] - c[2]) * 0.5).max(0.01);
            let cx = (c[0] + c[3]) * 0.5;
            let cy = (c[1] + c[4]) * 0.5;
            let cz = -((c[2] + c[5]) * 0.5);

            let Some(shape) = BulletShape::r#box(hx, hy, hz) else {
                continue;
            };
            let info = RigidBodyInfo {
                mass: 0.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                friction: 0.78,
                restitution: 0.02,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: false,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(cx, cy, cz)),
            };
            if let Some(body) = BulletRigidBody::new(&info, &shape) {
                self.world.add_rigid_body(&body, GROUP_WORLD, mask);
                self.terrain_bodies.insert(key, StaticTerrainBox { body, shape });
            }
        }

        // 仅在有地面支撑方块被挖掉或基岩变化时唤醒动态刚体，不强制触发全图 broadphase 重建
        if removed_any || bedrock_updated {
            self.world.activate_dynamic_bodies();
        }
    }

    /// 同步附近活体实体的运动学胶囊（每实体 8 float: [cx, cy, cz, radius, halfHeight, vx, vy, vz]）。
    pub fn sync_entities(&mut self, entities_flat: &[f32]) {
        let count = entities_flat.len() / 8;
        let mask = GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR;

        let mut same_shapes = self.entity_bodies.len() == count;
        if same_shapes {
            for (i, eb) in self.entity_bodies.iter().enumerate() {
                let r = entities_flat[i * 8 + 3].clamp(0.15, 2.5);
                let hh = entities_flat[i * 8 + 4].clamp(0.15, 2.5);
                if (eb.radius - r).abs() > 0.04 || (eb.half_height - hh).abs() > 0.04 {
                    same_shapes = false;
                    break;
                }
            }
        }

        if !same_shapes {
            for eb in self.entity_bodies.drain(..) {
                self.world.remove_rigid_body(&eb.body);
            }
            for i in 0..count {
                let base = i * 8;
                let (cx, cy, cz) = (entities_flat[base], entities_flat[base + 1], -entities_flat[base + 2]);
                let r = entities_flat[base + 3].clamp(0.15, 2.5);
                let hh = entities_flat[base + 4].clamp(0.15, 2.5);
                let (vx, vy, vz) = (
                    entities_flat[base + 5],
                    entities_flat[base + 6],
                    -entities_flat[base + 7],
                );
                if !cx.is_finite() || !cy.is_finite() || !cz.is_finite() {
                    continue;
                }
                let Some(shape) = BulletShape::capsule(r, (hh * 2.0).max(0.05)) else {
                    continue;
                };
                let info = RigidBodyInfo {
                    mass: 0.0,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    friction: 0.45,
                    restitution: 0.12,
                    additional_damping: false,
                    is_kinematic: true,
                    disable_deactivation: true,
                    no_contact_response: false,
                    initial_transform: Mat4::from_translation(Vec3::new(cx, cy, cz)),
                };
                if let Some(body) = BulletRigidBody::new(&info, &shape) {
                    if vx.is_finite() && vy.is_finite() && vz.is_finite() {
                        body.set_linear_velocity(vx, vy, vz);
                    }
                    self.world.add_rigid_body(&body, GROUP_ENTITY, mask);
                    self.entity_bodies.push(KinematicEntityCapsule {
                        radius: r,
                        half_height: hh,
                        body,
                        shape,
                    });
                }
            }
            return;
        }

        for (i, eb) in self.entity_bodies.iter().enumerate() {
            let base = i * 8;
            let (cx, cy, cz) = (entities_flat[base], entities_flat[base + 1], -entities_flat[base + 2]);
            let (vx, vy, vz) = (
                entities_flat[base + 5],
                entities_flat[base + 6],
                -entities_flat[base + 7],
            );
            if cx.is_finite() && cy.is_finite() && cz.is_finite() {
                eb.body.set_transform(Mat4::from_translation(Vec3::new(cx, cy, cz)));
            }
            if vx.is_finite() && vy.is_finite() && vz.is_finite() {
                eb.body.set_linear_velocity(vx, vy, vz);
            }
        }
    }

    pub fn step(&self, delta_time: f32) {
        if !self.enabled {
            return;
        }
        let dt = if delta_time.is_finite() {
            delta_time.clamp(0.001, 0.1)
        } else {
            0.016
        };
        let fixed_dt = 1.0 / self.tier.fixed_fps();
        self.world.step(dt, self.tier.max_substeps(), fixed_dt);
    }
}

impl Drop for SharedRagdollWorldInner {
    fn drop(&mut self) {
        self.clear_environment();
    }
}

pub struct SharedRagdollWorld;

static SHARED_WORLD: OnceLock<Option<Arc<Mutex<SharedRagdollWorldInner>>>> = OnceLock::new();

impl SharedRagdollWorld {
    pub fn global() -> Option<Arc<Mutex<SharedRagdollWorldInner>>> {
        SHARED_WORLD
            .get_or_init(|| SharedRagdollWorldInner::new().map(|w| Arc::new(Mutex::new(w))))
            .as_ref()
            .map(Arc::clone)
    }

    pub fn set_config(enabled: bool, tier: i32, min_world_y: f32) {
        if let Some(arc) = Self::global() {
            if let Ok(mut guard) = arc.lock() {
                guard.set_config(enabled, SharedRagdollTier::from_i32(tier), min_world_y);
            }
        }
    }

    pub fn sync_terrain(aabb_flat: &[f32]) {
        if let Some(arc) = Self::global() {
            if let Ok(mut guard) = arc.lock() {
                if guard.enabled {
                    guard.sync_terrain(aabb_flat);
                }
            }
        }
    }

    pub fn sync_entities(entities_flat: &[f32]) {
        if let Some(arc) = Self::global() {
            if let Ok(mut guard) = arc.lock() {
                if guard.enabled {
                    guard.sync_entities(entities_flat);
                }
            }
        }
    }

    pub fn step(delta_time: f32) {
        if let Some(arc) = Self::global() {
            if let Ok(guard) = arc.lock() {
                guard.step(delta_time);
            }
        }
    }

    pub fn clear() {
        if let Some(arc) = Self::global() {
            if let Ok(mut guard) = arc.lock() {
                guard.clear_environment();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::bullet_ffi::{BW_TAG_RAGDOLL_LEG, BW_TAG_RAGDOLL_SHARED};

    #[test]
    fn shared_world_stacks_different_corpses_and_supports_terrain_boxes() {
        let mut inner = SharedRagdollWorldInner::new().expect("SharedRagdollWorldInner");
        inner.set_config(true, SharedRagdollTier::Medium, -64.0);
        // 放置一个 4x1x4 的实心地面方块（顶面 y = 0.0）
        inner.sync_terrain(&[-2.0, -1.0, -2.0, 2.0, 0.0, 2.0]);

        let shape_a = BulletShape::capsule(0.25, 0.6).unwrap();
        let body_a = BulletRigidBody::new(
            &RigidBodyInfo {
                mass: 10.0,
                linear_damping: 0.1,
                angular_damping: 0.3,
                friction: 0.7,
                restitution: 0.02,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: false,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(0.0, 0.8, 0.0)),
            },
            &shape_a,
        )
        .unwrap();
        body_a.set_user_index(BW_TAG_RAGDOLL_SHARED | 1);
        inner.world.add_rigid_body(
            &body_a,
            GROUP_RAGDOLL_CORE,
            GROUP_WORLD | GROUP_ENTITY | GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR,
        );

        let shape_b = BulletShape::capsule(0.25, 0.6).unwrap();
        let body_b = BulletRigidBody::new(
            &RigidBodyInfo {
                mass: 10.0,
                linear_damping: 0.1,
                angular_damping: 0.3,
                friction: 0.7,
                restitution: 0.02,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: false,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(0.0, 2.2, 0.0)),
            },
            &shape_b,
        )
        .unwrap();
        body_b.set_user_index(BW_TAG_RAGDOLL_SHARED | 2);
        inner.world.add_rigid_body(
            &body_b,
            GROUP_RAGDOLL_CORE,
            GROUP_WORLD | GROUP_ENTITY | GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR,
        );

        for _ in 0..120 {
            inner.step(1.0 / 60.0);
        }

        let ya = body_a.get_position().y;
        let yb = body_b.get_position().y;
        assert!(ya > 0.35 && ya < 1.2, "尸体 A 应稳稳落在地面方块上: ya={ya}");
        assert!(yb > ya + 0.35, "尸体 B 应堆叠在尸体 A 上方而非穿过重合: ya={ya}, yb={yb}");

        // 同 slot 非腿部刚体互不自撞
        let shape_self = BulletShape::capsule(0.25, 0.5).unwrap();
        let body_self = BulletRigidBody::new(
            &RigidBodyInfo {
                mass: 5.0,
                linear_damping: 0.1,
                angular_damping: 0.3,
                friction: 0.7,
                restitution: 0.0,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: false,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(0.0, ya + 0.1, 0.0)),
            },
            &shape_self,
        )
        .unwrap();
        body_self.set_user_index(BW_TAG_RAGDOLL_SHARED | BW_TAG_RAGDOLL_LEG | 1);
        inner.world.add_rigid_body(
            &body_self,
            GROUP_RAGDOLL_CORE,
            GROUP_WORLD | GROUP_ENTITY | GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR,
        );

        inner.world.remove_rigid_body(&body_self);
        inner.world.remove_rigid_body(&body_b);
        inner.world.remove_rigid_body(&body_a);
    }

    #[test]
    fn incremental_terrain_sync_and_ccd_prevent_tunneling() {
        let mut inner = SharedRagdollWorldInner::new().expect("SharedRagdollWorldInner");
        inner.set_config(true, SharedRagdollTier::Medium, -64.0);
        // 仅 1 格厚的薄草方块平台（y ∈ [-1, 0]）
        inner.sync_terrain(&[-3.0, -1.0, -3.0, 3.0, 0.0, 3.0]);

        let shape = BulletShape::capsule(0.04, 0.12).unwrap();
        let body = BulletRigidBody::new(
            &RigidBodyInfo {
                mass: 1.5,
                linear_damping: 0.1,
                angular_damping: 0.3,
                friction: 0.7,
                restitution: 0.02,
                additional_damping: false,
                is_kinematic: false,
                disable_deactivation: false,
                no_contact_response: false,
                initial_transform: Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)),
            },
            &shape,
        )
        .unwrap();
        body.set_user_index(BW_TAG_RAGDOLL_SHARED | 1);
        body.set_ccd(0.015, 0.032);
        body.set_linear_velocity(0.0, -18.0, 0.0);
        inner.world.add_rigid_body(
            &body,
            GROUP_RAGDOLL_CORE,
            GROUP_WORLD | GROUP_ENTITY | GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR,
        );

        for tick in 0..40 {
            if tick % 5 == 0 {
                // 增量增减边缘块，同时保留中心支撑块
                inner.sync_terrain(&[
                    -3.0, -1.0, -3.0, 3.0, 0.0, 3.0,
                    (tick as f32), -1.0, 3.0, (tick as f32) + 1.0, 0.0, 4.0,
                ]);
            }
            inner.step(1.0 / 60.0);
        }

        let y = body.get_position().y;
        assert!(y > -0.1, "开启 CCD + 增量地形同步后薄胶囊不应高速隧穿 1 格地面: y={y}");
        inner.world.remove_rigid_body(&body);
    }

    #[test]
    fn identical_terrain_sync_fast_skips_without_changing_state() {
        let mut inner = SharedRagdollWorldInner::new().expect("SharedRagdollWorldInner");
        inner.set_config(true, SharedRagdollTier::Medium, -64.0);
        let payload = [-2.0, -1.0, -2.0, 2.0, 0.0, 2.0];
        inner.sync_terrain(&payload);
        assert_eq!(inner.terrain_bodies.len(), 1);
        assert_eq!(inner.last_terrain_payload, payload);

        inner.scratch_desired_keys.clear();
        inner.sync_terrain(&payload);
        assert!(
            inner.scratch_desired_keys.is_empty(),
            "相同地形负载应走快速返回跳过 diff 计算"
        );
        assert_eq!(inner.terrain_bodies.len(), 1);
    }
}
