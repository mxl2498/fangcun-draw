"""Self-test of sync_task_docs.py on tiny temporary files.

Usage: python3 scripts/ci/test_sync_task_docs.py
"""

import contextlib
import http.server
import io
import json
import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sync_task_docs as sync

CSV_HEADER = "ID,阶段,任务,依赖_空格分隔,完成标准,状态,验证命令与结果,证据路径或提交,阻塞及下一步,回退方法"


def make_csv(rows):
    """rows: (id, milestone, name, status[, verify, evidence, blocker])."""
    lines = [CSV_HEADER]
    for row in rows:
        task_id, milestone, name, status, *rest = row
        rest = list(rest) + [""] * (3 - len(rest))
        verify, evidence, blocker = rest[:3]
        lines.append(f"{task_id},{milestone},{name},,完成标准,{status},{verify},{evidence},{blocker},回退")
    return "\n".join(lines) + "\n"


SAMPLE_ROWS = [
    ("A01", "0.1", "甲一", "DONE"),
    ("A02", "0.1", "甲二", "DONE"),
    ("B01", "0.1", "乙一", "DONE"),
    ("B02", "0.1", "乙二", "TODO"),
    ("Q01", "0.1", "丙一", "REVIEW"),
    ("Q02", "0.1", "丙二", "TODO"),
    ("C01", "0.2", "丁一", "TODO"),
]

SAMPLE_ROADMAP = """\
# 路线图

仅 `DONE` 计入已完成，剩余包括 1 项 `REVIEW` 和 3 项 `TODO`。

| 阶段 | 里程碑 | 名称 | 任务数 | 已完成 | 剩余 | 状态 |
|---|---|---|---|---|---|---|
| A | 0.1 | 甲阶段 | 2 | 2 | 0 | 已完成（A01–A02 DONE） |
| B | 0.1 | 乙阶段 | 2 | 1 | 1 | B01 DONE |
| Q | 0.1 | 丙阶段 | 2 | 0 | 2 | Q01 REVIEW |
| C | 0.2 | 丁阶段 | 1 | 0 | 1 | 未开始 |
| **合计** | | | **7** | **3** | **4** | 人工备注：保留我 |

<details>
<summary>历史</summary>

| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |
|---|---|---|---|---|
| A 甲阶段 | 0.1 | 2 | 99 | 0 |
| **合计** | | **7** | **99** | **0** |

</details>

人工段落：本行必须保持原样。
"""


class DocSyncCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)
        self.tasks = self.dir / "DesignTasks-v1.1.csv"
        self.roadmap = self.dir / "ROADMAP.md"
        self.handoff = self.dir / "HANDOFF.md"

    def write(self, path, text, bom=False, crlf=False):
        data = text.encode("utf-8")
        if crlf:
            data = data.replace(b"\n", b"\r\n")
        if bom:
            data = b"\xef\xbb\xbf" + data
        path.write_bytes(data)

    def link_to(self, link, target):
        try:
            link.symlink_to(target)
        except (NotImplementedError, OSError) as e:
            self.skipTest(f"软链接不可用：{e}")

    def run_cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = sync.main(list(args))
        return code, out.getvalue(), err.getvalue()

    def scan(self, doc_text, rows):
        stats = sync.parse_tasks_text(make_csv(rows), "tasks")
        return sync.scan_document(doc_text, stats, "DOC.md")


class TaskStatsTest(unittest.TestCase):
    def test_stats_per_stage_and_total(self):
        stats = sync.parse_tasks_text(make_csv(SAMPLE_ROWS), "tasks")
        self.assertEqual(list(stats.stages), ["A", "B", "Q", "C"])
        self.assertEqual(stats.stages["A"].milestone, "0.1")
        self.assertEqual(stats.stages["C"].milestone, "0.2")
        self.assertEqual((stats.stages["A"].total, stats.stages["A"].done, stats.stages["A"].remaining), (2, 2, 0))
        self.assertEqual((stats.stages["B"].total, stats.stages["B"].done, stats.stages["B"].remaining), (2, 1, 1))
        self.assertEqual((stats.stages["Q"].total, stats.stages["Q"].done, stats.stages["Q"].remaining), (2, 0, 2))
        self.assertEqual((stats.total, stats.done, stats.remaining), (7, 3, 4))
        self.assertEqual(stats.status_count("REVIEW"), 1)
        self.assertEqual(stats.status_count("TODO"), 3)
        self.assertEqual(stats.status_count("DONE"), 3)
        self.assertEqual(stats.summary(), "DONE 3 / REVIEW 1 / TODO 3")

    def test_bad_csv_is_rejected_with_a_clear_error(self):
        good = make_csv(SAMPLE_ROWS)
        header = CSV_HEADER.split(",")
        cases = {
            "状态": ",".join(c for c in header if c != "状态") + "\nA01,0.1,甲一,,完成标准,补充,,,,\n",
            "字段": good + "Z01,0.1,多一列,,\n",
            "重复": good + "A01,0.1,重复,,完成标准,TODO,,,,\n",
            "状态无法识别": good.replace("B02,0.1,乙二,,完成标准,TODO", "B02,0.1,乙二,,完成标准,FINISHED"),
            "ID 无法识别": good + "x01,0.1,坏编号,,完成标准,TODO,,,,\n",
            "里程碑不一致": good + "A03,0.9,甲三,,完成标准,TODO,,,,\n",
        }
        for expected, text in cases.items():
            with self.subTest(expected):
                with self.assertRaises(sync.SyncError) as ctx:
                    sync.parse_tasks_text(text, "tasks")
                self.assertIn(expected, str(ctx.exception))
        with self.assertRaises(sync.SyncError) as ctx:
            sync.parse_tasks_text("", "tasks")
        self.assertIn("没有表头", str(ctx.exception))


