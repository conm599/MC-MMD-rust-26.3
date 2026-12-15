// 负责依据第一人称会话快照计算相机、交互眼位与视线方向。
package com.shiroha.mmdskin.client.firstperson;

import com.shiroha.mmdskin.config.ConfigManager;
import net.minecraft.client.Camera;
import net.minecraft.client.CameraType;
import net.minecraft.client.Minecraft;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.phys.Vec3;
import org.joml.Quaternionf;
import org.joml.Quaternionfc;
import org.joml.Vector3f;

import java.util.Objects;
import java.util.Optional;

public final class FirstPersonCamera {
    private final FirstPersonSession session;

    public FirstPersonCamera(FirstPersonSession session) {
        this.session = Objects.requireNonNull(session, "session");
    }

    public Optional<CameraPose> resolve(Entity entity, float partialTick, boolean detached) {
        if (detached || !isLocalCameraEntity(entity) || !session.eyeCameraActive()) {
            return Optional.empty();
        }
        if (session.vrEyePassActive()) {
            Vec3 position = resolveVrEyePosition(entity, partialTick);
            return Optional.of(new CameraPose(position, entity.getViewYRot(partialTick),
                    entity.getViewXRot(partialTick), false));
        }
        boolean headFollow = ConfigManager.isFirstPersonHeadFollowEnabled() && session.headRotationValid();
        if (!headFollow && !session.eyeBoneValid()) {
            return Optional.empty();
        }
        float yaw = entity.getViewYRot(partialTick);
        float pitch = entity.getViewXRot(partialTick);
        float forwardOffset = ConfigManager.getFirstPersonCameraForwardOffset();
        float verticalOffset = ConfigManager.getFirstPersonCameraVerticalOffset();
        if (headFollow) {
            Quaternionf orientation = composeAliveHeadOrientation(yaw, pitch, session.headLocalRotation());
            float bodyYaw = entity instanceof LivingEntity living
                    ? Mth.rotLerp(partialTick, living.yBodyRotO, living.yBodyRot)
                    : Mth.rotLerp(partialTick, entity.yRotO, entity.getYRot());
            Vec3 eye = rotateEyeOffset(interpolatedOrigin(entity, partialTick), bodyYaw,
                    session.headCameraEyeOffset(true));
            Vec3 position = applyViewOffsets(eye, orientation, forwardOffset, verticalOffset);
            float[] angles = extractYawPitchDegrees(orientation, yaw, pitch);
            return Optional.of(new CameraPose(position, angles[0], angles[1], true, orientation));
        }
        Vec3 eye = rotatedEyePosition(entity, partialTick);
        Vec3 position = applyViewOffsets(eye, yaw, pitch, forwardOffset, verticalOffset);
        return Optional.of(new CameraPose(position, yaw, pitch, true));
    }

    public Optional<Vec3> resolveInteractionEyePosition(Entity entity, float partialTick, Camera camera) {
        if (!isLocalCameraEntity(entity) || !session.eyeCameraActive()) {
            return Optional.empty();
        }
        if (!session.vrEyePassActive() && !session.eyeBoneValid()) {
            return Optional.empty();
        }
        Minecraft minecraft = Minecraft.getInstance();
        if (minecraft.options.getCameraType() == CameraType.FIRST_PERSON) {
            if (!session.vrEyePassActive()) {
                return resolve(entity, partialTick, false).map(CameraPose::position);
            }
            if (camera != null && camera.isInitialized() && camera.entity() == entity) {
                return Optional.of(camera.position());
            }
        }
        if (session.vrEyePassActive()) {
            return Optional.of(resolveVrEyePosition(entity, partialTick));
        }
        return Optional.of(rotatedEyePosition(entity, partialTick));
    }

    public Optional<Vec3> resolveViewVector(Entity entity, Camera camera) {
        Minecraft minecraft = Minecraft.getInstance();
        if (!isLocalCameraEntity(entity) || !session.eyeCameraActive()
                || minecraft.options.getCameraType() != CameraType.FIRST_PERSON
                || camera == null || !camera.isInitialized() || camera.entity() != entity) {
            return Optional.empty();
        }
        return Optional.of(viewVector(camera.yRot(), camera.xRot()));
    }

