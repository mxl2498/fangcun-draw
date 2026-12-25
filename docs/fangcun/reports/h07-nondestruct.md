# H07 非破坏编辑：复现步骤与测试结果（#121）

## 范围

本轮按 #121 帖内约定，用模拟位图数据并行实现独立组件与测试，H06（#120）尚未合入，暂不接入主流程。使用虚构样稿与模拟服务，不上传客户资料或密钥，不调用付费接口，不改动界面，因此无新增文案或语言包键。

- `apps/tracedraw/src/assistant/nondestruct_edit.rs`：只读原图快照与工作副本，裁切、蒙版、调色、取消、撤销与失败恢复。
- `apps/tracedraw/src/assistant/nondestruct_manifest.rs`：按 H04 格式（`schema = 1`）把编辑结果作为交换清单返回矢量侧，含能力摘要、图片与原图 SHA-256、动作名、成功标志与 H03/H04 原因码；`replace_original` 恒为 `false`。

## 复现步骤（离线）

1. 从最新 `origin/main` 切出独立分支，确认上述两个模块已由 `assistant/mod.rs` 注册。
2. 运行离线单元测试：

   ```sh
   cargo test -p tracedraw --lib assistant::nondestruct_edit
   cargo test -p tracedraw --lib assistant::nondestruct_manifest
   ```

3. 运行格式、静态检查与全量测试：

   ```sh
   cargo fmt --all
   cargo clippy --workspace --tests
   cargo test --workspace
   python3 scripts/ci/check_merged_work.py --base origin/main --head HEAD
   ```

4. 场景对应关系（均为纯内存模拟位图，无真实宿主与外部依赖）：
   - 裁切：`Edit::Crop` 在副本上改变尺寸与像素，原图字节与校验值不变。
   - 蒙版：`Edit::Mask` 的矩形与椭圆、正/反相，将区域外（或区域内）像素 alpha 置 0，保留 RGB。
   - 调色：`Edit::ColorAdjust` 的亮度、对比度、饱和度只作用于 alpha > 0 的像素，逐通道钳位到 0..=255。
   - 取消/撤销：`Session::cancel` 丢弃全部编辑与撤销栈，`Session::undo` 逐步回退到原图；重复撤销安全。
   - 失败恢复：零尺寸/越界裁切、零尺寸蒙版、超出 ±100 的调色参数返回 `Err`，副本逐字节不变，撤销栈不变；拒绝后仍可继续正常编辑。
   - 清单返回：`EditManifest` 携带 H04 字段与原因码，成功与拒绝都产出清单；`check` 拒绝错任务、能力变化、校验值不符与任何替换原图的清单。

## 实际结果

- 本地静态检查通过：非测试代码无 `unwrap` / `expect` / `panic!` / `todo!`，无裸索引；无 em dash；新增行宽不超过 100 列。
- 本地门禁 `python3 scripts/ci/check_merged_work.py --base origin/main --head HEAD` 通过：无已合并工作丢失，无测试函数消失。
- 测试函数：`nondestruct_edit.rs` 13 个，`nondestruct_manifest.rs` 7 个，共 20 个离线单元测试。

**未验证项**：本地环境没有 Rust 工具链（无 `cargo` / `rustc` / `rustfmt`），上述 20 个测试仅静态编写，**尚未编译、尚未执行**，不得视为通过。需云端 CI 完成 `cargo fmt` / `cargo clippy` / `cargo test` 验证；结果以 CI 为准。

## 回退方法

本分支只新增两个独立模块并修改 `assistant/mod.rs` 的 5 行（模块声明与文档），未触及主流程、界面或语言包。回退时删除这两个文件并撤销 `assistant/mod.rs` 的改动即可，不影响既有文档、历史或设置。