class CheckTest(DocSyncCase):
    def setUp(self):
        super().setUp()
        self.write(self.tasks, make_csv(SAMPLE_ROWS), bom=True, crlf=True)
        self.write(self.roadmap, SAMPLE_ROADMAP, crlf=True)
        self.write(
            self.handoff,
            "# HANDOFF\n\n<details>\n<summary>历史</summary>\n\n"
            "| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n"
            "| A 甲阶段 | 0.1 | 2 | 99 | 0 |\n| **合计** | | **7** | **99** | **0** |\n\n</details>\n",
            crlf=True,
        )

    def test_write_rejects_document_symlinks_before_updating_either_file(self):
        stale = SAMPLE_ROADMAP.replace("**7**", "**9**")
        self.write(self.roadmap, stale)
        self.write(self.handoff, stale)
        link = self.dir / "linked.md"
        self.link_to(link, self.handoff)
        for roadmap, handoff in [(self.roadmap, link), (link, self.roadmap)]:
            with self.subTest(roadmap=roadmap):
                code, _, err = self.run_cli(
                    "--write", "--tasks", str(self.tasks), "--roadmap", str(roadmap), "--handoff", str(handoff)
                )
                self.assertEqual(code, 2)
                self.assertIn("软链接", err)
                self.assertTrue(link.is_symlink())
                self.assertEqual(self.roadmap.read_text(encoding="utf-8"), stale)
                self.assertEqual(self.handoff.read_text(encoding="utf-8"), stale)

    def test_late_document_edit_is_preserved_during_staging(self):
        self.write(self.roadmap, SAMPLE_ROADMAP.replace("**7**", "**9**"))
        stage = tempfile.NamedTemporaryFile

        def edit(*args, **kwargs):
            self.write(self.roadmap, "A later human edit")
            return stage(*args, **kwargs)

        with mock.patch.object(sync.tempfile, "NamedTemporaryFile", side_effect=edit):
            code, _, _ = self.run_cli(
                "--write", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
            )
        self.assertEqual(code, 2)
        self.assertEqual(self.roadmap.read_bytes(), b"A later human edit")
        self.assertEqual(set(self.dir.iterdir()), {self.roadmap, self.handoff, self.tasks})

    def test_clean_docs_pass(self):
        code, out, err = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out + err)
        self.assertIn("一致", out)
        self.assertIn("识别：阶段统计表", out)
        self.assertIn("跳过", out)
        self.assertIn("历史 <details> 区域", out)
        self.assertEqual(err, "")

    def test_check_detects_count_differences_and_does_not_write(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS), crlf=True)  # drop BOM on purpose
        text = (self.dir / "DesignTasks-v1.1.csv").read_text(encoding="utf-8")
        text = text.replace("Q01,0.1,丙一,,完成标准,REVIEW", "Q01,0.1,丙一,,完成标准,DONE")
        text = text.replace("C01,0.2,丁一,,完成标准,TODO", "C01,0.2,丁一,,完成标准,DONE")
        self.write(self.tasks, text)
        before = self.roadmap.read_bytes()
        code, out, err = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 1, out + err)
        self.assertIn("Q 已完成：0 -> 1", out)
        self.assertIn("Q 剩余：2 -> 1", out)
        self.assertIn("C 已完成：0 -> 1", out)
        self.assertIn("合计 已完成：3 -> 5", out)
        self.assertIn("合计 剩余：4 -> 2", out)
        self.assertIn("`REVIEW` 项数：1 -> 0", out)
        self.assertIn("`TODO` 项数：3 -> 2", out)
        self.assertEqual(self.roadmap.read_bytes(), before, "--check must not touch files")

    def test_advisory_for_stale_status_column_does_not_fail(self):
        rows = list(SAMPLE_ROWS)
        rows[4] = ("Q01", "0.1", "丙一", "DONE")
        rows[5] = ("Q02", "0.1", "丙二", "DONE")
        self.write(self.tasks, make_csv(rows))
        # Make the numbers right in the roadmap; only the 状态 text is stale for Q.
        doc = SAMPLE_ROADMAP.replace(
            "剩余包括 1 项 `REVIEW` 和 3 项 `TODO`", "剩余包括 0 项 `REVIEW` 和 2 项 `TODO`"
        ).replace("| Q | 0.1 | 丙阶段 | 2 | 0 | 2 | Q01 REVIEW |", "| Q | 0.1 | 丙阶段 | 2 | 2 | 0 | Q01 REVIEW |")
        doc = doc.replace("| **合计** | | | **7** | **3** | **4** |", "| **合计** | | | **7** | **5** | **2** |")
        res = self.scan(doc, rows)
        self.assertEqual([d.describe() for d in res.diffs], [])
        self.assertTrue(any("阶段 Q" in a and "Q01 REVIEW" in a for a in res.advisories), res.advisories)
        self.write(self.roadmap, doc)
        code, out, _ = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out)
        self.assertIn("提示：", out)

    def test_missing_stage_row_is_unfixable(self):
        doc = SAMPLE_ROADMAP.replace("| Q | 0.1 | 丙阶段 | 2 | 0 | 2 | Q01 REVIEW |\n", "")
        res = self.scan(doc, SAMPLE_ROWS)
        problems = res.problems
        self.assertTrue(any(d.kind == "missing-row" and d.target == "Q" for d in problems), problems)
        self.assertEqual(res.new_text, doc)

    def test_unknown_stage_row_and_bad_cell_are_unfixable(self):
        doc = SAMPLE_ROADMAP.replace(
            "| B | 0.1 | 乙阶段 | 2 | 1 | 1 | B01 DONE |",
            "| B | 0.1 | 乙阶段 | 2 | 很多 | 1 | B01 DONE |\n| Z | 0.9 | 未知 | 1 | 0 | 1 | ? |",
        )
        res = self.scan(doc, SAMPLE_ROWS)
        kinds = {(d.kind, d.target) for d in res.problems}
        self.assertIn(("unparsed", "B"), kinds)
        self.assertIn(("unknown-row", "Z"), kinds)
        self.assertIn("很多", res.new_text, "unparsable cell must stay as it is")
        self.assertIn("| Q | 0.1 | 丙阶段 | 2 | 0 | 2 | Q01 REVIEW |", res.new_text)
        self.assertFalse(any(d.target == "Q" for d in res.diffs))

    def test_milestone_mismatch_is_reported_and_fixable(self):
        doc = SAMPLE_ROADMAP.replace("| C | 0.2 | 丁阶段 | 1 | 0 | 1 | 未开始 |", "| C | 0.9 | 丁阶段 | 1 | 0 | 1 | 未开始 |")
        res = self.scan(doc, SAMPLE_ROWS)
        self.assertEqual([(d.kind, d.target, d.old, d.new) for d in res.diffs], [("milestone", "C", "0.9", "0.2")])
        self.assertIn("| C | 0.2 | 丁阶段 | 1 | 0 | 1 | 未开始 |", res.new_text)


