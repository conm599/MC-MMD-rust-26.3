// 负责把 NeoForge 实体渲染入口路由到 MMD 主体，并保留 EntityRenderer 基类绘制。
//
// 26.3 适配要点：
//   * LivingEntityRenderer 的入口从 render(...) 换成了 submit(...)，
//     并且不再传 packedLight（光照等级在 EntityRenderState.lightCoords 里）。
//   * 26.3 走 Vulkan、没有 OpenGL 上下文：这里不碰任何 GL11.*，
//     渲染完全交给 common 的 MmdGpuDrawDevice（走 RenderPipeline）。
package com.shiroha.mmdskin.mixin.neoforge;

import com.mojang.blaze3d.vertex.PoseStack;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.draw.EntityBaseRenderBridge;
import com.shiroha.mmdskin.client.draw.MmdRenderRouter;
import com.shiroha.mmdskin.client.frame.MmdRenderSnapshot;
import com.shiroha.mmdskin.client.frame.MmdRenderStateExtension;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.EntityRenderer;
import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.client.renderer.entity.LivingEntityRenderer;
import net.minecraft.client.renderer.entity.state.AvatarRenderState;
import net.minecraft.client.renderer.entity.state.EntityRenderState;
import net.minecraft.client.renderer.entity.state.LivingEntityRenderState;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import net.minecraft.world.entity.LivingEntity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(LivingEntityRenderer.class)
public abstract class NeoForgeEntityBaseRenderMixin
        extends EntityRenderer<LivingEntity, LivingEntityRenderState>
        implements EntityBaseRenderBridge {
    protected NeoForgeEntityBaseRenderMixin(EntityRendererProvider.Context context) {
        super(context);
    }

    // 26.3 里 LivingEntityRenderer 的入口从 render(...) 换成 submit(...)，
    // 并且不再传 packedLight（光照等级在 EntityRenderState.lightCoords 里）。
    @Inject(
            method = "submit(Lnet/minecraft/client/renderer/entity/state/LivingEntityRenderState;Lcom/mojang/blaze3d/vertex/PoseStack;Lnet/minecraft/client/renderer/SubmitNodeCollector;Lnet/minecraft/client/renderer/state/level/CameraRenderState;)V",
            at = @At("HEAD"), cancellable = true)
    private void mmdskin$routeBody(LivingEntityRenderState state, PoseStack poseStack,
                                   SubmitNodeCollector collector, CameraRenderState camera,
                                   CallbackInfo callback) {
        if (!(state instanceof MmdRenderStateExtension extension)) {
            return;
        }
        MmdRenderSnapshot snapshot = extension.mmdskin$snapshot();
        if (snapshot == null) {
            return;
        }
        // InventoryScreen.extractEntityInInventoryFollowsMouse 在 createRenderState 之后
        // 会覆写 state.bodyRot / yRot / xRot / scale，这里必须在提交前同步到快照上。
        snapshot = snapshot.withPose(snapshot.pose().withOrientation(state.bodyRot, state.yRot, state.xRot));
        boolean isInventory = snapshot.context() == MmdRenderSnapshot.Context.INVENTORY
                || MmdClientRenderRuntime.currentIfInstalled()
                        .map(runtime -> runtime.inventory().active())
                        .orElse(false);
        int packedLight = isInventory ? 0xF000F0 : state.lightCoords;
        boolean pushedInventoryScale = isInventory
                && Float.isFinite(state.scale) && state.scale > 0.0F && state.scale != 1.0F;
        if (pushedInventoryScale) {
            poseStack.pushPose();
            poseStack.scale(state.scale, state.scale, state.scale);
        }
        MmdRenderRouter.Result result;
        try {
            result = state instanceof AvatarRenderState playerState
                    ? MmdRenderRouter.routePlayer(snapshot, playerState,
                            poseStack, collector, packedLight, false)
                    : MmdRenderRouter.route(snapshot, poseStack, packedLight, false);
        } finally {
            if (pushedInventoryScale) {
                poseStack.popPose();
            }
        }
        if (result == MmdRenderRouter.Result.FALLTHROUGH) {
            return;
        }
        if (result == MmdRenderRouter.Result.SUPPRESSED) {
            // 尸体已接管：尸体整体不画（原版主体也不画），避免死亡瞬间出现两重身影。
            callback.cancel();
            return;
        }
        mmdskin$renderEntityBase(state, poseStack, collector, camera);
        callback.cancel();
    }

    @Override
    public void mmdskin$renderEntityBase(EntityRenderState state, PoseStack poseStack,
                                         SubmitNodeCollector collector, CameraRenderState camera) {
        super.submit((LivingEntityRenderState) state, poseStack, collector, camera);
    }
}
