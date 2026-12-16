<p align="center">
  <img src="common/src/main/resources/assets/icon.png" alt="MCMMD！GO" width="160" />
</p>

# MCMMD！GO

> **MC 26.2 专用版（Fabric 单平台）**
>
> 本分支是给 **MC 26.2** 用的 Fabric 版（Fabric Loader 0.19.5 / Fabric API 0.158.0+26.2）。
> MC 26.3 与 MC 26.4 双平台版分别位于仓库的 `port/26.3` 与 `port/26.4` 分支，按自己游玩的 MC 版本选择对应 Release 即可。

面向 Minecraft 的 MMD（MikuMikuDance）模型、动画和物理模组。

[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](https://www.gnu.org/licenses/gpl-3.0)

> 上游 1.21.5 原作见 [shiroha-233/MC-MMD-rust](https://github.com/shiroha-233/MC-MMD-rust)。

## 功能特性

- **PMX / PMD / VRM 模型加载**: 在 Minecraft 中加载和渲染角色模型
- **VMD / FBX / VPD**: 支持骨骼动画、表情、Morph、镜头和姿态数据
- **Bullet3 物理模拟**: 头发、衣物与配饰实时物理，支持防穿模（身体全局碰撞 / 手臂自动避让 / 裙摆防腿穿模）、标准兼容与柔顺消抖双求解器模式，以及静止防抖与 30/60/120 FPS 适配
- **GPU 蒙皮与 CPU 回退**: Rust 统一执行动画、Morph 和物理，RenderPipeline 顶点着色器执行 48 骨骼 palette 蒙皮，不可用时自动回退 CPU
- **26.x 渲染管线**: 使用 `RenderPipeline`、`GpuBuffer`、`GpuTexture` 与批量 `RenderPass`
- **多层动画**: 支持多个动画同时混合播放，以及动作/表情轮盘自定义槽位
- **场景放置与舞台模式**: 支持在世界中放置 MMD 场景模型，以及加载舞台包（动作 + 镜头 + 音频）进行单人或多人联机共舞
- **原版生物模型替换**: 在「模组设置 → 生物替换」中将任意非玩家生物替换渲染为本地 MMD 模型
- **第一人称模型显示**: 支持第一人称头部裁剪（三角形级掩码）、眼骨骼锚点对齐、第一人称头部运动跟随与视距偏移调整
- **死亡布娃娃 + 灵魂出窍**: 死亡时生成带物理模拟的尸体（支持世界物理交互、定时/附近/永久保留策略与静止冻结），劫持死亡屏右下角提供「灵魂出窍 / 复活」按钮，灵魂出窍支持在已加载内存区块内自由飞行
- **本地指定玩家模型**: 在**自己屏幕上**把某个玩家渲染成指定的本地模型（纯客户端本地生效，不写服务器、不影响他人）
- **性能优化**: 加载前距离闸门、物理预算与 LOD、动画 LOD、模型池上限、纹理缓存软预算等

## 架构

本项目由两个主要部分组成：

1. **rust_engine**: 基于 Rust 的 MMD 物理和动画引擎
   - PMX / PMD / VRM / VMD / FBX / VPD 格式解析
   - 骨骼层次管理、VR IK 与物理驱动
   - Bullet3 物理模拟（含衣物物理与独立/共享布娃娃世界）
   - 受检 JNI bridge，不向 Java 暴露裸 native 指针

2. **Minecraft Mod**（Java）: 基于 Java 的渲染和集成
   - Fabric 加载器适配（26.x 上为**单模块**，无 Architectury）
   - Blaze3D `RenderPipeline` 与 GPU 资源生命周期
   - 异步模型/纹理解码、帧队列和兼容回退

26.x 后端使用 48 骨骼 palette 的顶点着色器蒙皮，不依赖 Compute Shader、SSBO 或裸 OpenGL。Morph 与 Bullet 物理仍由 Rust CPU 完整求值，只有 Morph 结果变化时才更新顶点缓冲；骨骼姿态通过独立的 `f32 mat4` palette revision 每帧同步。

> **为什么是单模块**：Architectury 多模块需要对应 MC 版本的 `de.oceanlabs.mcp:mcp_config`，
> 而 26.x 在 Mojang 侧**不存在**。因此移植把 `common/` 的源码与资源目录
> 直接挂到平台模块的 sourceSet 上（见 `fabric/build.gradle`）。

## 支持平台

| 平台 | 状态 | 说明 |
|---|---|---|
| **Fabric** | ✅ 已实机验证 | Fabric Loader 0.19.5 + Fabric API 0.158.0+26.2 |

## 使用教程

### 安装

1. 将模组 `.jar` 文件放入 `.minecraft/mods/` 目录
2. 启动游戏，模组会自动创建 `3d-skin` 资源目录并释放内置默认动画
3. 将自己的模型和动画文件放入对应目录（详见下文）

### 目录结构

模组使用 `.minecraft/3d-skin/` 作为资源根目录，结构如下：

```
.minecraft/
└── 3d-skin/
    ├── EntityPlayer/          # 玩家/替换用角色模型目录
    │   ├── 模型A/             # 每个子文件夹是一个模型，文件夹名就是模型名
    │   │   ├── model.pmx      # 模型文件（支持 .pmx / .pmd / .vrm）
    │   │   ├── *.png          # 贴图文件
    │   │   ├── anims/         # 模型专属动画子文件夹（推荐）
    │   │   │   ├── idle.vmd   # 覆盖该模型的待机动画
    │   │   │   └── walk.vmd   # 覆盖该模型的行走动画
    │   │   ├── animations.json # 动画槽位映射配置（UI 自动生成）
    │   │   ├── dance.vmd      # 根目录动画（向后兼容）
    │   │   └── smile.vpd      # 模型专属表情（可选）
    │   └── 模型B/
    │       └── ...
    ├── SceneModel/            # 场景模型目录（子文件夹内放场景 .pmx/.pmd/.vrm 与贴图）
    ├── StageAnim/             # 舞台包目录（子文件夹内放动作 .vmd、镜头 .vmd 与音频 .mp3/.ogg/.wav）
    ├── DefaultAnim/           # 系统预设动画（模组首次启动自动释放）
    ├── CustomAnim/            # 用户自定义动画（动作选择轮盘使用）
    ├── DefaultMorph/          # 系统预设表情
    ├── CustomMorph/           # 用户自定义表情（表情选择轮盘使用）
    └── shader/                # 可选自定义着色器目录
```

### 文件夹详解

#### `EntityPlayer/` - 角色模型目录

存放玩家与生物替换可用的 MMD/VRM 模型。**每个模型必须放在独立的子文件夹中**。

| 文件类型 | 扩展名 | 说明 |
|---------|--------|------|
| 模型文件 | `.pmx` / `.pmd` / `.vrm` | 必需，PMX 优先于 PMD，支持 VRM |
| 贴图文件 | `.png` / `.jpg` / `.bmp` / `.tga` | 模型引用的贴图（VRM 内嵌贴图自动提取） |
| 专属动画 | `.vmd` | 可选，推荐放入 `anims/` 子文件夹 |
| 动画映射 | `animations.json` | 可选，通过 UI 自动生成 |
| 专属表情 | `.vpd` | 可选，仅该模型可用 |

**模型识别规则**：
- 扫描每个子文件夹，查找 `.pmx`、`.pmd` 或 `.vrm` 文件
- 若文件夹内有多个模型文件，优先选择 `model.pmx` 或 `model.pmd`
- 若无 `model.*`，则按文件名排序选择第一个

**示例**：
```
EntityPlayer/
├── miku/
│   ├── model.pmx          # 被加载
│   ├── body.png
│   └── face.png
└── shiroha/
    ├── cirno_v2.pmx       # 被加载（文件夹内唯一 pmx）
    ├── cirno_old.pmd      # 忽略（pmx 优先）
    └── texture.png
```

#### `SceneModel/` 与 `StageAnim/` - 场景与舞台包目录

- `SceneModel/`：每个子文件夹放置一套场景模型，可在主轮盘 →「场景放置」中选择并在世界里摆放或移除。
- `StageAnim/`：每个子文件夹放置一套舞台包（支持多个动作 `.vmd` 片段、镜头 `.vmd` 与 `.mp3` / `.ogg` / `.wav` 音频），可在主轮盘 →「舞台模式」中开启单人播放或邀请附近玩家联机同步共舞。

#### `DefaultAnim/` - 系统预设动画

模组首次启动时自动从内置资源释放，包含游戏状态对应的基础动画：

| 动画文件名 | 触发条件 |
|-----------|----------|
| `idle.vmd` | 站立静止 |
| `walk.vmd` | 行走 |
| `sprint.vmd` | 疾跑 |
| `sneak.vmd` | 潜行 |
| `swim.vmd` | 游泳 |
| `crawl.vmd` | 爬行（匍匐） |
| `sleep.vmd` | 睡觉 |
| `die.vmd` | 死亡 |
| `elytraFly.vmd` | 鞘翅飞行 |
| `onClimbable.vmd` | 攀爬（静止） |
| `onClimbableUp.vmd` | 向上攀爬 |
| `onClimbableDown.vmd` | 向下攀爬 |
| `onHorse.vmd` / `ride.vmd` | 骑乘 / 骑马 |
| `lieDown.vmd` | 趴下 |
| `swingLeft.vmd` / `swingRight.vmd` | 左手 / 右手挥动 |
| `Drink.vmd` / `itemActive_*.vmd` | 饮用与特定物品使用动作 |

> **注意**：可直接替换这些文件来自定义基础动画，但建议备份原文件。

#### `CustomAnim/` - 用户自定义动画

存放用户添加的 `.vmd` 动画文件，可通过动作轮盘手动触发播放。

**命名建议**：文件名即为显示名称，建议使用有意义的名称如 `跳舞.vmd`、`打招呼.vmd`。

#### `DefaultMorph/` - 系统预设表情

存放系统预设的 `.vpd` 表情文件（如眨眼、微笑等）。

#### `CustomMorph/` - 用户自定义表情

存放用户添加的 `.vpd` 表情文件，可通过表情轮盘手动触发。

### 动画加载优先级

当需要播放动画时，模组按以下顺序查找（从高到低）：

| 优先级 | 来源 | 路径 | 说明 |
|:---:|------|------|------|
| 1 | **animations.json 映射** | `EntityPlayer/模型名/animations.json` | 用户通过 UI 显式配置 |
| 2 | **anims/ 子文件夹** | `EntityPlayer/模型名/anims/*.vmd` | 同名自动匹配 |
| 3 | **模型根目录** | `EntityPlayer/模型名/*.vmd` | 同名自动匹配（向后兼容） |
| 4 | **自定义动画目录** | `CustomAnim/*.vmd` | 全局自定义动画 |
| 5 | **默认动画目录** | `DefaultAnim/*.vmd` | 系统预设（最低） |

只需配置想要覆盖的槽位，未配置的自动 fallback 到低优先级来源。

**示例**：若 `EntityPlayer/初音未来/anims/idle.vmd` 存在，则该模型的待机动画使用此文件，而非 `DefaultAnim/idle.vmd`。

### 模型专属动画配置

为特定模型定制动画有两种方式：

#### 方式一：自动同名匹配（零配置）

在模型文件夹下创建 `anims/` 子文件夹，放入与动画槽位同名的 VMD 文件即可：

```
EntityPlayer/
└── 初音未来/
    ├── model.pmx
    └── anims/
        ├── idle.vmd      # 自动替代默认待机动画
        ├── walk.vmd      # 自动替代默认行走动画
        └── sprint.vmd    # 自动替代默认疾跑动画
```

可用的槽位名称（即文件名）：

| 槽位名 | 触发条件 | 槽位名 | 触发条件 |
|--------|----------|--------|----------|
| `idle` | 站立静止 | `walk` | 行走 |
| `sprint` | 疾跑 | `sneak` | 潜行 |
| `air` | 空中 | `swim` | 游泳 |
| `crawl` | 爬行 | `sleep` | 睡觉 |
| `die` | 死亡 | `ride` | 骑乘 |
| `elytraFly` | 鞘翅飞行 | `onHorse` | 骑马 |
| `onClimbable` | 攀爬（静止） | `onClimbableUp` | 向上攀爬 |
| `onClimbableDown` | 向下攀爬 | `lieDown` | 趴下 |
| `swingRight` | 右手挥动 | `swingLeft` | 左手挥动 |
| `itemRight` | 右手物品 | `itemLeft` | 左手物品 |
| `ridden` | 被骑乘 | `driven` | 驾驶 |

#### 方式二：UI 映射（自定义文件名）

当 VMD 文件名与槽位名不同时（如 `我的待机动画_v3.vmd`），可通过游戏内 UI 配置映射：

1. 将 VMD 文件放入模型的 `anims/` 文件夹
2. 进入游戏，打开**模型切换** → 选中模型 → 点击右下角 **「模型设置」** → 点击 **「动画」** 按钮
3. 点击槽位名称（如「待机」）→ 展开下拉列表 → 选择对应的 VMD 文件
4. 点击 **「保存」**

映射关系会自动保存到模型目录下的 `animations.json`：

```json
{
  "idle": "我的待机动画_v3.vmd",
  "walk": "走路_custom.vmd"
}
```

> **提示**：也可以手动编辑 `animations.json`，格式为 `"槽位名": "VMD文件名"`。

### 模型设置

在模型切换界面中选中模型后，点击「模型设置」可进入模型独立设置界面，包含以下功能：

| 设置项 | 说明 |
|--------|------|
| **眼球追踪** | 开启/关闭眼球追踪，调整最大转动角度 |
| **模型缩放** | 调整模型整体大小（0.5x ~ 2.0x） |
| **手持物品缩放** | 调整模型手持物品渲染大小（0.25x ~ 2.0x） |
| **快捷绑定** | 将模型绑定到快捷键槽位（1~4），按键快速切换 |
| **动画配置** | 打开动画映射界面，为模型配置专属动画（详见上文） |

### 快捷键操作

#### 主配置轮盘（按住左 `Alt` 键）

按住左 `Alt` 键打开主配置轮盘，移动鼠标选择功能，松开确认：

| 选项 | 功能 |
|------|------|
| **模型切换** | 打开模型选择界面，切换玩家使用的 MMD 模型，或进入「本地指定玩家模型」/「模型设置」 |
| **动作选择** | 打开动作轮盘，手动播放 `CustomAnim/` 中的动画 |
| **表情选择** | 打开表情轮盘，应用 `CustomMorph/` 与模型内置表情 |
| **材质控制** | 控制模型各部位材质的显示/隐藏 |
| **场景放置** | 打开场景选择界面，加载并摆放或移除 `SceneModel/` 中的场景 |
| **舞台模式** | 打开舞台工作台，播放 `StageAnim/` 舞台包并支持多人邀请同步 |
| **模组设置** | 打开完整模组配置界面（渲染 / 性能 / 3渲2 / 物理 / 调试 / VR / 生物替换 / 布娃娃系统） |

#### 快捷模型切换（`快捷模型 1` ~ `快捷模型 4`）

默认未绑定按键，可在游戏设置 → 按键绑定 → **MMD皮肤** 分类中为 4 个快捷槽位自定义按键；在「模型设置」中将模型绑定到对应槽位后，按对应快捷键即可一键切换（再按同一槽位快捷键可恢复默认渲染）。

> **提示**：所有快捷键均可在游戏设置 → 按键绑定 → **MMD皮肤** 分类中自定义。

### 模型切换界面

按住 `Alt` → 选择「模型切换」进入：

- 列表顶部提供「本地指定玩家模型」入口
- 下方列出 `EntityPlayer/` 下所有已扫描到的可用模型与「默认（原版渲染）」
- 点击模型卡片立即切换并向同服玩家同步名称
- 底部提供「完成 / 刷新 / 模型设置」三个按钮

### 动作/表情轮盘配置

动作轮盘和表情轮盘支持自定义槽位：

1. 打开对应轮盘界面
2. 点击右下角 ⚙ 按钮进入配置界面
3. 从可用列表中添加/移除槽位
4. 调整显示顺序

配置保存在 `.minecraft/config/mmdskin/` 目录下。

### 死亡布娃娃与灵魂出窍

在「模组设置 → 布娃娃系统」中可配置：

| 设置项 | 说明 |
|--------|------|
| **启用布娃娃系统** | 实体死亡时生成独立的 MMD 物理尸体 |
| **死亡一定创建尸体** | 在客户端收到死亡事件/死亡包时立即登记尸体，不依赖渲染帧（解决立即重生不创建尸体，默认关闭） |
| **随机倒地姿态** | 每次死亡施加载荷微扰，避免倒地姿势千篇一律（默认关闭） |
| **布娃娃静止冻结与动画 LOD** | 尸体静止后提前休眠并开启远距降频（默认关闭） |
| **布娃娃世界物理交互** | 让尸体进入全局共享物理世界，支持堆叠、水流冲刷、TNT 炸飞与活体碰撞推挤，提供低/中/高三档位（性能消耗极大，默认关闭） |
| **测试版重载方式** | 开启时保存设置/重载模型保留现有布娃娃；关闭时直接清除现存布娃娃（默认关闭） |
| **尸体保留模式 / 上限** | 支持附近半径 / 定时（秒）/ 永久保留，并受尸体数量上限控制 |
| **尸体物理保持时长** | 5 ~ 3600 秒（默认 5 秒）或永久模拟；到期冻结尸体姿势以节省性能 |
| **隐藏死亡白烟** | 有 MMD 尸体时隐藏原版死亡白色粒子 |
| **劫持死亡界面** | 透明死亡屏 + 自动第三人称 + 右下角「灵魂出窍 / 复活」按钮（困难模式放行原版界面） |

点击右下角 **「灵魂出窍」** 后进入灵魂飞行视角（仅在客户端已加载的内存区块内移动，不向服务端请求新区块）：
- `WASD` 飞行 / `空格` 上升 / `Shift` 下降 / `Ctrl` 加速 / `滚轮` 调速
- `右键` 或 `ESC` 返回死亡界面

> **注意**：死亡屏按钮点击在原始输入层（`MouseHandler.onButton`）处理，
> 因为 26.x 的输入层会把部分点击事件在派发到 `Screen` 之前消费掉。

### 本地指定玩家模型

在「模型切换」界面顶部点「本地指定玩家模型」，可以让你**在自己屏幕上**把某个玩家
渲染成你指定的模型。

- **纯本地**：不写进服务器、不广播、对方也不需要同意；服务器该怎么渲染怎么渲染
- **名字为主键**：输入玩家名，按 `TAB` 补全在线玩家；离线玩家的名字也能手输，
  他上线后自动生效
- **优先级最高**：盖过对方自选的模型；所有设置值都原样保留
- 记录存在你自己的 `config/mmdskin/model_overrides.json` 里

> 想让某个模型能被你指定，需要它在本机存在。

## 构建

### 前置要求

- Rust 1.88+（用于 rust_engine）
- JDK **25**（用 Minecraft 自带的 `java-runtime-epsilon` 即可，不要装新 JDK）
- Gradle **9.8.2**（Loom 1.19.3 要求 ≥ 9.8.0）

> 拉取依赖需要走代理时，记得把 `maven.fabricmc.net` 加进 `nonProxyHosts`。

### 构建 rust_engine

```bash
cd rust_engine
cargo build --release --locked
```

### 构建 Minecraft Mod

```bash
./gradlew :fabric:build
```

产物在 `fabric/build/libs/`。

## 许可证与版权声明

本项目及其本分支修改部分采用 **GNU General Public License v3.0（GPL v3）** 开源——详见 [LICENSE](LICENSE) 文件。

### 原作者与上游版权保留声明

本项目衍生自以下开源项目，依法完整保留原作者信息与上游 MIT 原始版权及许可声明（详见 [UPSTREAM_MIT_LICENSE](UPSTREAM_MIT_LICENSE) 与 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)）：

- **上游原作**: [MC-MMD-rust](https://github.com/shiroha-233/MC-MMD-rust) — `Copyright (c) 2026 shiroha`（原 MIT 许可证，完整文本保留于 [UPSTREAM_MIT_LICENSE](UPSTREAM_MIT_LICENSE)）
- **社区前身**: [KAIMyEntity-C](https://github.com/Gengorou-C/KAIMyEntity-C)（`Gengorou-C`，MIT 许可证）
- **原始模组**: [KAIMyEntity](https://github.com/kjkjkAIStudio/KAIMyEntity)（`kjkjkAIStudio`、`tarsin`，MIT 许可证）

## 贡献者

1. **`conm599`** — 本仓库当前维护与二次开发（26.2 / 26.3 / 26.4 适配改进、第一人称视野与头部追踪校准、本地玩家模型覆盖、生物替换、场景与舞台联机、物理防穿模/求解器与 120 FPS 稳态修复、布娃娃世界物理交互与灵魂出窍相机）
2. **`shiroha233`** — `MC-MMD-rust` 上游原作者（Rust 引擎与 26.x 核心架构）
3. **`kjkjkAIStudio`** — `KAIMyEntity` 原作者
4. **`asuka-mio`** — 上游早期贡献者
5. **`Gengorou-C`** — `KAIMyEntity-C` 作者

## 致谢

本项目基于众多开源项目和贡献者的工作。
完整致谢请参阅 [ACKNOWLEDGMENTS.md](ACKNOWLEDGMENTS.md)。

### 核心依赖

| 库 | 许可证 | 说明 |
|----|--------|------|
| [Bullet3](https://github.com/bulletphysics/bullet3) | zlib | 3D 物理引擎 |
| [glam](https://github.com/bitshifter/glam-rs) | MIT/Apache-2.0 | 3D 数学库 |
| [mmd-rs](https://github.com/aankor/mmd-rs) | BSD-2-Clause | MMD 格式解析器 |

### 设计参考

| 项目 | 许可证 | 参考内容 |
|------|--------|----------|
| [KAIMyEntity](https://github.com/kjkjkAIStudio/KAIMyEntity) | MIT | 原始 Minecraft MMD 模组 |
| [KAIMyEntity-C](https://github.com/Gengorou-C/KAIMyEntity-C) | MIT | 本项目的直接前身（二次开发基础） |
| [Saba](https://github.com/benikabocha/saba) | MIT | 物理系统架构 |
| [nphysics](https://github.com/dimforge/nphysics) | Apache-2.0 | 骨骼层次设计 |
| [mdanceio](https://github.com/ReaNAiveD/mdanceio) | MIT | 动画系统 |

完整的第三方许可证信息请参阅 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。

## 相关项目

- [MikuMikuDance](https://sites.google.com/view/vpvp/) - 樋口優开发的原版 MMD 软件
- [Bullet Physics](https://github.com/bulletphysics/bullet3) - Bullet3 3D 物理引擎
- [Saba](https://github.com/benikabocha/saba) - C++ MMD 库
