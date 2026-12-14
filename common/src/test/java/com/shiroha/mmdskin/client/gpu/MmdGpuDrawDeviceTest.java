// 负责验证纹理 Alpha 与材质透明管线的分类不会引入深度闪烁。
package com.shiroha.mmdskin.client.gpu;

import com.shiroha.mmdskin.bridge.render.NativeDrawCommand;
import com.shiroha.mmdskin.client.draw.PipelineVariant;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class MmdGpuDrawDeviceTest {
    @Test
    void shouldKeepOpaqueMaterialInDepthWritingPipeline() {
        NativeDrawCommand opaque = command(NativeDrawCommand.FLAG_VISIBLE);

        assertFalse(MmdGpuDrawDevice.requiresTransparentPipeline(false, opaque));
    }

    @Test
    void shouldUseTransparentPipelineOnlyForExplicitVisibilityOrMaterialAlpha() {
        NativeDrawCommand transparent = command(
                NativeDrawCommand.FLAG_VISIBLE | NativeDrawCommand.FLAG_TRANSPARENT);

        assertTrue(MmdGpuDrawDevice.requiresTransparentPipeline(false, transparent));
        assertTrue(MmdGpuDrawDevice.requiresTransparentPipeline(true, command(NativeDrawCommand.FLAG_VISIBLE)));
    }

    @Test
    void shouldRespectMaterialDoubleSidedFlagForSingleAndDoubleSidedMaterials() {
        NativeDrawCommand singleSided = command(NativeDrawCommand.FLAG_VISIBLE);
        NativeDrawCommand doubleSided = command(
                NativeDrawCommand.FLAG_VISIBLE | NativeDrawCommand.FLAG_DOUBLE_SIDED);

        assertEquals(PipelineVariant.TOON,
                MmdGpuDrawDevice.selectMainPipeline(PipelineVariant.TOON, singleSided, false));
        assertEquals(PipelineVariant.TOON_DOUBLE_SIDED,
                MmdGpuDrawDevice.selectMainPipeline(PipelineVariant.TOON, doubleSided, false));
        assertEquals(PipelineVariant.OPAQUE,
                MmdGpuDrawDevice.selectMainPipeline(PipelineVariant.OPAQUE, singleSided, false));
        assertEquals(PipelineVariant.OPAQUE_DOUBLE_SIDED,
                MmdGpuDrawDevice.selectMainPipeline(PipelineVariant.OPAQUE, doubleSided, false));
    }

    private static NativeDrawCommand command(int flags) {
        return new NativeDrawCommand(0, 0, 3, 1.0F, 0, flags,
                0.0F, 0.0F, 0.0F, 0xFFFFFFFF);
    }
}
