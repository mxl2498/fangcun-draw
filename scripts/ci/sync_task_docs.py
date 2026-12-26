#!/usr/bin/env python3
"""Keep the progress tables of ROADMAP.md / HANDOFF.md in step with the task CSV.

Usage:
  python3 scripts/ci/sync_task_docs.py [--check]      # default: dry run, report differences
  python3 scripts/ci/sync_task_docs.py --write        # update only the machine-readable numbers
  python3 scripts/ci/sync_task_docs.py --github       # read-only GitHub suggestions (needs GITHUB_TOKEN)
      Scans open PRs/Issues, recently updated merged PRs and every PR/Issue/commit the
      non-DONE rows of the CSV point at; prints only suggestions. It never edits the CSV,
      the documents or anything on GitHub, and never prints the token.

  python3 scripts/ci/sync_task_docs.py --backfill MAP.json [--fetch] [--task ID] [--since UTC] [--apply]
      Only explicit task-to-PR/issue mappings can update CSV status and append evidence.
      Preview by default. No acceptance decision is made by this mode.

Source of truth: docs/fangcun/DesignTasks-v1.1.csv
  (ID, 阶段, 任务, 依赖_空格分隔, 完成标准, 状态, 验证命令与结果, 证据路径或提交, 阻塞及下一步, 回退方法)
  阶段 column holds the milestone (0.1 .. 0.5); the stage letter is the first letter of the ID.

Machine-readable targets in the documents:
  * Markdown tables whose header has 阶段 + 任务数 + 已完成 + 剩余 (optional 里程碑 / 名称 / 状态).
    Stage rows are matched by their first cell ("A", "A 原生接入与可回退编辑", ...), the
    total row by "合计" / "总计" / "Total". Updated cells: 任务数, 已完成, 剩余, 里程碑.
    The 状态 column is free text written by people: it is never rewritten (an advisory is
    printed when it looks out of date).
  * Status counts written as `N 项 `STATUS`` (for example "2 项 `REVIEW` 和 81 项 `TODO`").

Scope rules (so history and hand-written prose are never touched):
  * If a document contains <!-- e48:sync:start --> ... <!-- e48:sync:end -->, only the lines
    between the markers are machine-managed.
  * Otherwise every line inside a <details> ... </details> block is treated as a historical
    record and skipped, as are tables outside the managed lines.
  * --write rewrites only the cells / numbers listed above. Every other byte of the file is
    kept as it was, including UTF-8 BOM, CRLF line endings, spacing and human notes.
    Only --backfill together with --apply can modify the task CSV.

Exit codes: 0 = consistent / update done; 1 = differences found (or left for a human);
2 = the check could not run (bad CSV, missing file, GitHub error, missing token).

Standard library only (plus the `git`-free GitHub REST calls through urllib).
"""

from __future__ import annotations

import argparse
import collections
import csv
import io
import json
import os
import re
import sys
import tempfile
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from datetime import datetime
from http.client import HTTPException
from pathlib import Path

KNOWN_STATUSES = ("TODO", "DOING", "REVIEW", "DONE", "BLOCKED")
STATUS_ORDER = ("DONE", "REVIEW", "DOING", "BLOCKED", "TODO")
TOTAL_LABELS = ("合计", "总计", "Total", "TOTAL", "total")
MARK_START = "<!-- e48:sync:start -->"
MARK_END = "<!-- e48:sync:end -->"
CELL_DECOR = " \t\u3000*`"

HEADER_KEYS = {
    "阶段": "stage",
    "里程碑": "milestone",
    "名称": "name",
    "任务数": "total",
    "已完成": "done",
    "剩余": "remaining",
    "状态": "status",
}


class SyncError(Exception):
    """A problem that stops the run (exit code 2)."""


class GitHubError(Exception):
    def __init__(self, message, status=None):
        super().__init__(message)
        self.status = status


# ---------------------------------------------------------------- task table


@dataclass
class TaskRow:
    id: str
    milestone: str
    status: str
    name: str = ""
    verify: str = ""
    evidence: str = ""
    blocker: str = ""


@dataclass
class StageStats:
    code: str
    milestone: str
    total: int = 0
    done: int = 0
    remaining: int = 0
    statuses: collections.Counter = field(default_factory=collections.Counter)


class TaskStats:
    def __init__(self, stages, rows):
        self.stages = stages  # code -> StageStats, in CSV order
        self.rows = rows
        self.by_id = {r.id: r for r in rows}

    @property
    def total(self):
        return sum(s.total for s in self.stages.values())

    @property
    def done(self):
        return sum(s.done for s in self.stages.values())

    @property
    def remaining(self):
        return self.total - self.done

    def status_counts(self):
        counts = collections.Counter()
        for s in self.stages.values():
            counts.update(s.statuses)
        return counts

    def status_count(self, status):
        return sum(s.statuses.get(status, 0) for s in self.stages.values())

    def summary(self):
        counts = self.status_counts()
        parts = [f"{s} {counts[s]}" for s in STATUS_ORDER if counts.get(s)]
        for s in sorted(counts):
            if s not in STATUS_ORDER and counts[s]:
                parts.append(f"{s} {counts[s]}")
        return " / ".join(parts) or "-"


def load_tasks(path):
    raw = read_bytes(path)
    if not raw.strip():
        raise SyncError(f"{path}: 任务表是空文件")
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError as e:
        raise SyncError(f"{path}: 不是有效的 UTF-8（{e}）") from None
    return parse_tasks_text(text, str(path))


