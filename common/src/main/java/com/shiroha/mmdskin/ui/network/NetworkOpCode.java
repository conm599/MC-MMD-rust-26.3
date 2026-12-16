package com.shiroha.mmdskin.ui.network;

/**
 * 网络操作码常量定义
 */
public final class NetworkOpCode {
    public static final int CUSTOM_ANIM = 1;
    public static final int RESET_PHYSICS = 2;
    public static final int MODEL_SELECT = 3;
    public static final int MORPH_SYNC = 6;
    public static final int REQUEST_ALL_MODELS = 10;
    public static final int STAGE_MULTI = 11;
    public static final int BONE_SYNC = 12;
    /** C↔S：有效视点高度与臂长倍率同步（格式："viewpointHeight|reachMultiplier" 或 "reset"）。 */
    public static final int VIEWPOINT_SYNC = 13;
    /** C→S：调试连续死亡压测自杀请求（仅单机房主或具备管理员权限时服务端放行）。 */
    public static final int DEBUG_SELF_KILL = 14;

    public static boolean isStringPayload(int opCode) {
        return opCode == CUSTOM_ANIM || opCode == MODEL_SELECT
                || opCode == MORPH_SYNC || opCode == REQUEST_ALL_MODELS
                || opCode == STAGE_MULTI || opCode == VIEWPOINT_SYNC;
    }

    private NetworkOpCode() {}
}
