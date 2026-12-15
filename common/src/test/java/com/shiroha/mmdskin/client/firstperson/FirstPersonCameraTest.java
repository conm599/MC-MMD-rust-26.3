// 负责验证第一人称相机的纯坐标变换与视线计算。
package com.shiroha.mmdskin.client.firstperson;

import net.minecraft.world.phys.Vec3;
import org.joml.Quaternionf;
import org.joml.Vector3f;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

class FirstPersonCameraTest {
    @Test
    void rotatesModelEyeOffsetAroundBodyYaw() {
        Vec3 actual = FirstPersonCamera.rotateEyeOffset(
                new Vec3(10.0D, 20.0D, 30.0D),
                90.0F,
                new Vec3(0.09D, 0.18D, 0.27D));

        assertVector(new Vec3(9.73D, 20.18D, 30.09D), actual);
    }

    @Test
    void appliesForwardAndVerticalOffsetsInViewSpace() {
        Vec3 actual = FirstPersonCamera.applyViewOffsets(
                new Vec3(1.0D, 2.0D, 3.0D),
                90.0F,
                0.0F,
                0.5D,
                0.25D);

        assertVector(new Vec3(0.5D, 2.25D, 3.0D), actual);
    }

    @Test
    void derivesViewVectorFromCameraRotation() {
        Vec3 actual = FirstPersonCamera.viewVector(90.0F, 0.0F);

        assertVector(new Vec3(-1.0D, 0.0D, 0.0D), actual);
    }

    @Test
    void worldHeadOrientationTracksModelYawAndTiltsWithHeadRoll() {
        // 面朝西 (+90°) 且头部向右倾斜 30°（模型空间 +Z 轴顺时针旋转 +30°）
        Quaternionf headLocal = new Quaternionf().rotationZ((float) Math.toRadians(30.0));
        Quaternionf worldCam = FirstPersonCamera.composeWorldHeadOrientation(90.0F, headLocal);

        Vector3f forward = new Vector3f(0.0F, 0.0F, -1.0F).rotate(worldCam);
        Vector3f right = new Vector3f(1.0F, 0.0F, 0.0F).rotate(worldCam);
        assertEquals(-1.0F, forward.x, 1.0E-4F);
        assertEquals(0.0F, forward.y, 1.0E-4F);
        assertEquals(0.0F, forward.z, 1.0E-4F);
        // 向右滚时相机右向量 y 分量向下（< 0），滚角约 30°
        assertTrue(right.y < -0.45F, "Right roll should tilt camera right axis down, got y=" + right.y);
        assertEquals(30.0F, FirstPersonCamera.rollDegrees(worldCam), 0.1F);
    }

    @Test
    void aliveHeadOrientationPreservesAimAndAppliesOffsetAlongHeadAxes() {
        Quaternionf nodDown = new Quaternionf().rotationX((float) Math.toRadians(45.0));
        Quaternionf camRot = FirstPersonCamera.composeAliveHeadOrientation(0.0F, 0.0F, nodDown);

        Vector3f forward = new Vector3f(0.0F, 0.0F, -1.0F).rotate(camRot);
        assertTrue(forward.y < -0.6F && forward.z > 0.6F,
                "Nodding head down when facing south should look down & south, got " + forward);

        Vec3 offsetPos = FirstPersonCamera.applyViewOffsets(Vec3.ZERO, camRot, 1.0D, 0.0D);
        assertEquals(forward.x, offsetPos.x, 1.0E-4);
        assertEquals(forward.y, offsetPos.y, 1.0E-4);
        assertEquals(forward.z, offsetPos.z, 1.0E-4);
    }

    private static void assertVector(Vec3 expected, Vec3 actual) {
        assertEquals(expected.x, actual.x, 1.0E-6D);
        assertEquals(expected.y, actual.y, 1.0E-6D);
        assertEquals(expected.z, actual.z, 1.0E-6D);
    }
}
