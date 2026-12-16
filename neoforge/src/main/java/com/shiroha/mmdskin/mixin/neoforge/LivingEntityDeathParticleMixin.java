package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityEvent;
import net.minecraft.world.entity.LivingEntity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** 有 MMD 尸体时取消原版死亡白烟，并在开启“死亡一定创建尸体”时于死亡事件瞬间登记布娃娃。 */
@Mixin(LivingEntity.class)
public abstract class LivingEntityDeathParticleMixin {

    @Inject(method = "handleEntityEvent", at = @At("HEAD"))
    private void mmd$onDeathEvent(byte id, CallbackInfo ci) {
        if (id != EntityEvent.DEATH) {
            return;
        }
        LivingEntity living = (LivingEntity) (Object) this;
        if (living.level().isClientSide()
                && ConfigManager.isRagdollEnabled()
                && ConfigManager.isRagdollForceCreateOnDeath()) {
            RagdollManager.getInstance().tryEnterRagdollFromDeathEvent(living);
        }
    }

    @Inject(method = "makePoofParticles", at = @At("HEAD"), cancellable = true)
    private void mmd$onDeathPoof(CallbackInfo ci) {
        if (RagdollManager.getInstance().shouldHideDeathPoof((Entity) (Object) this)) {
            ci.cancel();
        }
    }
}
