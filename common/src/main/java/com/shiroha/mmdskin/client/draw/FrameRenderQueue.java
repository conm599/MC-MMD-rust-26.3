// 负责收集、排序并在批处理边界统一提交 MMD 绘制请求。
package com.shiroha.mmdskin.client.draw;

import com.shiroha.mmdskin.client.metrics.FrameQueueMetricsPort;
import com.shiroha.mmdskin.config.ConfigManager;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Objects;

public final class FrameRenderQueue implements FrameQueueMetricsPort {
    /**
     * 绘制顺序：不透明在前，透明按由远到近。
     *
     * <p>透明体必须最后画且由远及近（近的盖住远的），否则半透明混合会错。
     */
    private static final Comparator<QueuedRequest> DRAW_ORDER = Comparator
            .comparing((QueuedRequest queued) -> queued.request.transparent())
            .thenComparing((QueuedRequest queued) -> queued.request.transparent()
                    ? -queued.request.snapshot().cameraDistanceSquared()
                    : 0.0D)
            .thenComparingLong(QueuedRequest::sequence);

    /**
     * 截断用的排序：按距离升序（近的优先）。
     *
     * <p>单独一套排序键的原因：{@link #DRAW_ORDER} 里不透明模型的距离键是 0，
     * 直接"排序后取前 N 个"会按入队顺序砍掉不透明模型，而不是砍掉远处那些
     * 根本看不清的模型——那样既没省到开销又丢了近处的画面。
     */
    private static final Comparator<QueuedRequest> NEAREST_FIRST = Comparator
            .comparingDouble((QueuedRequest queued) -> queued.request.snapshot().cameraDistanceSquared())
            .thenComparingLong(QueuedRequest::sequence);

    /**
     * 超限截断顺序：活人玩家/普通实体永远优先于尸体；同为尸体时，镜头前方或近身先于明确在镜头背后的；同类再按距离升序（近的优先）。
     * 防止满地尸体占满可见上限时把活人玩家挤掉，也避免镜头背后的尸体挤掉视野内可见尸体（转身才闪现）。
     */
    private static final Comparator<QueuedRequest> TRUNCATE_ORDER = Comparator
            .comparing(FrameRenderQueue::isCorpse)
            .thenComparing((QueuedRequest queued) -> !queued.inCameraView())
            .thenComparing(NEAREST_FIRST);

    private final List<QueuedRequest> requests = new ArrayList<>();
    private long nextSequence;

    public void enqueue(MmdDrawRequest request) {
        enqueue(request, null, true);
    }

    public void enqueue(MmdDrawRequest request, AutoCloseable frameLease) {
        enqueue(request, frameLease, true);
    }

    public void enqueue(MmdDrawRequest request, AutoCloseable frameLease, boolean inCameraView) {
        requests.add(new QueuedRequest(
                Objects.requireNonNull(request, "request"), nextSequence++, frameLease, inCameraView));
    }

    @Override
    public int size() {
        return requests.size();
    }

    public void clear() {
        requests.forEach(QueuedRequest::closeLease);
        requests.clear();
        nextSequence = 0L;
    }

    public DrainedBatch drainOrdered() {
        if (requests.isEmpty()) {
            return DrainedBatch.EMPTY;
        }
        List<QueuedRequest> queued = new ArrayList<>(requests);
        List<MmdDrawRequest> ordered = selectVisible(queued).stream()
                .map(QueuedRequest::request)
                .toList();
        requests.clear();
        nextSequence = 0L;
        return new DrainedBatch(ordered, queued);
    }

    public void flush(MmdDrawDevice device) {
        Objects.requireNonNull(device, "device");
        DrainedBatch batch = drainOrdered();
        if (batch.ordered().isEmpty() && batch.leases().isEmpty()) {
            return;
        }
        try {
            if (!batch.ordered().isEmpty()) {
                device.draw(batch.ordered());
            }
        } finally {
            batch.closeLeases();
        }
    }

    public record DrainedBatch(List<MmdDrawRequest> ordered, List<QueuedRequest> leases) {
        public static final DrainedBatch EMPTY = new DrainedBatch(List.of(), List.of());

        public void closeLeases() {
            for (QueuedRequest queued : leases) {
                queued.closeLease();
            }
        }
    }

    /**
     * 每帧可见模型数上限（{@code maxVisibleModelsPerFrame}）：只提交最近的 N 个。
     *
     * <p>选取按距离升序（留下最近的），画的时候透明体仍按原有优先级处理
     * （不透明先画、透明由远到近）——截断不能把半透明模型挪到不透明模型前面，
     * 否则混合顺序就错了。
     */
    private static List<QueuedRequest> selectVisible(List<QueuedRequest> queued) {
        int limit = ConfigManager.getMaxVisibleModelsPerFrame();
        List<QueuedRequest> selected = queued;
        if (limit > 0 && queued.size() > limit) {
            List<QueuedRequest> nearest = new ArrayList<>(queued);
            nearest.sort(TRUNCATE_ORDER);
            selected = new ArrayList<>(nearest.subList(0, limit));
        }
        selected.sort(DRAW_ORDER);
        return selected;
    }

    private static boolean isCorpse(QueuedRequest queued) {
        var key = queued.request.snapshot().modelKey();
        return key != null && key.ownerId() != null && key.ownerId().startsWith("corpse:");
    }

    private record QueuedRequest(MmdDrawRequest request, long sequence, AutoCloseable frameLease, boolean inCameraView) {
        private void closeLease() {
            if (frameLease == null) {
                return;
            }
            try {
                frameLease.close();
            } catch (Exception exception) {
                throw new IllegalStateException("failed to release frame model lease", exception);
            }
        }
    }
}
