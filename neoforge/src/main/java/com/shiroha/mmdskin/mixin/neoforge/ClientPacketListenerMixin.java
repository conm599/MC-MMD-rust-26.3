// 负责将客户端爆炸事件转交给布娃娃世界物理交互管理器。
package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.network.protocol.game.ClientboundExplodePacket;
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
}
