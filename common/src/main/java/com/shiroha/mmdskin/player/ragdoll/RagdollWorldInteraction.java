/* 文件职责：负责「布娃娃世界物理交互」的环境采集（3D 方块、活体实体、水流浮力与爆炸冲击）与档位预算控制。 */
package com.shiroha.mmdskin.player.ragdoll;

import net.minecraft.core.BlockPos;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.VoxelShape;

import java.util.ArrayList;
import java.util.Collection;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * 世界物理交互环境收集与流体/爆炸物理计算器。
 *
 * <p>设计要点：
 * <ul>
 *   <li><b>相对世界锚点精度</b>：所有传给原生 Bullet 共享世界的坐标都减去 {@code anchor}，避免高坐标浮点抖动。</li>
 *   <li><b>纯固体方盒采集</b>：跳过流体碰撞（空气 / 纯水 / 纯岩浆 {@code Shapes.empty()}），保留楼梯、台阶、含水半砖等真实几何。</li>
 *   <li><b>低/中/高三档</b>：分层限制周围方块采样半径、动态实体上限、流体探测部位数与爆炸影响半径。</li>
 * </ul>
 */
public final class RagdollWorldInteraction {
    private static final double GRAVITY_COMPENSATION = 10.65;
    private static final double TICK_DT = 0.05;
    private static final double FLUID_PROBE_DEPTH_TOLERANCE = 0.14;
    private static final double FLUID_SUBMERGE_SPAN = 0.28;

    private static final float[] EMPTY_FLOATS = new float[0];

    private RagdollWorldInteraction() {
    }

    /** 三档交互预算规格。 */
    public record TierSpec(
            int index,
            int terrainXzRadius,
            int terrainMinDy,
            int terrainMaxDy,
            int maxTerrainBoxes,
            double entitySearchRadius,
            int maxEntities,
            boolean includeMobs,
            int waterProbeCount,
            float explosionRadiusMultiplier
    ) {
    }

    public static TierSpec specForTier(int tierIndex) {
        return switch (tierIndex) {
            case 0 -> new TierSpec(0, 2, -2, 3, 256, 2.5D, 4, false, 1, 1.0f);
            case 2 -> new TierSpec(2, 4, -4, 5, 1024, 5.0D, 24, true, 16, 1.5f);
            default -> new TierSpec(1, 3, -3, 4, 512, 3.5D, 12, true, 5, 1.25f);
        };
    }

    /**
     * 围绕所有活动布娃娃按「由近及远壳层轮询 + 跳过深埋全实心块」采集 3D 方块 AABB，
     * 确保多具尸体共享配额时每具脚下的地表块都能优先进入 Bullet 共享世界。
     */
    public static float[] collectTerrainBoxes(
            Level level,
            Collection<double[]> corpseCenters,
            double anchorX,
            double anchorY,
            double anchorZ,
            TierSpec spec
    ) {
        if (level == null || corpseCenters == null || corpseCenters.isEmpty() || spec == null) {
            return EMPTY_FLOATS;
        }
        Set<Long> visitedBlocks = new HashSet<>();
        List<Float> out = new ArrayList<>(Math.min(spec.maxTerrainBoxes() * 6, 1024));
        BlockPos.MutableBlockPos cursor = new BlockPos.MutableBlockPos();
        BlockPos.MutableBlockPos neighborProbe = new BlockPos.MutableBlockPos();
        int maxFloats = spec.maxTerrainBoxes() * 6;
        int r = spec.terrainXzRadius();
        int maxShell = Math.max(r, Math.max(Math.abs(spec.terrainMinDy()), spec.terrainMaxDy()));

        // 按壳层从近到远轮询每具尸体：shell=0/1 必先把每具尸体紧贴脚下与身旁的方块填好
        for (int shell = 0; shell <= maxShell; shell++) {
            for (double[] center : corpseCenters) {
                if (center == null || center.length < 3
                        || !Double.isFinite(center[0])
                        || !Double.isFinite(center[1])
                        || !Double.isFinite(center[2])) {
                    continue;
                }
                int bx0 = (int) Math.floor(center[0]);
                int by0 = (int) Math.floor(center[1]);
                int bz0 = (int) Math.floor(center[2]);
                int minDy = Math.max(spec.terrainMinDy(), -shell);
                int maxDy = Math.min(spec.terrainMaxDy(), shell);
                int maxXz = Math.min(r, shell);

                for (int dy = minDy; dy <= maxDy; dy++) {
                    int y = by0 + dy;
                    for (int dx = -maxXz; dx <= maxXz; dx++) {
                        int x = bx0 + dx;
                        for (int dz = -maxXz; dz <= maxXz; dz++) {
                            if (Math.max(Math.abs(dy), Math.max(Math.abs(dx), Math.abs(dz))) != shell) {
                                continue;
                            }
                            int z = bz0 + dz;
                            long key = BlockPos.asLong(x, y, z);
                            if (!visitedBlocks.add(key)) {
                                continue;
                            }
                            cursor.set(x, y, z);
                            BlockState state = level.getBlockState(cursor);
                            if (state.isAir()) {
                                continue;
                            }
                            VoxelShape shape = state.getCollisionShape(level, cursor);
                            if (shape.isEmpty()) {
                                continue;
                            }
                            if (!isExposedBlock(level, x, y, z, shape, neighborProbe)) {
                                continue;
                            }
                            for (AABB box : shape.toAabbs()) {
                                if (out.size() + 6 > maxFloats) {
                                    return toPrimitiveArray(out);
                                }
                                out.add((float) (x + box.minX - anchorX));
                                out.add((float) (y + box.minY - anchorY));
                                out.add((float) (z + box.minZ - anchorZ));
                                out.add((float) (x + box.maxX - anchorX));
                                out.add((float) (y + box.maxY - anchorY));
                                out.add((float) (z + box.maxZ - anchorZ));
                            }
                        }
                    }
                }
            }
        }
        return toPrimitiveArray(out);
    }

