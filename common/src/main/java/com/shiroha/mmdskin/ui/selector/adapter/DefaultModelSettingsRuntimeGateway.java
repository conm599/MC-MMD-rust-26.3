// 负责把已保存的模型设置应用到当前本地 Model Instance。
package com.shiroha.mmdskin.ui.selector.adapter;

import com.shiroha.mmdskin.bridge.NativePortAdapters;
import com.shiroha.mmdskin.bridge.runtime.NativeModelPort;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.config.ModelConfigData;
import com.shiroha.mmdskin.ui.selector.port.ModelSettingsRuntimeGateway;

public class DefaultModelSettingsRuntimeGateway implements ModelSettingsRuntimeGateway {
    private final NativeModelPort nativeModels = NativePortAdapters.model();

    @Override
    public void applyConfigIfSelected(String modelName, ModelConfigData config) {
        if (modelName == null || modelName.isEmpty() || config == null) {
            return;
        }
        MmdClientRenderRuntime runtime = MmdClientRenderRuntime.currentIfInstalled().orElse(null);
        if (runtime == null) {
            return;
        }
        // 同步更新全部同名已加载实例（涵盖 ENTITY、FIRST_PERSON、SCENE 等全部 Usage），
        // 避免保存缩放或手持物缩放后第一人称挥手/渲染仍停留在旧配置。
        runtime.models().forEachLoadedModel(modelName, model -> {
            model.applyModelConfig(config);
            long handle = model.handle();
            nativeModels.setEyeTrackingEnabled(handle, config.eyeTrackingEnabled);
            nativeModels.setEyeMaxAngle(handle, config.eyeMaxAngle);
        });
    }
}
