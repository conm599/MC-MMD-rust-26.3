// 文件职责：在 MC 26.4 构建实体渲染器映射表时合并旧版 3d-skin 目录覆盖，避免修改已注册的 BuiltInClientRegistries。
package com.shiroha.mmdskin.mixin.fabric;

import com.shiroha.mmdskin.client.entity.LegacyEntityMmdRenderer;
import java.util.Map;
import net.minecraft.client.renderer.entity.EntityRenderer;
import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.client.renderer.entity.EntityRenderers;
import net.minecraft.world.entity.EntityType;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

@Mixin(EntityRenderers.class)
public abstract class EntityRenderersMixin {
    @Inject(method = "createEntityRenderers", at = @At("RETURN"), cancellable = true)
    private static void mmdskin$applyLegacyOverrides(
            EntityRendererProvider.Context context,
            CallbackInfoReturnable<Map<EntityType<?>, EntityRenderer<?, ?>>> cir) {
        cir.setReturnValue(LegacyEntityMmdRenderer.mergeOverrides(context, cir.getReturnValue()));
    }
}
