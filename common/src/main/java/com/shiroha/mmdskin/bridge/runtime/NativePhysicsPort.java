// 文件职责：定义全局物理参数写入的 native 边界。
package com.shiroha.mmdskin.bridge.runtime;

public interface NativePhysicsPort {
    void configure(boolean enabled, float gravityY, float physicsFps, int maxSubstepCount,
                   float inertiaStrength, float maxLinearVelocity, float maxAngularVelocity,
                   boolean jointsEnabled, boolean kinematicFilter, boolean debugLog);

    default void setArmAvoidanceEnabled(boolean enabled) {
    }

    default void setArmAvoidanceDistance(float distance) {
    }

    default void setClothLegCollisionEnabled(boolean enabled) {
    }

    default void setIdleStabilizeEnabled(boolean enabled) {
    }

    default void setGlobalCollisionEnabled(boolean enabled) {
    }

    default void setSoftSolverEnabled(boolean enabled) {
    }

    default void setSpringBaselineOffset(float offset) {
    }
}
