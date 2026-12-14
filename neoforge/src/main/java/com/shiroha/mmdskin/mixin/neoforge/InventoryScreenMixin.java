// 文件职责：在 NeoForge 物品栏实体绘制边界内开启并刷新 MMD 局部队列。
package com.shiroha.mmdskin.mixin.neoforge;

import com.llamalad7.mixinextras.injector.wrapmethod.WrapMethod;
import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.inventory.InventoryRenderSession;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.inventory.InventoryScreen;
import net.minecraft.world.entity.LivingEntity;
import org.spongepowered.asm.mixin.Mixin;

@Mixin(InventoryScreen.class)
public abstract class InventoryScreenMixin {
    // 26.3 里物品栏实体的绘制入口由 renderEntityInInventory 改名为 extractEntityInInventoryFollowsMouse，
    // 这里用 @WrapMethod + Scope 确保即使方法内抛异常也不会泄漏 InventoryRenderSession.depth。
    @WrapMethod(method = "extractEntityInInventoryFollowsMouse")
    private static void mmdskin$wrapInventoryRender(GuiGraphicsExtractor guiGraphics,
                                                    int x1, int y1, int x2, int y2,
                                                    int scale, float yOffset,
                                                    float mouseX, float mouseY,
                                                    LivingEntity entity,
                                                    Operation<Void> original) {
        var runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (runtime == null) {
            original.call(guiGraphics, x1, y1, x2, y2, scale, yOffset, mouseX, mouseY, entity);
            return;
        }
        try (InventoryRenderSession.Scope scope = runtime.inventory().openScope()) {
            original.call(guiGraphics, x1, y1, x2, y2, scale, yOffset, mouseX, mouseY, entity);
            scope.finishScope();
        }
    }
}
