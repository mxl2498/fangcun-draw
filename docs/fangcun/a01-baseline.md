# A01 锁定上游（基线记录）

记录日期：2026-12-19。环境：Windows 10.0.26300 x64，分支 `fangcun-dev`（基线锁定时的开发分支）。

## 基线提交

- 上游仓库：https://github.com/tracedraw/tracedraw
- 分支：`main`（浅克隆 `--depth 1`，远端 `origin` 保留）
- 基线 SHA：`9795a6812705190a909c7eddc38ef402b6cb8165`
- 提交信息：`Thumbnails: take in a symmetry's mirrored copies`，2026-12-19 05:38:57 +0000
- 工作区版本：`Cargo.toml` workspace version `0.62.0`；许可 MIT OR Apache-2.0

## 工具链

| 工具 | 版本 |
|---|---|
| rustc | 1.99.1 (58cf8f9c3 2026-10-13) |
| cargo | 1.99.1 (5f94df478 2026-08-27) |
| node | v26.7.0（仓库桌面端为原生 egui/eframe，不依赖 Node） |

说明：上游 AGENTS.md 写明 CI 用固定工具链 1.97.0 跑 clippy `-D warnings`；本机为 1.99.1，lint 集合可能略有差异，clippy 结论按本机记录。

## 构建方式

```sh
cargo build -p tracedraw
```

结果（未修改源码）：**成功**，退出码 0，dev profile，耗时 15m39s，`tracedraw` (lib) 产生 36 条 warning（上游既有）。日志：`/tmp/fc_build.log`（本机临时文件）。

## 未修改测试结果（基线）

### `cargo test --workspace`（整仓）

- 桌面端 `tracedraw` lib 测试二进制：`running 5482 tests`
  - 通过 5320，失败 95，未完成约 67
  - 约 67 项在运行 20 分钟以上无推进后手动终止（疑似 Windows 环境相关用例挂起，示例：`ui::tip_audit::*`、文件/剪贴板/安卓打包类）
- 失败项集中在：Android 打包与模拟器、文件对话框/书签/挂载盘、GPU 帧计数、剪贴板、页面命名、导出切片、眼滴管、AI 服务等，多数为平台/外部依赖相关。
- 失败清单：`docs/fangcun/a01-baseline-failed.txt`（95 项）。

### 仅库 crate（排除桌面端三个包）

```sh
cargo test --workspace --exclude tracedraw --exclude tracedraw-cli --exclude tracedraw-thumbnailer
```

- `tracedraw-cdr` lib：500 passed / 0 failed（39.31s）；其集成测试 conformance 20、gaussian_blur 2、hidden_group_flags 4、hidden_layer_flags 6、linked_frames 1、paragraph_shadow 1、paragraph_tabs 2、turned_group 1 全部通过
- `tracedraw-cdr-format` lib：28 passed / 0 failed
- `tracedraw-core` lib：运行超过 500s 仍未结束，被超时终止（debug 下用例量大，未取得汇总）
- 其余 crate 未及运行

## 结论

- 基线锁定为 `9795a681…`，构建可用。
- 未修改基线测试**并非全绿**：桌面端 95 项失败 + 部分用例挂起，core 全量未跑完；后续任务的"通过"必须相对本基线对比，不得把基线既有失败算作回归。
- A01 完成标准（记录提交 SHA、工具链、构建方式和未修改测试结果）已满足。

## 回退方法

```sh
git checkout -- .            # 丢弃本任务之后的改动
git reset --hard 9795a6812705190a909c7eddc38ef402b6cb8165
```
