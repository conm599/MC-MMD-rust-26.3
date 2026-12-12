/* 文件职责：验证视点高度、手臂骨骼链臂长倍率及同步载荷编解码与防作弊钳制逻辑。 */
package com.shiroha.mmdskin.player.sync;

import com.shiroha.mmdskin.bridge.runtime.NativeModelQueryPort;
import com.shiroha.mmdskin.client.model.ModelBounds;
import net.minecraft.world.entity.EntityDimensions;
import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.FloatBuffer;
import java.util.List;
import java.util.UUID;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

class PlayerViewpointSyncServiceTest {
    @Test
    void computesEffectiveViewpointHeightWithVerticalOffsetAndClamps() {
        assertEquals(1.75F, PlayerViewpointSyncService.computeEffectiveViewpointHeight(1.50F, 0.25F), 1.0E-4F);
        assertEquals(1.25F, PlayerViewpointSyncService.computeEffectiveViewpointHeight(1.50F, -0.25F), 1.0E-4F);
        assertEquals(PlayerViewpointSyncService.MIN_VIEWPOINT_HEIGHT,
                PlayerViewpointSyncService.computeEffectiveViewpointHeight(0.60F, -0.50F), 1.0E-4F);
        assertEquals(PlayerViewpointSyncService.MAX_VIEWPOINT_HEIGHT,
                PlayerViewpointSyncService.computeEffectiveViewpointHeight(3.20F, 0.50F), 1.0E-4F);
        assertEquals(PlayerViewpointSyncService.VANILLA_EYE_HEIGHT,
                PlayerViewpointSyncService.computeEffectiveViewpointHeight(Float.NaN, Float.NaN), 1.0E-4F);
    }

    @Test
    void computesReachMultiplierFromArmBoneChainAndFallsBackToBoundsHeight() {
        List<String> bones = List.of("センター", "左腕", "左ひじ", "左手首");
        float[] positions = new float[] {
                0.0F, 0.0F, 0.0F,
                2.0F, 12.0F, 0.0F,
                2.0F, 9.0F, 0.0F,
                2.0F, 5.0F, 0.0F
        };
        float armUnits = PlayerViewpointSyncService.computeArmChainLengthModelUnits(bones, positions);
        assertEquals(7.0F, armUnits, 1.0E-4F);

        // 7.0 * 0.09 * 1.0 = 0.63m -> 0.63 / 0.625 = 1.008
        float multiplier = PlayerViewpointSyncService.computeModelHeightArmReachMultiplier(null, 1.0F, armUnits);
        assertEquals(0.63F / 0.625F, multiplier, 1.0E-4F);

        // 无骨骼时回退到模型世界身高 / 1.80m（例如 30.0 * 0.09 = 2.70m -> 1.5x）
        ModelBounds tallBounds = new ModelBounds(-5.0F, 0.0F, -5.0F, 5.0F, 30.0F, 5.0F);
        assertEquals(1.5F, PlayerViewpointSyncService.computeModelHeightArmReachMultiplier(tallBounds, 1.0F, Float.NaN), 1.0E-4F);

        // 超出区间时安全钳制在 [0.5, 2.0]
        assertEquals(2.0F, PlayerViewpointSyncService.computeModelHeightArmReachMultiplier(tallBounds, 3.0F, Float.NaN), 1.0E-4F);
        assertEquals(0.5F, PlayerViewpointSyncService.computeModelHeightArmReachMultiplier(tallBounds, 0.1F, Float.NaN), 1.0E-4F);
    }

    @Test
    void readsArmChainFromNativeModelQueryPort() {
        NativeModelQueryPort port = new NativeModelQueryPort() {
            @Override public int getMaterialCount(long modelHandle) { return 0; }
            @Override public int getBoneCount(long modelHandle) { return 3; }
            @Override public long getVertexCount(long modelHandle) { return 0; }
            @Override public long getIndexCount(long modelHandle) { return 0; }
            @Override public String getBoneNames(long modelHandle) { return "[\"左腕\",\"左ひじ\",\"左手首\"]"; }
            @Override public int copyBonePositionsToBuffer(long modelHandle, ByteBuffer targetBuffer) {
                FloatBuffer floats = targetBuffer.asFloatBuffer();
                floats.put(new float[] {
                        0.0F, 10.0F, 0.0F,
                        0.0F, 7.0F, 0.0F,
                        0.0F, 3.0F, 0.0F
                });
                return 3;
            }
            @Override public int copyRealtimeUvsToBuffer(long modelHandle, ByteBuffer targetBuffer) { return 0; }
            @Override public int getMorphCount(long modelHandle) { return 0; }
            @Override public String getMorphName(long modelHandle, int morphIndex) { return ""; }
            @Override public String getMaterialName(long modelHandle, int materialIndex) { return ""; }
            @Override public boolean isMaterialVisible(long modelHandle, int materialIndex) { return false; }
        };

        assertEquals(7.0F, PlayerViewpointSyncService.readArmChainUnits(42L, port), 1.0E-4F);
    }