class WriteTest(DocSyncCase):
    def test_write_updates_only_counts_and_keeps_bytes_layout(self):
        mutated = make_csv(SAMPLE_ROWS)
        mutated = mutated.replace("Q01,0.1,丙一,,完成标准,REVIEW", "Q01,0.1,丙一,,完成标准,DONE")
        mutated = mutated.replace("C01,0.2,丁一,,完成标准,TODO", "C01,0.2,丁一,,完成标准,DONE")
        self.write(self.tasks, mutated, bom=True, crlf=True)
        self.write(self.roadmap, SAMPLE_ROADMAP, bom=True, crlf=True)
        handoff = "# HANDOFF\n\n人工内容。\n"
        self.write(self.handoff, handoff, crlf=True)
        csv_before = self.tasks.read_bytes()

        code, out, err = self.run_cli(
            "--write", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out + err)
        self.assertIn("已更新 8 处", out)
        self.assertEqual(self.tasks.read_bytes(), csv_before, "--write must not touch the CSV")
        self.assertEqual(self.handoff.read_bytes(), handoff.replace("\n", "\r\n").encode("utf-8"))

        data = self.roadmap.read_bytes()
        self.assertTrue(data.startswith(b"\xef\xbb\xbf"), "BOM preserved")
        self.assertEqual(data.count(b"\r\n"), SAMPLE_ROADMAP.count("\n"), "CRLF on every line, no bare LF added")
        self.assertEqual(data.count(b"\n"), data.count(b"\r\n"))
        text = data.decode("utf-8-sig")
        for expected in (
            "剩余包括 0 项 `REVIEW` 和 2 项 `TODO`。",
            "| A | 0.1 | 甲阶段 | 2 | 2 | 0 | 已完成（A01–A02 DONE） |",
            "| B | 0.1 | 乙阶段 | 2 | 1 | 1 | B01 DONE |",
            "| Q | 0.1 | 丙阶段 | 2 | 1 | 1 | Q01 REVIEW |",
            "| C | 0.2 | 丁阶段 | 1 | 1 | 0 | 未开始 |",
            "| **合计** | | | **7** | **5** | **2** | 人工备注：保留我 |",
            "| A 甲阶段 | 0.1 | 2 | 99 | 0 |",
            "| **合计** | | **7** | **99** | **0** |",
            "人工段落：本行必须保持原样。",
            "<summary>历史</summary>",
        ):
            self.assertIn(expected, text)

        # Second write: nothing to do, bytes unchanged.
        after_first = self.roadmap.read_bytes()
        code, out, _ = self.run_cli(
            "--write", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out)
        self.assertIn("无需更新", out)
        self.assertEqual(self.roadmap.read_bytes(), after_first)
        code, out, _ = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out)
        self.assertIn("提示：", out)  # C is fully DONE while its 状态 text still says 未开始


