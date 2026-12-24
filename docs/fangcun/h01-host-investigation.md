# H01 宿主调研：位图宿主选型决策（2026-12-24）

## 背景

ROADMAP 中 H 阶段（0.5，共 10 项）的第一项：**H01 宿主调研**。仅依赖 A01（已完成）。
当前阻塞面：B04 模型适配器 PR30 云端 CI 未全绿前不能合并（用户要求先 CI 后合并），B05/B06 已回退，继续推进 H01 不依赖它。

## 现状盘点（基于 `main` 仓库事实）

| 项目 | 事实 |
|---|---|
| GUI 宿主 | **eframe/egui**（`apps/tracedraw/Cargo.toml`：`eframe.workspace`、`egui.workspace`），`main.rs` 是薄入口；无 Qt、无 QML |
| 渲染后端 | `tracedraw-render`（Rust），app 依赖 `tiny-skia`（2D GPU 加速 rasterizer） |
| 位图编解码 | `image` crate（0.25）：png/jpeg/bmp/gif/ico/webp/tiff；另有 `tiff`、`png`、`zune-jpeg` 专用库 |
| 核心 | 纯 Rust headless（`crates/core`、`crates/cdr`、`crates/io` 等），无 GUI 耦合 |
| CDR 位图 | `crates/cdr/src/bitmap_effects.rs`、`shadow_image.rs`、`spot.rs`（专色/阴影位图） |
| JS 交互 | `boa_engine`（Rust 实现的 ECMAScript 引擎，用于 CDR JS 宏） |

## 方案选项对比

| 方案 | 优点 | 缺点 | 适合度 |
|---|---|---|---|
| **A. 保持 eframe/egui（推荐）** | 已选型、零新依赖；跨平台（Windows/Web/Android 同源）；Rust 原生、性能好；与现有 `tiny-skia` 渲染链一致 | egui 是 immediate-mode，UI 重写工作量在 Rust 内 | ★★★★★ |
| B. Qt6 + QML | 桌面 native 质感好；qml 声明式开发快 | 全量 QML 重写（与 eframe 并存成本高）；跨端打包复杂；与现有 Rust 核心需 FFI/IPC | ★★ |
| C. C++ Qt Widget 嵌入 | 可复用部分 Qt 生态 | 与现有 eframe 双宿主并行架构复杂；Windows 位图宿主需 FFI | ★★ |
| D. Python PyQt/PySide | 原型快 | Python-Rust 互操作成本高；性能开销大；发版打包复杂 | ★ |

## 位图宿主结论

**位图生成/预览不引入新宿主**。理由：

1. eframe/egui 已承载 UI，新增 Qt 只能“双宿主并存”，架构复杂度翻倍；
2. 位图预览可完全由 Rust 侧完成：`image` crate 解码 → `tiny-skia` 栅格化 → egui 纹理；CDR 位图（shadow/spot）已由 `crates/cdr` 现有模块覆盖；
3. 跨端（Windows/Web/Android）一致性：eframe 同源，Qt 需分别适配；
4. 已有 `crates/cdr` 位图模块（bitmap_effects、shadow_image、spot）可直接作为位图生成后端。

## 建议

- **H01 结论：宿主保持 eframe/egui，不再引入 Qt/QML 作为新宿主**。位图宿主即 Rust 核心 + tiny-skia。
- **H02 统一界面规范**：在 eframe/egui 内定义统一控件风格与布局规范，作为后续 H03–H10 的 UI 基础。
- 位图入口（H06）在 egui 面板内提供“上传/生成位图 → 插入画布”能力，不新增宿主。

## 证据与依据

- `apps/tracedraw/Cargo.toml`（eframe、egui、tiny-skia、image 依赖）
- `apps/tracedraw/src/main.rs`（eframe 入口）
- `crates/cdr/src/bitmap_effects.rs`、`shadow_image.rs`、`spot.rs`（位图后端）
- `docs/fangcun/ROADMAP.md`（H01–H10 依赖链）

## 与任务表衔接

- H01 状态更新为 **DOING**（调研完成中），证据路径：本文档。
- H02 依赖 H01 + G10（模型评测完成）；H02 可先启动界面规范起草，不阻塞于 G10 完成。
