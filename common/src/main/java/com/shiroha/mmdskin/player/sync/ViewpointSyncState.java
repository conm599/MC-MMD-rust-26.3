/* 文件职责：保存服务端/客户端双端安全的视点高度同步状态、尺寸适配与纯计算逻辑（不引用客户端类）。 */
package com.shiroha.mmdskin.player.sync;

import com.shiroha.mmdskin.bridge.runtime.NativeModelQueryPort;
import com.shiroha.mmdskin.client.model.ModelBounds;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.player.Player;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

public final class ViewpointSyncState {
    public static final float VANILLA_EYE_HEIGHT = 1.62F;
    public static final float VANILLA_PLAYER_HEIGHT = 1.80F;
    public static final float VANILLA_ARM_LENGTH = 0.625F;
    public static final float BASE_MODEL_TO_WORLD = 0.09F;

    public static final float MIN_VIEWPOINT_HEIGHT = 0.45F;
    public static final float MAX_VIEWPOINT_HEIGHT = 3.24F;
    public static final float MIN_SCALED_POSE_EYE_HEIGHT = 0.25F;
    public static final float MIN_REACH_MULTIPLIER = 0.50F;
    public static final float MAX_REACH_MULTIPLIER = 2.00F;
    public static final String RESET_PAYLOAD = "reset";

    private static final int MAX_QUERY_BONES = 4096;

    private static final Map<UUID, Float> SERVER_VIEWPOINT_HEIGHTS = new ConcurrentHashMap<>();
    private static final Map<UUID, Float> CLIENT_VIEWPOINT_HEIGHTS = new ConcurrentHashMap<>();

    private ViewpointSyncState() {
    }

    public static void setServerViewpointHeight(UUID playerId, float standingEyeHeight) {
        if (playerId != null) {
            SERVER_VIEWPOINT_HEIGHTS.put(playerId, clampViewpointHeight(standingEyeHeight));
        }
    }

    public static void clearServerViewpointHeight(UUID playerId) {
        if (playerId != null) {
            SERVER_VIEWPOINT_HEIGHTS.remove(playerId);
        }
    }

    public static void setClientViewpointHeight(UUID playerId, float standingEyeHeight) {
        if (playerId != null) {
            CLIENT_VIEWPOINT_HEIGHTS.put(playerId, clampViewpointHeight(standingEyeHeight));
        }
    }

    public static void clearClientViewpointHeight(UUID playerId) {
        if (playerId != null) {
            CLIENT_VIEWPOINT_HEIGHTS.remove(playerId);
        }
    }

    public static void clearAllClientViewpointHeights() {
        CLIENT_VIEWPOINT_HEIGHTS.clear();
    }

    public static EntityDimensions resolveSyncedDimensions(LivingEntity entity, EntityDimensions base) {
        if (base == null || !(entity instanceof Player player)) {
            return base;
        }
        boolean isClient = entity.level() != null && entity.level().isClientSide();
        return resolveSyncedDimensions(player.getUUID(), isClient, base);
    }

    public static EntityDimensions resolveSyncedDimensions(UUID playerId, boolean isClientSide, EntityDimensions base) {
        if (base == null || playerId == null) {
            return base;
        }
        Float syncedStandingEyeHeight = isClientSide
                ? CLIENT_VIEWPOINT_HEIGHTS.get(playerId)
                : SERVER_VIEWPOINT_HEIGHTS.get(playerId);
        if (syncedStandingEyeHeight == null || !Float.isFinite(syncedStandingEyeHeight)) {
            return base;
        }
        float ratio = syncedStandingEyeHeight / VANILLA_EYE_HEIGHT;
        float scaledEyeHeight = Math.clamp(base.eyeHeight() * ratio, MIN_SCALED_POSE_EYE_HEIGHT, MAX_VIEWPOINT_HEIGHT);
        if (Math.abs(scaledEyeHeight - base.eyeHeight()) < 1.0E-4F) {
            return base;
        }
        return base.withEyeHeight(scaledEyeHeight);
    }

    public static float computeEffectiveViewpointHeight(float baseEyeHeightWorld, float verticalOffset) {
        float base = (Float.isFinite(baseEyeHeightWorld) && baseEyeHeightWorld > 0.05F)
                ? baseEyeHeightWorld
                : VANILLA_EYE_HEIGHT;
        float offset = Float.isFinite(verticalOffset) ? verticalOffset : 0.0F;
        return clampViewpointHeight(base + offset);
    }

