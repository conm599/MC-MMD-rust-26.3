/* 文件职责：客户端侧定时采样静态模型身高与臂长，并节流向服务端同步视点高度。 */
package com.shiroha.mmdskin.player.sync;

import com.shiroha.mmdskin.bridge.NativePortAdapters;
import com.shiroha.mmdskin.bridge.runtime.NativeModelQueryPort;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.client.firstperson.FirstPersonSession;
import com.shiroha.mmdskin.client.model.ModelBounds;
import com.shiroha.mmdskin.client.model.ModelKey;
import com.shiroha.mmdskin.client.model.ModelLease;
import com.shiroha.mmdskin.client.model.ModelRepository;
import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.config.ModelConfigManager;
import com.shiroha.mmdskin.player.runtime.MmdSkinRendererPlayerHelper;
import com.shiroha.mmdskin.ui.network.PlayerModelSyncManager;
import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;

import java.util.List;
import java.util.Objects;
import java.util.UUID;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

public final class PlayerViewpointSyncService {
    public static final float VANILLA_EYE_HEIGHT = ViewpointSyncState.VANILLA_EYE_HEIGHT;
    public static final float VANILLA_PLAYER_HEIGHT = ViewpointSyncState.VANILLA_PLAYER_HEIGHT;
    public static final float VANILLA_ARM_LENGTH = ViewpointSyncState.VANILLA_ARM_LENGTH;
    public static final float BASE_MODEL_TO_WORLD = ViewpointSyncState.BASE_MODEL_TO_WORLD;

    public static final float MIN_VIEWPOINT_HEIGHT = ViewpointSyncState.MIN_VIEWPOINT_HEIGHT;
    public static final float MAX_VIEWPOINT_HEIGHT = ViewpointSyncState.MAX_VIEWPOINT_HEIGHT;
    public static final float MIN_REACH_MULTIPLIER = ViewpointSyncState.MIN_REACH_MULTIPLIER;
    public static final float MAX_REACH_MULTIPLIER = ViewpointSyncState.MAX_REACH_MULTIPLIER;
    public static final long THROTTLE_INTERVAL_MS = 200L;
    public static final String RESET_PAYLOAD = ViewpointSyncState.RESET_PAYLOAD;

    private static String lastSentPayload;
    private static long lastSentAtMs;
    private static String lastModelName;
    private static boolean lastReachEnabled;
    private static boolean serverConfirmed;
    private static long cachedArmModelHandle;
    private static float cachedArmChainModelUnits = Float.NaN;

    private PlayerViewpointSyncService() {
    }

    public static void onJoin() {
        resetClientState();
    }

    public static void onDisconnect() {
        resetClientState();
    }

    public static void onServerAck(String payload) {
        onServerAck(null, payload);
    }

    public static void onServerAck(UUID playerId, String payload) {
        ViewpointSyncState.SyncSpec spec = ViewpointSyncState.parseSyncPayload(payload);
        if (spec == null) {
            return;
        }
        serverConfirmed = true;
        if (playerId != null) {
            if (spec.reset()) {
                ViewpointSyncState.clearClientViewpointHeight(playerId);
            } else {
                ViewpointSyncState.setClientViewpointHeight(playerId, spec.viewpointHeight());
            }
        }
    }

    public static boolean isServerConfirmed() {
        return serverConfirmed;
    }

    public static void tickClient(Minecraft minecraft, BooleanSupplier canSend, Consumer<String> packetSender) {
        if (minecraft == null || minecraft.player == null || canSend == null || packetSender == null) {
            return;
        }
        if (!canSend.getAsBoolean()) {
            return;
        }
        LocalPlayer player = minecraft.player;
        boolean usingMmd = MmdSkinRendererPlayerHelper.isUsingMmdModel(player);
        boolean reachEnabled = ConfigManager.isModelHeightArmReachEnabled();
        String modelName = usingMmd
                ? PlayerModelSyncManager.getPlayerModel(player.getUUID(), player.getName().getString(), true)
                : null;

        String desiredPayload;
        if (!usingMmd || modelName == null || modelName.isEmpty()) {
            desiredPayload = RESET_PAYLOAD;
        } else {
            MmdClientRenderRuntime runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
            if (runtime == null) {
                return;
            }
            float modelScale = ViewpointSyncState.sanitizeModelScale(ModelConfigManager.getLiveConfig(modelName).modelScale);
            float verticalOffset = sanitizeOffset(ConfigManager.getFirstPersonCameraVerticalOffset());
            SampledModelMetrics metrics = sampleModelMetrics(runtime, player, modelName, modelScale, reachEnabled);
            if (!metrics.ready()) {
                return;
            }
            float effectiveViewpoint = computeEffectiveViewpointHeight(metrics.staticStandingEyeHeight(), verticalOffset);
            float reachMultiplier = reachEnabled
                    ? computeModelHeightArmReachMultiplier(metrics.bounds(), modelScale, metrics.armChainModelUnits())
                    : 1.0F;
            desiredPayload = encodeSyncPayload(effectiveViewpoint, reachMultiplier);
        }

        if (Objects.equals(desiredPayload, lastSentPayload)) {
            return;
        }

        long now = System.currentTimeMillis();
        boolean immediate = lastSentPayload == null
                || RESET_PAYLOAD.equals(desiredPayload)
                || RESET_PAYLOAD.equals(lastSentPayload)
                || !Objects.equals(modelName, lastModelName)
                || reachEnabled != lastReachEnabled;
        if (!immediate && now - lastSentAtMs < THROTTLE_INTERVAL_MS) {
            return;
        }

        packetSender.accept(desiredPayload);
        lastSentPayload = desiredPayload;
        lastSentAtMs = now;
        lastModelName = modelName;
        lastReachEnabled = reachEnabled;
    }