def parse_tasks_text(text, name="任务表"):
    try:
        rows = list(csv.reader(io.StringIO(text, newline="")))
    except csv.Error as e:
        raise SyncError(f"{name}: CSV 解析失败（{e}）") from None
    if not rows:
        raise SyncError(f"{name}: 文件为空或没有表头")
    header = [c.strip() for c in rows[0]]
    for required in ("ID", "阶段", "状态"):
        if required not in header:
            raise SyncError(f"{name}: 缺少列 “{required}”（实际列：{', '.join(header)}）")
    idx = {c: i for i, c in enumerate(header)}

    def cell(row, column):
        i = idx.get(column)
        return row[i].strip() if i is not None and i < len(row) else ""

    stages = {}
    parsed = []
    seen = {}
    for lineno, row in enumerate(rows[1:], start=2):
        if not row or all(not c.strip() for c in row):
            continue
        if len(row) != len(header):
            raise SyncError(f"{name}: 第 {lineno} 行有 {len(row)} 个字段，期望 {len(header)} 个")
        task_id = row[idx["ID"]].strip()
        if not re.fullmatch(r"[A-Z]\d{2}", task_id):
            raise SyncError(f"{name}: 第 {lineno} 行 ID 无法识别：{task_id!r}（应为一个大写字母加两位数字）")
        if task_id in seen:
            raise SyncError(f"{name}: ID {task_id} 重复（第 {seen[task_id]} 行与第 {lineno} 行）")
        seen[task_id] = lineno
        milestone = cell(row, "阶段")
        if not milestone:
            raise SyncError(f"{name}: 第 {lineno} 行（{task_id}）的里程碑（阶段列）为空")
        raw_status = cell(row, "状态")
        status = raw_status.upper()
        if status not in KNOWN_STATUSES:
            raise SyncError(
                f"{name}: 第 {lineno} 行（{task_id}）状态无法识别：{raw_status!r}"
                f"（允许：{', '.join(KNOWN_STATUSES)}）"
            )
        code = task_id[0]
        stage = stages.get(code)
        if stage is None:
            stage = stages[code] = StageStats(code, milestone)
        elif stage.milestone != milestone:
            raise SyncError(
                f"{name}: 阶段 {code} 的里程碑不一致：{stage.milestone} 与 {milestone}（{task_id}）"
            )
        stage.total += 1
        stage.statuses[status] += 1
        if status == "DONE":
            stage.done += 1
        parsed.append(
            TaskRow(
                id=task_id,
                milestone=milestone,
                status=status,
                name=cell(row, "任务"),
                verify=cell(row, "验证命令与结果"),
                evidence=cell(row, "证据路径或提交"),
                blocker=cell(row, "阻塞及下一步"),
            )
        )
    if not parsed:
        raise SyncError(f"{name}: 没有任何任务行")
    for stage in stages.values():
        stage.remaining = stage.total - stage.done
    return TaskStats(stages, parsed)


# ---------------------------------------------------------------- file helpers


def reject_symlink(path):
    if Path(path).is_symlink():
        raise SyncError(f"{path} 是软链接，已停止操作")


def read_bytes(path):
    reject_symlink(path)
    try:
        return Path(path).read_bytes()
    except OSError as e:
        raise SyncError(f"无法读取 {path}：{e}") from None


def read_document(path):
    raw = read_bytes(path)
    bom = raw.startswith(b"\xef\xbb\xbf")
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError as e:
        raise SyncError(f"{path}: 不是有效的 UTF-8 文本（{e}）") from None
    return text, bom


def write_document(path, text, bom, original=None):
    data = text.encode("utf-8")
    if bom:
        data = b"\xef\xbb\xbf" + data
    target = Path(path)
    reject_symlink(target)
    tmp = None
    try:
        mode = target.stat().st_mode & 0o777
        with tempfile.NamedTemporaryFile(dir=target.parent, delete=False) as staged:
            tmp = Path(staged.name)
            staged.write(data)
        tmp.chmod(mode)
        if original is not None and read_document(target) != (original, bom):
            raise SyncError(f"{path} 在扫描期间被修改，未覆盖")
        reject_symlink(target)
        os.replace(tmp, target)
        tmp = None
    except OSError as e:
        raise SyncError(f"写入 {path} 失败：{e}") from None
    finally:
        if tmp is not None:
            tmp.unlink(missing_ok=True)


def split_lines(text):
    """Split on "\\n" only, keeping the line ends (so CRLF survives)."""
    lines = []
    start = 0
    while True:
        i = text.find("\n", start)
        if i < 0:
            if start < len(text):
                lines.append(text[start:])
            break
        lines.append(text[start : i + 1])
        start = i + 1
    return lines


def line_body(line):
    return line.rstrip("\r\n")


# ---------------------------------------------------------------- markdown


@dataclass
class Diff:
    path: str
    line: int
    kind: str  # row | milestone | count | missing-row | unknown-row | unparsed
    target: str
    field: str
    old: str
    new: str
    fixable: bool = True

    def describe(self):
        where = f"{self.path}:{self.line}" if self.line else self.path
        flag = "" if self.fixable else "（需人工）"
        return f"{where}  {self.target} {self.field}：{self.old} -> {self.new}{flag}"


@dataclass
class DocResult:
    path: str
    original: str
    new_text: str
    diffs: list
    advisories: list
    blocks: list
    skipped: list

    @property
    def found(self):
        return bool(self.blocks)

    @property
    def fixable(self):
        return [d for d in self.diffs if d.fixable]

    @property
    def problems(self):
        return [d for d in self.diffs if not d.fixable]


def clean_cell(text):
    return text.strip(CELL_DECOR)


def row_cell_spans(body):
    """(start, end) of every cell's content in a Markdown table row, or None."""
    stripped = body.lstrip()
    if not stripped.startswith("|"):
        return None
    base = len(body) - len(stripped)
    spans = []
    i = base + 1
    start = i
    n = len(body)
    while i < n:
        ch = body[i]
        if ch == "\\" and i + 1 < n and body[i + 1] == "|":
            i += 2
            continue
        if ch == "|":
            spans.append((start, i))
            i += 1
            start = i
            continue
        i += 1
    if body[start:].strip():
        spans.append((start, n))
    return spans


