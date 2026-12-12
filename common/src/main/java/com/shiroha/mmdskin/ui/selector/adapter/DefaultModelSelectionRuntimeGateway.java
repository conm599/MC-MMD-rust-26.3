// 负责在本地模型选择完成后同步网络状态并失效旧实例。
package com.shiroha.mmdskin.ui.selector.adapter;

import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.config.UIConstants;
import com.shiroha.mmdskin.player.model.PlayerModelResolver;
import com.shiroha.mmdskin.player.sync.PlayerModelOverrideRegistry;
import com.shiroha.mmdskin.ui.network.ModelSelectorNetworkHandler;
import com.shiroha.mmdskin.ui.selector.port.ModelSelectionRuntimeGateway;
import net.minecraft.client.Minecraft;

public class DefaultModelSelectionRuntimeGateway implements ModelSelectionRuntimeGateway {
    @Override
    public void afterLocalModelSelection(String modelName) {
        Minecraft minecraft = Minecraft.getInstance();
        if (minecraft.player != null) {
            // 若本地玩家先前在「本地指定玩家模型」里固定过自己，主动在模型选择器切换时解除该本地覆盖，
            // 否则 PlayerModelSyncManager 仍会优先命中旧覆盖导致怎么切换都回弹回旧模型。
            PlayerModelOverrideRegistry.removeOverride(
                    minecraft.player.getGameProfile().name(), minecraft.player.getUUID());
            String displayName = minecraft.player.getName().getString();
            if (!displayName.equals(minecraft.player.getGameProfile().name())) {
                PlayerModelOverrideRegistry.removeOverride(displayName, minecraft.player.getUUID());
            }
        }

        ModelSelectorNetworkHandler.getInstance().syncModelSelection(modelName);

        if (minecraft.player == null) {
            return;
        }

        MmdClientRenderRuntime runtime = MmdClientRenderRuntime.current();
        runtime.models().invalidateOwner(PlayerModelResolver.getCacheKey(minecraft.player));
        if (modelName == null || modelName.isEmpty() || UIConstants.DEFAULT_MODEL_NAME.equals(modelName)) {
            runtime.firstPerson().reset();
        }
    }
}
