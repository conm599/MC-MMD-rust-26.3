//! MMD 物理配置

use once_cell::sync::Lazy;
use std::sync::RwLock;

/// 物理配置
#[derive(Debug, Clone)]
pub struct PhysicsConfig {
    /// 是否启用物理模拟
    pub enabled: bool,
    /// 重力 Y 分量（负数向下），默认 -98.0（MMD 标准）
    pub gravity_y: f32,
    /// 物理 FPS（Bullet3 固定时间步），默认 60.0
    pub physics_fps: f32,
    /// 每帧最大子步数，默认 5
    pub max_substep_count: i32,
    /// 惯性效果强度（0.0=无惯性, 1.0=正常）
    pub inertia_strength: f32,
    /// 最大线速度（防止物理爆炸），默认 20.0
    pub max_linear_velocity: f32,
    /// 最大角速度（防止物理爆炸），默认 20.0
    pub max_angular_velocity: f32,
    /// 是否启用关节
    pub joints_enabled: bool,
    /// 运动学-动态碰撞过滤（解决头发穿透胸部抖动）
    pub kinematic_filter: bool,
    /// 调试日志
    pub debug_log: bool,
    /// 手臂自动避让（默认关闭：防止手臂/手掌穿入躯干或裙摆刚体）
    pub arm_avoidance_enabled: bool,
    /// 手臂避让距离偏移（用户微调手与躯干/裙摆的额外间距，单位：模型空间比例）
    pub arm_avoidance_distance: f32,
    /// 衣物/裙摆防腿穿模（默认关闭：物理步进后由腿部胶囊抵开穿入腿部的动态裙摆刚体）
    pub cloth_leg_collision_enabled: bool,
    /// 静止物理防抖稳定（默认开启：静止或低微动画时抑制残余震荡并在完全静止后休眠省电）
    pub idle_stabilize_enabled: bool,
    /// 身体组件全局防穿模（默认开启：用躯干/骨盆/胸/头/手臂胶囊抵开穿入身体的衣物、裙摆与长发）
    pub global_collision_enabled: bool,
    /// 柔顺消抖求解器模式（默认关闭=标准兼容求解器；开启=24次迭代+柔和CFM/ERP抑制静止微抖但奔跑裙摆更易软塌）
    pub soft_solver_enabled: bool,
    /// 弹簧蓬松度基准偏移（以 60 帧为 0 点，范围 -45..=60；负值偏垂，正值更蓬松）
    pub spring_baseline_offset: f32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            gravity_y: -98.0,
            physics_fps: 60.0,
            max_substep_count: 5,
            inertia_strength: 0.5,
            max_linear_velocity: 20.0,
            max_angular_velocity: 20.0,
            joints_enabled: true,
            kinematic_filter: true,
            debug_log: false,
            arm_avoidance_enabled: false,
            arm_avoidance_distance: 0.12,
            cloth_leg_collision_enabled: false,
            idle_stabilize_enabled: true,
            global_collision_enabled: true,
            soft_solver_enabled: false,
            spring_baseline_offset: 0.0,
        }
    }
}

static PHYSICS_CONFIG: Lazy<RwLock<PhysicsConfig>> =
    Lazy::new(|| RwLock::new(PhysicsConfig::default()));

pub fn get_config() -> PhysicsConfig {
    PHYSICS_CONFIG
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_config(config: PhysicsConfig) {
    *PHYSICS_CONFIG.write().unwrap_or_else(|e| e.into_inner()) = config;
}

pub fn reset_config() {
    *PHYSICS_CONFIG.write().unwrap_or_else(|e| e.into_inner()) = PhysicsConfig::default();
}
