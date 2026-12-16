// 负责将客户端爆炸、死亡与立即重生事件转交给布娃娃管理器。
package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.network.protocol.game.ClientboundExplodePacket;
import net.minecraft.network.protocol.game.ClientboundPlayerCombatKillPacket;
import net.minecraft.network.protocol.game.ClientboundRespawnPacket;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.phys.Vec3;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(ClientPacketListener.class)
public abstract class ClientPacketListenerMixin {
    @Inject(method = "handleExplosion", at = @At("TAIL"))
    private void mmdskin$onExplosion(ClientboundExplodePacket packet, CallbackInfo ci) {
        if (packet == null) {
            return;
        }
        Vec3 center = packet.center();
        RagdollManager.getInstance().onWorldExplosion(center.x, center.y, center.z, packet.radius());
    }

    @Inject(method = "handlePlayerCombatKill", at = @At("HEAD"))
    private void mmdskin$onCombatKill(ClientboundPlayerCombatKillPacket packet, CallbackInfo ci) {
        Minecraft minecraft = Minecraft.getInstance();
        if (packet == null || !minecraft.isSameThread()) {
            return;
        }
        if (!ConfigManager.isRagdollEnabled() || !ConfigManager.isRagdollForceCreateOnDeath()) {
            return;
        }
        LivingEntity target = null;
        if (minecraft.level != null) {
            Entity entity = minecraft.level.getEntity(packet.playerId());
            if (entity instanceof LivingEntity living) {
                target = living;
            }
        }
        if (target == null && minecraft.player != null && minecraft.player.getId() == packet.playerId()) {
            target = minecraft.player;
        }
        if (target != null) {
            RagdollManager.getInstance().tryEnterRagdollFromDeathEvent(target);
        }
    }

    @Inject(method = "handleRespawn", at = @At("HEAD"))
    private void mmdskin$beforeRespawn(ClientboundRespawnPacket packet, CallbackInfo ci) {
        Minecraft minecraft = Minecraft.getInstance();
        if (!minecraft.isSameThread() || minecraft.player == null) {
            return;
        }
        if (ConfigManager.isRagdollEnabled()
                && ConfigManager.isRagdollForceCreateOnDeath()
                && minecraft.player.isDeadOrDying()) {
            RagdollManager.getInstance().tryEnterRagdollFromDeathEvent(minecraft.player);
        }
    }

    @Inject(method = "handleRespawn", at = @At("TAIL"))
    private void mmdskin$afterRespawn(ClientboundRespawnPacket packet, CallbackInfo ci) {
        Minecraft minecraft = Minecraft.getInstance();
        if (!minecraft.isSameThread() || minecraft.player == null) {
            return;
        }
        RagdollManager.getInstance().onLocalPlayerRespawn(minecraft.player);
    }
}
