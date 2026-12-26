# E48 任务表与 ROADMAP / HANDOFF 同步脚本

`docs/fangcun/DesignTasks-v1.1.csv` 是任务状态的唯一来源。本脚本从它计算各阶段与合计统计，核对并（可选）更新 `docs/fangcun/ROADMAP.md` 与 `HANDOFF.md` 里机器可识别的统计数字。GitHub 扫描只提供建议。另有回填模式，需人工指定任务与 PR 或 Issue 的对应关系。

实现文件：

- `scripts/ci/sync_task_docs.py`
- `scripts/ci/test_sync_task_docs.py`（单元测试）
- 本说明

只用 Python 3 标准库，不依赖 `git`、`gh` 或第三方包。只有 `--backfill` 与 `--apply` 一起使用才会修改任务表。

任务表、映射和文档自身为软链接时，脚本会在读取前停止。写入前会再次核对目标和原文。`--github` 和 `--fetch` 均拒绝 API 重定向，遇到跳转请核对仓库和 API 地址后再试。

## 用法

```bash
# 默认干跑：核对差异，有差异返回 1，一致返回 0
python3 scripts/ci/sync_task_docs.py
python3 scripts/ci/sync_task_docs.py --check

# 只更新文档里机器可识别的统计数字/表格行（保留其余全部内容）
python3 scripts/ci/sync_task_docs.py --write

# 只读扫描 GitHub，输出“可能可更新状态”的建议（需 GITHUB_TOKEN）
GITHUB_TOKEN=... python3 scripts/ci/sync_task_docs.py --github

# 可选参数：--tasks / --roadmap / --handoff 指定路径，--repo owner/name（默认 mxl2498/fangcun-draw），
# --api-url（GitHub Enterprise 或本地测试），--branch（默认 main）
```

默认路径相对脚本所在仓库解析（`docs/fangcun/DesignTasks-v1.1.csv`、`docs/fangcun/ROADMAP.md`、`HANDOFF.md`），可在任意目录运行。

退出码：`0` 无差异或更新完成；`1` 有差异（或仍有需人工处理的项）；`2` 无法执行（CSV 坏了、文件缺失、缺少 token、网络/HTTP 错误等，错误信息写到 stderr）。

## --check 核对什么

1. **阶段统计表**：表头同时含 `阶段`、`任务数`、`已完成`、`剩余` 的 Markdown 表格（`里程碑`、`名称`、`状态` 列可选，列顺序从实际表头解析，不写死）。
   - 阶段行按首格识别：`A`、`A 原生接入与可回退编辑` 均可；合计行首格为 `合计` / `总计` / `Total`（可带 `**`）。
   - 核对每个阶段与合计行的 `任务数`、`已完成`、`剩余`，以及（有 `里程碑` 列时）该列是否等于 CSV 的“阶段”列（0.1–0.5）。
   - `状态` 列是人工说明文字，**不改写、不判失败**；只在明显过时（如阶段已全部 DONE 但状态仍写“未开始”“REVIEW”等）时打印“提示”。
2. **状态计数行**：`N 项 `STATUS`` 形式的文字（例如 ROADMAP 里的“剩余包括 2 项 `REVIEW` 和 81 项 `TODO`”），按 CSV 中的 REVIEW / TODO / DOING / BLOCKED / DONE 计数核对。

一处差异输出一行：路径 + 行号 + 目标 + 字段 + `旧 -> 新`；无法自动修复的差异（缺少阶段行、多出未知阶段行、单元格不是数字）标注“（需人工）”，同样让 `--check` 返回 1。

## --write 改什么、保留什么

- 只改上节列出的单元格数字（保留 `**` 加粗与两侧空格）与状态计数里的数字。
- 其余字节原样保留：UTF-8 BOM、CRLF 行尾、表头/分隔行、`名称`/`状态`/备注等人工文字、表格以外的段落、`<details>` 历史区域。
- 按文件原子写入（临时文件 + `os.replace`），幂等：再跑一次输出“无需更新”；有剩余需人工项时返回 1。
- 不改任务表 CSV，不改 `HANDOFF.md` 里没有识别到进度块的内容。

## 作用域规则（历史记录与人工段落不被改动）

1. 文档中有 `<!-- e48:sync:start -->` 与 `<!-- e48:sync:end -->` 时，**只有两行标记之间**是机器管理区；标记不成对直接报错（退出码 2）。标记是 HTML 注释，不影响 Markdown 渲染。
2. 没有标记时，`<details> ... </details>` 折叠块内一律视为历史记录，跳过不核对也不改写；其余行按上面的表头/状态计数规则识别。
3. 现状：`ROADMAP.md` 的阶段统计表和状态计数行都在折叠块之外，`--check` 当前核对通过；`HANDOFF.md` 唯一的全阶段表在“历史交接”的 `<details>` 里（截至 2026-12-24 的快照），所以 `--check` 会提示“未找到可同步的进度块，跳过（第 37 行的阶段统计表在历史 `<details>` 区域内，保持原样）”。
4. 若希望 HANDOFF 也自动同步，在它的非折叠位置放一个带标记的实时块即可（脚本不用改）：

   ```markdown
   <!-- e48:sync:start -->

   | 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |
   |---|---|---|---|---|
   | A 原生接入与可回退编辑 | 0.1 | 10 | 10 | 0 |
   | **合计** | | **130** | **47** | **83** |

   <!-- e48:sync:end -->
   ```

   列的写法同 ROADMAP（可加 `名称` / `状态` 列；`阶段` 列可只写阶段字母）。

