package com.shiroha.mmdskin.client.deathscreen;

/**
 * 死亡灵魂出窍纯客户端自由飞行控制器。
 *
 * <p>模拟原版旁观者模式的 360° 环视与全向穿墙飞行手感，并将活动范围严格限制在
 * 客户端内存中已经加载的区块（不触发任何区块加载请求或服务端位移）。
 */
public final class DeathCamFlightController {

    /** 区块是否在客户端内存中已加载的只读查询。 */
    @FunctionalInterface
    public interface ChunkLoadedPredicate {
        boolean isChunkLoaded(int chunkX, int chunkZ);
    }

    private static final double BASE_SPEED_BLOCKS_PER_SEC = 10.8;
    private static final double SPRINT_MULTIPLIER = 2.0;
    private static final double MIN_SPEED_MULTIPLIER = 0.2;
    private static final double MAX_SPEED_MULTIPLIER = 5.0;
    private static final double SCROLL_STEP_BASE = 1.15;
    private static final double VELOCITY_DAMPING_RATE = 14.0;
    private static final double MAX_DT_SECONDS = 0.05;
    private static final double DEFAULT_FIRST_DT_SECONDS = 0.016;
    private static final double CHUNK_BORDER_EPSILON = 0.05;
    private static final double VERTICAL_BELOW_MIN_Y = 8.0;
    private static final double VERTICAL_ABOVE_MAX_Y = 32.0;
    private static final float MIN_PITCH = -89.5f;
    private static final float MAX_PITCH = 89.5f;

    private boolean active;
    private double x;
    private double y;
    private double z;
    private double velX;
    private double velY;
    private double velZ;
    private float yaw;
    private float pitch = 18.0f;
    private double speedMultiplier = 1.0;
    private long lastStepNs;
    private boolean wasEscapeDown;

    public boolean isActive() {
        return active;
    }

    public double getSpeedMultiplier() {
        return speedMultiplier;
    }

    /** 进入灵魂出窍状态，起点为尸体中心或玩家位置。 */
    public void enter(double startX, double startY, double startZ, float startYaw, float startPitch) {
        this.active = true;
        this.x = startX;
        this.y = startY;
        this.z = startZ;
        this.velX = 0.0;
        this.velY = 0.0;
        this.velZ = 0.0;
        this.yaw = startYaw;
        this.pitch = clampFloat(startPitch, MIN_PITCH, MAX_PITCH);
        this.speedMultiplier = 1.0;
        this.lastStepNs = 0L;
        this.wasEscapeDown = false;
    }

    /** 退出灵魂出窍状态（返回按钮页面或复活时调用）。 */
    public void exit() {
        this.active = false;
        this.velX = 0.0;
        this.velY = 0.0;
        this.velZ = 0.0;
        this.lastStepNs = 0L;
        this.wasEscapeDown = false;
    }

    /**
     * ESC 按键上升沿检测：只在按下那一帧触发退出，避免长按抖动。
     */
    public boolean consumeEscapePress(boolean escapeDown) {
        boolean pressed = escapeDown && !wasEscapeDown;
        wasEscapeDown = escapeDown;
        return pressed;
    }

    /**
     * 鼠标环视（与原版 {@code MouseHandler.turnPlayer} + {@code Entity.turn} 灵敏度曲线一致）。
     */
    public void onMouseMove(double dx, double dy, double sensitivity) {
        if (!active) {
            return;
        }
        double f = sensitivity * 0.6 + 0.2;
        double mult = f * f * f * 8.0 * 0.15;
        this.yaw += (float) (dx * mult);
        this.pitch = clampFloat(this.pitch + (float) (dy * mult), MIN_PITCH, MAX_PITCH);
    }

    /** 滚轮调节飞行速度倍率（[0.2, 5.0]）。 */
    public void onScroll(double delta) {
        if (!active || delta == 0.0) {
            return;
        }
        double factor = Math.pow(SCROLL_STEP_BASE, delta);
        this.speedMultiplier = clampDouble(this.speedMultiplier * factor, MIN_SPEED_MULTIPLIER, MAX_SPEED_MULTIPLIER);
    }

