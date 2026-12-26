# E46 贡献者致谢名单维护与校验

致谢名单（Special thanks）出现在「欢迎屏 Get Started 页」的卡片和「帮助 > 关于」里，数据源只有一个文件：
`apps/tracedraw/src/ui/thanks.rs`。头像在 `apps/tracedraw/assets/thanks/`。行为与界面见
[docs/behavior/about-and-startup.md](../behavior/about-and-startup.md) 的「Special thanks」一节。

本文件说明名单的约定、维护步骤，以及校验脚本 `scripts/ci/check_thanks.py` 的用法。

## 1. 数据在哪里

`thanks.rs` 里两个常量就是名单，顺序即界面显示顺序：

| 常量 | 人数 | 含义 | 说明 |
|---|---|---|---|
| `ORIGINAL: [Person; 10]` | 10 | 原 TraceDraw 项目的贡献者 | 上传者，卡片上标为 upstream |
| `TEAM: [Person; 5]` | 5 | 现在开发与协助方寸的成员 | 卡片上标为 team |

每人一个 `Person`：

```rust
Person {
    login: "mxl2498",
    avatar: include_bytes!("../../assets/thanks/team-01-mxl2498.png"),
},
```

- `login`：GitHub 登录名，原样保留大小写。界面显示为 `@login` 并链接到 `https://github.com/<login>`。
  必须是合法的 GitHub 登录名：只含字母、数字和单个连字符，不以连字符开头或结尾，1 到 39 个字符。
- `avatar`：`include_bytes!` 的路径相对 `thanks.rs` 所在目录（`src/ui/`），因此写成
  `../../assets/thanks/<文件名>`，编译进二进制。
- 两个数组的 `[Person; N]` 长度必须等于实际条数（否则 Rust 编译也会报错）。
- 数组里用 `//` 或 `/* */` 注释掉的行不算条目，脚本与编译器都不计。

## 2. 头像规格

| 项 | 要求 |
|---|---|
| 尺寸 | 64 × 64 像素，脚本会同时校验 PNG 头与 IHDR 尺寸 |
| 格式 | PNG，带 alpha 通道（颜色类型 6），四角透明 |
| 大小 | 单张 1 到 11 KB（现有 15 张合计约 91 KB），全部编译进二进制 |
| 命名 | `up-NN-<login 小写>.png`（ORIGINAL）或 `team-NN-<login 小写>.png`（TEAM），`NN` 为 01 起的序号 |
| 位置 | 直接放在 `apps/tracedraw/assets/thanks/` 下，不建子目录 |
| 来源 | GitHub 头像地址 `https://github.com/<login>.png?size=128` 下载后缩到 64 × 64 |

命名与字号是约定不是硬限制：名字不符合约定时脚本只报 `WARN`，不会失败，方便 login 改名时保留旧文件。

## 3. 校验脚本

```bash
python3 scripts/ci/check_thanks.py                # 校验本仓库
python3 scripts/ci/check_thanks.py --github       # 再对比 GitHub contributors
python3 scripts/ci/test_check_thanks.py           # 脚本自测（36 个用例，离线）
```

| 参数 | 默认 | 作用 |
|---|---|---|
| `--thanks-rs FILE` | `apps/tracedraw/src/ui/thanks.rs` | 名单源文件，脚本按自身位置定位仓库，不依赖当前目录 |
| `--assets-dir DIR` | 源文件旁的 `../../assets/thanks` | 头像目录 |
| `--github` | 关 | 对比 GitHub contributors，见第 5 节 |
| `--repo OWNER/NAME` | `mxl2498/fangcun-draw` | `--github` 查询的仓库 |
| `--quiet` | 关 | 不打印，只留退出码 |

退出码：`0` 通过（可能有 `WARN`）；`1` 校验失败；`2` 无法运行（源文件或头像目录不存在）。

### 检查项