def header_mapping(body, spans):
    if not spans:
        return None
    mapping = {}
    for idx, (s, e) in enumerate(spans):
        key = clean_cell(body[s:e])
        if key in HEADER_KEYS:
            mapping[HEADER_KEYS[key]] = idx
    if {"stage", "total", "done", "remaining"} <= set(mapping):
        return mapping
    return None


def is_separator_row(body):
    spans = row_cell_spans(body)
    if not spans or len(spans) < 2:
        return False
    return all(re.fullmatch(r":?-{1,}:?", body[s:e].strip()) for s, e in spans)


def replace_number(raw, value):
    m = re.fullmatch(r"(\s*)(\*\*|\*|`)?(\d+)(\*\*|\*|`)?(\s*)", raw)
    if not m:
        return None
    lead, open_m, _, close_m, tail = m.groups()
    open_m = open_m or ""
    close_m = close_m or ""
    if open_m != close_m:
        return raw[: m.start(3)] + str(value) + raw[m.end(3) :]
    return f"{lead}{open_m}{value}{close_m}{tail}"


def replace_text(raw, value):
    m = re.fullmatch(r"(\s*)(\*\*|\*|`)?([^\s*`]+)(\*\*|\*|`)?(\s*)", raw)
    if not m:
        if clean_cell(raw) == "" and "*" not in raw and "`" not in raw:
            lead = raw[: len(raw) - len(raw.lstrip())]
            tail = raw[len(raw.rstrip()) :]
            return f"{lead}{value}{tail}"
        return None
    lead, open_m, _, close_m, tail = m.groups()
    open_m = open_m or ""
    close_m = close_m or ""
    if open_m != close_m:
        return raw[: m.start(3)] + str(value) + raw[m.end(3) :]
    return f"{lead}{open_m}{value}{close_m}{tail}"


def live_mask(bodies):
    """Which lines are machine-managed (see the module docstring)."""
    starts = [i for i, b in enumerate(bodies) if MARK_START in b]
    ends = [i for i, b in enumerate(bodies) if MARK_END in b]
    if starts or ends:
        if not starts or not ends or starts[0] >= ends[-1]:
            raise SyncError(
                f"同步标记不成对：需要 {MARK_START} 后跟 {MARK_END}（找到 start {len(starts)} 个、end {len(ends)} 个）"
            )
        lo, hi = starts[0] + 1, ends[-1]
        return [lo <= i < hi for i in range(len(bodies))]
    mask = []
    depth = 0
    for body in bodies:
        opens = len(re.findall(r"<details\b", body, re.IGNORECASE))
        closes = len(re.findall(r"</details\s*>", body, re.IGNORECASE))
        live = depth == 0 and opens == 0
        depth = max(0, depth + opens - closes)
        mask.append(live)
    return mask


PROSE_RE = re.compile(r"(?P<num>\d+)(?P<mid>\s*项\s*`)(?P<status>[A-Z]+)(?P<post>`)")