class ScopeTest(DocSyncCase):
    def test_handoff_live_table_is_updated(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS))
        self.write(self.roadmap, "# 路线图\n\n无表格。\n")
        handoff = (
            "# HANDOFF\n\n"
            "## 进度\n\n"
            "| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n"
            "| A 甲阶段 | 0.1 | 2 | 2 | 0 |\n"
            "| B 乙阶段 | 0.1 | 2 | 0 | 2 |\n"
            "| Q 丙阶段 | 0.1 | 2 | 0 | 2 |\n"
            "| C 丁阶段 | 0.2 | 1 | 0 | 1 |\n"
            "| **合计** | | **7** | **2** | **5** |\n"
        )
        self.write(self.handoff, handoff)
        res = sync.scan_document(handoff, sync.parse_tasks_text(make_csv(SAMPLE_ROWS)), "HANDOFF.md")
        self.assertTrue(res.found)
        self.assertEqual(
            [(d.target, d.field, d.old, d.new) for d in res.diffs],
            [("B", "已完成", "0", "1"), ("B", "剩余", "2", "1"), ("合计", "已完成", "2", "3"), ("合计", "剩余", "5", "4")],
        )
        code, out, _ = self.run_cli(
            "--write", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out)
        text = self.handoff.read_text(encoding="utf-8")
        self.assertIn("| B 乙阶段 | 0.1 | 2 | 1 | 1 |", text)
        self.assertIn("| **合计** | | **7** | **3** | **4** |", text)
        self.assertTrue(text.startswith("# HANDOFF\n\n## 进度\n\n"))

    def test_handoff_historical_table_only_is_skipped(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS))
        self.write(self.roadmap, SAMPLE_ROADMAP)
        handoff = (
            "# HANDOFF\n\n说明文字。\n\n<details>\n<summary>历史</summary>\n\n"
            "| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n"
            "| A 甲阶段 | 0.1 | 2 | 99 | 0 |\n| **合计** | | **7** | **99** | **0** |\n\n</details>\n"
        )
        self.write(self.handoff, handoff)
        before = self.handoff.read_bytes()
        res = sync.scan_document(handoff, sync.parse_tasks_text(make_csv(SAMPLE_ROWS)), "HANDOFF.md")
        self.assertFalse(res.found)
        self.assertEqual(res.diffs, [])
        self.assertTrue(any("<details>" in s for s in res.skipped))
        code, out, _ = self.run_cli(
            "--write", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 0, out)
        self.assertEqual(self.handoff.read_bytes(), before)

    def test_sync_markers_restrict_the_managed_region(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS))
        doc = (
            "# 路线图\n\n"
            "旧表（不在标记内，必须原样保留）：\n\n"
            "| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n"
            "| A 甲阶段 | 0.1 | 2 | 77 | 0 |\n| **合计** | | **7** | **77** | **0** |\n\n"
            "<!-- e48:sync:start -->\n"
            "| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n"
            "| A 甲阶段 | 0.1 | 2 | 2 | 0 |\n"
            "| B 乙阶段 | 0.1 | 2 | 1 | 1 |\n"
            "| Q 丙阶段 | 0.1 | 2 | 0 | 2 |\n"
            "| C 丁阶段 | 0.2 | 1 | 0 | 1 |\n"
            "| **合计** | | **7** | **3** | **4** |\n"
            "<!-- e48:sync:end -->\n\n"
            "人工段落保留 `77` 这个数字不会被当成统计。\n"
        )
        res = sync.scan_document(doc, sync.parse_tasks_text(make_csv(SAMPLE_ROWS)), "ROADMAP.md")
        self.assertTrue(res.found)
        self.assertEqual(res.diffs, [])
        self.assertEqual(res.new_text, doc)

        stale = doc.replace("| **合计** | | **7** | **3** | **4** |", "| **合计** | | **7** | **1** | **6** |")
        res = sync.scan_document(stale, sync.parse_tasks_text(make_csv(SAMPLE_ROWS)), "ROADMAP.md")
        self.assertEqual([(d.target, d.field, d.old, d.new) for d in res.diffs], [("合计", "已完成", "1", "3"), ("合计", "剩余", "6", "4")])
        self.assertIn("| **合计** | | **7** | **77** | **0** |", res.new_text)
        self.assertNotIn("| **合计** | | **7** | **1** | **6** |", res.new_text)

    def test_unbalanced_markers_are_an_error(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS))
        self.write(self.roadmap, "# x\n\n<!-- e48:sync:start -->\n| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n")
        code, _, err = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 2)
        self.assertIn("同步标记", err)
        self.assertEqual(self.roadmap.read_text(encoding="utf-8"), "# x\n\n<!-- e48:sync:start -->\n| 阶段 | 里程碑 | 任务数 | 已完成 | 剩余 |\n|---|---|---|---|---|\n")

    def test_crlf_lines_are_preserved_when_only_counts_change(self):
        doc = SAMPLE_ROADMAP.replace("\n", "\r\n")
        res = self.scan(doc, SAMPLE_ROWS)
        self.assertEqual(res.diffs, [])
        self.assertEqual(res.new_text, doc)
        rows = [("Q01", "0.1", "丙一", "DONE") if r[0] == "Q01" else r for r in SAMPLE_ROWS]
        res = self.scan(doc, rows)
        self.assertEqual(
            [(d.target, d.field, d.old, d.new) for d in res.diffs],
            [
                ("Q", "已完成", "0", "1"),
                ("Q", "剩余", "2", "1"),
                ("合计", "已完成", "3", "4"),
                ("合计", "剩余", "4", "3"),
                ("REVIEW", "`REVIEW` 项数", "1", "0"),
            ],
        )
        self.assertEqual(res.new_text.count("\r\n"), doc.count("\r\n"))
        self.assertNotIn("\n", res.new_text.replace("\r\n", ""))
        self.assertIn("| Q | 0.1 | 丙阶段 | 2 | 1 | 1 | Q01 REVIEW |", res.new_text)

    def test_missing_or_broken_files_are_errors(self):
        self.write(self.roadmap, SAMPLE_ROADMAP)
        self.write(self.handoff, "# HANDOFF\n")
        code, _, err = self.run_cli(
            "--check", "--tasks", str(self.dir / "nope.csv"), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 2)
        self.assertIn("错误", err)
        (self.dir / "bad.csv").write_bytes(b"\xff\xfe\x00\x00bad")
        code, _, err = self.run_cli(
            "--check", "--tasks", str(self.dir / "bad.csv"), "--roadmap", str(self.roadmap), "--handoff", str(self.handoff)
        )
        self.assertEqual(code, 2)
        self.assertIn("UTF-8", err)
        self.write(self.tasks, make_csv(SAMPLE_ROWS))
        code, _, err = self.run_cli(
            "--check", "--tasks", str(self.tasks), "--roadmap", str(self.roadmap), "--handoff", str(self.dir / "missing.md")
        )
        self.assertEqual(code, 2)
        self.assertIn("错误", err)