    public static float computeStaticStandingEyeHeight(ModelBounds bounds, float modelScale) {
        if (bounds == null) {
            return Float.NaN;
        }
        float scale = sanitizeModelScale(modelScale);
        float worldHeight = (bounds.maxY() - bounds.minY()) * BASE_MODEL_TO_WORLD * scale;
        if (!Float.isFinite(worldHeight) || worldHeight <= 0.05F) {
            return Float.NaN;
        }
        return worldHeight * (VANILLA_EYE_HEIGHT / VANILLA_PLAYER_HEIGHT);
    }

    public static float computeModelHeightArmReachMultiplier(ModelBounds bounds, float modelScale,
                                                             float armChainModelUnits) {
        float scale = sanitizeModelScale(modelScale);
        if (Float.isFinite(armChainModelUnits) && armChainModelUnits > 0.01F) {
            float armWorldLength = armChainModelUnits * BASE_MODEL_TO_WORLD * scale;
            if (Float.isFinite(armWorldLength) && armWorldLength > 0.05F) {
                return clampReachMultiplier(armWorldLength / VANILLA_ARM_LENGTH);
            }
        }
        if (bounds != null) {
            float worldHeight = (bounds.maxY() - bounds.minY()) * BASE_MODEL_TO_WORLD * scale;
            if (Float.isFinite(worldHeight) && worldHeight > 0.05F) {
                return clampReachMultiplier(worldHeight / VANILLA_PLAYER_HEIGHT);
            }
        }
        return 1.0F;
    }

    public static float computeArmChainLengthModelUnits(List<String> boneNames, float[] bonePositions) {
        if (boneNames == null || boneNames.isEmpty() || bonePositions == null || bonePositions.length < 3) {
            return Float.NaN;
        }
        float left = measureChain(boneNames, bonePositions, "左腕", "左ひじ", "左手首");
        if (Float.isFinite(left) && left > 0.01F) {
            return left;
        }
        float right = measureChain(boneNames, bonePositions, "右腕", "右ひじ", "右手首");
        if (Float.isFinite(right) && right > 0.01F) {
            return right;
        }
        float leftEn = measureChain(boneNames, bonePositions, "leftUpperArm", "leftLowerArm", "leftHand");
        if (Float.isFinite(leftEn) && leftEn > 0.01F) {
            return leftEn;
        }
        return measureChain(boneNames, bonePositions, "rightUpperArm", "rightLowerArm", "rightHand");
    }

    public static float readArmChainUnits(long handle, NativeModelQueryPort queryPort) {
        if (handle == 0L || queryPort == null) {
            return Float.NaN;
        }
        try {
            int boneCount = queryPort.getBoneCount(handle);
            if (boneCount <= 0 || boneCount > MAX_QUERY_BONES) {
                return Float.NaN;
            }
            List<String> boneNames = parseBoneNames(queryPort.getBoneNames(handle));
            if (boneNames.isEmpty()) {
                return Float.NaN;
            }
            ByteBuffer buffer = ByteBuffer.allocateDirect(boneCount * 3 * Float.BYTES)
                    .order(ByteOrder.nativeOrder());
            int copied = queryPort.copyBonePositionsToBuffer(handle, buffer);
            if (copied <= 0) {
                return Float.NaN;
            }
            int count = Math.min(boneCount, copied);
            float[] positions = new float[count * 3];
            buffer.position(0);
            buffer.asFloatBuffer().get(positions);
            return computeArmChainLengthModelUnits(boneNames, positions);
        } catch (RuntimeException exception) {
            return Float.NaN;
        }
    }

    public static float clampViewpointHeight(float height) {
        if (!Float.isFinite(height)) {
            return VANILLA_EYE_HEIGHT;
        }
        return Math.clamp(height, MIN_VIEWPOINT_HEIGHT, MAX_VIEWPOINT_HEIGHT);
    }

    public static float clampReachMultiplier(float multiplier) {
        if (!Float.isFinite(multiplier)) {
            return 1.0F;
        }
        return Math.clamp(multiplier, MIN_REACH_MULTIPLIER, MAX_REACH_MULTIPLIER);
    }

