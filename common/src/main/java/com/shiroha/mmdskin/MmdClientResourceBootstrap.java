package com.shiroha.mmdskin;

import com.shiroha.mmdskin.config.PathConstants;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

final class MmdClientResourceBootstrap {
    private static final String[] DEFAULT_ANIM_FILES = {
            "Drink.vmd", "crawl.vmd", "die.vmd", "elytraFly.vmd", "idle.vmd",
            "itemActive_minecraft.bow_Left_using.vmd", "itemActive_minecraft.iron_sword_Right_swinging.vmd",
            "itemActive_minecraft.shield_Left_using.vmd", "itemActive_minecraft.shield_Right_using.vmd",
            "lieDown.vmd", "onClimbable.vmd", "onClimbableDown.vmd", "onClimbableUp.vmd",
            "onHorse.vmd", "ride.vmd", "sleep.vmd", "sneak.vmd",
            "sprint.vmd", "swim.vmd", "swingLeft.vmd", "swingRight.vmd", "walk.vmd"
    };

    private MmdClientResourceBootstrap() {
    }

    static void initialize() {
        check3DSkinFolder();
        extractDefaultAnimIfNeeded();
        ensureEntityPlayerDirectory();
    }

    private static void ensureEntityPlayerDirectory() {
        PathConstants.ensureDirectoryExists(PathConstants.getEntityPlayerDir());
        PathConstants.ensureDirectoryExists(PathConstants.getCustomAnimDir());
        PathConstants.ensureDirectoryExists(PathConstants.getCustomMorphDir());
        PathConstants.ensureDirectoryExists(PathConstants.getDefaultMorphDir());
        PathConstants.ensureDirectoryExists(PathConstants.getSceneModelDir());
    }

    private static void extractDefaultAnimIfNeeded() {
        File defaultAnimDir = PathConstants.getDefaultAnimDir();
        PathConstants.ensureDirectoryExists(defaultAnimDir);

        for (String fileName : DEFAULT_ANIM_FILES) {
            File targetFile = new File(defaultAnimDir, fileName);
            if (targetFile.exists()) {
                continue;
            }

            try (InputStream is = MmdSkinClient.class.getResourceAsStream("/assets/mmdskin/default_anim/" + fileName)) {
                if (is != null) {
                    Files.copy(is, targetFile.toPath(), StandardCopyOption.REPLACE_EXISTING);
                    MmdSkinClient.logger.info("提取默认动画: {}", fileName);
                }
            } catch (IOException e) {
                MmdSkinClient.logger.warn("提取动画文件失败: " + fileName, e);
            }
        }
    }

    private static void check3DSkinFolder() {
        File skin3DFolder = PathConstants.getSkinRootDir();
        if (!skin3DFolder.exists()) {
            skin3DFolder.mkdirs();
        }
    }
}
