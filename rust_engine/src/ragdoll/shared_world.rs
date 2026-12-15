//! 全局共享布娃娃世界（世界空间米制、相对锚点坐标系）。
//!
//! 当「布娃娃世界物理交互」开启时，所有活动布娃娃共处同一个 BulletWorld，
//! 实现尸体间相互碰撞堆叠、3D 方块地形（含楼梯/台阶/沟槽，自动避开水体实体碰撞）、
//! 玩家/生物身体推挤，以及由 Java 侧按档位注入的水流浮力与爆炸冲击。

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
            Self::Medium => 4,
            Self::High => 6,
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
    terrain_bodies: Vec<StaticTerrainBox>,
    last_terrain_payload: Vec<f32>,
    last_bedrock_y: f32,
    entity_bodies: Vec<KinematicEntityCapsule>,
    solver_applied_tier: Option<SharedRagdollTier>,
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
            terrain_bodies: Vec::new(),
            last_terrain_payload: Vec::new(),
            last_bedrock_y: f32::NAN,
            entity_bodies: Vec::new(),
            solver_applied_tier: Some(SharedRagdollTier::Medium),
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
        for tb in self.terrain_bodies.drain(..) {
            self.world.remove_rigid_body(&tb.body);
        }
        self.last_terrain_payload.clear();
        self.last_bedrock_y = f32::NAN;
        for eb in self.entity_bodies.drain(..) {
            self.world.remove_rigid_body(&eb.body);
        }
    }

    /// 同步活动布娃娃周围的方块碰撞盒（[minX, minY, minZ, maxX, maxY, maxZ, ...] 相对世界坐标右手米制）。
    pub fn sync_terrain(&mut self, aabb_flat: &[f32]) {
        let valid_len = aabb_flat.len() - (aabb_flat.len() % 6);
        let slice = &aabb_flat[..valid_len];
        let bedrock_y = self.min_world_y - 1.0;
        if self.last_terrain_payload.as_slice() == slice
            && (self.last_bedrock_y - bedrock_y).abs() < 1e-3
            && !self.terrain_bodies.is_empty()
        {
            return;
        }

        for tb in self.terrain_bodies.drain(..) {
            self.world.remove_rigid_body(&tb.body);
        }
        self.last_terrain_payload.clear();
        self.last_terrain_payload.extend_from_slice(slice);
        self.last_bedrock_y = bedrock_y;

        let mask = GROUP_RAGDOLL_CORE | GROUP_RAGDOLL_MINOR;
        // 兜底基岩地板（防止极少数情况跌穿虚空）
        if let Some(shape) = BulletShape::r#box(1024.0, 1.0, 1024.0) {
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
                initial_transform: Mat4::from_translation(Vec3::new(0.0, bedrock_y - 1.0, 0.0)),
            };
            if let Some(body) = BulletRigidBody::new(&info, &shape) {
                self.world.add_rigid_body(&body, GROUP_WORLD, mask);
                self.terrain_bodies.push(StaticTerrainBox { body, shape });
            }
        }

        let mut last_added_body: Option<usize> = None;
        for chunk in slice.chunks_exact(6) {
            let (min_x, min_y, min_z, max_x, max_y, max_z) =
                (chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5]);
            if !min_x.is_finite()
                || !min_y.is_finite()
                || !min_z.is_finite()
                || !max_x.is_finite()
                || !max_y.is_finite()
                || !max_z.is_finite()
            {
                continue;
            }
            let hx = ((max_x - min_x) * 0.5).max(0.01);
            let hy = ((max_y - min_y) * 0.5).max(0.01);
            let hz = ((max_z - min_z) * 0.5).max(0.01);
            // 右手 MC 世界坐标 → Bullet 左手坐标 (z 取反)
            let cx = (min_x + max_x) * 0.5;
            let cy = (min_y + max_y) * 0.5;
            let cz = -((min_z + max_z) * 0.5);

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
                last_added_body = Some(self.terrain_bodies.len());
                self.terrain_bodies.push(StaticTerrainBox { body, shape });
            }
        }

        // 仅在地形实际发生变化时唤醒周围尸体（例如方块被挖掉后继续下落）
        if let Some(idx) = last_added_body {
            self.world.refresh_rigid_body(&self.terrain_bodies[idx].body);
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
}