    @Test
    void encodesParsesAndSanitizesSyncPayloads() {
        String encoded = PlayerViewpointSyncService.encodeSyncPayload(1.485F, 1.125F);
        ViewpointSyncState.SyncSpec parsed = PlayerViewpointSyncService.parseSyncPayload(encoded);
        assertNotNull(parsed);
        assertFalse(parsed.reset());
        assertEquals(1.485F, parsed.viewpointHeight(), 1.0E-3F);
        assertEquals(1.125F, parsed.reachMultiplier(), 1.0E-3F);

        ViewpointSyncState.SyncSpec reset = PlayerViewpointSyncService.parseSyncPayload("reset");
        assertNotNull(reset);
        assertTrue(reset.reset());

        // 服务端防作弊钳制：恶意超高/超远值会被钳制到安全上限
        ViewpointSyncState.SyncSpec clamped = PlayerViewpointSyncService.parseSyncPayload("99.0|50.0");
        assertNotNull(clamped);
        assertEquals(PlayerViewpointSyncService.MAX_VIEWPOINT_HEIGHT, clamped.viewpointHeight(), 1.0E-4F);
        assertEquals(PlayerViewpointSyncService.MAX_REACH_MULTIPLIER, clamped.reachMultiplier(), 1.0E-4F);

        assertNull(PlayerViewpointSyncService.parseSyncPayload("NaN|1.0"));
        assertNull(PlayerViewpointSyncService.parseSyncPayload("1.6|Infinity"));
        assertNull(PlayerViewpointSyncService.parseSyncPayload("malformed"));
        assertNull(PlayerViewpointSyncService.parseSyncPayload(""));
    }

    @Test
    void adjustsOnlyEyeHeightPreservingVanillaHitboxAndClearingOnReset() {
        UUID playerId = UUID.randomUUID();
        EntityDimensions standing = EntityDimensions.scalable(0.6F, 1.8F).withEyeHeight(1.62F);
        EntityDimensions crouching = EntityDimensions.scalable(0.6F, 1.5F).withEyeHeight(1.27F);

        try {
            ModelBounds tallBounds = new ModelBounds(-5.0F, 0.0F, -5.0F, 5.0F, 30.0F, 5.0F);
            // 30.0 * 0.09 * 1.0 = 2.70m 身高 -> 站立眼高 = 2.70 * (1.62 / 1.80) = 2.43m
            float staticEye = ViewpointSyncState.computeStaticStandingEyeHeight(tallBounds, 1.0F);
            assertEquals(2.43F, staticEye, 1.0E-4F);

            ViewpointSyncState.setServerViewpointHeight(playerId, staticEye);
            EntityDimensions syncedStanding = ViewpointSyncState.resolveSyncedDimensions(playerId, false, standing);
            assertEquals(0.6F, syncedStanding.width(), 1.0E-4F);
            assertEquals(1.8F, syncedStanding.height(), 1.0E-4F);
            assertEquals(2.43F, syncedStanding.eyeHeight(), 1.0E-4F);

            EntityDimensions syncedCrouching = ViewpointSyncState.resolveSyncedDimensions(playerId, false, crouching);
            assertEquals(0.6F, syncedCrouching.width(), 1.0E-4F);
            assertEquals(1.5F, syncedCrouching.height(), 1.0E-4F);
            assertEquals(1.27F * (2.43F / 1.62F), syncedCrouching.eyeHeight(), 1.0E-4F);

            // 客户端状态与服务端状态隔离
            assertEquals(standing, ViewpointSyncState.resolveSyncedDimensions(playerId, true, standing));

            PlayerViewpointSyncService.onServerAck(playerId, "2.4300|1.0000");
            EntityDimensions clientSynced = ViewpointSyncState.resolveSyncedDimensions(playerId, true, standing);
            assertEquals(2.43F, clientSynced.eyeHeight(), 1.0E-4F);

            PlayerViewpointSyncService.onServerAck(playerId, "reset");
            assertEquals(standing, ViewpointSyncState.resolveSyncedDimensions(playerId, true, standing));

            ViewpointSyncState.clearServerViewpointHeight(playerId);
            assertEquals(standing, ViewpointSyncState.resolveSyncedDimensions(playerId, false, standing));
        } finally {
            ViewpointSyncState.clearServerViewpointHeight(playerId);
            PlayerViewpointSyncService.onDisconnect();
        }
    }
}
