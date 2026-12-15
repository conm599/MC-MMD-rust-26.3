package com.shiroha.mmdskin.mixin.fabric;

import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.ScreenEffectRenderer;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * 灵魂出窍与第一人称布娃娃头部跟随时消除方块窒息黑屏遮挡（26.2 适配）。
 */
@Mixin(ScreenEffectRenderer.class)
public abstract class ScreenEffectRendererMixin {

    @Inject(method = "submit", at = @At("HEAD"), cancellable = true)
    private void mmd$onSubmit(boolean isFirstPerson, boolean isSpectator, float partialTick,
                              SubmitNodeCollector collector, boolean isInWater, CallbackInfo ci) {
        if (RagdollManager.getInstance().isDeathCamObserve()) {
            ci.cancel();
        }
    }

    @Inject(method = "getViewBlockingState", at = @At("HEAD"), cancellable = true)
    private static void mmd$onGetViewBlockingState(Player player, CallbackInfoReturnable<BlockState> cir) {
        if (RagdollManager.getInstance().isDeathCamObserve()) {
            cir.setReturnValue(null);
            return;
        }
        Minecraft mc = Minecraft.getInstance();
        if (player != null && player == mc.player && player.isDeadOrDying()
                && ConfigManager.isFirstPersonModelEnabled()
                && ConfigManager.isFirstPersonHeadFollowEnabled()) {
            cir.setReturnValue(null);
        }
    }
}
