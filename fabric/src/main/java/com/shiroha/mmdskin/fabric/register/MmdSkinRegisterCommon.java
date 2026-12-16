package com.shiroha.mmdskin.fabric.register;

import com.shiroha.mmdskin.fabric.network.MmdSkinPayload;
import com.shiroha.mmdskin.fabric.stage.FabricStageSessionRegistry;
import com.shiroha.mmdskin.player.sync.ViewpointSyncState;
import com.shiroha.mmdskin.ui.network.NetworkOpCode;
import com.shiroha.mmdskin.ui.network.ServerModelRegistry;

import net.fabricmc.fabric.api.networking.v1.PayloadTypeRegistry;
import net.fabricmc.fabric.api.networking.v1.PlayerLookup;
import net.fabricmc.fabric.api.networking.v1.ServerPlayNetworking;
import net.minecraft.core.Holder;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.AttributeInstance;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.Attributes;

import org.apache.logging.log4j.LogManager;
import org.apache.logging.log4j.Logger;

import java.util.UUID;

/**
 * Fabric 服务端网络注册
 */
public class MmdSkinRegisterCommon {
    private static final Logger logger = LogManager.getLogger();
    private static final Identifier BLOCK_REACH_MODIFIER_ID =
            Identifier.fromNamespaceAndPath("mmdskin", "model_arm_block_reach");
    private static final Identifier ENTITY_REACH_MODIFIER_ID =
            Identifier.fromNamespaceAndPath("mmdskin", "model_arm_entity_reach");

    public static void Register() {
        // 26.3 的 PayloadTypeRegistry 改成了"方向 + 阶段"命名：playC2S/playS2C →
        // serverboundPlay/clientboundPlay。
        PayloadTypeRegistry.serverboundPlay().register(MmdSkinPayload.TYPE, MmdSkinPayload.CODEC);
        PayloadTypeRegistry.clientboundPlay().register(MmdSkinPayload.TYPE, MmdSkinPayload.CODEC);

        ServerPlayNetworking.registerGlobalReceiver(MmdSkinPayload.TYPE, (payload, context) -> {
            ServerPlayer player = context.player();
            UUID realUUID = player.getUUID();

            if (!realUUID.equals(payload.playerUUID())) {
                logger.warn("UUID 不匹配，丢弃数据包: claimed={}, real={}", payload.playerUUID(), realUUID);
                return;
            }

            int opCode = payload.opCode();

            if (opCode == NetworkOpCode.MODEL_SELECT) {
                ServerModelRegistry.updateModel(realUUID, payload.stringArg());
            }

            if (opCode == NetworkOpCode.REQUEST_ALL_MODELS) {
                context.server().execute(() -> {
                    ServerModelRegistry.sendAllTo((modelOwnerUUID, modelName) -> {
                        MmdSkinPayload reply = MmdSkinPayload.createString(NetworkOpCode.MODEL_SELECT, modelOwnerUUID, modelName);
                        ServerPlayNetworking.send(player, reply);
                    });
                });
                return;
            }

            if (opCode == NetworkOpCode.VIEWPOINT_SYNC) {
                ViewpointSyncState.SyncSpec spec =
                        ViewpointSyncState.parseSyncPayload(payload.stringArg());
                if (spec != null) {
                    context.server().execute(() -> {
                        if (player.hasDisconnected()) {
                            return;
                        }
                        applyPlayerViewpointSync(player, spec);
                        String ackPayload = spec.reset()
                                ? ViewpointSyncState.RESET_PAYLOAD
                                : ViewpointSyncState.encodeSyncPayload(
                                        spec.viewpointHeight(), spec.reachMultiplier());
                        ServerPlayNetworking.send(player,
                                MmdSkinPayload.createString(NetworkOpCode.VIEWPOINT_SYNC, realUUID, ackPayload));
                    });
                }
                return;
            }

            if (opCode == NetworkOpCode.STAGE_MULTI) {
                String stagePayload = payload.stringArg();
                if (stagePayload != null && !stagePayload.isEmpty()) {
                    context.server().execute(() ->
                        FabricStageSessionRegistry.getInstance().handlePacket(context.server(), player, stagePayload));
                }
                return;
            }

            if (opCode == NetworkOpCode.DEBUG_SELF_KILL) {
                net.minecraft.server.MinecraftServer server = context.server();
                server.execute(() -> {
                    if (player.hasDisconnected() || !player.isAlive()) {
                        return;
                    }
                    if (!server.isSingleplayer() && !player.canUseGameMasterBlocks()) {
                        return;
                    }
                    if (player.level() instanceof net.minecraft.server.level.ServerLevel serverLevel) {
                        player.kill(serverLevel);
                    }
                });
                return;
            }

            MmdSkinPayload corrected = new MmdSkinPayload(
                opCode, realUUID, payload.intArg(), payload.entityId(), payload.stringArg(), payload.binaryData());

            context.server().execute(() -> {
                for (ServerPlayer serverPlayer : PlayerLookup.all(context.server())) {
                    if (!serverPlayer.equals(player)) {
                        ServerPlayNetworking.send(serverPlayer, corrected);
                    }
                }
            });
        });

        net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents.DISCONNECT.register(
                (handler, server) -> {
                    resetPlayerViewpointAttributes(handler.getPlayer());
                    ServerModelRegistry.onPlayerLeave(handler.getPlayer().getUUID());
                    FabricStageSessionRegistry.getInstance().onPlayerDisconnect(server, handler.getPlayer());
                });
    }

    private static void applyPlayerViewpointSync(ServerPlayer player, ViewpointSyncState.SyncSpec spec) {
        if (player == null || spec == null) {
            return;
        }
        if (spec.reset()) {
            resetPlayerViewpointAttributes(player);
            return;
        }
        ViewpointSyncState.setServerViewpointHeight(player.getUUID(), spec.viewpointHeight());
        player.refreshDimensions();

        double reachAmount = spec.reachMultiplier() - 1.0D;
        updateTransientMultiplier(player, Attributes.BLOCK_INTERACTION_RANGE, BLOCK_REACH_MODIFIER_ID, reachAmount);
        updateTransientMultiplier(player, Attributes.ENTITY_INTERACTION_RANGE, ENTITY_REACH_MODIFIER_ID, reachAmount);
    }

    private static void resetPlayerViewpointAttributes(ServerPlayer player) {
        if (player == null) {
            return;
        }
        ViewpointSyncState.clearServerViewpointHeight(player.getUUID());
        player.refreshDimensions();
        removeModifier(player, Attributes.BLOCK_INTERACTION_RANGE, BLOCK_REACH_MODIFIER_ID);
        removeModifier(player, Attributes.ENTITY_INTERACTION_RANGE, ENTITY_REACH_MODIFIER_ID);
    }

    private static void updateTransientMultiplier(ServerPlayer player, Holder<Attribute> attribute,
                                                  Identifier modifierId, double multipliedBaseAmount) {
        AttributeInstance instance = player.getAttribute(attribute);
        if (instance == null) {
            return;
        }
        if (!Double.isFinite(multipliedBaseAmount) || Math.abs(multipliedBaseAmount) < 1.0E-4D) {
            instance.removeModifier(modifierId);
            return;
        }
        instance.addOrUpdateTransientModifier(new AttributeModifier(
                modifierId, multipliedBaseAmount, AttributeModifier.Operation.ADD_MULTIPLIED_BASE));
    }

    private static void removeModifier(ServerPlayer player, Holder<Attribute> attribute, Identifier modifierId) {
        AttributeInstance instance = player.getAttribute(attribute);
        if (instance != null) {
            instance.removeModifier(modifierId);
        }
    }
}
