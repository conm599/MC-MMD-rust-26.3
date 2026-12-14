package com.shiroha.mmdskin.debug.client;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import org.apache.logging.log4j.LogManager;
import org.apache.logging.log4j.Logger;

/**
 * 调试压测控制器：按 0.1s 存活 → 死亡 → 0.1s 后自动复活的节奏连续触发指定次数，
 * 用于在单机或测试场景下快速堆积尸体，验证随机倒地姿态与多尸体性能表现。
 */
public final class RapidDeathTestController {
    private static final Logger LOGGER = LogManager.getLogger();
    /**
     * MC 客户端 tick 周期约 50ms，用 90ms 门限对齐 2 ticks（约 0.1s），
     * 避免偶发 98ms/99ms 误差把单轮周期拉长到 3 ticks（0.15s）。
     */
    private static final long STEP_INTERVAL_MS = 90L;
    private static final long CONFIRM_TIMEOUT_MS = 2000L;

    private enum Phase {
        IDLE,
        WAITING_TO_DIE,
        WAITING_FOR_DEATH_CONFIRM,
        WAITING_TO_RESPAWN
    }

    private static final RapidDeathTestController INSTANCE = new RapidDeathTestController();

    private Phase phase = Phase.IDLE;
    private int remainingCount;
    private long phaseStartMs;

    private RapidDeathTestController() {
    }

    public static RapidDeathTestController getInstance() {
        return INSTANCE;
    }

    public synchronized void start(int count) {
        if (count <= 0) {
            stop();
            return;
        }
        remainingCount = count;
        phase = Phase.WAITING_TO_DIE;
        phaseStartMs = System.currentTimeMillis();
        LOGGER.info("[RapidDeathDebug] 启动连续死亡压测: {} 次（0.1s 死亡 / 0.1s 复活）", count);
    }

    public synchronized void stop() {
        if (phase != Phase.IDLE) {
            LOGGER.info("[RapidDeathDebug] 连续死亡压测结束/已停止，剩余未执行={}", remainingCount);
        }
        phase = Phase.IDLE;
        remainingCount = 0;
        phaseStartMs = 0L;
    }

    public synchronized boolean isActive() {
        return phase != Phase.IDLE && remainingCount > 0;
    }

    public synchronized void tick(Minecraft minecraft, Runnable selfKillAction) {
        if (phase == Phase.IDLE || remainingCount <= 0) {
            phase = Phase.IDLE;
            return;
        }
        if (minecraft == null || minecraft.level == null || minecraft.player == null) {
            stop();
            return;
        }

        LocalPlayer player = minecraft.player;
        long now = System.currentTimeMillis();

        switch (phase) {
            case WAITING_TO_DIE -> {
                // 等玩家关闭设置界面回到游戏画面后再开始计时与执行死亡
                if (minecraft.gui.screen() != null) {
                    phaseStartMs = now;
                    return;
                }
                if (!player.isAlive()) {
                    phase = Phase.WAITING_TO_RESPAWN;
                    phaseStartMs = now;
                    return;
                }
                if (now - phaseStartMs >= STEP_INTERVAL_MS) {
                    if (selfKillAction != null) {
                        selfKillAction.run();
                    }
                    phase = Phase.WAITING_FOR_DEATH_CONFIRM;
                    phaseStartMs = now;
                }
            }
            case WAITING_FOR_DEATH_CONFIRM -> {
                if (!player.isAlive()) {
                    phase = Phase.WAITING_TO_RESPAWN;
                    phaseStartMs = now;
                } else if (now - phaseStartMs >= CONFIRM_TIMEOUT_MS) {
                    LOGGER.warn("[RapidDeathDebug] 触发死亡超时（可能缺少作弊权限或无敌模式阻止），自动终止压测");
                    stop();
                }
            }
            case WAITING_TO_RESPAWN -> {
                if (player.isAlive()) {
                    phase = Phase.WAITING_TO_DIE;
                    phaseStartMs = now;
                    return;
                }
                if (now - phaseStartMs >= STEP_INTERVAL_MS) {
                    player.respawn();
                    minecraft.gui.setScreen(null);
                    remainingCount--;
                    if (remainingCount > 0) {
                        phase = Phase.WAITING_TO_DIE;
                        phaseStartMs = now;
                    } else {
                        LOGGER.info("[RapidDeathDebug] 连续死亡压测全部完成");
                        stop();
                    }
                }
            }
            case IDLE -> {
            }
        }
    }
}