def scan_document(text, stats, path=""):
    lines = split_lines(text)
    bodies = [line_body(l) for l in lines]
    endings = [l[len(b) :] for l, b in zip(lines, bodies)]
    mask = live_mask(bodies)

    diffs = []
    advisories = []
    blocks = []
    skipped = []
    edits = {}  # line index -> [(start, end, replacement)]

    def add_edit(li, start, end, repl):
        for s, e, _ in edits.get(li, ()):
            if s == start and e == end:
                return
        edits.setdefault(li, []).append((start, end, repl))

    def check_total_row(li, raw_cells, spans):
        for key, label, value in (
            ("total", "任务数", stats.total),
            ("done", "已完成", stats.done),
            ("remaining", "剩余", stats.remaining),
        ):
            idx = mapping_ids[key]
            if idx >= len(raw_cells):
                diffs.append(Diff(path, li + 1, "unparsed", "合计", label, "（缺单元格）", str(value), False))
                continue
            raw = raw_cells[idx]
            old = clean_cell(raw)
            if old == str(value):
                continue
            new_raw = replace_number(raw, value)
            if new_raw is None or not re.fullmatch(r"-?\d+", old):
                diffs.append(Diff(path, li + 1, "unparsed", "合计", label, old or "（空）", str(value), False))
                continue
            start, end = spans[idx]
            add_edit(li, start, end, new_raw)
            diffs.append(Diff(path, li + 1, "row", "合计", label, old, str(value), True))

    def check_stage_row(li, code, raw_cells, spans):
        stage = stats.stages.get(code)
        if stage is None:
            diffs.append(Diff(path, li + 1, "unknown-row", code, "阶段行", code, "（任务表没有该阶段）", False))
            return
        for key, label, value in (
            ("total", "任务数", stage.total),
            ("done", "已完成", stage.done),
            ("remaining", "剩余", stage.remaining),
        ):
            idx = mapping_ids[key]
            if idx >= len(raw_cells):
                diffs.append(Diff(path, li + 1, "unparsed", code, label, "（缺单元格）", str(value), False))
                continue
            raw = raw_cells[idx]
            old = clean_cell(raw)
            if old == str(value):
                continue
            new_raw = replace_number(raw, value)
            if new_raw is None or not re.fullmatch(r"-?\d+", old):
                diffs.append(Diff(path, li + 1, "unparsed", code, label, old or "（空）", str(value), False))
                continue
            start, end = spans[idx]
            add_edit(li, start, end, new_raw)
            diffs.append(Diff(path, li + 1, "row", code, label, old, str(value), True))

        idx = mapping_ids.get("milestone")
        if idx is not None and idx < len(raw_cells):
            raw = raw_cells[idx]
            old = clean_cell(raw)
            if old != stage.milestone:
                new_raw = replace_text(raw, stage.milestone)
                if new_raw is None:
                    diffs.append(
                        Diff(path, li + 1, "milestone", code, "里程碑", old or "（空）", stage.milestone, False)
                    )
                else:
                    start, end = spans[idx]
                    add_edit(li, start, end, new_raw)
                    diffs.append(
                        Diff(path, li + 1, "milestone", code, "里程碑", old or "（空）", stage.milestone, True)
                    )

        idx = mapping_ids.get("status")
        if idx is not None and idx < len(raw_cells):
            note = clean_cell(raw_cells[idx])
            stale_done = (
                stage.remaining == 0
                and stage.total > 0
                and any(word in note for word in ("未开始", "REVIEW", "TODO", "BLOCKED"))
            )
            stale_start = stage.done > 0 and "未开始" in note and "DONE" not in note.upper()
            if stale_done or stale_start:
                advisories.append(
                    f"{path}:{li + 1} 阶段 {code} 的计数已变为 {stage.done}/{stage.total}，"
                    f"但状态列仍写着 “{note}”，请人工核对状态说明"
                )

    mapping_ids = {}
    seen_stages = set()
    table_found = False
    i = 0
    n = len(lines)
    while i < n:
        spans = row_cell_spans(bodies[i])
        mapping = header_mapping(bodies[i], spans)
        if not mapping or i + 1 >= n or not is_separator_row(bodies[i + 1]):
            i += 1
            continue
        mapping_ids = mapping
        live = mask[i]
        j = i + 2
        row_count = 0
        while j < n:
            row_spans = row_cell_spans(bodies[j])
            if not row_spans or is_separator_row(bodies[j]):
                break
            row_count += 1
            if live and mask[j]:
                raw_cells = [bodies[j][s:e] for s, e in row_spans]
                key_idx = mapping["stage"]
                key = clean_cell(raw_cells[key_idx]) if key_idx < len(raw_cells) else ""
                if key in TOTAL_LABELS:
                    check_total_row(j, raw_cells, row_spans)
                else:
                    m = re.match(r"^([A-Z])(?:\s|$|[（(、:：])", key)
                    if m:
                        code = m.group(1)
                        seen_stages.add(code)
                        check_stage_row(j, code, raw_cells, row_spans)
                    else:
                        diffs.append(
                            Diff(path, j + 1, "unparsed", key or "（空）", "阶段列", key, "（无法识别的行）", False)
                        )
            j += 1
        if live:
            table_found = True
            blocks.append(f"阶段统计表（第 {i + 1} 行表头，{row_count} 行数据）")
        else:
            skipped.append(f"第 {i + 1} 行的阶段统计表在历史 <details> 区域内，保持原样")
        i = j if j > i else i + 1

    if table_found:
        for code in stats.stages:
            if code not in seen_stages:
                diffs.append(
                    Diff(path, 0, "missing-row", code, "阶段行", "（缺少）", f"阶段 {code}", False)
                )

    prose_lines = []
    for li, body in enumerate(bodies):
        if not mask[li]:
            continue
        for m in PROSE_RE.finditer(body):
            status = m.group("status")
            if status not in KNOWN_STATUSES:
                continue
            prose_lines.append(li + 1)
            expected = stats.status_count(status)
            old = int(m.group("num"))
            if old == expected:
                continue
            add_edit(li, m.start("num"), m.end("num"), str(expected))
            diffs.append(
                Diff(path, li + 1, "count", status, f"`{status}` 项数", str(old), str(expected), True)
            )
    if prose_lines:
        uniq = sorted(set(prose_lines))
        blocks.append("状态计数（第 " + "、".join(str(x) for x in uniq) + " 行）")

    new_lines = list(lines)
    for li, lst in edits.items():
        body = bodies[li]
        for start, end, repl in sorted(lst, key=lambda t: -t[0]):
            body = body[:start] + repl + body[end:]
        new_lines[li] = body + endings[li]

    return DocResult(
        path=str(path),
        original=text,
        new_text="".join(new_lines),
        diffs=diffs,
        advisories=advisories,
        blocks=blocks,
        skipped=skipped,
    )


def sync_file(path, stats):
    text, _bom = read_document(path)
    return scan_document(text, stats, str(path))


# ---------------------------------------------------------------- modes


def run_check(tasks_path, roadmap_path, handoff_path, out=None):
    out = out if out is not None else sys.stdout
    stats = load_tasks(tasks_path)
    print(f"任务表 {tasks_path}：{stats.total} 项，{len(stats.stages)} 阶段（{stats.summary()}）", file=out)
    all_diffs = []
    for path in (roadmap_path, handoff_path):
        if not path:
            continue
        res = sync_file(path, stats)
        print(f"\n{path}：", file=out)
        if not res.found:
            note = "未找到可同步的进度块，跳过"
            if res.skipped:
                note += "（" + "；".join(res.skipped) + "）"
            print(f"  {note}", file=out)
        else:
            for block in res.blocks:
                print(f"  识别：{block}", file=out)
            if res.diffs:
                for d in res.diffs:
                    print("  " + d.describe(), file=out)
            else:
                print("  一致", file=out)
            for a in res.advisories:
                print(f"  提示：{a}", file=out)
        all_diffs += res.diffs
    print("", file=out)
    if all_diffs:
        fixable = [d for d in all_diffs if d.fixable]
        manual = len(all_diffs) - len(fixable)
        tail = f"，其中 {manual} 处需人工处理" if manual else ""
        print(
            f"结果：发现 {len(all_diffs)} 处差异（可自动修复 {len(fixable)} 处{tail}）。"
            "运行 --write 可更新可修复项。",
            file=out,
        )
        return 1
    print("结果：ROADMAP / HANDOFF 与任务表一致。", file=out)
    return 0


