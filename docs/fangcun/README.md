# 方寸 FANGCUN · 产品方向与开发资料

**方寸之间，创意无限。**

方寸是一款面向广告图文行业的 AI 设计软件。新手可以用日常语言描述需求，专业设计师可以精确控制每个对象的尺寸、位置与印刷参数。让 AI 承担重复工作，让人决定最终画面。

## 产品原则

- 新手、标准和专业模式共用一份可编辑原稿，切换时保留选区和撤销历史。
- AI 操作先预览、再确认，保留一步撤销。关闭 AI 也能完成基础设计与出稿。
- 用户可分别选择规划、生图和高清放大服务，外发素材和计费操作需要明确授权。

## 视觉与命名

白色取景框代表精准选区和画布边界，橙色方块象征像素与灵感，靛蓝底色体现专业与稳定。
矢量端称 **方寸 Draw**，位图端称 **方寸 Photo**。

> 品牌名称与图标为概念稿，尚未完成商标检索与矢量规范制作。

## 与上游的关系

本仓库是 [TraceDraw](https://github.com/tracedraw/tracedraw) 的 fork（基线提交 `9795a6812705190a909c7eddc38ef402b6cb8165`，许可 MIT OR Apache-2.0）。上游是一个用 Rust 编写的原生 egui/eframe 桌面矢量编辑器；本仓库在其之上：

- 使用方寸品牌（名称、图标、口号、配色）；
- 新增可关闭的原生「方寸助手」面板（`apps/tracedraw/src/ui/assistant_docker.rs`、`apps/tracedraw/src/assistant/`）；
- 按任务表推进原生 AI 设计套件的开发。

上游的文档、许可与归属声明保持原样，本仓库与上游各自独立维护。

> 本仓库以单个初始提交发布，未包含上游的提交历史。上游远端已配置为 `upstream`，
> 合并上游更新时使用：`git fetch upstream && git merge --allow-unrelated-histories upstream/main`。

## 本目录的内容

| 文件 | 内容 |
|---|---|
| `DesignSuite-v1.1.md` | 开发规格：界面状态、计划协议、可靠执行、各阶段验收标准 |
| [DesignTasks-v1.1.csv](DesignTasks-v1.1.csv) | 130 项任务的依赖、完成标准、状态与证据 |
| [ROADMAP.md](ROADMAP.md) | 阶段进度、组件合入记录、依赖关系与阻塞项 |
| `START.md` | 给编程工具的长期执行指令 |
| `S01.csv` | 首版整单测试用的虚构工作证样本 |
| [HANDOFF.md](../../HANDOFF.md)（仓库根目录） | 交接入口、待验收工作与历史记录 |
| `a01-baseline.md` / `a01-baseline-failed.txt` | 基线构建与未修改测试结果 |
| `a03-command-map.md` | 移动、字号、填充、撤销、导出五条菜单调用链的命令映射 |
| `old-plugin-diagnosis.md` | 旧 MCP 插件的失败诊断（实测与构造样本） |
| `reports/` | 每轮的可视化进度报告 |
| `brand/` | 品牌图标、组合标志与口号、品牌理念 |

## 开发阶段概览

| 里程碑 | 阶段 | 内容 |
|---|---|---|
| 0.1 技术预览 | A、B | 原生接入与可回退编辑；从指令到可交付校样 |
| 0.1 首版 | Q、U、R、P | 快速开始与生图；新手与专业共用画布；高清放大；位图联动与生产出稿 |
| 0.2 首版增强 | C、D、V | 精确排版；中文文字与品牌样式；文件可靠性 |
| 0.3 生产增强 | E、F | 印前检查与副本输出；批量制作与节省材料 |
| 0.4 智能辅助 | G | 多方案与自动复查 |
| 0.5 双端验证 | H | 位图端深度集成 |

技术预览阶段 A、B 已完成。首版以 P10 整单验收为准。接手时请按 [任务表](DesignTasks-v1.1.csv) 核对状态，再查[组件合入记录](ROADMAP.md#组件合入记录)和[开发交接](../../HANDOFF.md)，避免重复实现。

## 如何参与

```sh
cargo build -p tracedraw          # 构建桌面端
cargo test --workspace           # 全量测试
cargo clippy --workspace         # 静态检查
cargo run --release -p tracedraw # 运行
```

- 先读仓库根目录的 `AGENTS.md`（上游的贡献约定：命令化修改、测试把关、毫米单位、英文代码与注释）与 `docs/fangcun/START.md`。
- 提交信息使用英文并带 `Signed-off-by:`（DCO）。
- 新增用户可见功能请同步更新 `docs/features.md`。
- 任务认领与讨论请开 Issue；每完成一项请更新任务表状态与证据路径。

## 许可

本仓库沿用上游许可：MIT OR Apache-2.0（见 `LICENSE-MIT`、`LICENSE-APACHE`、`ATTRIBUTION.md`）。