    private static boolean isExposedBlock(
            Level level,
            int x,
            int y,
            int z,
            VoxelShape shape,
            BlockPos.MutableBlockPos probe
    ) {
        if (!Block.isShapeFullBlock(shape)) {
            return true;
        }
        return !isFullNeighbor(level, probe.set(x, y + 1, z))
                || !isFullNeighbor(level, probe.set(x, y - 1, z))
                || !isFullNeighbor(level, probe.set(x + 1, y, z))
                || !isFullNeighbor(level, probe.set(x - 1, y, z))
                || !isFullNeighbor(level, probe.set(x, y, z + 1))
                || !isFullNeighbor(level, probe.set(x, y, z - 1));
    }

    private static boolean isFullNeighbor(Level level, BlockPos pos) {
        BlockState neighbor = level.getBlockState(pos);
        if (neighbor.isAir()) {
            return false;
        }
        return Block.isShapeFullBlock(neighbor.getCollisionShape(level, pos));
    }

    /**
     * 收集附近活体实体的运动学碰撞胶囊，打包为 [cx,cy,cz,radius,halfHeight,vx,vy,vz,...]（相对锚点）。
     *
     * <p>低档位优先同步玩家（可含刚复活的活体玩家）；中/高档位同步全部活体玩家与生物，
     * 从而支持玩家或生物用身体推动任何布娃娃（包括已死亡尚未复活玩家的布娃娃）。
     */
    public static float[] collectEntityCapsules(
            Level level,
            Collection<double[]> activeCorpseCenters,
            Set<? extends Entity> ignoredEntities,
            double anchorX,
            double anchorY,
            double anchorZ,
            TierSpec spec
    ) {
        if (level == null || activeCorpseCenters == null || activeCorpseCenters.isEmpty() || spec == null) {
            return EMPTY_FLOATS;
        }
        double minX = Double.POSITIVE_INFINITY;
        double minY = Double.POSITIVE_INFINITY;
        double minZ = Double.POSITIVE_INFINITY;
        double maxX = Double.NEGATIVE_INFINITY;
        double maxY = Double.NEGATIVE_INFINITY;
        double maxZ = Double.NEGATIVE_INFINITY;
        for (double[] c : activeCorpseCenters) {
            if (c == null || c.length < 3) {
                continue;
            }
            minX = Math.min(minX, c[0]);
            minY = Math.min(minY, c[1]);
            minZ = Math.min(minZ, c[2]);
            maxX = Math.max(maxX, c[0]);
            maxY = Math.max(maxY, c[1]);
            maxZ = Math.max(maxZ, c[2]);
        }
        if (!Double.isFinite(minX)) {
            return EMPTY_FLOATS;
        }
        double r = spec.entitySearchRadius();
        AABB searchArea = new AABB(minX - r, minY - r, minZ - r, maxX + r, maxY + r, maxZ + r);
        List<Entity> candidates = level.getEntities((Entity) null, searchArea, entity -> {
            if (!(entity instanceof LivingEntity living)) {
                return false;
            }
            if (living.isRemoved() || !living.isAlive() || living.isSpectator()) {
                return false;
            }
            if (ignoredEntities != null && ignoredEntities.contains(living)) {
                return false;
            }
            if (!spec.includeMobs() && !(living instanceof net.minecraft.world.entity.player.Player)) {
                return false;
            }
            return nearestCenterDistanceSq(living.getX(), living.getY() + living.getBbHeight() * 0.5, living.getZ(), activeCorpseCenters)
                    <= r * r;
        });
        if (candidates.isEmpty()) {
            return EMPTY_FLOATS;
        }
        if (candidates.size() > spec.maxEntities()) {
            candidates.sort(Comparator.comparingDouble(
                    e -> nearestCenterDistanceSq(e.getX(), e.getY() + e.getBbHeight() * 0.5, e.getZ(), activeCorpseCenters)));
            candidates = candidates.subList(0, spec.maxEntities());
        }

        float[] result = new float[candidates.size() * 8];
        int idx = 0;
        for (Entity entity : candidates) {
            float halfW = Math.max(0.18f, entity.getBbWidth() * 0.52f);
            float halfH = Math.max(0.20f, entity.getBbHeight() * 0.50f);
            double cx = entity.getX() - anchorX;
            double cy = entity.getY() + halfH - anchorY;
            double cz = entity.getZ() - anchorZ;

            // 客户端远端玩家与生物的 getDeltaMovement() 常为零，优先与位置差分取较大趋势速度
            Vec3 dm = entity.getDeltaMovement();
            double stepVx = (entity.getX() - entity.xo) * 20.0;
            double stepVy = (entity.getY() - entity.yo) * 20.0;
            double stepVz = (entity.getZ() - entity.zo) * 20.0;
            double dmVx = dm.x * 20.0;
            double dmVy = dm.y * 20.0;
            double dmVz = dm.z * 20.0;
            double vx = Math.abs(stepVx) >= Math.abs(dmVx) ? stepVx : dmVx;
            double vy = Math.abs(stepVy) >= Math.abs(dmVy) ? stepVy : dmVy;
            double vz = Math.abs(stepVz) >= Math.abs(dmVz) ? stepVz : dmVz;

            result[idx++] = (float) cx;
            result[idx++] = (float) cy;
            result[idx++] = (float) cz;
            result[idx++] = halfW;
            result[idx++] = Math.max(0.15f, halfH - halfW * 0.5f);
            result[idx++] = clampSpeed(vx);
            result[idx++] = clampSpeed(vy);
            result[idx++] = clampSpeed(vz);
        }
        return result;
    }