class GitHubTest(DocSyncCase):
    GITHUB_ROWS = [
        ("A01", "0.1", "甲一", "DONE"),
        ("B01", "0.1", "乙一", "REVIEW", "", "PR #12 (abcdef1)", ""),
        ("B02", "0.1", "乙二", "TODO"),
        ("Q02", "0.1", "丙二", "TODO"),
    ]

    @staticmethod
    def fake_api(url):
        if url.endswith("/pulls?state=open&per_page=100"):
            return [{"number": 5, "title": "feat: B02 乙二", "body": "实现 B02，顺带提到 Q02", "state": "open"}]
        if url.endswith("/pulls?state=closed&sort=updated&direction=desc&per_page=30"):
            return [
                {
                    "number": 8,
                    "title": "fix: B02 修正",
                    "body": "",
                    "state": "closed",
                    "merged_at": "2026-12-21T00:00:00Z",
                },
                {"number": 9, "title": "wip: B02 废弃", "body": "", "state": "closed", "merged_at": None},
            ]
        if url.endswith("/issues?state=open&per_page=100"):
            return [{"number": 7, "title": "Q02 需要补充说明", "body": "", "state": "open"}]
        if url.endswith("/commits/abcdef1/pulls"):
            return [{"number": 12, "merged_at": "2026-12-20T10:00:00Z"}]
        if "/compare/" in url:
            return {"status": "ahead"}
        raise AssertionError("unexpected URL: " + url)

    def test_collect_suggestions_from_read_only_scan(self):
        stats = sync.parse_tasks_text(make_csv(self.GITHUB_ROWS), "tasks")
        fetched = []

        def fetch(url):
            fetched.append(url)
            url = url.replace("https://api.github.com", "")
            if url.endswith("/issues/12"):
                return {"number": 12, "state": "closed", "title": "feat: B01", "pull_request": {"url": "x"}}
            if url.endswith("/pulls/12"):
                return {
                    "number": 12,
                    "state": "closed",
                    "merged_at": "2026-12-20T10:00:00Z",
                    "merge_commit_sha": "abcdef1234567890",
                    "title": "feat: B01",
                }
            if url.endswith("/issues/7"):
                return {"number": 7, "state": "open", "title": "Q02 需要补充说明", "body": ""}
            return self.fake_api(url)

        suggestions, notes = sync.collect_github_suggestions(stats, "o/r", fetch)
        joined = "\n".join(suggestions)
        self.assertIn("B01（REVIEW）引用 PR #12 已合并", joined)
        self.assertIn("合并提交 abcdef1", joined)
        self.assertIn("B01（REVIEW）引用提交 abcdef1，随 PR #12 已合并", joined)
        self.assertIn("开放 PR #5", joined)
        self.assertIn("提到 B02（当前 TODO）", joined)
        self.assertIn("提到 Q02（当前 TODO）", joined)
        self.assertIn("开放 Issue #7", joined)
        self.assertIn("已合并 PR #8", joined)
        self.assertIn("提到 B02（当前 TODO）", joined)
        self.assertNotIn("#9", joined)
        self.assertNotIn("A01", joined)
        self.assertEqual(notes, [])
        self.assertTrue(all(url.startswith("https://api.github.com/repos/o/r/") for url in fetched))

    def test_missing_token_is_a_clear_error_and_touches_nothing(self):
        self.write(self.tasks, make_csv(self.GITHUB_ROWS), bom=True)
        before = self.tasks.read_bytes()
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": ""}, clear=False):
            code, out, err = self.run_cli("--github", "--tasks", str(self.tasks))
        self.assertEqual(code, 2)
        self.assertIn("GITHUB_TOKEN", err)
        self.assertEqual(out, "")
        self.assertEqual(self.tasks.read_bytes(), before)

    def test_cli_github_reports_suggestions_without_printing_token_or_writing(self):
        self.write(self.tasks, make_csv(self.GITHUB_ROWS), bom=True)
        csv_before = self.tasks.read_bytes()

        def fake_get(url, token=None, timeout=None):
            self.assertIn("ghp_secret_token_value", token)
            short = url.replace("https://api.github.com", "")
            if short.endswith("/issues/12"):
                return {"number": 12, "state": "closed", "title": "feat: B01", "pull_request": {"url": "x"}}
            if short.endswith("/pulls/12"):
                return {"number": 12, "merged_at": "2026-12-20T10:00:00Z", "merge_commit_sha": "abcdef1234567890"}
            if short.endswith("/issues/7"):
                return {"number": 7, "state": "open", "title": "Q02", "body": ""}
            return self.fake_api(short)

        token = "ghp_secret_token_value"
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": token}, clear=False), mock.patch.object(
            sync, "github_get_json", fake_get
        ):
            code, out, err = self.run_cli("--github", "--tasks", str(self.tasks), "--repo", "o/r")
        self.assertEqual(code, 0, out + err)
        self.assertIn("只读扫描", out)
        self.assertIn("B01（REVIEW）引用 PR #12 已合并", out)
        self.assertNotIn(token, out)
        self.assertNotIn(token, err)
        self.assertEqual(self.tasks.read_bytes(), csv_before)

    def test_http_error_is_reported_with_token_redacted(self):
        self.write(self.tasks, make_csv(self.GITHUB_ROWS))
        before = self.tasks.read_bytes()

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(500)
                self.end_headers()
                self.wfile.write(b"boom")

            def log_message(self, *args):
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        token = "ghp_secret_token_value"
        port = server.server_address[1]
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": token}, clear=False):
            code, out, err = self.run_cli(
                "--github", "--tasks", str(self.tasks), "--repo", "o/r", "--api-url", f"http://127.0.0.1:{port}"
            )
        self.assertEqual(code, 2)
        self.assertIn("错误", err)
        self.assertIn("HTTP 500", err)
        self.assertIn("未修改任何文件", err)
        self.assertNotIn(token, err)
        self.assertNotIn(token, out)
        self.assertEqual(self.tasks.read_bytes(), before)

    def test_unreachable_api_is_a_clear_error(self):
        self.write(self.tasks, make_csv(self.GITHUB_ROWS))
        token = "ghp_secret_token_value"
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": token}, clear=False), mock.patch.object(
            sync, "GITHUB_TIMEOUT", 1
        ):
            code, _, err = self.run_cli(
                "--github", "--tasks", str(self.tasks), "--repo", "o/r", "--api-url", "http://127.0.0.1:1"
            )
        self.assertEqual(code, 2)
        self.assertIn("无法访问 GitHub API", err)
        self.assertNotIn(token, err)

    def test_bad_repo_name_is_rejected(self):
        stats = sync.parse_tasks_text(make_csv(self.GITHUB_ROWS), "tasks")
        with self.assertRaises(sync.SyncError):
            sync.collect_github_suggestions(stats, "not-a-repo", lambda url: {})


