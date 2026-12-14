package com.shiroha.mmdskin.client.model;

import com.shiroha.mmdskin.bridge.runtime.NativeAnimationPort;
import com.shiroha.mmdskin.bridge.runtime.NativeModelLoadPort;
import com.shiroha.mmdskin.bridge.runtime.NativeModelMatrixPort;
import com.shiroha.mmdskin.bridge.runtime.NativeModelPort;
import com.shiroha.mmdskin.client.draw.FrameRenderQueue;
import com.shiroha.mmdskin.client.frame.MmdFrameUpdater;
import com.shiroha.mmdskin.scene.client.ScenePlacement;
import com.shiroha.mmdskin.scene.client.SceneRenderContributor;
import com.shiroha.mmdskin.scene.client.SceneSession;
import org.junit.jupiter.api.Test;

import java.lang.reflect.Proxy;
import java.time.Clock;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Executor;
import java.util.concurrent.atomic.AtomicLong;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

class ModelRepositoryTest {

    @Test
    void invalidateAllShouldDisposeAllLoadedModelsAndForceFreshReload() {
        AtomicLong nextHandle = new AtomicLong(100L);
        List<Long> deletedHandles = new ArrayList<>();
        List<Long> disposedEvents = new ArrayList<>();

        ModelRepository repository = createRepository(nextHandle, deletedHandles, disposedEvents);
        ModelKey firstKey = new ModelKey("Nahida", "player-1", ModelKey.Usage.ENTITY);
        ModelKey secondKey = new ModelKey("Nahida", "player-2", ModelKey.Usage.ENTITY);

        long h1;
        try (ModelLease lease1 = repository.acquire(firstKey).orElseThrow();
             ModelLease lease2 = repository.acquire(secondKey).orElseThrow()) {
            h1 = lease1.instance().handle();
            assertNotEquals(h1, lease2.instance().handle());
            assertEquals(2, repository.loadedCount());
        }

        repository.invalidateAll();

        assertEquals(0, repository.loadedCount());
        assertEquals(2, deletedHandles.size());
        assertEquals(2, disposedEvents.size());
        assertTrue(deletedHandles.contains(h1));

        try (ModelLease reloaded = repository.acquire(firstKey).orElseThrow()) {
            assertNotEquals(h1, reloaded.instance().handle());
        }
    }

    @Test
    void sceneSessionShouldReacquireFreshModelWhenLeaseReleasedAndRepositoryInvalidated() {
        AtomicLong nextHandle = new AtomicLong(200L);
        List<Long> deletedHandles = new ArrayList<>();
        List<Long> disposedEvents = new ArrayList<>();
        ModelRepository repository = createRepository(nextHandle, deletedHandles, disposedEvents);

        SceneSession scene = new SceneSession(
                repository,
                new SceneRenderContributor(new FrameRenderQueue(), new MmdFrameUpdater()));
        scene.place(new ScenePlacement("Nahida", 0.0, 64.0, 0.0, 0.0f));
        assertTrue(scene.isActive());

        scene.releaseLease();
        repository.invalidateAll();
        assertFalse(scene.isActive());
        assertEquals("Nahida", scene.modelName());

        scene.tick();
        assertTrue(scene.isActive());
        assertEquals(1, deletedHandles.size());
        scene.remove();
    }

    private static ModelRepository createRepository(
            AtomicLong nextHandle,
            List<Long> deletedHandles,
            List<Long> disposedEvents) {
        NativeModelLoadPort loadPort = noopProxy(NativeModelLoadPort.class, (method, args) -> {
            if ("loadModel".equals(method.getName())) {
                return nextHandle.getAndIncrement();
            }
            return defaultReturnValue(method.getReturnType());
        });
        NativeAnimationPort animPort = noopProxy(NativeAnimationPort.class,
                (method, args) -> defaultReturnValue(method.getReturnType()));
        NativeModelPort modelPort = noopProxy(NativeModelPort.class, (method, args) -> {
            if ("deleteModel".equals(method.getName()) && args != null && args.length == 1) {
                deletedHandles.add((Long) args[0]);
            }
            return defaultReturnValue(method.getReturnType());
        });
        NativeModelMatrixPort matrixPort = noopProxy(NativeModelMatrixPort.class,
                (method, args) -> defaultReturnValue(method.getReturnType()));
        Executor directExecutor = Runnable::run;
        return new ModelRepository(
                loadPort,
                animPort,
                modelPort,
                matrixPort,
                directExecutor,
                Clock.systemUTC(),
                Duration.ofSeconds(5),
                disposedEvents::add,
                handle -> null,
                name -> new ModelSource(name, name + "/model.pmx", name, NativeModelLoadPort.Format.PMX));
    }

    @FunctionalInterface
    private interface MethodHandler {
        Object invoke(java.lang.reflect.Method method, Object[] args);
    }

    @SuppressWarnings("unchecked")
    private static <T> T noopProxy(Class<T> iface, MethodHandler handler) {
        return (T) Proxy.newProxyInstance(
                iface.getClassLoader(),
                new Class<?>[]{iface},
                (proxy, method, args) -> handler.invoke(method, args));
    }

    private static Object defaultReturnValue(Class<?> returnType) {
        if (returnType == boolean.class) return false;
        if (returnType == int.class) return 0;
        if (returnType == long.class) return 0L;
        if (returnType == float.class) return 0.0f;
        if (returnType == double.class) return 0.0d;
        return null;
    }
}