    /**
     * 推进一帧灵魂出窍飞行位置，并沿内存中已加载区块边界平滑滑墙限制。
     */
    public void step(
            boolean forward,
            boolean back,
            boolean left,
            boolean right,
            boolean up,
            boolean down,
            boolean sprint,
            double minWorldY,
            double maxWorldY,
            ChunkLoadedPredicate chunkLoaded,
            long nowNs) {
        if (!active) {
            return;
        }
        double dt;
        if (lastStepNs == 0L || nowNs <= lastStepNs) {
            dt = DEFAULT_FIRST_DT_SECONDS;
        } else {
            dt = clampDouble((nowNs - lastStepNs) / 1_000_000_000.0, 0.0, MAX_DT_SECONDS);
        }
        lastStepNs = nowNs;

        int moveForward = (forward ? 1 : 0) - (back ? 1 : 0);
        int moveLeft = (left ? 1 : 0) - (right ? 1 : 0);
        int moveUp = (up ? 1 : 0) - (down ? 1 : 0);

        double radYaw = Math.toRadians(yaw);
        double radPitch = Math.toRadians(pitch);
        double cosPitch = Math.cos(radPitch);
        double lookX = -Math.sin(radYaw) * cosPitch;
        double lookY = -Math.sin(radPitch);
        double lookZ = Math.cos(radYaw) * cosPitch;

        // MC 世界坐标系（+Z 南、+X 东为面南时的左侧），与 Camera.FORWARDS x UP 一致
        double strafeLeftX = Math.cos(radYaw);
        double strafeLeftZ = Math.sin(radYaw);

        double dirX = lookX * moveForward + strafeLeftX * moveLeft;
        double dirY = lookY * moveForward + moveUp;
        double dirZ = lookZ * moveForward + strafeLeftZ * moveLeft;

        double lenSq = dirX * dirX + dirY * dirY + dirZ * dirZ;
        double speed = BASE_SPEED_BLOCKS_PER_SEC * speedMultiplier * (sprint ? SPRINT_MULTIPLIER : 1.0);
        double targetVx = 0.0;
        double targetVy = 0.0;
        double targetVz = 0.0;
        if (lenSq > 1e-6) {
            double invLen = 1.0 / Math.sqrt(lenSq);
            targetVx = dirX * invLen * speed;
            targetVy = dirY * invLen * speed;
            targetVz = dirZ * invLen * speed;
        }

        double blend = 1.0 - Math.exp(-VELOCITY_DAMPING_RATE * dt);
        velX += (targetVx - velX) * blend;
        velY += (targetVy - velY) * blend;
        velZ += (targetVz - velZ) * blend;

        applyHorizontalMovementWithChunkClamp(dt, chunkLoaded);

        double nextY = y + velY * dt;
        double minAllowedY = minWorldY - VERTICAL_BELOW_MIN_Y;
        double maxAllowedY = maxWorldY + VERTICAL_ABOVE_MAX_Y;
        if (nextY < minAllowedY) {
            nextY = minAllowedY;
            velY = 0.0;
        } else if (nextY > maxAllowedY) {
            nextY = maxAllowedY;
            velY = 0.0;
        }
        y = nextY;
    }

    /**
     * 获取当前相机接管位姿 {x, y, z, yaw, pitch}；未启用时返回 null。
     */
    public double[] targetSnapshot() {
        if (!active) {
            return null;
        }
        return new double[]{x, y, z, yaw, pitch};
    }

    private void applyHorizontalMovementWithChunkClamp(double dt, ChunkLoadedPredicate chunkLoaded) {
        if (chunkLoaded == null) {
            x += velX * dt;
            z += velZ * dt;
            return;
        }

        int curCx = blockChunkCoord(x);
        int curCz = blockChunkCoord(z);

        double nextX = x + velX * dt;
        int nextCx = blockChunkCoord(nextX);
        if (chunkLoaded.isChunkLoaded(nextCx, curCz)) {
            x = nextX;
        } else if (chunkLoaded.isChunkLoaded(curCx, curCz)) {
            x = clampCoordInsideChunk(x, nextX, curCx);
            velX = 0.0;
        } else {
            velX = 0.0;
        }

        int updatedCx = blockChunkCoord(x);
        double nextZ = z + velZ * dt;
        int nextCz = blockChunkCoord(nextZ);
        if (chunkLoaded.isChunkLoaded(updatedCx, nextCz)) {
            z = nextZ;
        } else if (chunkLoaded.isChunkLoaded(updatedCx, curCz)) {
            z = clampCoordInsideChunk(z, nextZ, curCz);
            velZ = 0.0;
        } else {
            velZ = 0.0;
        }
    }

    private static int blockChunkCoord(double coord) {
        return (int) Math.floor(coord) >> 4;
    }

    private static double clampCoordInsideChunk(double curCoord, double targetCoord, int chunkCoord) {
        double minCoord = chunkCoord * 16.0 + CHUNK_BORDER_EPSILON;
        double maxCoord = (chunkCoord + 1) * 16.0 - CHUNK_BORDER_EPSILON;
        if (targetCoord > curCoord) {
            return Math.max(curCoord, Math.min(targetCoord, maxCoord));
        }
        if (targetCoord < curCoord) {
            return Math.min(curCoord, Math.max(targetCoord, minCoord));
        }
        return curCoord;
    }

    private static double clampDouble(double value, double min, double max) {
        return Math.max(min, Math.min(max, value));
    }

    private static float clampFloat(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }
}