class BackfillTest(DocSyncCase):
    def setUp(self):
        super().setUp()
        self.source = self.dir / "approved.json"
        self.args = ["--tasks", str(self.tasks), "--backfill", str(self.source)]
        self.write(self.tasks, make_csv(SAMPLE_ROWS), bom=True, crlf=True)
        self.pr = dict(task="B02", type="pr", number=15, state="closed", base="main", merged=True)
        self.issue = dict(task="Q02", type="issue", number=1, state="closed", state_reason="completed")
        self.root = f"https://github.com/{sync.DEFAULT_REPO}"

    def run_map(self, items, *args):
        self.write(self.source, json.dumps(items))
        return self.run_cli(*self.args, *args)

    def test_linked_inputs_are_rejected_before_parsing_or_fetching(self):
        linked = self.dir / "linked"
        sample = self.dir / "sample.txt"
        self.write(sample, "synthetic-private-header")
        self.link_to(linked, sample)
        self.write(self.source, json.dumps([self.pr]))
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub"}), mock.patch.object(sync, "github_get_json") as get:
            for tasks, source in [(linked, self.source), (self.tasks, linked)]:
                code, out, err = self.run_cli("--tasks", str(tasks), "--backfill", str(source), "--fetch", "--apply")
                self.assertEqual(code, 2)
                self.assertNotIn("synthetic-private-header", out + err)
                self.assertIn("软链接", err)
                self.assertTrue(linked.is_symlink())
            get.assert_not_called()
        self.assertEqual(sample.read_bytes(), b"synthetic-private-header")

    def test_fetch_refuses_redirects_without_forwarding_credentials_or_using_the_body(self):
        before = self.tasks.read_bytes()
        endpoint = f"https://api.github.com/repos/{sync.DEFAULT_REPO}/issues/1"

        def redirect(_connection, request, **kwargs):
            self.assertEqual(request.full_url, endpoint, "must not request the redirect destination")
            self.assertEqual(request.get_header("Authorization"), "Bearer stub")
            headers = {"location": "https://other.invalid/hidden-location"}
            body = io.BytesIO(b"private-upstream-body")
            response = sync.urllib.request.addinfourl(body, headers, endpoint, 302)
            response.msg = "Found"
            return response

        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub", "no_proxy": "*"}), mock.patch.object(
                sync.urllib.request.AbstractHTTPHandler, "do_open", side_effect=redirect) as transport:
            code, out, err = self.run_map([self.issue], "--fetch", "--apply")
        self.assertEqual(code, 2)
        self.assertEqual(transport.call_count, 1)
        self.assertIn("302", err)
        for sensitive in ("stub", "hidden-location", "private-upstream-body"):
            self.assertNotIn(sensitive, out + err)
        self.assertEqual(self.tasks.read_bytes(), before)

    def test_preview_then_apply_preserves_notes_quoting_and_line_endings(self):
        text = (CSV_HEADER + '\nB02,0.1,"乙,二",,标准,"TODO","验\n证","注""释,手工",保留,回退')
        self.write(self.tasks, text, bom=True, crlf=True)
        before = self.tasks.read_bytes()
        code, out, _ = self.run_map([self.pr])
        self.assertEqual(code, 1)
        self.assertIn("B02 TODO -> REVIEW", out)
        self.assertEqual(self.tasks.read_bytes(), before)
        self.assertEqual(self.run_map([self.pr], "--apply")[0], 0)
        after = before.replace(b'"TODO"', b'"REVIEW"').replace(
            '手工"'.encode(), f'手工；{self.root}/pull/15"'.encode())
        self.assertEqual(self.tasks.read_bytes(), after)
        with mock.patch.object(sync, "write_document") as write:
            self.assertEqual(self.run_map([self.pr], "--apply")[0], 0)
            write.assert_not_called()
        self.assertFalse(self.roadmap.exists() or self.handoff.exists())

    def test_only_mapped_delivery_can_reach_review_never_done(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS + [("C02", "0.2", "丁二", "BLOCKED")]))
        before = self.tasks.read_bytes()
        for event in [dict(self.pr, merged=False), dict(self.pr, base="feature"),
                      dict(self.issue, state_reason="not_planned"), dict(self.issue, state="open"),
                      *(dict(self.pr, task=key) for key in ("A01", "Q01", "C02"))]:
            with self.subTest(event=event):
                self.assertEqual(self.run_map([event], "--apply")[0], 0)
                self.assertEqual(self.tasks.read_bytes(), before)
        self.assertEqual(self.run_map([dict(self.issue, title="B02 C01")], "--apply")[0], 0)
        rows = sync.load_tasks(self.tasks).by_id
        self.assertEqual((rows["Q02"].status, rows["Q02"].evidence), ("REVIEW", self.root + "/issues/1"))
        self.assertEqual((rows["B02"].status, rows["C01"].status), ("TODO", "TODO"))

    def test_active_slot_dependency_and_delivery_priority(self):
        self.write(self.tasks, make_csv(SAMPLE_ROWS).replace("乙二,,", "乙二,Q01,"))
        opened = dict(self.pr, state="open", merged=False)
        events = [dict(opened, task="C01", number=17), opened, dict(opened, task="Q02", number=16)]
        self.assertEqual(self.run_map(events, "--apply")[0], 0)
        rows = sync.load_tasks(self.tasks).by_id
        self.assertEqual([rows[k].status for k in ("B02", "Q02", "C01")], ["TODO", "DOING", "TODO"])
        self.assertEqual(self.run_map(events)[0], 0)
        self.assertEqual(self.run_map(events + [self.issue], "--apply")[0], 0)
        rows = sync.load_tasks(self.tasks).by_id
        self.assertEqual((rows["Q02"].status, rows["C01"].status), ("REVIEW", "DOING"))
        self.assertEqual(rows["Q02"].evidence, self.root + "/pull/16；" + self.root + "/issues/1")
        self.assertEqual(self.run_map(events + [self.issue])[0], 0)

    def test_invalid_map_or_csv_never_applies_partial_batch(self):
        before = self.tasks.read_bytes()
        for item in [dict(self.issue, task="Z77"), dict(self.issue, repo="o/r"), dict(self.issue, number=True),
                     dict(self.issue, pull_request={}), dict(self.issue, merged=False), dict(self.issue, base=None),
                     dict(self.pr, task="C01", state="open"), self.pr]:
            with self.subTest(item=item):
                self.assertEqual(self.run_map([self.pr, item], "--apply")[0], 2)
                self.assertEqual(self.tasks.read_bytes(), before)
        for broken in [before.replace(b"TODO", b"UNKNOWN"), before.replace("乙二".encode(), b'bad"quote'),
                       before.replace("完成标准,TODO".encode(), b",TODO"), before.replace("乙二,,".encode(), b"B,Z01,"),
                       before.replace(b"B01,", b"A01,"), before.replace(b"B02,", b"B02,extra,")]:
            self.tasks.write_bytes(broken)
            self.assertEqual(self.run_map([self.pr], "--apply")[0], 2)
            self.assertEqual(self.tasks.read_bytes(), broken)

    def test_live_mapping_filters_before_get_and_respects_since(self):
        data = dict(self.pr, base={"ref": "main", "repo": {"full_name": sync.DEFAULT_REPO}},
                    updated_at="2026-12-11T08:00:00+08:00")
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub"}), mock.patch.object(
                sync, "github_get_json", return_value=data) as get:
            args = ["--fetch", "--task", "B02", "--since"]
            items = [dict(task="B02", type="pr", number=15), self.issue]
            self.assertEqual(self.run_map(items, *args, "2026-12-11T00:00:01Z")[0], 0)
            get.assert_called_once_with(f"https://api.github.com/repos/{sync.DEFAULT_REPO}/pulls/15", "stub")
            self.assertEqual(self.run_map(items, *args, "2026-12-11T00:00:00Z", "--apply")[0], 0)
        rows = sync.load_tasks(self.tasks).by_id
        self.assertEqual((rows["B02"].status, rows["Q02"].status), ("REVIEW", "TODO"))

    def test_live_issue_requires_exact_type_number_and_repository(self):
        before = self.tasks.read_bytes()
        data = dict(self.issue, repository_url=f"https://api.github.com/repos/{sync.DEFAULT_REPO}")
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub"}), mock.patch.object(sync, "github_get_json") as get:
            for invalid in [dict(number=True), dict(number=1.0), dict(number=2), dict(pull_request={}),
                            dict(merged=False), dict(base=None), dict(repository_url="another")]:
                get.return_value = dict(data, **invalid)
                with self.subTest(invalid=invalid):
                    self.assertEqual(self.run_map([self.issue], "--fetch", "--apply")[0], 2)
                    self.assertEqual(self.tasks.read_bytes(), before)

    def test_backfill_rejects_foreign_host_and_repository(self):
        before = self.tasks.read_bytes()
        other = dict(self.pr, base={"ref": "main", "repo": {"full_name": "owner/other"}})
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub"}), mock.patch.object(
                sync, "github_get_json", return_value=other) as get:
            for flags in [("--api-url", "https://other.invalid"), ("--repo", "owner/other"), ("--branch", "dev")]:
                self.assertEqual(self.run_map([self.pr], "--fetch", "--apply", *flags)[0], 2)
            get.assert_not_called()
            self.assertEqual(self.run_map([self.pr], "--fetch", "--apply")[0], 2)
        self.assertEqual(self.tasks.read_bytes(), before)

    def test_failed_second_get_redacts_token_and_preserves_csv(self):
        before = self.tasks.read_bytes()
        data = dict(self.issue, repository_url=f"https://api.github.com/repos/{sync.DEFAULT_REPO}")
        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "do-not-print"}), mock.patch.object(
                sync, "github_get_json", side_effect=[data, sync.GitHubError("timeout do-not-print")]):
            code, out, err = self.run_map([self.issue, self.pr], "--fetch", "--apply")
        self.assertEqual(code, 2)
        self.assertIn("timeout", err)
        self.assertNotIn("do-not-print", out + err)
        self.assertEqual(self.tasks.read_bytes(), before)

    def test_concurrent_edit_and_failed_replace_do_not_clobber_files(self):
        before = self.tasks.read_bytes()
        other = self.tasks.with_name(self.tasks.name + ".e48-tmp")
        other.write_bytes(b"not ours")
        with mock.patch.object(sync.os, "replace", side_effect=OSError("read-only")):
            self.assertEqual(self.run_map([self.pr], "--apply")[0], 2)
        self.assertEqual(self.tasks.read_bytes(), before)
        self.assertEqual(other.read_bytes(), b"not ours")
        self.assertEqual(set(self.dir.iterdir()), {self.tasks, self.source, other})

        def edit(*args):
            self.tasks.write_bytes(before + b"\r\n")
            return dict(self.issue, repository_url=f"https://api.github.com/repos/{sync.DEFAULT_REPO}")

        with mock.patch.dict(os.environ, {"GITHUB_TOKEN": "stub"}), mock.patch.object(sync, "github_get_json", edit):
            self.assertEqual(self.run_map([self.issue], "--fetch", "--apply")[0], 2)
        self.assertEqual(self.tasks.read_bytes(), before + b"\r\n")


class RepositoryDocsTest(unittest.TestCase):
    def test_repository_docs_are_in_sync(self):
        root = Path(sync.__file__).resolve().parents[2]
        tasks = root / "docs" / "fangcun" / "DesignTasks-v1.1.csv"
        roadmap = root / "docs" / "fangcun" / "ROADMAP.md"
        handoff = root / "HANDOFF.md"
        if not (tasks.exists() and roadmap.exists() and handoff.exists()):
            self.skipTest("repository docs not found next to scripts/ci")
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = sync.main(
                ["--check", "--tasks", str(tasks), "--roadmap", str(roadmap), "--handoff", str(handoff)]
            )
        self.assertEqual(code, 0, out.getvalue() + err.getvalue())


if __name__ == "__main__":
    unittest.main()
