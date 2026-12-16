# 第三方库与上游原作版权声明

本项目基于 **GNU General Public License v3.0（GPL v3）** 分发（见 [LICENSE](LICENSE)）。上游原作的 MIT 原始版权及许可声明保留于 [UPSTREAM_MIT_LICENSE](UPSTREAM_MIT_LICENSE)，编译并分发二进制文件的用户亦应包含本文件中列出的开源许可证声明。

---

## 上游原作与直接前身

| 项目 | 作者 | 原始许可证 | 仓库地址 | 说明 |
|------|------|------------|----------|------|
| MC-MMD-rust | shiroha233 | MIT | https://github.com/shiroha-233/MC-MMD-rust | 本项目直接上游原作（`Copyright (c) 2026 shiroha`，见 [UPSTREAM_MIT_LICENSE](UPSTREAM_MIT_LICENSE)） |
| KAIMyEntity-C | Gengorou-C | MIT | https://github.com/Gengorou-C/KAIMyEntity-C | Java 层架构直接前身 |
| KAIMyEntity | kjkjkAIStudio, tarsin | MIT | https://github.com/kjkjkAIStudio/KAIMyEntity | 原始 Minecraft MMD 模组 |

---

## 直接依赖

### Rust / C++ 引擎 (rust_engine)

| 库名 | 版本 / 来源 | 许可证 | 仓库地址 |
|------|-------------|--------|----------|
| Bullet3 | vendored (`deps/bullet3`) | zlib | https://github.com/bulletphysics/bullet3 |
| glam | 0.29 | MIT 或 Apache-2.0 | https://github.com/bitshifter/glam-rs |
| mmd (mmd-rs) | vendored (`deps/mmd-rs`) | BSD-2-Clause | https://github.com/aankor/mmd-rs |
| jni | 0.21 | MIT 或 Apache-2.0 | https://github.com/jni-rs/jni-rs |
| rayon | 1.11.0 | MIT 或 Apache-2.0 | https://github.com/rayon-rs/rayon |
| thiserror | 2.0 | MIT 或 Apache-2.0 | https://github.com/dtolnay/thiserror |
| bitflags | 2.6 | MIT 或 Apache-2.0 | https://github.com/bitflags/bitflags |
| byteorder | 1.5 | Unlicense 或 MIT | https://github.com/BurntSushi/byteorder |
| encoding_rs | 0.8 | MIT 或 Apache-2.0 | https://github.com/hsivonen/encoding_rs |
| flate2 | 1.0 | MIT 或 Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| log | 0.4 | MIT 或 Apache-2.0 | https://github.com/rust-lang/log |
| once_cell | 1.19 | MIT 或 Apache-2.0 | https://github.com/matklad/once_cell |
| image | 0.25 | MIT 或 Apache-2.0 | https://github.com/image-rs/image |
| vek | 0.17 | MIT | https://github.com/yoanlecoq/vek |
| gltf | 1.4 | MIT 或 Apache-2.0 | https://github.com/gltf-rs/gltf |
| serde_json | 1.0 | MIT 或 Apache-2.0 | https://github.com/serde-rs/json |

---

## 设计参考

以下项目作为架构设计参考，其代码未被包含在本项目中。

| 项目 | 许可证 | 仓库地址 | 参考内容 |
|------|--------|----------|----------|
| KAIMyEntity | MIT | https://github.com/kjkjkAIStudio/KAIMyEntity | 原始 Minecraft MMD 模组 |
| KAIMyEntity-C | MIT | https://github.com/Gengorou-C/KAIMyEntity-C | 本项目直接前身（二次开发基础） |
| Saba | MIT | https://github.com/benikabocha/saba | 物理系统设计 |
| nphysics | Apache-2.0 | https://github.com/dimforge/nphysics | 骨骼层次结构 |
| mdanceio | MIT | https://github.com/ReaNAiveD/mdanceio | 动画系统 |