| 类别 | 失败（退出码 1） | 警告（退出码 0） |
|---|---|---|
| 人数 | 某组人数不是 10 / 5；`[Person; N]` 的 N 与实际条数不符 | |
| 条目 | 缺 `login`；缺 `avatar: include_bytes!(...)`；找不到 `ORIGINAL` / `TEAM` 常量 | |
| 登录名 | 不是合法 GitHub 登录名；同一 login 出现两次（不分大小写） | |
| 头像路径 | 不在头像目录内（含子目录、跳出目录）；文件不存在；两人共用同一文件 | 文件名不符合 `up-NN-login.png` 约定 |
| 头像内容 | PNG 签名不对；IHDR 尺寸不是 64 × 64；IHDR 校验和错；缺 IEND（文件被截断）；过短 | 无 alpha 通道（四角会是方块）；目录里有没被引用的文件 |

### 输出示例

通过：

```
Special thanks: apps\tracedraw\src\ui\thanks.rs
Avatars: apps\tracedraw\assets\thanks

ORIGINAL: 10 people, contributors of the original TraceDraw project
   1. @archit995sipah-ai        64 x 64 PNG
...
TEAM: 5 people, people developing and helping Fangcun Draw
   1. @mxl2498                  64 x 64 PNG
...

OK: 15 people (ORIGINAL 10, TEAM 5), each with a 64 x 64 PNG avatar, no duplicate login.
```

失败（示例：删了头像、换错尺寸、login 重复）：

```
FAIL: ORIGINAL[5] 2CLC: the avatar file is missing: apps\tracedraw\assets\thanks\up-05-2clc.png
FAIL: ORIGINAL[10] corelsnake: the login corelsnake is already in the roster at line 56
FAIL: TEAM[2] liaoyouyue: ...\team-02-liaoyouyue.png is 48 x 48 px, not 64 x 64
FAIL: TEAM[3] Yangguo688: ...\team-03-yangguo688.png not a PNG (the signature is missing)

FAIL: 4 problem(s) in the Special thanks roster. ...
```

## 4. 维护步骤

### 新增一位协助者（TEAM）或原贡献者（ORIGINAL）

1. 取头像：`https://github.com/<login>.png?size=128`，缩放到 64 × 64，保留透明圆角，存成
   `apps/tracedraw/assets/thanks/team-06-<login 小写>.png`（ORIGINAL 用 `up-11-...`）。
2. 改 `apps/tracedraw/src/ui/thanks.rs`：把对应常量的 `[Person; 5]` 改成 `[Person; 6]`，并按显示顺序
   在数组里加上 `Person { login: "...", avatar: include_bytes!("../../assets/thanks/team-06-....png"), },`。
3. 同步改 `scripts/ci/check_thanks.py` 顶部的 `EXPECTED = {"ORIGINAL": 10, "TEAM": 6}`（只改数字，
   脚本会提示这一句）。
4. 界面文案 `welcome.thanks_body` / `welcome.thanks_upstream` / `welcome.thanks_team` 不含人数，无需改语言包；
   只有新增分组时才需要同步 `docs/behavior/about-and-startup.md`（该节列了三个 Rust 测试名）。
5. 运行校验：

   ```bash
   python3 scripts/ci/check_thanks.py
   python3 scripts/ci/check_thanks.py --github    # 可选，看是否漏人
   ```

   两者都应通过；`WARN` 出现时按提示改名或清理未被引用的旧文件。
6. 提交前由 CI 的 Rust 测试复核：`ui::thanks::tests::fifteen_distinct_people_with_avatars`
   （会在 CI 里用 `image` 解码每张头像并断言 64 × 64）与 `ui::thanks::tests::ten_distinct_names`。

### 移除或改名

1. 删掉 `thanks.rs` 里的 `Person` 并改小 `[Person; N]`，同步改 `EXPECTED`。
2. 删掉不再引用的 PNG（否则脚本报「未被任何条目引用」的 `WARN`）。
3. 只改 login 大小写或改名时，文件名按 `up-NN-<新 login>.png` 同步改；http 链接由 `profile_url` 生成，不用改别处。

### 不要做的事

- 不要只改 `ORIGINAL` / `TEAM` 的人数而不改 `EXPECTED`：CI 会失败，且提示会指向两处需要一起改。
- 不要把头像放到子目录或用 `.jpg`：`include_bytes!` 会编译进二进制，脚本按 64 × 64 PNG 校验。
- 不要把同一个 PNG 复制给两个人（脚本按「两人共用同一文件」报错），GitHub 头像应按 login 单独取。

## 5. `--github`：与 GitHub contributors 对比

