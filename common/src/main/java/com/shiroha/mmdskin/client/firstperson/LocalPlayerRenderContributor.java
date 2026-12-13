// 负责在实体阶段结束时提取本地玩家状态并贡献一次第一人称模型绘制。
package com.shiroha.mmdskin.client.firstperson;

import com.mojang.blaze3d.vertex.PoseStack;
import com.shiroha.mmdskin.client.draw.FrameRenderQueue;
import com.shiroha.mmdskin.client.draw.MmdDrawRequest;
import com.shiroha.mmdskin.client.draw.MmdHeldItemRenderer;
import com.shiroha.mmdskin.client.draw.PipelineVariant;
import com.shiroha.mmdskin.client.animation.MmdAnimationIntent;
import com.shiroha.mmdskin.client.frame.MmdFrameUpdater;
import com.shiroha.mmdskin.client.frame.MmdRenderSnapshot;
import com.shiroha.mmdskin.client.frame.MmdSnapshotFactory;
import com.shiroha.mmdskin.client.frame.ModelTransform;
import com.shiroha.mmdskin.client.gpu.MmdRenderPipelines;
import com.shiroha.mmdskin.client.model.MmdModelInstance;
import com.shiroha.mmdskin.client.model.ModelLease;
import com.shiroha.mmdskin.client.model.ModelRepository;
import com.shiroha.mmdskin.compat.iris.IrisCompatibility;
import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.config.ModelConfigManager;
import com.shiroha.mmdskin.player.ragdoll.RagdollManager;
import com.shiroha.mmdskin.player.runtime.MmdSkinRendererPlayerHelper;
import net.minecraft.client.Camera;
import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.EntityRenderer;
import net.minecraft.client.renderer.entity.state.EntityRenderState;
import net.minecraft.client.renderer.entity.state.LivingEntityRenderState;
import net.minecraft.client.renderer.entity.state.AvatarRenderState;
import org.joml.Matrix4f;

import java.util.Objects;

public final class LocalPlayerRenderContributor {
    private final ModelRepository models;
    private final MmdFrameUpdater frameUpdater;
    private final FrameRenderQueue frameQueue;
    private final FirstPersonSession session;

    public LocalPlayerRenderContributor(ModelRepository models, MmdFrameUpdater frameUpdater,
                                        FrameRenderQueue frameQueue, FirstPersonSession session) {
        this.models = Objects.requireNonNull(models, "models");
        this.frameUpdater = Objects.requireNonNull(frameUpdater, "frameUpdater");
        this.frameQueue = Objects.requireNonNull(frameQueue, "frameQueue");
        this.session = Objects.requireNonNull(session, "session");
    }

    /**
     * 在 Camera.update 之前预先推进本帧模型并采样眼位骨骼，消除第一人称相机的 1 帧滞后。
     */
    public void syncEyeAnchorBeforeCamera(Minecraft minecraft, float partialTick,
                                          float deltaTicks, long nextFrameId,
                                          boolean compatibilityConflict) {
        if (minecraft == null) {
            return;
        }
        float deltaSeconds = (Float.isFinite(deltaTicks) && deltaTicks >= 0.0F)
                ? Math.clamp(deltaTicks / 20.0F, 0.0F, 0.25F)
                : 0.0F;
        PreparedFrame preparedFrame = prepareAndUpdateModel(
                minecraft, partialTick, nextFrameId, deltaSeconds, compatibilityConflict);
        if (preparedFrame != null) {
            preparedFrame.lease().close();
        }
    }

