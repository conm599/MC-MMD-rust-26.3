/* 文件职责：仅调整已同步玩家的实体眼高（保留原版碰撞箱宽高，客户端与独立服务端共用）。 */
package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.player.sync.ViewpointSyncState;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Pose;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

@Mixin(LivingEntity.class)
public abstract class LivingEntityDimensionsMixin {
    @Inject(
            method = "getDimensions(Lnet/minecraft/world/entity/Pose;)Lnet/minecraft/world/entity/EntityDimensions;",
            at = @At("RETURN"),
            cancellable = true)
    private void mmdskin$adjustSyncedEyeHeight(Pose pose, CallbackInfoReturnable<EntityDimensions> cir) {
        EntityDimensions base = cir.getReturnValue();
        EntityDimensions adjusted = ViewpointSyncState.resolveSyncedDimensions((LivingEntity) (Object) this, base);
        if (adjusted != base) {
            cir.setReturnValue(adjusted);
        }
    }
}
