package com.shiroha.mmdskin.mixin.neoforge;

import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.stage.client.camera.MMDCameraController;
import net.minecraft.client.Minecraft;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.projectile.ProjectileUtil;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.EntityHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Minecraft Mixin — 舞台模式下拦截暂停和游戏按键，以及第一人称拾取校正
 *
 * <p>pauseGame: 阻止 ESC/左键 打开 PauseScreen（由 MMDCameraController 统一处理 ESC）
 * handleKeybinds: 阻止舞台播放期间的绘画、使用物品等游戏操作
 * pick: 26.3 准星拾取从 {@code GameRenderer.pick} 挪到了 {@code Minecraft.pick(float)}
 *      （旧版 GameRenderer 已无 pick 方法），这里接管它来"第一人称 MMD 眼睛位置"的
 *      交互距离校正。
 */
@Mixin(Minecraft.class)
public abstract class MinecraftMixin {

    @Inject(method = "pauseGame", at = @At("HEAD"), cancellable = true)
    private void onPauseGame(boolean showPauseMenu, CallbackInfo ci) {
        if (MMDCameraController.getInstance().isActive()) {
            ci.cancel();
        }
    }

    @Inject(method = "handleKeybinds", at = @At("HEAD"), cancellable = true)
    private void onHandleKeybinds(CallbackInfo ci) {
        if (MMDCameraController.getInstance().shouldBlockInput()) {
            ci.cancel();
        }
    }

    @Inject(method = "pick", at = @At("RETURN"))
    private void mmdskin$adjustPickResult(float partialTick, CallbackInfo ci) {
        Minecraft mc = Minecraft.getInstance();
        Player player = mc.player;
        var runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (player == null || mc.level == null || runtime == null) {
            return;
        }
        var firstPersonCamera = runtime.firstPerson().camera();
        if (!firstPersonCamera.shouldValidateVanillaReach(player)) {
            return;
        }
        if (player.getActiveItem().has(DataComponents.ATTACK_RANGE)) {
            // 带自定义攻击距离的物品已由 LocalPlayer.raycastHitResult 通过 EntityMixin 对齐眼位和视线方向处理。
            return;
        }

        Vec3 cameraPos = firstPersonCamera
                .resolveInteractionEyePosition(player, partialTick, mc.gameRenderer.mainCamera())
                .orElse(mc.gameRenderer.mainCamera().position());
        Vec3 viewDir = player.getViewVector(partialTick);
        if (viewDir.lengthSqr() < 1.0E-6) {
            return;
        }

        double blockRange = player.blockInteractionRange();
        double entityRange = player.entityInteractionRange();
        HitResult blockHit = player.pick(blockRange, partialTick, false);
        HitResult finalHit = blockHit;
        mc.crosshairPickEntity = null;

        if (entityRange > 1.0E-6D) {
            Vec3 entityEnd = cameraPos.add(viewDir.scale(entityRange));
            AABB searchBox = player.getBoundingBox()
                .minmax(new AABB(cameraPos, cameraPos))
                .expandTowards(viewDir.scale(entityRange))
                .inflate(1.0D, 1.0D, 1.0D);
            double maxDistanceSqr = mmdskin$getHitDistanceSqr(cameraPos, blockHit, entityRange);
            EntityHitResult entityHit = ProjectileUtil.getEntityHitResult(
                player,
                cameraPos,
                entityEnd,
                searchBox,
                target -> !target.isSpectator() && target.isPickable(),
                maxDistanceSqr
            );
            if (entityHit != null) {
                double entityDistanceSqr = cameraPos.distanceToSqr(entityHit.getLocation());
                double blockDistanceSqr = mmdskin$getHitDistanceSqr(cameraPos, blockHit, entityRange);
                if (entityDistanceSqr <= entityRange * entityRange + 1.0E-6D && entityDistanceSqr <= blockDistanceSqr) {
                    finalHit = entityHit;
                    Entity target = entityHit.getEntity();
                    if (target instanceof LivingEntity || target instanceof ItemFrame) {
                        mc.crosshairPickEntity = target;
                    }
                }
            }
        }

        mc.hitResult = finalHit;
    }

    private static double mmdskin$getHitDistanceSqr(Vec3 cameraPos, HitResult hitResult, double fallbackRange) {
        if (hitResult == null || hitResult.getType() == HitResult.Type.MISS) {
            return fallbackRange * fallbackRange;
        }
        return cameraPos.distanceToSqr(hitResult.getLocation());
    }
}