def run_write(tasks_path, roadmap_path, handoff_path, out=None):
    out = out if out is not None else sys.stdout
    stats = load_tasks(tasks_path)
    print(f"任务表 {tasks_path}：{stats.total} 项，{len(stats.stages)} 阶段（{stats.summary()}）", file=out)
    # Check both targets before replacing even the first document.
    for path in (roadmap_path, handoff_path):
        if path:
            reject_symlink(path)
    updated = 0
    problems = []
    for path in (roadmap_path, handoff_path):
        if not path:
            continue
        res = sync_file(path, stats)
        print(f"\n{path}：", file=out)
        if not res.found:
            note = "未找到可同步的进度块，跳过"
            if res.skipped:
                note += "（" + "；".join(res.skipped) + "）"
            print(f"  {note}", file=out)
            continue
        if not res.diffs:
            print("  无需更新（已一致）", file=out)
        else:
            for d in res.diffs:
                if d.fixable:
                    print("  更新 " + d.describe(), file=out)
                else:
                    print("  需人工 " + d.describe(), file=out)
                    problems.append(d)
            if res.fixable:
                text, bom = read_document(path)
                if text != res.original:
                    raise SyncError(f"{path} 在扫描期间被修改，请重新运行")
                write_document(path, res.new_text, bom, original=res.original)
                updated += len(res.fixable)
        for a in res.advisories:
            print(f"  提示：{a}", file=out)
    print("", file=out)
    if problems:
        print(f"结果：已更新 {updated} 处，仍有 {len(problems)} 处需人工处理（见上）。", file=out)
        return 1
    if updated:
        print(f"结果：已更新 {updated} 处统计数字。", file=out)
    else:
        print("结果：无需更新。", file=out)
    return 0


# ---------------------------------------------------------------- GitHub


GITHUB_TIMEOUT = 20
REF_NUM_RE = re.compile(r"(?:#|/issues/|/pull/|issues/|pull/)\s*(\d+)")
REF_SHA_RE = re.compile(r"\b(?=[0-9a-f]*\d)[0-9a-f]{7,40}\b")
MAX_REFS_PER_TASK = 20


class NoGitHubRedirects(urllib.request.HTTPRedirectHandler):
    """Do not forward credentials or accept evidence from a redirect target."""

    def http_error_302(self, req, fp, code, msg, headers):
        fp.close()
        raise GitHubError(f"拒绝 GitHub API 重定向（HTTP {code}）", status=code)

    http_error_301 = http_error_303 = http_error_307 = http_error_308 = http_error_302


def github_get_json(url, token, timeout=GITHUB_TIMEOUT):
    request = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "fangcun-sync-task-docs",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    request.add_unredirected_header("Authorization", f"Bearer {token}")
    opener = urllib.request.build_opener(NoGitHubRedirects)
    try:
        with opener.open(request, timeout=timeout) as response:
            raw = response.read()
    except urllib.error.HTTPError as e:
        raise GitHubError(f"GitHub API 返回 HTTP {e.code}：{url}", status=e.code) from None
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        reason = getattr(e, "reason", e)
        raise GitHubError(f"无法访问 GitHub API（{reason}）：{url}") from None
    try:
        return json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        raise GitHubError(f"GitHub API 返回了无法解析的内容：{url}") from None


def _fetch_optional(fetch, url):
    try:
        return fetch(url)
    except GitHubError as e:
        if e.status in (404, 422):
            return None
        raise