    public static float computeEffectiveViewpointHeight(float baseEyeHeightWorld, float verticalOffset) {
        return ViewpointSyncState.computeEffectiveViewpointHeight(baseEyeHeightWorld, verticalOffset);
    }

    public static float computeModelHeightArmReachMultiplier(ModelBounds bounds, float modelScale,
                                                             float armChainModelUnits) {
        return ViewpointSyncState.computeModelHeightArmReachMultiplier(bounds, modelScale, armChainModelUnits);
    }

    public static float computeArmChainLengthModelUnits(List<String> boneNames, float[] bonePositions) {
        return ViewpointSyncState.computeArmChainLengthModelUnits(boneNames, bonePositions);
    }

    public static float clampViewpointHeight(float height) {
        return ViewpointSyncState.clampViewpointHeight(height);
    }

    public static float clampReachMultiplier(float multiplier) {
        return ViewpointSyncState.clampReachMultiplier(multiplier);
    }

    public static String encodeSyncPayload(float viewpointHeight, float reachMultiplier) {
        return ViewpointSyncState.encodeSyncPayload(viewpointHeight, reachMultiplier);
    }

    public static ViewpointSyncState.SyncSpec parseSyncPayload(String raw) {
        return ViewpointSyncState.parseSyncPayload(raw);
    }

    static float readArmChainUnits(long handle, NativeModelQueryPort queryPort) {
        return ViewpointSyncState.readArmChainUnits(handle, queryPort);
    }

    /**
     * 仅使用姿态无关的静态模型包围盒高度作为服务端站立眼高基准，
     * 避免潜行、游泳、跳舞等动画态眼骨高度变化导致服务端视点每 200ms 抖动与蹲伏双重压低。
     */
    private static SampledModelMetrics sampleModelMetrics(MmdClientRenderRuntime runtime,
                                                          LocalPlayer player,
                                                          String modelName,
                                                          float modelScale,
                                                          boolean sampleArmChain) {
        ModelRepository models = runtime.models();
        ModelBounds bounds = models.loadedBounds(modelName);
        float staticStandingEyeHeight = ViewpointSyncState.computeStaticStandingEyeHeight(bounds, modelScale);
        if (!Float.isFinite(staticStandingEyeHeight)) {
            return new SampledModelMetrics(false, Float.NaN, bounds, Float.NaN);
        }

        float armChainUnits = Float.NaN;
        if (sampleArmChain) {
            FirstPersonSession session = runtime.firstPerson().session();
            long handle = session.activeModelHandle();
            if (handle != 0L) {
                armChainUnits = resolveArmChainUnitsCached(handle);
            } else {
                ModelKey entityKey = new ModelKey(modelName, player.getStringUUID(), ModelKey.Usage.ENTITY);
                if (models.isLoaded(entityKey)) {
                    try (ModelLease lease = models.acquire(entityKey).orElse(null)) {
                        if (lease != null && lease.instance().nativeHandle() != 0L) {
                            armChainUnits = resolveArmChainUnitsCached(lease.instance().nativeHandle());
                        }
                    } catch (RuntimeException ignored) {
                    }
                }
            }
        }
        return new SampledModelMetrics(true, staticStandingEyeHeight, bounds, armChainUnits);
    }

    private static float resolveArmChainUnitsCached(long handle) {
        if (handle == 0L) {
            return Float.NaN;
        }
        if (cachedArmModelHandle == handle) {
            return cachedArmChainModelUnits;
        }
        float measured = ViewpointSyncState.readArmChainUnits(handle, NativePortAdapters.modelQuery());
        cachedArmModelHandle = handle;
        cachedArmChainModelUnits = measured;
        return measured;
    }

    private static float sanitizeOffset(float offset) {
        return Float.isFinite(offset) ? offset : 0.0F;
    }

    private static void resetClientState() {
        lastSentPayload = null;
        lastSentAtMs = 0L;
        lastModelName = null;
        lastReachEnabled = false;
        serverConfirmed = false;
        cachedArmModelHandle = 0L;
        cachedArmChainModelUnits = Float.NaN;
        ViewpointSyncState.clearAllClientViewpointHeights();
    }

    private record SampledModelMetrics(boolean ready, float staticStandingEyeHeight,
                                       ModelBounds bounds, float armChainModelUnits) {
    }
}