    /** 流体采样接口（与 Minecraft Level 解耦以便单元测试纯流体算式）。 */
    @FunctionalInterface
    public interface FluidSampler {
        /**
         * @return 4-element [fluidSurfaceWorldYOrNaN, flowX, flowY, flowZ]，非液体返回 null。
         */
        double[] sampleFluid(double worldX, double worldY, double worldZ);
    }

    /** Level 标准流体采样适配器。 */
    public static FluidSampler levelFluidSampler(Level level) {
        BlockPos.MutableBlockPos pos = new BlockPos.MutableBlockPos();
        return (wx, wy, wz) -> {
            pos.set(Math.floor(wx), Math.floor(wy), Math.floor(wz));
            FluidState fluid = level.getFluidState(pos);
            if (fluid.isEmpty()) {
                return null;
            }
            float h = fluid.getHeight(level, pos);
            if (!Float.isFinite(h) || h <= 0.0f) {
                return null;
            }
            double surfaceY = pos.getY() + h;
            Vec3 flow = fluid.getFlow(level, pos);
            return new double[]{surfaceY, flow.x, flow.y, flow.z};
        };
    }

    /**
     * 计算当前帧对单个布娃娃各部位的流体浮力/水流冲量（每部位 4 float: [partIndex, dvx, dvy, dvz]）。
     *
     * @param prevPartPosLen48 可选的上一 tick 部位相对坐标 [x,y,z]*16（方法会就地刷新为本帧坐标）
     * @param hasPrevPos 是否已有上一帧位置（首次采样不估算速度差，只施加纯浮力/推力）
     */
    public static float[] computeWaterImpulses(
            float[] partPos4,
            int partCount,
            float[] prevPartPosLen48,
            boolean hasPrevPos,
            double anchorX,
            double anchorY,
            double anchorZ,
            TierSpec spec,
            FluidSampler sampler
    ) {
        if (partPos4 == null || partCount <= 0 || spec == null || sampler == null) {
            return EMPTY_FLOATS;
        }
        int clampedCount = Math.min(partCount, partPos4.length / 4);
        if (clampedCount <= 0) {
            return EMPTY_FLOATS;
        }

        // 记录已采集的每个部位流场结果：[partIdx] -> [surfaceY, flowX, flowY, flowZ] 或 null
        double[][] probeResults = new double[16][];
        if (spec.waterProbeCount() <= 1) {
            // 低档：仅采核心部位（优先 part 0 骨盆，否则取第一个可用部位），将流体向量均匀映射到所有部位
            double[] singleSample = null;
            int coreIdx = findEntryIndexForPart(partPos4, clampedCount, 0);
            if (coreIdx < 0) {
                coreIdx = 0;
            }
            float rx = partPos4[coreIdx * 4 + 1];
            float ry = partPos4[coreIdx * 4 + 2];
            float rz = partPos4[coreIdx * 4 + 3];
            singleSample = sampler.sampleFluid(anchorX + rx, anchorY + ry, anchorZ + rz);
            if (singleSample == null) {
                // 下探半格水深，避免刚漂到水面之上就丢失浮力
                singleSample = sampler.sampleFluid(anchorX + rx, anchorY + ry - 0.12, anchorZ + rz);
            }
            if (singleSample != null) {
                for (int i = 0; i < 16; i++) {
                    probeResults[i] = singleSample;
                }
            }
        } else if (spec.waterProbeCount() <= 5) {
            // 中档：采 5 个核心躯干与肢根，并映射到各自子肢体
            int[] sampleParts = {0, 1, 3, 10, 13};
            for (int targetPart : sampleParts) {
                int entry = findEntryIndexForPart(partPos4, clampedCount, targetPart);
                if (entry < 0) {
                    continue;
                }
                double wx = anchorX + partPos4[entry * 4 + 1];
                double wy = anchorY + partPos4[entry * 4 + 2];
                double wz = anchorZ + partPos4[entry * 4 + 3];
                double[] hit = sampler.sampleFluid(wx, wy, wz);
                if (hit == null) {
                    hit = sampler.sampleFluid(wx, wy - 0.12, wz);
                }
                if (hit != null) {
                    assignMediumClusterFluid(probeResults, targetPart, hit);
                }
            }
        } else {
            // 高档：全 16 部位逐一采样
            for (int i = 0; i < clampedCount; i++) {
                int partIdx = Math.round(partPos4[i * 4]);
                if (partIdx < 0 || partIdx >= 16) {
                    continue;
                }
                double wx = anchorX + partPos4[i * 4 + 1];
                double wy = anchorY + partPos4[i * 4 + 2];
                double wz = anchorZ + partPos4[i * 4 + 3];
                double[] hit = sampler.sampleFluid(wx, wy, wz);
                if (hit == null) {
                    hit = sampler.sampleFluid(wx, wy - 0.12, wz);
                }
                probeResults[partIdx] = hit;
            }
        }

        List<Float> impulses = null;
        for (int i = 0; i < clampedCount; i++) {
            int partIdx = Math.round(partPos4[i * 4]);
            if (partIdx < 0 || partIdx >= 16) {
                continue;
            }
            float rx = partPos4[i * 4 + 1];
            float ry = partPos4[i * 4 + 2];
            float rz = partPos4[i * 4 + 3];

            double estVx = 0.0;
            double estVy = 0.0;
            double estVz = 0.0;
            if (prevPartPosLen48 != null && (partIdx * 3 + 2) < prevPartPosLen48.length) {
                int base = partIdx * 3;
                if (hasPrevPos) {
                    estVx = (rx - prevPartPosLen48[base]) / TICK_DT;
                    estVy = (ry - prevPartPosLen48[base + 1]) / TICK_DT;
                    estVz = (rz - prevPartPosLen48[base + 2]) / TICK_DT;
                }
                prevPartPosLen48[base] = rx;
                prevPartPosLen48[base + 1] = ry;
                prevPartPosLen48[base + 2] = rz;
            }

            double[] fluid = probeResults[partIdx];
            if (fluid == null) {
                continue;
            }
            double surfaceY = fluid[0];
            double worldPartY = anchorY + ry;
            double depth = surfaceY - (worldPartY - FLUID_PROBE_DEPTH_TOLERANCE);
            if (depth <= 0.0) {
                continue;
            }
            double submerged = Math.min(1.0, depth / FLUID_SUBMERGE_SPAN);

            // 垂直浮力 + 水阻尼：在接近液面处轻轻托浮并吸收下砸速度，避免在水面来回弹跳
            double buoyantImpulse = GRAVITY_COMPENSATION * submerged * TICK_DT;
            double verticalDamp = hasPrevPos ? -estVy * 0.30 * submerged : 0.0;
            double dvy = buoyantImpulse + verticalDamp;

            // 水平水流推动：按目标流速趋近，保证顺流飘走而不会在原地无限加速
            double flowX = fluid[1];
            double flowZ = fluid[3];
            double flowLen = Math.hypot(flowX, flowZ);
            double dvx = 0.0;
            double dvz = 0.0;
            if (flowLen > 1e-4) {
                double streamSpeed = 1.65 + Math.min(flowLen, 1.5) * 0.75;
                double targetVx = (flowX / flowLen) * streamSpeed;
                double targetVz = (flowZ / flowLen) * streamSpeed;
                double followGain = 0.24 * submerged;
                dvx = (targetVx - (hasPrevPos ? estVx : 0.0)) * followGain;
                dvz = (targetVz - (hasPrevPos ? estVz : 0.0)) * followGain;
            } else if (hasPrevPos) {
                // 静水水平阻尼，减缓尸体水下无摩擦滑行
                dvx = -estVx * 0.14 * submerged;
                dvz = -estVz * 0.14 * submerged;
            }

            if (dvx * dvx + dvy * dvy + dvz * dvz > 1e-6) {
                if (impulses == null) {
                    impulses = new ArrayList<>(clampedCount * 4);
                }
                impulses.add((float) partIdx);
                impulses.add((float) dvx);
                impulses.add((float) dvy);
                impulses.add((float) dvz);
            }
        }
        return impulses == null ? EMPTY_FLOATS : toPrimitiveArray(impulses);
    }

