/* 文件职责：构建 NeoForge 侧模组配置界面并同步运行时配置。 */
package com.shiroha.mmdskin.neoforge.config;

import com.shiroha.mmdskin.bridge.NativePortAdapters;
import com.shiroha.mmdskin.asset.catalog.ModelInfo;
import com.shiroha.mmdskin.client.MmdClientRenderRuntime;
import com.shiroha.mmdskin.config.ConfigData;
import com.shiroha.mmdskin.config.ConfigManager;
import com.shiroha.mmdskin.config.UIConstants;
import com.shiroha.mmdskin.debug.client.RapidDeathTestController;
import com.shiroha.mmdskin.neoforge.render.MobReplacementTargets;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import me.shedaniel.clothconfig2.api.AbstractConfigListEntry;
import me.shedaniel.clothconfig2.api.ConfigBuilder;
import me.shedaniel.clothconfig2.api.ConfigCategory;
import me.shedaniel.clothconfig2.api.ConfigEntryBuilder;
import me.shedaniel.clothconfig2.api.Requirement;
import me.shedaniel.clothconfig2.gui.entries.BooleanListEntry;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;
import org.apache.logging.log4j.LogManager;
import org.apache.logging.log4j.Logger;

public final class ModConfigScreen {
    private static final Logger LOGGER = LogManager.getLogger();
    private static final int COLOR_INFO = 0xFF8A8A8A;

    private ModConfigScreen() {
    }

    public static Screen create(Screen parent) {
        ConfigData data = MmdSkinConfig.getData();

        ConfigBuilder builder = ConfigBuilder.create()
            .setParentScreen(parent)
            .setTitle(Component.translatable("gui.mmdskin.mod_settings.title"));
        ConfigEntryBuilder entryBuilder = builder.entryBuilder();

        buildRenderCategory(builder, entryBuilder, data);
        buildPerformanceCategory(builder, entryBuilder, data);
        buildToonCategory(builder, entryBuilder, data);
        buildPhysicsCategory(builder, entryBuilder, data);
        buildDebugCategory(builder, entryBuilder, data);
        buildVrCategory(builder, entryBuilder, data);
        buildMobReplacementCategory(builder, entryBuilder, data);
        buildRagdollCategory(builder, entryBuilder, data);

        builder.setSavingRunnable(() -> saveConfig(data));
        return builder.build();
    }