    public boolean contribute(Minecraft minecraft, Camera camera, float partialTick,
                              long frameId, float deltaSeconds, boolean compatibilityConflict,
                              PoseStack worldPose, SubmitNodeCollector buffers) {
        PreparedFrame preparedFrame = prepareAndUpdateModel(
                minecraft, partialTick, frameId, deltaSeconds, compatibilityConflict);
        if (preparedFrame == null) {
            return false;
        }

        ModelLease lease = preparedFrame.lease();
        MmdModelInstance model = preparedFrame.model();
        LivingEntityRenderState state = preparedFrame.state();
        MmdRenderSnapshot animationSnapshot = preparedFrame.animationSnapshot();
        boolean queued = false;
        try {
            double x = state.x - camera.position().x;
            double y = state.y - camera.position().y;
            double z = state.z - camera.position().z;
            int packedLight = minecraft.getEntityRenderDispatcher().getPackedLightCoords(minecraft.player, partialTick);
            Matrix4f matrix = new Matrix4f()
                    .translation((float) x, (float) y, (float) z)
                    .rotateY((float) Math.toRadians(-state.bodyRot));
            MmdRenderSnapshot snapshot = animationSnapshot.withRenderTransform(
                    ModelTransform.from(matrix), packedLight);
            boolean transparent = snapshot.visibility() == MmdRenderSnapshot.Visibility.TRANSLUCENT;
            frameQueue.enqueue(new MmdDrawRequest(
                    model,
                    snapshot,
                    choosePipeline(snapshot),
                    transparent), lease);
            queued = true;

            if (state instanceof AvatarRenderState playerState && worldPose != null && buffers != null) {
                worldPose.pushPose();
                try {
                    worldPose.translate(x, y, z);
                    MmdHeldItemRenderer.render(playerState, model, worldPose, buffers,
                            packedLight, state.bodyRot);
                } finally {
                    worldPose.popPose();
                }
            }
            return true;
        } finally {
            if (!queued) {
                lease.close();
            }
        }
    }

    private PreparedFrame prepareAndUpdateModel(Minecraft minecraft, float partialTick,
                                                long frameId, float deltaSeconds,
                                                boolean compatibilityConflict) {
        LocalPlayer player = minecraft.player;
        if (IrisCompatibility.isShadowPass()) {
            return null;
        }
        if (player == null || compatibilityConflict || !MmdRenderPipelines.isReady()
                || RagdollManager.getInstance().shouldSuppressEntityRender(player)
                || !session.shouldContribute(player)) {
            session.reset();
            return null;
        }

        LivingEntityRenderState state = extractState(minecraft, player, partialTick);
        MmdRenderSnapshot extracted = state == null ? null : MmdSnapshotFactory.capture(
                player, state, MmdRenderSnapshot.Context.FIRST_PERSON);
        if (extracted == null || (!extracted.rendersBody() && !extracted.glowing())) {
            session.reset();
            return null;
        }
        ModelLease lease = models.acquire(extracted.modelKey()).orElse(null);
        if (lease == null) {
            session.reset();
            return null;
        }

        boolean handedOff = false;
        try {
            MmdModelInstance model = lease.instance();
            var liveConfig = ModelConfigManager.getLiveConfig(model.modelName());
            model.applyModelConfig(liveConfig);
            float configuredScale = liveConfig.modelScale;
            FirstPersonSession.PreparedModel prepared = session.prepareModel(
                    model, player, partialTick, configuredScale, frameId);
            if (prepared.enteredVr()) {
                MmdSkinRendererPlayerHelper.suppressDefaultAnimationState(model);
            } else if (prepared.leftVr()) {
                MmdSkinRendererPlayerHelper.resetModelAnimationState(player, model);
            }
            MmdRenderSnapshot animationSnapshot = prepared.vr()
                    ? extracted.withAnimationIntent(MmdAnimationIntent.none())
                    : extracted;
            frameUpdater.updateOnce(frameId, model, animationSnapshot, deltaSeconds);
            session.captureUpdatedEyeAnchor(model, player, partialTick);
            PreparedFrame result = new PreparedFrame(lease, model, state, animationSnapshot);
            handedOff = true;
            return result;
        } finally {
            if (!handedOff) {
                lease.close();
            }
        }
    }

    private record PreparedFrame(ModelLease lease, MmdModelInstance model,
                                 LivingEntityRenderState state, MmdRenderSnapshot animationSnapshot) {
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    private static LivingEntityRenderState extractState(Minecraft minecraft, LocalPlayer player,
                                                         float partialTick) {
        EntityRenderer renderer = minecraft.getEntityRenderDispatcher().getRenderer(player);
        EntityRenderState state = (EntityRenderState) renderer.createRenderState(player, partialTick);
        return state instanceof LivingEntityRenderState livingState ? livingState : null;
    }

    private static PipelineVariant choosePipeline(MmdRenderSnapshot snapshot) {
        if (snapshot.glowing() && !snapshot.rendersBody()) {
            return PipelineVariant.GLOWING;
        }
        if (ConfigManager.isToonRenderingEnabled()) {
            return PipelineVariant.TOON;
        }
        return snapshot.visibility() == MmdRenderSnapshot.Visibility.TRANSLUCENT
                ? PipelineVariant.TRANSLUCENT : PipelineVariant.OPAQUE;
    }
}
