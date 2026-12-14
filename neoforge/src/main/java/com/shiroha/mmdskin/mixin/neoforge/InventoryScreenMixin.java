// 文件职责：在 NeoForge 物品栏实体绘制边界内开启并刷新 MMD 局部队列。
package com.shiroha.mmdskin.mixin.neoforge;

import com.llamalad7.mixinextras.injector.wrapmethod.WrapMethod;
import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.inventory.InventoryRenderSession;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.social.EntityPortraitWidget;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;

@Mixin(EntityPortraitWidget.class)
public abstract class InventoryScreenMixin {
    // 26.4 里物品栏实体的提取入口从 InventoryScreen 移到了 EntityPortraitWidget，
    // 签名去掉了 mouseX/mouseY（已内置于 GuiGraphicsExtractor）且 scale 变为 float、实体参数放宽为 Entity。
    @WrapMethod(
            method = "extractEntityInInventoryFollowsMouse(Lnet/minecraft/client/gui/GuiGraphicsExtractor;IIIIFFLnet/minecraft/world/entity/Entity;)V")
    private static void mmdskin$wrapInventoryRender(GuiGraphicsExtractor guiGraphics,
                                                    int x1, int y1, int x2, int y2,
                                                    float scale, float yOffset,
                                                    Entity entity,
                                                    Operation<Void> original) {
        var runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (runtime == null) {
            original.call(guiGraphics, x1, y1, x2, y2, scale, yOffset, entity);
            return;
        }
        try (InventoryRenderSession.Scope scope = runtime.inventory().openScope()) {
            original.call(guiGraphics, x1, y1, x2, y2, scale, yOffset, entity);
            scope.finishScope();
        }
    }
}
