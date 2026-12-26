# E35 网页版工作流稳定化与全平台构建裁剪（GitHub Issue #205）

分支：`feat/e35-web-workflow-stabilize`（基于最新 `origin/main` b0d449f）
范围：`.github/workflows/build.yml`、`.github/workflows/fangcun-web.yml`、`scripts/ci/check_web_workflow.py`（新增）、`scripts/ci/test_check_web_workflow.py`（新增）、`docs/fangcun/e35-web-workflow.md`（本文件）。

## 目标

主分支每次推送都会触发全部平台的构建（桌面 Windows/Linux/macOS、Android 与模拟器、Flatpak、网页版）并刷新 nightly 预发布，一次运行接近 40 分钟且反复互相取消。这让普通改动的反馈变慢，也让正式发版路径被日常推送淹没。E35 把日常更新收敛到只跑网页版，把重型构建留给明确需要它们的时机，正式发版路径保持不变。

## 触发约定（改动后）

`build.yml`：

| 事件 | 跑的 job | 不跑的 job |
| --- | --- | --- |
| 普通推送到 `main` | `test`、`app-test*`、`web`、`pages-config`、`pages` | `build`、`android`、`android-emulator`、`flatpak`、`release`、`chocolatey`、`store` |
| 版本标签 `v*` | 全部（含 `release`、`chocolatey`、`store`） | 无 |
| 每日定时（UTC 02:17） | 全部（含 `release` 刷新 nightly） | 无 |
| 手动运行（Actions > build > Run workflow） | 全部；填了版本号时额外发正式版 | 无 |
| 普通 PR | `test`、`app-test*` | 其余（需 `full-ci` 标签才跑全平台） |
| 带 `full-ci` 标签的 PR | 全部平台（不含 `release`） | `release`、`chocolatey`、`store` |

`fangcun-web.yml`：手动运行 + 每日定时（UTC 02:23），只构建网页版并部署 Pages，不碰其他平台。

两个定时错开 6 分钟：网页版先跑，主工作流的 nightly 随后用同一天的代码出安装包。

## 具体改动

- `build.yml`
  - 新增 `schedule` 触发（UTC 每日 02:17），给全平台构建和 nightly 一个稳定的时间点。
  - `build`、`android`、`flatpak` 三个重型 job 加显式条件：只在版本标签、每日定时、手动运行或带 `full-ci` 标签的 PR 上跑；普通推送到 `main` 直接跳过。`flatpak` 原本靠 `needs: build` 隐式跟随，现在写成显式条件，语义不再依赖推断。
  - `release` job 不再在普通推送到 `main` 时运行，只在版本标签、每日定时和手动填版本号时运行；发布说明里「每次推送自动更新」改为「每日定时更新」。
  - `pages-config` 的条件加上 `schedule`，定时运行也能部署 Pages。
  - `test` job 增加 `Web workflow` 步骤：跑新脚本的自测和检查，防止触发约定被后来的改动回退。
- `fangcun-web.yml`
  - 新增 `schedule` 触发（UTC 每日 02:23）。
  - `web` job 加 `timeout-minutes: 45`，`deploy` job 加 `timeout-minutes: 15`，避免卡住的运行一直占着并发名额。
  - 新增 `Check the site` 步骤，在发布前核对产物：模块、页面、脚本、应用清单（`manifest.webmanifest`）、服务 worker（`sw.js`）和语言文件都在，页面里没有残留的 `@VERSION@` / `@BUILD@` 占位符，`data-wasm-size` 与模块实际大小一致。
- `scripts/ci/check_web_workflow.py`（新增）
  - 只用标准库读两个工作流文件，核对上面表格里的规则：重型 job 不在普通推送跑、仍保留标签/定时/手动/full-ci 四条路径、`release` 仍发 nightly 与版本标签、Pages 在推送时仍部署、网页版工作流仍按需可手动触发。
  - 退出码 0 表示规则成立，1 表示有规则被破坏，2 表示读不到文件。
- `scripts/ci/test_check_web_workflow.py`（新增）
  - 11 个用例，给脚本自身做自测：符合约定的文件通过，缺条件、会在每次推送跑、丢掉 full-ci、丢掉 nightly、丢掉版本标签、丢掉 Pages 推送、网页版工作流没有定时等情况都会被抓住。

## 验证

本机没有 Rust 工具链，不做本地编译，以云端 CI 为准。已做的本地检查：

- `python3 scripts/ci/check_web_workflow.py`：退出码 0，10 条规则全部成立。
- `python3 scripts/ci/test_check_web_workflow.py`：11 个用例通过。
- 两个工作流文件用 YAML 解析器读取成功，各 job 的 `if` 条件逐条打印核对。
- 触发矩阵用脚本模拟核对：普通推送只跑 `test` / `app-test` / `web` / `pages`；标签、定时、手动仍跑全平台并出 release；普通 PR 不跑重型 job，`full-ci` 的 PR 跑全平台。

云端 CI（PR 检查）待这次提交上传后确认。

## 未验证

- 云端 Actions 的实际运行结果还没看，普通推送是否真的只跑网页版、Pages 是否真的部署成功、定时任务是否真的触发，都要等云端运行记录。
- 正式发版流程（版本标签 → 安装包 → release → Chocolatey / Store）本机没有跑过，只有工作流条件的静态核对。
- 网页版页面、Pages 站点没有人工点开检查。

## 回退

改动都在两个工作流文件里。回退方式是还原 `.github/workflows/build.yml` 和 `.github/workflows/fangcun-web.yml` 到改动前的样子，并删除两个新脚本；不需要动任何 Rust 代码或数据文件，改动对运行中的应用没有影响。