def collect_github_suggestions(stats, repo, fetch, api_url="https://api.github.com", branch="main"):
    """Read-only scan; returns (suggestions, notes). Never writes anything."""
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo or ""):
        raise SyncError(f"--repo 需要 owner/name 形式：{repo!r}")
    base = api_url.rstrip("/") + f"/repos/{repo}"
    suggestions = []
    notes = []
    cache = {}

    def get(url):
        if url not in cache:
            cache[url] = fetch(url)
        return cache[url]

    def get_optional(url):
        if url not in cache:
            cache[url] = _fetch_optional(fetch, url)
        return cache[url]

    pulls = get(f"{base}/pulls?state=open&per_page=100")
    if not isinstance(pulls, list):
        raise GitHubError(f"GitHub API 返回的开放 PR 列表格式不对：{base}/pulls")
    closed_pulls = get(f"{base}/pulls?state=closed&sort=updated&direction=desc&per_page=30")
    if not isinstance(closed_pulls, list):
        raise GitHubError(f"GitHub API 返回的最近 PR 列表格式不对：{base}/pulls")
    issues = get(f"{base}/issues?state=open&per_page=100")
    if not isinstance(issues, list):
        raise GitHubError(f"GitHub API 返回的开放 Issue 列表格式不对：{base}/issues")
    if len(pulls) >= 100 or len(issues) >= 100:
        notes.append("开放 PR 或 Issue 达到 100 条，只扫描了第一页。")

    def add(text):
        if text not in suggestions:
            suggestions.append(text)

    def describe_number(number):
        issue = get_optional(f"{base}/issues/{number}")
        if issue is None:
            return f"#{number} 在 GitHub 上未找到", None
        if isinstance(issue, dict) and issue.get("pull_request"):
            pr = get_optional(f"{base}/pulls/{number}") or {}
            merged_at = pr.get("merged_at") or (issue.get("pull_request") or {}).get("merged_at")
            state = pr.get("state") or issue.get("state") or "unknown"
            title = (pr.get("title") or issue.get("title") or "").strip()
            if merged_at:
                sha = (pr.get("merge_commit_sha") or "")[:7]
                extra = f"，合并提交 {sha}" if sha else ""
                return f"PR #{number} 已合并（{str(merged_at)[:10]}{extra}）", "merged"
            if state == "open":
                return f"PR #{number} 仍开放（{title[:40]}）", "open"
            return f"PR #{number} 已关闭且未合并（{title[:40]}）", "closed"
        state = issue.get("state") or "unknown"
        title = (issue.get("title") or "").strip()
        reason = issue.get("state_reason") or ""
        if state == "open":
            return f"Issue #{number} 仍开放（{title[:40]}）", "open"
        return f"Issue #{number} 已关闭（{reason or state}，{title[:40]}）", "closed"

    for row in stats.rows:
        if row.status == "DONE":
            continue
        text = "\n".join([row.verify, row.evidence, row.blocker])
        numbers = []
        for m in REF_NUM_RE.finditer(text):
            n = int(m.group(1))
            if n not in numbers:
                numbers.append(n)
        numbers = numbers[:MAX_REFS_PER_TASK]
        shas = []
        for m in REF_SHA_RE.finditer(text):
            sha = m.group(0)
            if sha not in shas:
                shas.append(sha)
        shas = shas[:MAX_REFS_PER_TASK]

        for number in numbers:
            desc, kind = describe_number(number)
            if kind is None:
                notes.append(f"{row.id}（{row.status}）引用 {desc}")
            elif kind == "merged":
                add(f"{row.id}（{row.status}）引用 {desc}：核对完成标准与证据后，可把状态改为 DONE。")
            elif kind == "open":
                add(f"{row.id}（{row.status}）引用 {desc}：合并前可考虑置 REVIEW，合并后按完成标准改 DONE。")
            else:
                add(f"{row.id}（{row.status}）引用 {desc}：确认证据是否仍然适用。")

        for sha in shas:
            refs = get_optional(f"{base}/commits/{sha}/pulls")
            merged = []
            if isinstance(refs, list):
                merged = [p for p in refs if isinstance(p, dict) and p.get("merged_at")]
            if merged:
                p = merged[0]
                add(
                    f"{row.id}（{row.status}）引用提交 {sha}，随 PR #{p.get('number')} 已合并"
                    f"（{str(p.get('merged_at'))[:10]}）：核对后可把状态改为 DONE。"
                )
                continue
            compare = get_optional(f"{base}/compare/{sha}...{branch}")
            if isinstance(compare, dict):
                status = compare.get("status")
                if status in ("ahead", "identical"):
                    add(f"{row.id}（{row.status}）引用提交 {sha}，已在 {branch} 中：核对后可把状态改为 DONE。")
                else:
                    notes.append(f"{row.id}（{row.status}）引用提交 {sha}，尚未合入 {branch}（{status}）。")
            elif isinstance(refs, list) and refs:
                notes.append(f"{row.id}（{row.status}）引用提交 {sha}，关联的 PR 尚未合并。")
            else:
                notes.append(f"{row.id}（{row.status}）引用提交 {sha}，在 GitHub 上未找到。")

    stage_letters = "".join(sorted(stats.stages))
    id_re = re.compile(rf"(?<![A-Za-z0-9])([{stage_letters}])(\d{{2}})(?![0-9])")

    for item in pulls:
        if not isinstance(item, dict):
            continue
        text = f"{item.get('title') or ''}\n{item.get('body') or ''}"
        ids = sorted({m.group(0) for m in id_re.finditer(text)})
        for task_id in ids:
            row = stats.by_id.get(task_id)
            if row is None or row.status == "DONE":
                continue
            title = (item.get("title") or "").strip()[:40]
            add(
                f"开放 PR #{item.get('number')}（{title}）提到 {task_id}（当前 {row.status}）："
                "合并前可考虑置 REVIEW，合并后按完成标准改 DONE。"
            )
    for item in closed_pulls:
        if not isinstance(item, dict) or not item.get("merged_at"):
            continue
        text = f"{item.get('title') or ''}\n{item.get('body') or ''}"
        ids = sorted({m.group(0) for m in id_re.finditer(text)})
        for task_id in ids:
            row = stats.by_id.get(task_id)
            if row is None or row.status == "DONE":
                continue
            title = (item.get("title") or "").strip()[:40]
            add(
                f"已合并 PR #{item.get('number')}（{title}，{str(item.get('merged_at'))[:10]}）"
                f"提到 {task_id}（当前 {row.status}）：核对完成标准与证据后可更新状态。"
            )
    for item in issues:
        if not isinstance(item, dict) or item.get("pull_request"):
            continue
        text = f"{item.get('title') or ''}\n{item.get('body') or ''}"
        ids = sorted({m.group(0) for m in id_re.finditer(text)})
        for task_id in ids:
            row = stats.by_id.get(task_id)
            if row is None or row.status == "DONE":
                continue
            title = (item.get("title") or "").strip()[:40]
            add(f"开放 Issue #{item.get('number')}（{title}）提到 {task_id}（当前 {row.status}）：确认进展后更新状态。")

    return suggestions, notes


def run_github(tasks_path, repo, token, api_url="https://api.github.com", branch="main", out=None):
    out = out if out is not None else sys.stdout
    stats = load_tasks(tasks_path)
    fetch = lambda url: github_get_json(url, token)  # noqa: E731
    suggestions, notes = collect_github_suggestions(stats, repo, fetch, api_url=api_url, branch=branch)
    open_tasks = sum(1 for r in stats.rows if r.status != "DONE")
    print("GitHub 状态建议（只读扫描；没有修改任务表、文档或仓库）", file=out)
    print(f"任务表 {tasks_path}：{stats.total} 项，其中非 DONE {open_tasks} 项（{stats.summary()}）", file=out)
    if notes:
        print("\n说明：", file=out)
        for note in notes:
            print(f"  - {note}", file=out)
    print("", file=out)
    if suggestions:
        print(f"可能可以更新状态的项（{len(suggestions)} 条）：", file=out)
        for s in suggestions:
            print(f"  - {s}", file=out)
    else:
        print("没有发现需要更新的状态。", file=out)
    return 0