    public Optional<Vec3> resolveViewVector(Entity entity, float partialTick, Camera camera) {
        Minecraft minecraft = Minecraft.getInstance();
        if (!isLocalCameraEntity(entity) || !session.eyeCameraActive()
                || minecraft.options.getCameraType() != CameraType.FIRST_PERSON) {
            return Optional.empty();
        }
        if (!session.vrEyePassActive() && session.eyeBoneValid()) {
            return Optional.of(viewVector(entity.getViewYRot(partialTick), entity.getViewXRot(partialTick)));
        }
        return resolveViewVector(entity, camera);
    }

    public boolean shouldValidateVanillaReach(LivingEntity entity) {
        Minecraft minecraft = Minecraft.getInstance();
        return session.desktopActive()
                && session.eyeBoneValid()
                && minecraft.player != null
                && minecraft.player.getUUID().equals(entity.getUUID())
                && minecraft.options.getCameraType() == CameraType.FIRST_PERSON;
    }

    public Vec3 vanillaEyePosition(LivingEntity entity, float partialTick) {
        Vec3 origin = interpolatedOrigin(entity, partialTick);
        return origin.add(0.0D, entity.getEyeHeight(), 0.0D);
    }

    public Vec3 rotatedEyePosition(Entity entity, float partialTick) {
        Vec3 origin = interpolatedOrigin(entity, partialTick);
        float bodyYaw = entity instanceof LivingEntity living
                ? Mth.rotLerp(partialTick, living.yBodyRotO, living.yBodyRot)
                : Mth.rotLerp(partialTick, entity.yRotO, entity.getYRot());
        return rotateEyeOffset(origin, bodyYaw, session.scaledEyeBoneOffset());
    }

    private Vec3 resolveVrEyePosition(Entity entity, float partialTick) {
        if (!(entity instanceof Player player)) {
            return rotatedEyePosition(entity, partialTick);
        }
        Vec3 head = session.vrRuntime().getWorldRenderHeadPosition(player);
        if (head != null) {
            return head;
        }
        Vec3 origin = session.renderOrigin(player, partialTick)
                .add(session.localVrModelRootOffset(player));
        return rotateEyeOffset(origin, session.bodyYawDegrees(player, partialTick),
                session.scaledEyeBoneOffset());
    }

    private static boolean isLocalCameraEntity(Entity entity) {
        Minecraft minecraft = Minecraft.getInstance();
        return entity != null && minecraft.player != null
                && minecraft.player.getUUID().equals(entity.getUUID());
    }

    static Vec3 interpolatedOrigin(Entity entity, float partialTick) {
        return new Vec3(
                Mth.lerp(partialTick, entity.xo, entity.getX()),
                Mth.lerp(partialTick, entity.yo, entity.getY()),
                Mth.lerp(partialTick, entity.zo, entity.getZ()));
    }

    public static Vec3 rotateEyeOffset(Vec3 origin, float bodyYawDegrees, Vec3 offset) {
        double radians = Math.toRadians(bodyYawDegrees);
        double sin = Math.sin(radians);
        double cos = Math.cos(radians);
        double x = offset.x * cos - offset.z * sin;
        double z = offset.x * sin + offset.z * cos;
        return origin.add(x, offset.y, z);
    }

    /**
     * 存活第一人称头部跟随：在玩家鼠标视角的旋转基础上叠加模型头部骨骼的局部动画/动作旋转。
     * 模型空间 +Z 前向、+X 向左、+Y 向上；相机空间 -Z 前向、+X 向右、+Y 向上，
     * 经 rotateY(pi) 共轭映射后局部旋转为 (-qx, qy, -qz, qw)。
     */
    public static Quaternionf composeAliveHeadOrientation(float viewYawDegrees, float viewPitchDegrees,
                                                          Quaternionfc headLocalRotation) {
        Quaternionf base = new Quaternionf().rotationYXZ(
                (float) Math.PI - (float) Math.toRadians(viewYawDegrees),
                -(float) Math.toRadians(viewPitchDegrees),
                0.0F);
        Quaternionf headInCam = new Quaternionf(
                -headLocalRotation.x(),
                headLocalRotation.y(),
                -headLocalRotation.z(),
                headLocalRotation.w()).normalize();
        return base.mul(headInCam).normalize();
    }