    private static void buildRenderCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.render"));

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.lighting"), data.lightingEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.lighting.tooltip"))
            .setSaveConsumer(value -> data.lightingEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.gpu_skinning"), data.gpuSkinningEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.gpu_skinning.tooltip"))
            .setSaveConsumer(value -> data.gpuSkinningEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.first_person_model"), data.firstPersonModelEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.first_person_model.tooltip"))
            .setSaveConsumer(value -> data.firstPersonModelEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.first_person_head_follow"), data.firstPersonHeadFollowEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.first_person_head_follow.tooltip"))
            .setSaveConsumer(value -> data.firstPersonHeadFollowEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startTextDescription(Component.translatable("gui.mmdskin.mod_settings.first_person_head_follow.warning"))
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(
                Component.translatable("gui.mmdskin.mod_settings.first_person_camera_forward_offset"),
                Math.round(data.firstPersonCameraForwardOffset * 1000.0F),
                -100, 500)
            .setDefaultValue(0)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.first_person_camera_forward_offset.tooltip"))
            .setTextGetter(value -> Component.literal(String.format(Locale.ROOT, "%.3f", value.intValue() / 1000.0F)))
            .setSaveConsumer(value -> data.firstPersonCameraForwardOffset = value.intValue() / 1000.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(
                Component.translatable("gui.mmdskin.mod_settings.first_person_camera_vertical_offset"),
                Math.round(data.firstPersonCameraVerticalOffset * 1000.0F),
                -500, 500)
            .setDefaultValue(0)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.first_person_camera_vertical_offset.tooltip"))
            .setTextGetter(value -> Component.literal(String.format(Locale.ROOT, "%.3f", value.intValue() / 1000.0F)))
            .setSaveConsumer(value -> data.firstPersonCameraVerticalOffset = value.intValue() / 1000.0F)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(
                Component.translatable("gui.mmdskin.mod_settings.model_height_arm_reach"),
                ConfigManager.isModelHeightArmReachEnabled())
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.model_height_arm_reach.tooltip"))
            .setSaveConsumer(ConfigManager::setModelHeightArmReachEnabled)
            .build());
    }

    private static void buildPerformanceCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.performance"));

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.model_pool_max"), data.modelPoolMaxCount, 5, 100)
            .setDefaultValue(20)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.model_pool_max.tooltip"))
            .setSaveConsumer(value -> data.modelPoolMaxCount = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.texture_cache_budget"), data.textureCacheBudgetMB, 64, 1024)
            .setDefaultValue(256)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.texture_cache_budget.tooltip"))
            .setTextGetter(value -> Component.literal(value + " MB"))
            .setSaveConsumer(value -> data.textureCacheBudgetMB = value)
            .build());

        List<AbstractConfigListEntry> runtimeEntries = new ArrayList<>();
        runtimeEntries.add(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.performance_profiling"), data.performanceProfilingEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.performance_profiling.tooltip"))
            .setSaveConsumer(value -> data.performanceProfilingEnabled = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.performance_log_interval"), data.performanceLogIntervalSeconds, 1, 60)
            .setDefaultValue(5)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.performance_log_interval.tooltip"))
            .setTextGetter(value -> Component.literal(value + "s"))
            .setSaveConsumer(value -> data.performanceLogIntervalSeconds = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.max_visible_models"), data.maxVisibleModelsPerFrame, 1, 50)
            .setDefaultValue(10)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.max_visible_models.tooltip"))
            .setSaveConsumer(value -> data.maxVisibleModelsPerFrame = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.animation_lod_medium_distance"), Math.round(data.animationLodMediumDistance), 0, 128)
            .setDefaultValue(24)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.animation_lod_medium_distance.tooltip"))
            .setTextGetter(value -> Component.literal(value + "m"))
            .setSaveConsumer(value -> data.animationLodMediumDistance = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.animation_lod_far_distance"), Math.round(data.animationLodFarDistance), 0, 192)
            .setDefaultValue(48)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.animation_lod_far_distance.tooltip"))
            .setTextGetter(value -> Component.literal(value + "m"))
            .setSaveConsumer(value -> data.animationLodFarDistance = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.animation_lod_medium_interval"), data.animationLodMediumUpdateInterval, 1, 10)
            .setDefaultValue(2)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.animation_lod_medium_interval.tooltip"))
            .setTextGetter(value -> Component.literal(value + "f"))
            .setSaveConsumer(value -> data.animationLodMediumUpdateInterval = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.animation_lod_far_interval"), data.animationLodFarUpdateInterval, 1, 20)
            .setDefaultValue(4)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.animation_lod_far_interval.tooltip"))
            .setTextGetter(value -> Component.literal(value + "f"))
            .setSaveConsumer(value -> data.animationLodFarUpdateInterval = value)
            .build());
        runtimeEntries.add(entryBuilder
            .startTextDescription(Component.translatable("gui.mmdskin.mod_settings.performance_runtime_note"))
            .setColor(COLOR_INFO)
            .build());

        category.addEntry(entryBuilder
            .startSubCategory(Component.translatable("gui.mmdskin.mod_settings.performance_runtime_group"), runtimeEntries)
            .setExpanded(true)
            .build());
    }

    private static void buildToonCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.toon"));

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.toon_enabled"), data.toonRenderingEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_enabled.tooltip"))
            .setSaveConsumer(value -> data.toonRenderingEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_levels"), data.toonLevels, 2, 5)
            .setDefaultValue(4)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_levels.tooltip"))
            .setSaveConsumer(value -> data.toonLevels = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_rim_power"), Math.round(data.toonRimPower * 10.0F), 1, 100)
            .setDefaultValue(56)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_rim_power.tooltip"))
            .setTextGetter(value -> Component.literal(String.format(Locale.ROOT, "%.1f", value.intValue() / 10.0F)))
            .setSaveConsumer(value -> data.toonRimPower = value.intValue() / 10.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_rim_intensity"), Math.round(data.toonRimIntensity * 100.0F), 0, 100)
            .setDefaultValue(2)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_rim_intensity.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonRimIntensity = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_shadow_r"), Math.round(data.toonShadowR * 100.0F), 0, 100)
            .setDefaultValue(78)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_shadow.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonShadowR = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_shadow_g"), Math.round(data.toonShadowG * 100.0F), 0, 100)
            .setDefaultValue(84)
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonShadowG = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_shadow_b"), Math.round(data.toonShadowB * 100.0F), 0, 100)
            .setDefaultValue(94)
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonShadowB = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_specular_power"), Math.round(data.toonSpecularPower), 1, 128)
            .setDefaultValue(96)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_specular_power.tooltip"))
            .setSaveConsumer(value -> data.toonSpecularPower = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_specular_intensity"), Math.round(data.toonSpecularIntensity * 100.0F), 0, 100)
            .setDefaultValue(2)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_specular_intensity.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonSpecularIntensity = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.toon_outline"), data.toonOutlineEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_outline.tooltip"))
            .setSaveConsumer(value -> data.toonOutlineEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_outline_width"), Math.round(data.toonOutlineWidth * 1000.0F), 1, 100)
            .setDefaultValue(2)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_outline_width.tooltip"))
            .setTextGetter(value -> Component.literal(String.format(Locale.ROOT, "%.3f", value.intValue() / 1000.0F)))
            .setSaveConsumer(value -> data.toonOutlineWidth = value.intValue() / 1000.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_outline_r"), Math.round(data.toonOutlineR * 100.0F), 0, 100)
            .setDefaultValue(6)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.toon_outline_color.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonOutlineR = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_outline_g"), Math.round(data.toonOutlineG * 100.0F), 0, 100)
            .setDefaultValue(8)
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonOutlineG = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.toon_outline_b"), Math.round(data.toonOutlineB * 100.0F), 0, 100)
            .setDefaultValue(12)
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.toonOutlineB = value.intValue() / 100.0F)
            .build());
    }

    private static void buildPhysicsCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.physics"));

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_enabled"), data.physicsEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_enabled.tooltip"))
            .setSaveConsumer(value -> data.physicsEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_gravity"), Math.round(data.physicsGravityY * -1.0F), 10, 200)
            .setDefaultValue(98)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_gravity.tooltip"))
            .setSaveConsumer(value -> data.physicsGravityY = value.intValue() * -1.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_fps"), Math.round(data.physicsFps), 30, 120)
            .setDefaultValue(60)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_fps.tooltip"))
            .setSaveConsumer(value -> data.physicsFps = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(
                Component.translatable("gui.mmdskin.mod_settings.physics_spring_baseline_offset"),
                Math.round(data.physicsSpringBaselineOffset), -45, 60)
            .setDefaultValue(0)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_spring_baseline_offset.tooltip"))
            .setTextGetter(value -> {
                int offset = value.intValue();
                int equivFps = 60 + offset;
                if (offset == 0) {
                    return Component.translatable("gui.mmdskin.mod_settings.physics_spring_baseline_offset.default");
                }
                if (offset < 0) {
                    return Component.translatable("gui.mmdskin.mod_settings.physics_spring_baseline_offset.negative", offset, equivFps);
                }
                return Component.translatable("gui.mmdskin.mod_settings.physics_spring_baseline_offset.positive", "+" + offset, equivFps);
            })
            .setSaveConsumer(value -> data.physicsSpringBaselineOffset = value.floatValue())
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_substeps"), data.physicsMaxSubstepCount, 1, 10)
            .setDefaultValue(5)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_substeps.tooltip"))
            .setSaveConsumer(value -> data.physicsMaxSubstepCount = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_inertia"), Math.round(data.physicsInertiaStrength * 100.0F), 0, 300)
            .setDefaultValue(50)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_inertia.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.physicsInertiaStrength = value.intValue() / 100.0F)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_max_linear_velocity"), Math.round(data.physicsMaxLinearVelocity), 0, 100)
            .setDefaultValue(20)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_max_linear_velocity.tooltip"))
            .setSaveConsumer(value -> data.physicsMaxLinearVelocity = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_max_angular_velocity"), Math.round(data.physicsMaxAngularVelocity), 0, 100)
            .setDefaultValue(20)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_max_angular_velocity.tooltip"))
            .setSaveConsumer(value -> data.physicsMaxAngularVelocity = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_joints_enabled"), data.physicsJointsEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_joints_enabled.tooltip"))
            .setSaveConsumer(value -> data.physicsJointsEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_kinematic_filter"), data.physicsKinematicFilter)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_kinematic_filter.tooltip"))
            .setSaveConsumer(value -> data.physicsKinematicFilter = value)
            .build());

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_debug_log"), data.physicsDebugLog)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_debug_log.tooltip"))
            .setSaveConsumer(value -> data.physicsDebugLog = value)
            .build());

        List<AbstractConfigListEntry> collisionEntries = new ArrayList<>();
        collisionEntries.add(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_arm_avoidance"), data.physicsArmAvoidanceEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_arm_avoidance.tooltip"))
            .setSaveConsumer(value -> data.physicsArmAvoidanceEnabled = value)
            .build());
        collisionEntries.add(entryBuilder
            .startIntSlider(
                Component.translatable("gui.mmdskin.mod_settings.physics_arm_avoidance_distance"),
                Math.round(data.physicsArmAvoidanceDistance * 100.0F),
                -35, 80)
            .setDefaultValue(60)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_arm_avoidance_distance.tooltip"))
            .setTextGetter(value -> Component.literal(String.format(Locale.ROOT, "%.2f", value.intValue() / 100.0F)))
            .setSaveConsumer(value -> data.physicsArmAvoidanceDistance = value.intValue() / 100.0F)
            .build());
        collisionEntries.add(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_cloth_leg_collision"), data.physicsClothLegCollisionEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_cloth_leg_collision.tooltip"))
            .setSaveConsumer(value -> data.physicsClothLegCollisionEnabled = value)
            .build());
        collisionEntries.add(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_global_collision"), data.physicsGlobalCollisionEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_global_collision.tooltip"))
            .setSaveConsumer(value -> data.physicsGlobalCollisionEnabled = value)
            .build());
        collisionEntries.add(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.physics_idle_stabilize"), data.physicsIdleStabilizeEnabled)
            .setDefaultValue(true)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_idle_stabilize.tooltip"))
            .setSaveConsumer(value -> data.physicsIdleStabilizeEnabled = value)
            .build());
        collisionEntries.add(entryBuilder
            .startIntSlider(
                Component.translatable("gui.mmdskin.mod_settings.physics_solver_mode"),
                data.physicsSoftSolverEnabled ? 1 : 0,
                0, 1)
            .setDefaultValue(0)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_solver_mode.tooltip"))
            .setTextGetter(value -> Component.translatable(
                value.intValue() == 1
                    ? "gui.mmdskin.mod_settings.physics_solver_mode.soft"
                    : "gui.mmdskin.mod_settings.physics_solver_mode.standard"))
            .setSaveConsumer(value -> data.physicsSoftSolverEnabled = value.intValue() == 1)
            .build());

        category.addEntry(entryBuilder
            .startSubCategory(Component.translatable("gui.mmdskin.mod_settings.physics_collision_group"), collisionEntries)
            .setExpanded(true)
            .build());

        List<AbstractConfigListEntry> lodEntries = new ArrayList<>();
        lodEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.max_physics_models"), data.maxPhysicsModelsPerFrame, 1, 50)
            .setDefaultValue(10)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.max_physics_models.tooltip"))
            .setSaveConsumer(value -> data.maxPhysicsModelsPerFrame = value)
            .build());
        lodEntries.add(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.physics_lod_distance"), Math.round(data.physicsLodMaxDistance), 0, 128)
            .setDefaultValue(24)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.physics_lod_distance.tooltip"))
            .setTextGetter(value -> Component.literal(value + "m"))
            .setSaveConsumer(value -> data.physicsLodMaxDistance = value)
            .build());

        category.addEntry(entryBuilder
            .startSubCategory(Component.translatable("gui.mmdskin.mod_settings.physics_budget_group"), lodEntries)
            .setExpanded(true)
            .build());
    }

    private static void buildDebugCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.debug"));

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.debug_hud"), data.debugHudEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.debug_hud.tooltip"))
            .setSaveConsumer(value -> data.debugHudEnabled = value)
            .build());

        // 连续死亡压测滑块在正式版设置界面隐藏，底层 RapidDeathTestController 与配置字段保留不动
        // category.addEntry(...) debug_rapid_death_count
    }

    private static void buildVrCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.vr"));

        category.addEntry(entryBuilder
            .startBooleanToggle(Component.translatable("gui.mmdskin.mod_settings.vr_enabled"), data.vrEnabled)
            .setDefaultValue(false)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.vr_enabled.tooltip"))
            .setSaveConsumer(value -> data.vrEnabled = value)
            .build());

        category.addEntry(entryBuilder
            .startIntSlider(Component.translatable("gui.mmdskin.mod_settings.vr_arm_ik_strength"), Math.round(data.vrArmIKStrength * 100.0F), 0, 100)
            .setDefaultValue(100)
            .setTooltip(Component.translatable("gui.mmdskin.mod_settings.vr_arm_ik_strength.tooltip"))
            .setTextGetter(value -> Component.literal(value + "%"))
            .setSaveConsumer(value -> data.vrArmIKStrength = value.intValue() / 100.0F)
            .build());
    }

    private static void buildMobReplacementCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(Component.translatable("gui.mmdskin.mod_settings.category.mob_replacement"));
        category.addEntry(entryBuilder
            .startTextDescription(Component.translatable("gui.mmdskin.mod_settings.mob_replacement.description"))
            .build());

        for (MobReplacementTargets.Target target : MobReplacementTargets.all()) {
            String entityTypeId = target.entityTypeId().toString();
            category.addEntry(new MobReplacementListEntry(
                target,
                getMobReplacementValue(data, entityTypeId),
                value -> saveMobReplacementSelection(data, entityTypeId, value)
            ));
        }
    }

    /**
     * 模型分发分类：自动下载开关与扫描半径。
     *
     * <p>1.20.1 的"模型自动下载"在 26.3 落地为普通配置项（控件与文案照抄 1.20.1）。
     */
    private static void buildDistributionCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(
                Component.translatable("gui.mmdskin.mod_settings.category.distribution"));

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.auto_download_nearby"),
                        data.autoDownloadNearbyModels)
                .setDefaultValue(false)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.auto_download_nearby.tooltip"))
                .setSaveConsumer(value -> data.autoDownloadNearbyModels = value)
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.auto_download_radius"),
                        data.autoDownloadRadius, 16, 128)
                .setDefaultValue(48)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.auto_download_radius.tooltip"))
                .setSaveConsumer(value -> data.autoDownloadRadius = value)
                .build());
    }

    /**
     * 布娃娃分类：开关、尸体保留策略与物理参数。
     *
     * <p>1.20.1 就有这一页，26.3 移植时整页漏掉了 —— 配置项本身（ConfigData 里
     * ragdollEnabled / corpseKeepMode / corpseKeepRadius / corpseKeepSeconds /
     * maxCorpses / ragdollPhysicsKeepSeconds / ragdollJointStrength /
     * hideDeathPoof / hijackDeathScreen / ragdollDeathAnimSeconds）一直都在，
     * 但用户在界面里改不到。控件与文案照抄 1.20.1。
     */
    private static void buildRagdollCategory(ConfigBuilder builder, ConfigEntryBuilder entryBuilder, ConfigData data) {
        ConfigCategory category = builder.getOrCreateCategory(
                Component.translatable("gui.mmdskin.mod_settings.category.ragdoll"));

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_enabled"),
                        data.ragdollEnabled)
                .setDefaultValue(true)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_enabled.tooltip"))
                .setSaveConsumer(value -> data.ragdollEnabled = value)
                .build());

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_random_pose"),
                        data.ragdollRandomPoseEnabled)
                .setDefaultValue(false)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_random_pose.tooltip"))
                .setSaveConsumer(value -> data.ragdollRandomPoseEnabled = value)
                .build());

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_auto_freeze_lod"),
                        data.ragdollAutoFreezeAndLodEnabled)
                .setDefaultValue(false)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_auto_freeze_lod.tooltip"))
                .setSaveConsumer(value -> data.ragdollAutoFreezeAndLodEnabled = value)
                .build());

        BooleanListEntry worldInteractionEntry = entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_world_interaction"),
                        data.ragdollWorldInteractionEnabled)
                .setDefaultValue(false)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_world_interaction.tooltip"))
                .setSaveConsumer(value -> data.ragdollWorldInteractionEnabled = value)
                .build();
        category.addEntry(worldInteractionEntry);

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_world_interaction_tier"),
                        worldInteractionTierIndex(data.ragdollWorldInteractionTier), 0, 2)
                .setDefaultValue(1)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_world_interaction_tier.tooltip"))
                .setTextGetter(value -> Component.translatable(
                        WORLD_INTERACTION_TIER_LABEL_KEYS[Math.max(0, Math.min(2, value.intValue()))]))
                .setRequirement(Requirement.isTrue(worldInteractionEntry))
                .setSaveConsumer(value -> data.ragdollWorldInteractionTier =
                        WORLD_INTERACTION_TIER_VALUES[Math.max(0, Math.min(2, value.intValue()))])
                .build());

        // 这项 Cloth Config 版本没有下拉控件：保留模式用 int 滑条 0-2 映射三种模式
        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_mode"),
                        keepModeIndex(data.corpseKeepMode), 0, 2)
                .setDefaultValue(0)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_mode.tooltip"))
                .setTextGetter(value -> Component.translatable(
                        KEEP_MODE_LABEL_KEYS[Math.max(0, Math.min(2, value.intValue()))]))
                .setSaveConsumer(value -> data.corpseKeepMode =
                        KEEP_MODE_VALUES[Math.max(0, Math.min(2, value.intValue()))])
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_radius"),
                        (int) data.corpseKeepRadius, 8, 256)
                .setDefaultValue(48)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_radius.tooltip"))
                .setTextGetter(value -> Component.translatable(
                        "gui.mmdskin.mod_settings.ragdoll_keep_radius.value", value))
                .setSaveConsumer(value -> data.corpseKeepRadius = value.intValue())
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_seconds"),
                        (int) data.corpseKeepSeconds, 5, 600)
                .setDefaultValue(60)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_keep_seconds.tooltip"))
                .setTextGetter(value -> Component.translatable(
                        "gui.mmdskin.mod_settings.ragdoll_keep_seconds.value", value))
                .setSaveConsumer(value -> data.corpseKeepSeconds = value.intValue())
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_max_corpses"),
                        data.maxCorpses, 1, 64)
                .setDefaultValue(2)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_max_corpses.tooltip"))
                .setSaveConsumer(value -> data.maxCorpses = value)
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_physics_keep_seconds"),
                        Math.max(5, data.ragdollPhysicsKeepSeconds), 5, 3600)
                .setDefaultValue(5)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_physics_keep_seconds.tooltip"))
                .setTextGetter(value -> Component.translatable(
                        "gui.mmdskin.mod_settings.ragdoll_physics_keep_seconds.value", value))
                .setSaveConsumer(value -> data.ragdollPhysicsKeepSeconds = value)
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_joint_strength"),
                        Math.round(data.ragdollJointStrength * 20.0F), 6, 80)
                .setDefaultValue(27)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_joint_strength.tooltip"))
                .setTextGetter(value -> Component.literal(String.format("%.2f", value.intValue() / 20.0F)))
                .setSaveConsumer(value -> data.ragdollJointStrength = value.intValue() / 20.0F)
                .build());

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_hide_poof"),
                        data.hideDeathPoof)
                .setDefaultValue(true)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_hide_poof.tooltip"))
                .setSaveConsumer(value -> data.hideDeathPoof = value)
                .build());

        category.addEntry(entryBuilder
                .startBooleanToggle(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_hijack_death_screen"),
                        data.hijackDeathScreen)
                .setDefaultValue(true)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_hijack_death_screen.tooltip"))
                .setSaveConsumer(value -> data.hijackDeathScreen = value)
                .build());

        category.addEntry(entryBuilder
                .startIntSlider(
                        Component.translatable("gui.mmdskin.mod_settings.ragdoll_death_anim"),
                        Math.round(data.ragdollDeathAnimSeconds * 10.0F), 0, 50)
                .setDefaultValue(0)
                .setTooltip(Component.translatable("gui.mmdskin.mod_settings.ragdoll_death_anim.tooltip"))
                .setTextGetter(value -> value.intValue() == 0
                        ? Component.translatable("gui.mmdskin.mod_settings.ragdoll_death_anim.off")
                        : Component.literal(String.format("%.1fs", value.intValue() / 10.0F)))
                .setSaveConsumer(value -> data.ragdollDeathAnimSeconds = value.intValue() / 10.0F)
                .build());
    }

    /** 尸体保留模式：与 ConfigData.corpseKeepMode 的取值一一对应。 */
    private static final String[] KEEP_MODE_VALUES = {"NEARBY", "SECONDS", "FOREVER"};
    private static final String[] KEEP_MODE_LABEL_KEYS = {
        "gui.mmdskin.mod_settings.ragdoll_keep_mode.nearby",
        "gui.mmdskin.mod_settings.ragdoll_keep_mode.seconds",
        "gui.mmdskin.mod_settings.ragdoll_keep_mode.forever"
    };

    private static int keepModeIndex(String mode) {
        for (int i = 0; i < KEEP_MODE_VALUES.length; i++) {
            if (KEEP_MODE_VALUES[i].equals(mode)) {
                return i;
            }
        }
        return 0;
    }

    /** 世界物理交互性能档位：与 ConfigData.ragdollWorldInteractionTier 一一对应。 */
    private static final String[] WORLD_INTERACTION_TIER_VALUES = {"LOW", "MEDIUM", "HIGH"};
    private static final String[] WORLD_INTERACTION_TIER_LABEL_KEYS = {
        "gui.mmdskin.mod_settings.ragdoll_world_interaction_tier.low",
        "gui.mmdskin.mod_settings.ragdoll_world_interaction_tier.medium",
        "gui.mmdskin.mod_settings.ragdoll_world_interaction_tier.high"
    };

    private static int worldInteractionTierIndex(String tier) {
        for (int i = 0; i < WORLD_INTERACTION_TIER_VALUES.length; i++) {
            if (WORLD_INTERACTION_TIER_VALUES[i].equalsIgnoreCase(tier)) {
                return i;
            }
        }
        return 1;
    }

    static void saveConfig(ConfigData data) {
        int rapidDeathCount = Math.max(0, data.debugRapidDeathCount);
        data.debugRapidDeathCount = 0;
        cleanupInvalidMobReplacements(data);
        MmdSkinConfig.save();
        applyPhysicsConfig(data);
        NativePortAdapters.ragdoll().configureSharedWorld(
                data.ragdollWorldInteractionEnabled,
                worldInteractionTierIndex(data.ragdollWorldInteractionTier),
                -64.0f);
        MmdClientRenderRuntime.currentIfInstalled().ifPresent(MmdClientRenderRuntime::reloadAllModels);
        if (rapidDeathCount > 0) {
            RapidDeathTestController.getInstance().start(rapidDeathCount);
        }
    }

    static String getMobReplacementValue(ConfigData data, String entityTypeId) {
        String currentValue = data.mobModelReplacements.getOrDefault(entityTypeId, UIConstants.DEFAULT_MODEL_NAME);
        if (currentValue == null || currentValue.isBlank()) {
            return UIConstants.DEFAULT_MODEL_NAME;
        }
        return currentValue;
    }

    static List<String> createModelSelections() {
        List<String> selections = new ArrayList<>();
        selections.add(UIConstants.DEFAULT_MODEL_NAME);
        for (ModelInfo modelInfo : ModelInfo.scanModels()) {
            String folderName = modelInfo.getFolderName();
            if (!folderName.isBlank() && !selections.contains(folderName)) {
                selections.add(folderName);
            }
        }
        return selections;
    }

    static Component toModelSelectionComponent(String modelName) {
        if (modelName == null || modelName.isBlank() || UIConstants.DEFAULT_MODEL_NAME.equals(modelName)) {
            return Component.translatable("gui.mmdskin.mod_settings.mob_replacement.vanilla");
        }
        return Component.literal(modelName);
    }

    static void saveMobReplacementSelection(ConfigData data, String entityTypeId, String value) {
        if (value == null || value.isBlank() || UIConstants.DEFAULT_MODEL_NAME.equals(value)) {
            data.mobModelReplacements.remove(entityTypeId);
            return;
        }
        data.mobModelReplacements.put(entityTypeId, value);
    }

    static void cleanupInvalidMobReplacements(ConfigData data) {
        Iterator<String> iterator = data.mobModelReplacements.values().iterator();
        while (iterator.hasNext()) {
            String modelName = iterator.next();
            if (modelName == null || modelName.isBlank() || ModelInfo.findByFolderName(modelName) == null) {
                iterator.remove();
            }
        }
    }

    private static void applyPhysicsConfig(ConfigData data) {
        try {
            NativePortAdapters.physics().configure(
                data.physicsEnabled,
                data.physicsGravityY,
                data.physicsFps,
                data.physicsMaxSubstepCount,
                data.physicsInertiaStrength,
                data.physicsMaxLinearVelocity,
                data.physicsMaxAngularVelocity,
                data.physicsJointsEnabled,
                data.physicsKinematicFilter,
                data.physicsDebugLog
            );
            NativePortAdapters.physics().setArmAvoidanceEnabled(data.physicsArmAvoidanceEnabled);
            NativePortAdapters.physics().setArmAvoidanceDistance(data.physicsArmAvoidanceDistance);
            NativePortAdapters.physics().setClothLegCollisionEnabled(data.physicsClothLegCollisionEnabled);
            NativePortAdapters.physics().setIdleStabilizeEnabled(data.physicsIdleStabilizeEnabled);
            NativePortAdapters.physics().setGlobalCollisionEnabled(data.physicsGlobalCollisionEnabled);
            NativePortAdapters.physics().setSoftSolverEnabled(data.physicsSoftSolverEnabled);
            NativePortAdapters.physics().setSpringBaselineOffset(data.physicsSpringBaselineOffset);
        } catch (UnsatisfiedLinkError error) {
            LOGGER.warn("Physics JNI is unavailable; skip runtime physics config sync.", error);
        }
    }

}