# ---------------------------------------------------------------- reviewed task mappings


DEFAULT_REPO = "mxl2498/fangcun-draw"
CSV_FIELD = re.compile(r'("(?:[^"]|"")*"|[^,"\r\n]*)(,|\r?\n|\Z)')


def backfill_cells(text, stats):
    """Locate cells without normalizing CSV quotation, multiline notes or line endings."""
    stream = io.StringIO(text, newline="")
    reader = csv.reader(stream, strict=True)
    header = [c.strip() for c in next(reader)]
    required = {"任务", "完成标准", "依赖_空格分隔", "证据路径或提交"}
    if len(set(header)) != len(header) or not required <= set(header):
        raise SyncError("CSV 表头重复或缺少任务、完成标准、依赖、证据列")
    start = stream.tell()
    cells = {}
    for row in reader:
        pos, start = start, stream.tell()
        if not any(c.strip() for c in row):
            continue
        key = row[header.index("ID")].strip()
        if not row[header.index("任务")].strip() or not row[header.index("完成标准")].strip():
            raise SyncError(f"CSV {key} 缺少任务或完成标准")
        deps = row[header.index("依赖_空格分隔")].split()
        if not set(deps) <= stats.by_id.keys():
            raise SyncError(f"CSV {key} 引用了未知的依赖")
        spans = {}
        for i, column in enumerate(header):
            match = CSV_FIELD.match(text, pos, start)
            if not match or (match[2] == ",") != (i < len(header) - 1):
                raise SyncError(f"CSV {key} 字段引号错误")
            spans[column] = match.span(1)
            pos = match.end()
        cells[key] = deps, spans["状态"], spans["证据路径或提交"]
    return cells


def timestamp(value):
    if not isinstance(value, str):
        raise SyncError("缺少带时区的 updated_at 时间")
    date = datetime.fromisoformat(value.replace("Z", "+00:00"))
    if not date.tzinfo:
        raise SyncError("时间必须指定时区")
    return date


def mapped_status(item, token, since):
    """Use an explicit issue or PR number only, never a title or body match."""
    kind, number = item["type"], item["number"]
    api = f"https://api.github.com/repos/{DEFAULT_REPO}"
    endpoint = "pulls" if kind == "pr" else "issues"
    data = github_get_json(f"{api}/{endpoint}/{number}", token) if token else item
    if (not isinstance(data, dict) or type(data.get("number")) is not int
            or data["number"] != number or "pull_request" in data):
        raise SyncError(f"GitHub #{number} 编号或类型不匹配")
    state = data.get("state")
    if state not in ("open", "closed"):
        raise SyncError(f"GitHub #{number} 状态无效")
    status = None
    if kind == "pr":
        base, merged = data.get("base"), data.get("merged")
        if token:
            repo = base.get("repo") if isinstance(base, dict) else None
            if not isinstance(repo, dict) or repo.get("full_name") != DEFAULT_REPO:
                raise SyncError(f"PR #{number} 目标仓库不匹配")
            base = base.get("ref")
        if not isinstance(base, str) or not base or type(merged) is not bool or (merged and state != "closed"):
            raise SyncError(f"PR #{number} 目标分支或合并状态无效")
        if base == "main":
            status = "REVIEW" if merged else "DOING" if state == "open" else None
    else:
        if "merged" in data or "base" in data or data.get("repository_url", None if token else api) != api:
            raise SyncError(f"Issue #{number} 类型或仓库不匹配")
        if state == "closed" and data.get("state_reason") == "completed":
            status = "REVIEW"
    if since and timestamp(data.get("updated_at")) < since:
        return None
    return status


def run_backfill(tasks, args, token, out):
    if args.repo != DEFAULT_REPO or args.branch != "main" or args.api_url.rstrip("/") != "https://api.github.com":
        raise SyncError("--backfill 只接受本仓库的 main 和 GitHub 官方 API")
    if args.fetch and not token:
        raise SyncError("--fetch 需要 GITHUB_TOKEN")
    original, bom = read_document(tasks)
    stats = parse_tasks_text(original, tasks)
    cells = backfill_cells(original, stats)
    items = json.loads(read_document(args.backfill)[0])
    if not isinstance(items, list):
        raise SyncError("映射必须是 JSON 数组")
    since = timestamp(args.since) if args.since is not None else None
    selected = set(args.task)
    seen = set()
    proposals = collections.defaultdict(list)
    for item in items:
        if not isinstance(item, dict):
            raise SyncError("映射项必须是 JSON 对象")
        key, kind, number = (item.get(k) for k in ("task", "type", "number"))
        if not isinstance(key, str) or key not in cells or kind not in ("pr", "issue"):
            raise SyncError("映射中的任务 ID 或类型无效")
        if (item.get("repo", DEFAULT_REPO) != DEFAULT_REPO or type(number) is not int
                or number < 1 or (key, number) in seen):
            raise SyncError(f"{key} 的仓库或编号无效，或编号重复")
        seen.add((key, number))
        if selected and key not in selected:
            continue
        target = mapped_status(item, token, since)
        if target and stats.by_id[key].status in ("TODO", "DOING"):
            path = "pull" if kind == "pr" else "issues"
            proposals[key].append((target, f"https://github.com/{DEFAULT_REPO}/{path}/{number}"))
        else:
            print(f"保留 {key} {stats.by_id[key].status}（{kind} #{number}）", file=out)
    if selected - {key for key, _ in seen}:
        raise SyncError("--task 未在映射中找到")

    # Record delivery before selecting at most one new active task in CSV order.
    edits = []
    for target in ("REVIEW", "DOING"):
        for row in stats.rows:
            links = sorted(url for status, url in proposals.get(row.id, ()) if status == target)
            if not links or row.status == "REVIEW":
                continue
            deps, state, evidence = cells[row.id]
            if target == "DOING" and row.status != "DOING":
                if any(r.status == "DOING" for r in stats.rows) or any(stats.by_id[d].status != "DONE" for d in deps):
                    print(f"保留 {row.id} {row.status}（有在办任务或依赖未满足）", file=out)
                    continue
            links = [url for url in links if not re.search(re.escape(url) + r"(?!\d)", row.evidence)]
            if row.status == target and not links:
                continue
            print(f"{row.id} {row.status} -> {target}  {' '.join(links)}", file=out)
            if row.status != target:
                left, right = state
                quoted = int(original[left] == '"')
                edits.append((left + quoted, right - quoted, target))
                row.status = target
            if links:
                left, right = evidence
                pos = right - int(original[left:right].startswith('"'))
                edits.append((pos, pos, ("；" if row.evidence else "") + "；".join(links)))
    if not edits:
        print("无需回填。", file=out)
        return 0
    if not args.apply:
        print("仅预览。核对映射后加 --apply 才写入任务表。", file=out)
        return 1
    updated = original
    for left, right, value in sorted(edits, reverse=True):
        updated = updated[:left] + value + updated[right:]
    write_document(tasks, updated, bom, original=original)
    print("已回填任务表。可运行 --check 核对文档统计。", file=out)
    return 0