```bash
GITHUB_TOKEN=ghp_xxx python3 scripts/ci/check_thanks.py --github
GH_TOKEN=ghp_xxx    python3 scripts/ci/check_thanks.py --github   # 也读 GH_TOKEN
```

- 只读一次：`GET https://api.github.com/repos/<repo>/contributors?per_page=100&anon=0`。
  只需要公开只读权限（经典 token 不需要任何 scope；细粒度 token 给 public repo 的 read 即可）。
- 输出两条建议，都不改变退出码、都不写任何文件：
  - `not in ORIGINAL or TEAM: ...`：API 列出但名单里没有的 login（含提交数），据此决定是否加入 TEAM；
  - `in TEAM, no commit credited to the login: ...`：名单里有、但 API 没列出的 login。
    GitHub 只统计默认分支的提交，用别人账号合并的 PR 会记到合并者名下，所以这一条多为提示而非错误。
- 只在 `/usr/bin/env` 中读到 `GITHUB_TOKEN` / `GH_TOKEN` 时才会联网；没有 token 时脚本打印
  `GITHUB_TOKEN (or GH_TOKEN) is not set: the comparison ... is skipped, nothing was requested`，
  不发任何请求。
- token 只放在请求头 `Authorization: Bearer ...` 里，不打印、不写入输出；请求失败（403 限流、网络不可达、
  返回非 JSON）只给一行说明并继续。
- 该对比是给维护者看的建议，不接入自动合并或发布流程。

## 6. 与测试、CI 的关系

| 检查 | 时机 | 内容 |
|---|---|---|
| `scripts/ci/check_thanks.py` | 本地，提交前 | 人数、login 合法性、重复、头像路径与 64 × 64 PNG 头、命名与孤儿文件 |
| `ui::thanks::tests::ten_distinct_names` | CI `app-test-shard` | ORIGINAL 10 个名字互不重复 |
| `ui::thanks::tests::fifteen_distinct_people_with_avatars` | CI `app-test-shard` | 15 人互不重复，每张头像能被 `image` 解码且为 64 × 64 |
| `ui::thanks::tests::the_card_shows_once_with_every_name` | CI `app-test-shard` | 卡片显示每个人的 `@login` |

脚本不依赖 Rust 工具链，可在没有 `cargo` 的机器上先查一遍；Rust 测试是最终把关（真实解码与界面渲染）。
本脚本目前尚未挂进 `.github/workflows/build.yml`（该文件正由 E47 的语言包校验分支改动，避免冲突），
接入时在 `test` 任务里加一步即可：

```yaml
      - name: Special thanks roster
        run: |
          python3 scripts/ci/test_check_thanks.py
          python3 scripts/ci/check_thanks.py
```

## 7. 常见报错对照

| 输出 | 原因 | 处理 |
|---|---|---|
| `the avatar file is missing: ...` | `include_bytes!` 指的文件不在 | 放回头像文件，或改 `thanks.rs` 的路径 |
| `is 48 x 48 px, not 64 x 64` | 头像尺寸不对 | 重缩放到 64 × 64 |
| `not a PNG (the signature is missing)` | 文件不是 PNG（可能是 JPEG/HTML） | 重新下载并转 PNG |
| `does not end with an IEND chunk` | 下载被截断 | 重新下载 |
| `the IHDR checksum is wrong` | 文件损坏或被改写过 | 重新下载 |
| `has colour type 2, so no alpha channel` | 无 alpha 的 PNG，四角会是方块 | 导出 RGBA |
| `is not a file of ...\assets\thanks` | 路径跳出头像目录或用了子目录 | 放回 `assets/thanks/` 平铺 |
| `the login X is already in the roster at line N` | 重复 login（不分大小写） | 改成正确的 login |
| `X is not a GitHub login` | 登录名带空格、点、连字符开头结尾或过长 | 按 GitHub 规则改正 |
| `declares [Person; 5] but has 4 entries` | 改条目忘了改长度 | 让数字与条数一致 |
| `has 6 people, the roster is 5` | 人数与策略不符 | 改 `EXPECTED` 与本文第 1 节 |
| `the avatar file X does not follow the name Y` | 文件名未按约定 | 改名为 `up-NN-login.png` / `team-NN-login.png` |
| `X is not used by any person` | 目录里有没被引用的图 | 删除，或加进名单 |
