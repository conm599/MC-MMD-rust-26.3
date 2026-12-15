package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.ScreenEffectRenderer;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import net.minecraft.client.renderer.state.level.PlayerRenderState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * 灵魂出窍与第一人称布娃娃头部跟随时消除方块窒息黑屏遮挡。
 */
@Mixin(ScreenEffectRenderer.class)
public abstract class ScreenEffectRendererMixin {

    @Inject(method = "submit", at = @At("HEAD"), cancellable = true)
    private void mmd$onSubmit(float partialTick, SubmitNodeCollector collector,
                              PlayerRenderState playerState, CameraRenderState cameraState,
                              boolean isInWater, CallbackInfo ci) {
        RagdollManager ragdoll = RagdollManager.getInstance();
        if (ragdoll.isDeathCamObserve()) {
            ci.cancel();
            return;
        }
        Minecraft mc = Minecraft.getInstance();
        if (playerState != null && mc.player != null && mc.player.isDeadOrDying()
                && ConfigManager.isFirstPersonModelEnabled()
                && ConfigManager.isFirstPersonHeadFollowEnabled()) {
            playerState.blockOverlay = null;
        }
    }
}