    public static String encodeSyncPayload(float viewpointHeight, float reachMultiplier) {
        return String.format(
                Locale.ROOT,
                "%.4f|%.4f",
                clampViewpointHeight(viewpointHeight),
                clampReachMultiplier(reachMultiplier));
    }

    public static SyncSpec parseSyncPayload(String raw) {
        if (raw == null || raw.isBlank()) {
            return null;
        }
        String trimmed = raw.trim();
        if (RESET_PAYLOAD.equals(trimmed)) {
            return new SyncSpec(true, VANILLA_EYE_HEIGHT, 1.0F);
        }
        int separator = trimmed.indexOf('|');
        if (separator <= 0 || separator >= trimmed.length() - 1) {
            return null;
        }
        try {
            float viewpointHeight = Float.parseFloat(trimmed.substring(0, separator));
            float reachMultiplier = Float.parseFloat(trimmed.substring(separator + 1));
            if (!Float.isFinite(viewpointHeight) || !Float.isFinite(reachMultiplier)) {
                return null;
            }
            return new SyncSpec(
                    false,
                    clampViewpointHeight(viewpointHeight),
                    clampReachMultiplier(reachMultiplier));
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static float measureChain(List<String> boneNames, float[] bonePositions,
                                      String upperName, String middleName, String endName) {
        int upperIdx = boneNames.indexOf(upperName);
        int middleIdx = boneNames.indexOf(middleName);
        int endIdx = boneNames.indexOf(endName);
        if (upperIdx < 0 || middleIdx < 0 || endIdx < 0) {
            return Float.NaN;
        }
        int maxIdx = Math.max(upperIdx, Math.max(middleIdx, endIdx));
        if (maxIdx * 3 + 2 >= bonePositions.length) {
            return Float.NaN;
        }
        float d1 = distanceBetween(bonePositions, upperIdx, middleIdx);
        float d2 = distanceBetween(bonePositions, middleIdx, endIdx);
        if (!Float.isFinite(d1) || !Float.isFinite(d2)) {
            return Float.NaN;
        }
        return d1 + d2;
    }

    private static float distanceBetween(float[] positions, int idxA, int idxB) {
        int offA = idxA * 3;
        int offB = idxB * 3;
        float dx = positions[offA] - positions[offB];
        float dy = positions[offA + 1] - positions[offB + 1];
        float dz = positions[offA + 2] - positions[offB + 2];
        float lenSq = dx * dx + dy * dy + dz * dz;
        return Float.isFinite(lenSq) ? (float) Math.sqrt(lenSq) : Float.NaN;
    }

    private static List<String> parseBoneNames(String json) {
        if (json == null || json.length() <= 2) {
            return Collections.emptyList();
        }
        String trimmed = json.trim();
        if (trimmed.length() <= 2 || trimmed.charAt(0) != '[' || trimmed.charAt(trimmed.length() - 1) != ']') {
            return Collections.emptyList();
        }
        List<String> names = new ArrayList<>();
        int index = 1;
        int end = trimmed.length() - 1;
        while (index < end) {
            char ch = trimmed.charAt(index);
            if (ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r' || ch == ',') {
                index++;
                continue;
            }
            if (ch != '"') {
                return Collections.emptyList();
            }
            index++;
            StringBuilder sb = new StringBuilder();
            boolean closed = false;
            while (index < end) {
                char c = trimmed.charAt(index++);
                if (c == '\\' && index < end) {
                    char escaped = trimmed.charAt(index++);
                    switch (escaped) {
                        case '"', '\\', '/' -> sb.append(escaped);
                        case 'n' -> sb.append('\n');
                        case 'r' -> sb.append('\r');
                        case 't' -> sb.append('\t');
                        default -> sb.append(escaped);
                    }
                } else if (c == '"') {
                    closed = true;
                    break;
                } else {
                    sb.append(c);
                }
            }
            if (!closed) {
                return Collections.emptyList();
            }
            names.add(sb.toString());
        }
        return names;
    }

    static float sanitizeModelScale(float modelScale) {
        return (Float.isFinite(modelScale) && modelScale > 0.0F) ? modelScale : 1.0F;
    }

    public record SyncSpec(boolean reset, float viewpointHeight, float reachMultiplier) {
    }
}
