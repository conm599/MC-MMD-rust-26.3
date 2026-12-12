// 文件职责：在 GUI 实体预览（背包里的玩家模型）的提交点维护 MMD 背包队列作用域。
package com.shiroha.mmdskin.mixin.fabric;

import com.llamalad7.mixinextras.injector.wrapmethod.WrapMethod;
import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import com.mojang.blaze3d.vertex.PoseStack;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.inventory.InventoryRenderSession;
import net.minecraft.client.gui.render.pip.GuiEntityRenderer;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.state.gui.pip.GuiEntityRenderState;
import org.spongepowered.asm.mixin.Mixin;

/**
 * 26.x 的背包预览走的是 Picture-in-Picture：实体渲染状态在
 * {@code InventoryScreen.extractEntityInInventoryFollowsMouse} 里提取，
 * 但**真正的绘制**发生在 GUI 阶段的 {@code GuiEntityRenderer.renderToTexture}。
 *
 * <p>26.2 在 {@code PictureInPictureRenderer.prepare} 期间已设置
 * {@code RenderSystem.outputColorTextureOverride} / {@code outputDepthTextureOverride}，
 * 用 {@code @WrapMethod} + {@link InventoryRenderSession.Scope} 保证异常安全并在返回时刷新到 PiP 目标。
 */
@Mixin(GuiEntityRenderer.class)
public abstract class GuiEntityRendererMixin {

    @WrapMethod(
            method = "renderToTexture(Lnet/minecraft/client/renderer/state/gui/pip/GuiEntityRenderState;Lcom/mojang/blaze3d/vertex/PoseStack;Lnet/minecraft/client/renderer/SubmitNodeCollector;)V")
    private void mmdskin$wrapGuiEntityRender(GuiEntityRenderState state, PoseStack poseStack,
                                             SubmitNodeCollector collector, Operation<Void> original) {
        var runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (runtime == null) {
            original.call(state, poseStack, collector);
            return;
        }
        try (InventoryRenderSession.Scope scope = runtime.inventory().openScope()) {
            original.call(state, poseStack, collector);
            scope.finishScope();
        }
    }
}
