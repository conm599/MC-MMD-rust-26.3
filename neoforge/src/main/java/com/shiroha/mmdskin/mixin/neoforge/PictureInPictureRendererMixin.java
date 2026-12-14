// 文件职责：在 MC 26.3 PictureInPictureRenderer.prepare 期间绑定 PiP 离屏 color/depth 视图并刷新 MMD 背包队列。
package com.shiroha.mmdskin.mixin.neoforge;

import com.llamalad7.mixinextras.injector.wrapmethod.WrapMethod;
import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import com.mojang.renderpearl.api.textures.GpuTextureView;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.gpu.MmdGpuDrawDevice;
import com.shiroha.mmdskin.client.inventory.InventoryRenderSession;
import net.minecraft.client.gui.render.pip.GuiEntityRenderer;
import net.minecraft.client.gui.render.pip.PictureInPictureRenderer;
import net.minecraft.client.renderer.feature.FeatureRenderDispatcher;
import net.minecraft.client.renderer.state.gui.GuiRenderState;
import net.minecraft.client.renderer.state.gui.pip.PictureInPictureRenderState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * 26.3 的 {@code PictureInPictureRenderer.prepare} 在 {@code renderToTexture} 返回之后，
 * 才用 {@code this.textureView} 与 {@code this.depthTextureView} 创建并提交 "Picture in picture" RenderPass。
 * 因此外层会话必须在 {@code prepare} 边界开启，并在原版 PiP RenderPass 关闭后、
 * {@code modelViewStack.popMatrix()} 之前把 MMD 背包队列绘制到 PiP 离屏目标上。
 */
@Mixin(PictureInPictureRenderer.class)
public abstract class PictureInPictureRendererMixin {
    @Shadow
    private GpuTextureView textureView;

    @Shadow
    private GpuTextureView depthTextureView;

    @Unique
    private InventoryRenderSession.Scope mmdskin$activeScope;

    @WrapMethod(method = "prepare")
    private void mmdskin$wrapPrepare(PictureInPictureRenderState renderState,
                                     GuiRenderState guiRenderState,
                                     FeatureRenderDispatcher featureRenderDispatcher,
                                     int guiScale,
                                     Operation<Void> original) {
        if (!((Object) this instanceof GuiEntityRenderer)) {
            original.call(renderState, guiRenderState, featureRenderDispatcher, guiScale);
            return;
        }
        var runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (runtime == null) {
            original.call(renderState, guiRenderState, featureRenderDispatcher, guiScale);
            return;
        }
        InventoryRenderSession.Scope previous = mmdskin$activeScope;
        try (InventoryRenderSession.Scope scope = runtime.inventory().openScope()) {
            mmdskin$activeScope = scope;
            original.call(renderState, guiRenderState, featureRenderDispatcher, guiScale);
            scope.finishScope();
        } finally {
            mmdskin$activeScope = previous;
        }
    }

    @Inject(
            method = "prepare",
            at = @At(
                    value = "INVOKE",
                    target = "Lorg/joml/Matrix4fStack;popMatrix()Lorg/joml/Matrix4fStack;"))
    private void mmdskin$flushEntityToPipTargets(PictureInPictureRenderState renderState,
                                                 GuiRenderState guiRenderState,
                                                 FeatureRenderDispatcher featureRenderDispatcher,
                                                 int guiScale,
                                                 CallbackInfo ci) {
        InventoryRenderSession.Scope scope = mmdskin$activeScope;
        if (scope == null || !((Object) this instanceof GuiEntityRenderer)) {
            return;
        }
        MmdGpuDrawDevice.pushTargetOverride(this.textureView, this.depthTextureView);
        try {
            scope.finishScope();
        } finally {
            MmdGpuDrawDevice.popTargetOverride();
        }
    }
}
