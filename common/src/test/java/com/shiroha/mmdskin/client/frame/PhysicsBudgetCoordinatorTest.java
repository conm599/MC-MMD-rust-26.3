package com.shiroha.mmdskin.client.frame;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class PhysicsBudgetCoordinatorTest {
    @Test
    void allowsNearestModelsAndAlwaysPrioritizesLocalPlayer() {
        PhysicsBudgetCoordinator budget = new PhysicsBudgetCoordinator();
        // 首帧预热默认放行
        budget.beginFrame(2);
        assertTrue(budget.isAllowed(10L));

        budget.record(1L, 100.0D, false);
        budget.record(2L, 4.0D, false);
        budget.record(99L, 900.0D, true);
        budget.finishFrame();

        // 下一帧配额为 2：高优先本地玩家(99) + 最近的非本地(2) 允许物理，远处的(1)被限制
        budget.beginFrame(2);
        assertTrue(budget.isAllowed(99L));
        assertTrue(budget.isAllowed(2L));
        assertFalse(budget.isAllowed(1L));
    }
}