    private static void assignMediumClusterFluid(double[][] results, int repPart, double[] hit) {
        switch (repPart) {
            case 0 -> results[0] = hit;
            case 1 -> {
                for (int p : new int[]{1, 2, 4, 5, 6, 7, 8, 9}) {
                    results[p] = hit;
                }
            }
            case 3 -> results[3] = hit;
            case 10 -> {
                results[10] = hit;
                results[11] = hit;
                results[12] = hit;
            }
            case 13 -> {
                results[13] = hit;
                results[14] = hit;
                results[15] = hit;
            }
            default -> {
            }
        }
    }

    private static int findEntryIndexForPart(float[] partPos4, int count, int targetPart) {
        for (int i = 0; i < count; i++) {
            if (Math.round(partPos4[i * 4]) == targetPart) {
                return i;
            }
        }
        return -1;
    }

    private static double nearestCenterDistanceSq(double x, double y, double z, Collection<double[]> centers) {
        double best = Double.POSITIVE_INFINITY;
        for (double[] c : centers) {
            if (c == null || c.length < 3) {
                continue;
            }
            double dx = x - c[0];
            double dy = y - c[1];
            double dz = z - c[2];
            double dSq = dx * dx + dy * dy + dz * dz;
            if (dSq < best) {
                best = dSq;
            }
        }
        return best;
    }

    private static float clampSpeed(double v) {
        if (!Double.isFinite(v)) {
            return 0.0f;
        }
        return (float) Math.max(-16.0, Math.min(16.0, v));
    }

    private static float[] toPrimitiveArray(List<Float> list) {
        float[] arr = new float[list.size()];
        for (int i = 0; i < list.size(); i++) {
            arr[i] = list.get(i);
        }
        return arr;
    }
}