# ---------------------------------------------------------------- CLI


REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_TASKS = REPO_ROOT / "docs" / "fangcun" / "DesignTasks-v1.1.csv"
DEFAULT_ROADMAP = REPO_ROOT / "docs" / "fangcun" / "ROADMAP.md"
DEFAULT_HANDOFF = REPO_ROOT / "HANDOFF.md"


def build_parser():
    ap = argparse.ArgumentParser(
        prog="sync_task_docs.py",
        allow_abbrev=False,
        description="同步 ROADMAP.md / HANDOFF.md 的阶段统计与任务表 CSV 一致（默认 --check 干跑）。",
    )
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="核对差异（默认）；有差异返回 1")
    mode.add_argument("--write", action="store_true", help="只更新文档里机器可识别的统计数字/表格行")
    mode.add_argument("--github", action="store_true", help="只读扫描 GitHub PR/Issue，输出可更新状态的建议")
    mode.add_argument("--backfill", metavar="MAP.json", help="预览显式 PR/Issue 映射可回填的任务和证据")
    ap.add_argument("--apply", action="store_true", help="将 --backfill 的差异写入任务表 CSV")
    ap.add_argument("--fetch", action="store_true", help="按映射逐项只读查询 GitHub（默认使用离线状态）")
    ap.add_argument("--task", action="append", default=[], help="只回填指定的任务 ID，可重复")
    ap.add_argument("--since", help="只回填不早于该时间的更新（ISO 8601 含时区）")
    ap.add_argument("--tasks", default=None, help="任务表 CSV（默认 docs/fangcun/DesignTasks-v1.1.csv）")
    ap.add_argument("--roadmap", default=None, help="ROADMAP 路径（默认 docs/fangcun/ROADMAP.md）")
    ap.add_argument("--handoff", default=None, help="HANDOFF 路径（默认 HANDOFF.md）")
    ap.add_argument("--repo", default=DEFAULT_REPO, help="--github 用的 owner/name")
    ap.add_argument("--api-url", default="https://api.github.com", help="GitHub API 根地址（测试或企业版用）")
    ap.add_argument("--branch", default="main", help="--github 判断提交是否已合入时比较的分支")
    return ap


def main(argv=None, out=None):
    out = out if out is not None else sys.stdout
    args = build_parser().parse_args(argv)
    tasks = args.tasks or str(DEFAULT_TASKS)
    roadmap = args.roadmap or str(DEFAULT_ROADMAP)
    handoff = args.handoff or str(DEFAULT_HANDOFF)
    if args.backfill is not None:
        token = os.environ.get("GITHUB_TOKEN", "").strip() if args.fetch else ""
        try:
            return run_backfill(tasks, args, token, out)
        except (SyncError, GitHubError, csv.Error, ValueError, HTTPException, OSError) as e:
            message = str(e).replace(token, "***") if token else str(e)
            print(f"回填失败：{message}", file=sys.stderr)
            return 2
    if args.apply or args.fetch or args.task or args.since is not None:
        print("错误：--apply / --fetch / --task / --since 只用于 --backfill", file=sys.stderr)
        return 2
    if args.github:
        token = os.environ.get("GITHUB_TOKEN", "").strip()
        if not token:
            print(
                "错误：--github 需要环境变量 GITHUB_TOKEN（只读查询用的令牌；不会被打印或写入任何文件）。",
                file=sys.stderr,
            )
            return 2
        try:
            return run_github(tasks, args.repo, token, args.api_url, args.branch, out=out)
        except GitHubError as e:
            message = str(e).replace(token, "***")
            print(f"错误：{message}", file=sys.stderr)
            print("未修改任何文件。", file=sys.stderr)
            return 2
        except SyncError as e:
            print(f"错误：{e}", file=sys.stderr)
            return 2
    if args.write:
        try:
            return run_write(tasks, roadmap, handoff, out=out)
        except SyncError as e:
            print(f"错误：{e}", file=sys.stderr)
            return 2
    try:
        return run_check(tasks, roadmap, handoff, out=out)
    except SyncError as e:
        print(f"错误：{e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
