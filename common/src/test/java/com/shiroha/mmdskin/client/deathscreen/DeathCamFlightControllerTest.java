package com.shiroha.mmdskin.client.deathscreen;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

class DeathCamFlightControllerTest {

    @Test
    void inactiveReturnsNullAndResetsOnExit() {
        DeathCamFlightController controller = new DeathCamFlightController();
        assertFalse(controller.isActive());
        assertNull(controller.targetSnapshot());

        controller.enter(10.0, 70.0, -5.0, 90.0f, 15.0f);
        assertTrue(controller.isActive());
        double[] snap = controller.targetSnapshot();
        assertNotNull(snap);
        assertArrayEquals(new double[]{10.0, 70.0, -5.0, 90.0, 15.0}, snap, 1e-6);

        controller.exit();
        assertFalse(controller.isActive());
        assertNull(controller.targetSnapshot());
    }

    @Test
    void movesAlongLookAndVerticalWithLoadedChunkWallSliding() {
        DeathCamFlightController controller = new DeathCamFlightController();
        // 面朝南 (+Z), 水平视角 (yaw=0, pitch=0)，位于区块 (0,0) 靠东边界
        controller.enter(15.5, 64.0, 8.0, 0.0f, 0.0f);

        // 仅区块 (0,0) 与 (0,1) 在内存中，(1,0) 与 (1,1) 未加载
        DeathCamFlightController.ChunkLoadedPredicate onlyColumnZeroLoaded =
                (cx, cz) -> cx == 0 && (cz == 0 || cz == 1);

        long t = 1_000_000_000L;
        for (int i = 0; i < 40; i++) {
            t += 20_000_000L; // 50 FPS
            // W (+Z 向前) + D (-X? 当 yaw=0 时左是 +X，所以 A=left 向 +X 撞未加载区块 cx=1) + Space (+Y)
            controller.step(true, false, true, false, true, false, true,
                    -64.0, 320.0, onlyColumnZeroLoaded, t);
        }

        double[] snap = controller.targetSnapshot();
        assertNotNull(snap);
        // X 必须停在 cx=0 右边界以内（< 16.0），不能进入未加载的 cx=1
        assertTrue(snap[0] > 15.5 && snap[0] < 16.0, "X should slide along loaded chunk border, got " + snap[0]);
        // Z 应该平滑滑行跨过 cz=0 进入已加载的 cz=1
        assertTrue(snap[2] > 16.0, "Z should advance into loaded chunk (0,1), got " + snap[2]);
        // Y 应该上升
        assertTrue(snap[1] > 64.0, "Y should ascend with Space, got " + snap[1]);
    }

    @Test
    void negativeCoordinatesChunkBoundaryClampsCleanly() {
        DeathCamFlightController controller = new DeathCamFlightController();
        // yaw=90 面朝 -X，处于 cx=-1 区块 [-16, 0) 内
        controller.enter(-15.5, 64.0, -8.0, 90.0f, 0.0f);
        DeathCamFlightController.ChunkLoadedPredicate onlyMinusOneLoaded =
                (cx, cz) -> cx == -1 && cz == -1;

        long t = 1_000_000_000L;
        for (int i = 0; i < 25; i++) {
            t += 20_000_000L;
            controller.step(true, false, false, false, false, false, false,
                    -64.0, 320.0, onlyMinusOneLoaded, t);
        }

        double[] snap = controller.targetSnapshot();
        assertNotNull(snap);
        assertTrue(snap[0] >= -15.96 && snap[0] < 0.0, "Negative chunk clamp failed: " + snap[0]);
        assertEquals(-1, (int) Math.floor(snap[0]) >> 4);
    }

    @Test
    void scrollAdjustsSpeedAndEscapeUsesRisingEdge() {
        DeathCamFlightController controller = new DeathCamFlightController();
        controller.enter(0.0, 64.0, 0.0, 0.0f, 0.0f);

        double initialSpeed = controller.getSpeedMultiplier();
        controller.onScroll(5.0);
        assertTrue(controller.getSpeedMultiplier() > initialSpeed);
        controller.onScroll(100.0);
        assertEquals(5.0, controller.getSpeedMultiplier(), 1e-6);
        controller.onScroll(-100.0);
        assertEquals(0.2, controller.getSpeedMultiplier(), 1e-6);

        assertFalse(controller.consumeEscapePress(false));
        assertTrue(controller.consumeEscapePress(true));
        assertFalse(controller.consumeEscapePress(true));
        assertFalse(controller.consumeEscapePress(false));
        assertTrue(controller.consumeEscapePress(true));
    }

    @Test
    void clampsVerticalBoundsAndPitch() {
        DeathCamFlightController controller = new DeathCamFlightController();
        controller.enter(8.0, 340.0, 8.0, 0.0f, 0.0f);
        controller.onMouseMove(100.0, 10000.0, 0.5);
        assertEquals(89.5, controller.targetSnapshot()[4], 1e-4);

        long t = 1_000_000_000L;
        for (int i = 0; i < 60; i++) {
            t += 20_000_000L;
            controller.step(false, false, false, false, true, false, true,
                    -64.0, 320.0, (cx, cz) -> true, t);
        }
        assertTrue(controller.targetSnapshot()[1] <= 320.0 + 32.0 + 1e-6);
    }
}