## --github 只读建议

需要环境变量 `GITHUB_TOKEN`（没有时打印明确错误并返回 2，不读写任何文件）。脚本只发 GET 请求，token 只用于 `Authorization` 头，不打印、不落盘；错误信息里也会把 token 替换成 `***`。网络或 HTTP 失败时给出清晰错误并返回 2，不破坏任何文件。

扫描内容与建议：

- CSV 中所有非 `DONE` 任务在“验证命令与结果 / 证据路径或提交 / 阻塞及下一步”里引用的 `#N`、`pull/N`、`issues/N`、7–40 位十六进制提交：
  - 引用的 PR 已合并 → 建议核对完成标准后改 `DONE`；仍开放 → 合并前可考虑置 `REVIEW`；已关闭未合并 → 核对证据是否适用。
  - 引用的 Issue 已关闭/仍开放 → 对应建议。
  - 引用的提交随已合并 PR 进入，或已在 `--branch`（默认 `main`）中 → 建议核对后更新；未合入或未找到 → 记入“说明”。
- 开放的 PR / Issue（各取第一页 100 条）与最近更新的已合并 PR（30 条）：标题或正文提到 CSV 里的任务 ID 且该任务尚非 `DONE` 时给出建议。
- 只输出建议，不自动改 CSV、不自动改 ROADMAP/HANDOFF、不写评论、不建分支。

## --backfill 按人工核准的映射回填

先核对任务 ID 与本仓库中的 PR 或 Issue 编号。将核准的映射存成 JSON 数组，例如下面的离线样例 `approved.json`。样例中的状态仅用于演示，请勿直接写入正式表。

```json
[
  {"task":"Q05","type":"pr","number":133,"state":"closed","base":"main","merged":true,"updated_at":"2026-12-25T12:00:00Z"},
  {"task":"U10","type":"issue","number":102,"state":"closed","state_reason":"completed","updated_at":"2026-12-25T12:00:00Z"}
]
```

```bash
# 先预览离线快照，有待回填项返回 1
python3 scripts/ci/sync_task_docs.py --backfill approved.json
# 只对指定任务查询最新状态，需预先设置只读 GITHUB_TOKEN
python3 scripts/ci/sync_task_docs.py --backfill approved.json --fetch --task Q05 --since 2026-12-25T00:00:00Z
# 人工核准后，按已核对的离线快照写入 CSV。文档统计仍用原来的命令单独处理
python3 scripts/ci/sync_task_docs.py --backfill approved.json --apply
python3 scripts/ci/sync_task_docs.py --check
python3 scripts/ci/sync_task_docs.py --write
```

- 默认离线使用快照。加 `--fetch` 时映射只需 `task`、`type`、`number`，脚本按编号从 GitHub 官方 API 读取本仓库的状态。两种方式均不按标题、正文或任务编号猜测关联。
- `--task` 可重复指定，在请求前筛选。可选 `--since` 要求状态记录含带时区的 `updated_at`，保留不早于该时间的更新。离线快照的真实性需人工核对，在线预览后加 `--apply` 会重新查询。
- 合入 `main` 的 PR 或明确以 `completed` 关闭的 Issue 最多推进到 `REVIEW`，仍需按完成标准验收。未合并就关闭的 PR、其他目标分支及普通关闭不推进。开放且指向 `main` 的 PR 在没有其他 `DOING`、依赖均为 `DONE` 时按表序只启动一项。
- 保留已有 `REVIEW`、`BLOCKED`、`DONE`。仅改选中行的状态，向证据列追加去重的来源链接。保留旧证据、验证结果、人工备注、引号、BOM 与换行。网络错误、无效映射、坏 CSV 或检测到并发修改时停止写入，返回 2。

## 测试

```bash
python3 scripts/ci/test_sync_task_docs.py
# 或
python3 -m unittest discover -s scripts/ci -p "test_sync_task_docs.py"
```

覆盖：各阶段/合计统计与状态计数、坏 CSV 与编码错误、`--check` 检测差异且不写文件、`--write` 只改统计并保留人工段落/BOM/CRLF、幂等、里程碑同步、`<details>` 与同步标记的作用域、`HANDOFF` 历史表跳过与实时表更新、需人工项（缺行/未知行/非数字单元格）、`--github` 缺 token、HTTP 错误脱敏、建议生成与不改文件；最后一项用仓库真实文档核对当前 `--check` 为 0 差异。

## 已知限制

- 只维护“统计数字”，不维护正文里的总数描述（如标题“全 13 阶段 / 130 项”、进度日期与提交 SHA）与 `状态` 列的自由文本；这些仍需人工更新，脚本只在状态列明显过时给出“提示”。
- 表格必须逐行连续、无空行；跨行的复杂表格或 `>` 引用块里的表格不会被识别。
- `--github` 的开放列表只取第一页（100 条），建议仅供参考，不代替按完成标准逐项验收。
- 同步标记只能出现一对；标记之间的所有识别到的统计块都会被维护。
- 回填不会判定 `DONE`。正式验收、人工备注和最终证据仍按 `HANDOFF.md` / `ROADMAP.md` 的持续执行规则维护。
