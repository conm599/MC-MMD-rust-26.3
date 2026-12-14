package com.shiroha.mmdskin.client.frame;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * 每帧物理模型配额调度器：确保实际运行 Bullet3 物理的世界数严格受 {@code maxPhysicsModelsPerFrame} 约束。
 *
 * <p>基于上一帧观测到的候选模型距离分布决定本帧准入集合（本地活人玩家始终优先保留配额，
 * 其余实体与未休眠尸体按距离从近到远竞争剩余名额）。第一帧预热期默认放行避免首帧闪烁。
 */
public final class PhysicsBudgetCoordinator {
    private static final Comparator<Candidate> BUDGET_ORDER = Comparator
            .comparing((Candidate c) -> !c.priority())
            .thenComparingDouble(Candidate::distanceSquared);

    private final List<Candidate> candidates = new ArrayList<>();
    private final Set<Long> allowedIds = new HashSet<>();
    private int currentLimit;
    private boolean hasSnapshot;

    public void beginFrame(int maxPhysicsModelsPerFrame) {
        currentLimit = maxPhysicsModelsPerFrame;
        candidates.clear();
    }

    public void record(long modelInstanceId, double distanceSquared, boolean priority) {
        if (modelInstanceId <= 0L) {
            return;
        }
        double safeDist = Double.isFinite(distanceSquared) && distanceSquared >= 0.0D
                ? distanceSquared : Double.MAX_VALUE;
        candidates.add(new Candidate(modelInstanceId, safeDist, priority));
    }

    public boolean isAllowed(long modelInstanceId) {
        if (currentLimit <= 0 || !hasSnapshot) {
            return true;
        }
        return allowedIds.contains(modelInstanceId);
    }

    public void finishFrame() {
        allowedIds.clear();
        if (currentLimit <= 0 || candidates.isEmpty()) {
            hasSnapshot = false;
            return;
        }
        if (candidates.size() > currentLimit) {
            candidates.sort(BUDGET_ORDER);
        }
        int keep = Math.min(currentLimit, candidates.size());
        for (int i = 0; i < keep; i++) {
            allowedIds.add(candidates.get(i).modelInstanceId());
        }
        hasSnapshot = true;
    }

    public void reset() {
        candidates.clear();
        allowedIds.clear();
        hasSnapshot = false;
    }

    private record Candidate(long modelInstanceId, double distanceSquared, boolean priority) {
    }
}
