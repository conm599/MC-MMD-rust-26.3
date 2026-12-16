// 负责验证布娃娃世界物理交互的档位预算、水体浮力与水流冲量算式。
package com.shiroha.mmdskin.player.ragdoll;

import com.shiroha.mmdskin.config.ConfigData;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class RagdollWorldInteractionTest {

    @Test
    void tierSpecsScaleResourcesMonotonically() {
        RagdollWorldInteraction.TierSpec low = RagdollWorldInteraction.specForTier(0);
        RagdollWorldInteraction.TierSpec medium = RagdollWorldInteraction.specForTier(1);
        RagdollWorldInteraction.TierSpec high = RagdollWorldInteraction.specForTier(2);

        assertEquals(0, low.index());
        assertEquals(1, medium.index());
        assertEquals(2, high.index());

        assertTrue(low.maxTerrainBoxes() < medium.maxTerrainBoxes());
        assertTrue(medium.maxTerrainBoxes() < high.maxTerrainBoxes());
        assertTrue(low.maxEntities() < medium.maxEntities());
        assertTrue(medium.maxEntities() < high.maxEntities());
        assertEquals(1, low.waterProbeCount());
        assertEquals(5, medium.waterProbeCount());
        assertEquals(16, high.waterProbeCount());
        assertFalse(low.includeMobs());
        assertTrue(medium.includeMobs());
        assertTrue(high.includeMobs());
    }

    @Test
    void defaultsMatchSafeDisabledAndMediumTier() {
        ConfigData data = new ConfigData();
        assertFalse(data.ragdollWorldInteractionEnabled);
        assertFalse(data.ragdollBetaReloadPreserve);
        assertEquals("MEDIUM", data.ragdollWorldInteractionTier);

        assertEquals("MEDIUM", ConfigData.normalizeRagdollWorldInteractionTier("unknown"));
        assertEquals("LOW", ConfigData.normalizeRagdollWorldInteractionTier("low"));
        assertEquals("HIGH", ConfigData.normalizeRagdollWorldInteractionTier("high"));
    }

    @Test
    void computesUpwardBuoyancyAndStreamFlowWhenSubmerged() {
        float[] partPos = {
                0.0f, 0.0f, 0.2f, 0.0f,
                1.0f, 0.0f, 0.6f, 0.0f,
                10.0f, 0.2f, 0.0f, 0.0f
        };
        float[] prevPos = new float[48];
        RagdollWorldInteraction.TierSpec low = RagdollWorldInteraction.specForTier(0);
        RagdollWorldInteraction.FluidSampler riverSampler = (wx, wy, wz) ->
                new double[]{63.875, 1.0, 0.0, 0.0};

        float[] impulses = RagdollWorldInteraction.computeWaterImpulses(
                partPos, 3, prevPos, false, 100.0, 63.0, 200.0, low, riverSampler);

        assertEquals(12, impulses.length);
        // 第一个部位（0）受正 X 水流推动与向上浮力
        assertEquals(0.0f, impulses[0]);
        assertTrue(impulses[1] > 0.1f, "水流应推动尸体沿 +X 方向漂浮: " + impulses[1]);
        assertTrue(impulses[2] > 0.2f, "水中应产生向上浮力: " + impulses[2]);
    }

    @Test
    void returnsEmptyImpulsesAboveWaterSurface() {
        float[] partPos = {
                0.0f, 0.0f, 3.0f, 0.0f
        };
        float[] prevPos = new float[48];
        RagdollWorldInteraction.TierSpec high = RagdollWorldInteraction.specForTier(2);
        RagdollWorldInteraction.FluidSampler shallowWater = (wx, wy, wz) ->
                wy > 64.5 ? null : new double[]{63.875, 0.5, 0.0, 0.5};

        float[] impulses = RagdollWorldInteraction.computeWaterImpulses(
                partPos, 1, prevPos, false, 100.0, 64.0, 200.0, high, shallowWater);

        assertEquals(0, impulses.length);
    }

    @Test
    void worldScratchReusesBuffersAcrossRepeatedCalls() {
        RagdollWorldInteraction.WorldScratch scratch = new RagdollWorldInteraction.WorldScratch();
        float[] partPos = {0.0f, 0.0f, 0.2f, 0.0f};
        float[] prevPos = new float[48];
        RagdollWorldInteraction.TierSpec medium = RagdollWorldInteraction.specForTier(1);
        RagdollWorldInteraction.FluidSampler riverSampler = (wx, wy, wz) ->
                new double[]{63.875, 1.0, 0.0, 0.0};

        float[] first = RagdollWorldInteraction.computeWaterImpulses(
                partPos, 1, prevPos, false, 100.0, 63.0, 200.0, medium, riverSampler, scratch);
        float[] second = RagdollWorldInteraction.computeWaterImpulses(
                partPos, 1, prevPos, true, 100.0, 63.0, 200.0, medium, riverSampler, scratch);

        assertEquals(4, first.length);
        assertEquals(4, second.length);
    }
}