    /**
     * 世界绝对头部跟随（如死亡布娃娃）：直接按模型根偏航与头骨局部旋转重建相机世界朝向四元数。
     */
    public static Quaternionf composeWorldHeadOrientation(float modelYawDegrees, Quaternionfc headLocalRotation) {
        return new Quaternionf()
                .rotateY((float) Math.toRadians(-modelYawDegrees))
                .mul(headLocalRotation)
                .rotateY((float) Math.PI)
                .normalize();
    }

    public static Vec3 applyViewOffsets(Vec3 eye, Quaternionfc worldOrientation,
                                        double forward, double vertical) {
        Vector3f fwd = new Vector3f(0.0F, 0.0F, -1.0F).rotate(worldOrientation);
        Vector3f up = new Vector3f(0.0F, 1.0F, 0.0F).rotate(worldOrientation);
        return eye.add(
                fwd.x * forward + up.x * vertical,
                fwd.y * forward + up.y * vertical,
                fwd.z * forward + up.z * vertical);
    }

    public static float[] extractYawPitchDegrees(Quaternionfc worldOrientation,
                                                 float fallbackYaw, float fallbackPitch) {
        Vector3f fwd = new Vector3f(0.0F, 0.0F, -1.0F).rotate(worldOrientation);
        float clampedY = Math.clamp(-fwd.y, -1.0F, 1.0F);
        float pitch = (float) Math.toDegrees(Math.asin(clampedY));
        float yaw = (Math.abs(fwd.x) + Math.abs(fwd.z) > 1.0E-4F)
                ? (float) Math.toDegrees(Math.atan2(-fwd.x, fwd.z))
                : fallbackYaw;
        return new float[]{yaw, Float.isFinite(pitch) ? pitch : fallbackPitch};
    }

    public static float rollDegrees(Quaternionfc worldOrientation) {
        Vector3f right = new Vector3f(1.0F, 0.0F, 0.0F).rotate(worldOrientation);
        float clamped = Math.clamp(Math.abs(right.y), 0.0F, 1.0F);
        return (float) Math.toDegrees(Math.asin(clamped));
    }

    static Vec3 applyViewOffsets(Vec3 eye, float yawDegrees, float pitchDegrees,
                                 double forward, double vertical) {
        double pitch = Math.toRadians(pitchDegrees);
        double yaw = Math.toRadians(yawDegrees);
        double rotatedY = vertical * Math.cos(pitch) - forward * Math.sin(pitch);
        double horizontal = vertical * Math.sin(pitch) + forward * Math.cos(pitch);
        return eye.add(-Math.sin(yaw) * horizontal, rotatedY, Math.cos(yaw) * horizontal);
    }

    static Vec3 viewVector(float yawDegrees, float pitchDegrees) {
        double pitch = Math.toRadians(pitchDegrees);
        double yaw = Math.toRadians(-yawDegrees);
        double cosPitch = Math.cos(pitch);
        return new Vec3(Math.sin(yaw) * cosPitch, -Math.sin(pitch), Math.cos(yaw) * cosPitch);
    }

    public record CameraPose(Vec3 position, float yaw, float pitch, boolean applyRotation, Quaternionf orientation) {
        public CameraPose(Vec3 position, float yaw, float pitch, boolean applyRotation) {
            this(position, yaw, pitch, applyRotation, null);
        }

        public CameraPose {
            position = Objects.requireNonNull(position, "position");
            orientation = orientation == null ? null : new Quaternionf(orientation);
        }
    }
}
