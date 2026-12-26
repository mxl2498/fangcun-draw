"""Self-test of check_lang_keys.py on small temporary language folders.

Usage: python3 scripts/ci/test_check_lang_keys.py
"""

import contextlib
import io
import os
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_lang_keys as ck

ENGLISH = """\
# English (source)
menu.file = "File"
menu.open = "Open"
doc.page_n = "Page {n} of {total}"
status.n_selected = "{n} selected"
options.tip = "Tip"
"""

GERMAN = """\
# Deutsch
[comments]
menu.file = "Datei"
menu.open = "Öffnen"
doc.page_n = "Seite {n} von {total}" # mt
status.n_selected = "{n} ausgewählt"
options.tip = "Tipp"
"""


class Folder:
    """A temporary language folder."""

    def __init__(self, path, files):
        self.path = path
        os.makedirs(path, exist_ok=True)
        for code, text in files.items():
            with open(os.path.join(path, code + ".toml"), "w", encoding="utf-8", newline="") as f:
                f.write(text)

    def write(self, code, text):
        with open(os.path.join(self.path, code + ".toml"), "w", encoding="utf-8", newline="") as f:
            f.write(text)


class Parsing(unittest.TestCase):
    def test_parse_skips_comments_blanks_and_tables(self):
        entries, malformed = ck.parse(
            '# c\n\n[table]\nkey.one = "value"\n  key.two  =  "x = y"  # mt\n'
        )
        self.assertEqual(entries, [("key.one", "value", 4), ("key.two", "x = y", 5)])
        self.assertEqual(malformed, [])

    def test_parse_reads_the_escapes_of_i18n_rs(self):
        entries, _ = ck.parse('a = "one\\ntwo \\"quoted\\" back\\\\slash \\x"')
        self.assertEqual(entries[0][1], 'one\ntwo "quoted" back\\slash \\x')

    def test_parse_reports_lines_the_program_would_skip(self):
        _, malformed = ck.parse('a = "ok"\nnot a pair\nb = bare\nc = "x"\n')
        self.assertEqual([line for line, _ in malformed], [2, 3])

    def test_a_bom_and_crlf_endings_read_as_utf8(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "en.toml")
            with open(path, "wb") as f:
                f.write(b'\xef\xbb\xbfmenu.file = "File"\r\nmenu.open = "Open"\r\n')
            got = ck.File("en", path)
        self.assertEqual(got.table, {"menu.file": "File", "menu.open": "Open"})
        self.assertEqual(got.malformed, [])

    def test_placeholders_are_the_braced_names_sorted(self):
        self.assertEqual(ck.placeholders("Page {n} of {total}"), ["n", "total"])
        self.assertEqual(ck.placeholders("{n} of {n}"), ["n", "n"])
        self.assertEqual(ck.placeholders("no field"), [])
        # An opening brace without a closing one is no field, as in the
        # i18n tests.
        self.assertEqual(ck.placeholders("50% { off"), [])
        self.assertEqual(ck.fields([]), "(none)")
        self.assertEqual(ck.fields(["n", "total"]), "{n} {total}")

    def test_repeated_keys_keep_the_last_value_and_the_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Folder(tmp, {"en": 'a = "one"\nb = "two"\na = "three"\n'})
            got = ck.File("en", os.path.join(folder.path, "en.toml"))
        self.assertEqual(got.table["a"], "three")
        self.assertEqual(got.duplicates, {"a": [1, 3]})


class Comparing(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.folder = Folder(self.tmp.name, {"en": ENGLISH, "de": GERMAN})

    def run_check(self, *args):
        """(exit code, printed text) of check() on the folder."""
        english, others = ck.load(self.folder.path, *args)
        out = io.StringIO()
        code = ck.check(english, others, out=out)
        return code, out.getvalue()

    def test_matching_files_pass(self):
        code, out = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("OK", out)
        self.assertIn("de.toml", out)

    def test_a_missing_key_fails(self):
        self.folder.write("de", GERMAN.replace('menu.open = "Öffnen"\n', ""))
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("missing     menu.open", out)

    def test_a_new_duplicate_key_fails(self):
        self.folder.write("de", GERMAN + 'menu.file = "Datei"\n')
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("duplicate   menu.file  (lines 3, 8)", out)

    def test_retired_duplicates_fail_again_even_with_the_baseline(self):
        for lang, key in (("en", "options.open_grid_panel_tip"),
                          ("hu", "options.open_grid_panel_tip"),
                          ("hu", "github.repository"),
                          ("ko", "options.open_grid_panel_tip")):
            with self.subTest(lang=lang, key=key), tempfile.TemporaryDirectory() as tmp:
                row = f'{key} = "sample"\n'
                files = {"en": row, lang: row * 3}
                src, others = ck.load(Folder(tmp, files).path)
                out = io.StringIO()
                self.assertEqual(ck.check(src, others, out=out), 1, out.getvalue())
                self.assertIn(f"duplicate   {key}  (lines 1, 2, 3)", out.getvalue())

    def test_a_lone_cr_does_not_start_a_second_entry_in_rust(self):
        self.folder.write("de", GERMAN.replace('Datei"\n', 'Datei"\r'))
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("missing     menu.open", out)

    def test_a_baseline_duplicate_is_only_a_warning(self):
        self.folder.write("de", GERMAN + 'menu.file = "Datei"\n')
        ck.KNOWN_DUPLICATES.add(("de", "menu.file"))
        self.addCleanup(ck.KNOWN_DUPLICATES.discard, ("de", "menu.file"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("[known, baseline]", out)
        self.assertNotIn("FAIL", out)
        # --no-baseline makes the same duplicate fail.
        english, others = ck.load(self.folder.path)
        code = ck.check(english, others, baseline=False, out=io.StringIO())
        self.assertEqual(code, 1)

    def test_an_empty_value_fails(self):
        self.folder.write("de", GERMAN.replace('options.tip = "Tipp"', 'options.tip = "  "'))
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("empty       options.tip", out)

    def test_a_changed_placeholder_fails(self):
        self.folder.write("de", GERMAN.replace("{total}", "{count}"))
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn(
            "placeholder doc.page_n  en {n} {total} -> {count} {n}  (line 5)", out
        )

    def test_a_dropped_or_added_placeholder_fails(self):
        cases = (
            ('doc.page_n = "Seite {n} von {total}" # mt', 'doc.page_n = "Seite {n}"',
             "en {n} {total} -> {n}"),
            ('status.n_selected = "{n} ausgewählt"',
             'status.n_selected = "{n} von {total}"', "en {n} -> {n} {total}"),
        )
        for old, new, shown in cases:
            self.folder.write("de", GERMAN.replace(old, new))
            code, out = self.run_check()
            self.assertEqual(code, 1, out)
            self.assertIn(shown, out)

    def test_a_reordered_but_complete_placeholder_passes(self):
        # The programs fills the fields by name, so the order is free.
        self.folder.write(
            "de", GERMAN.replace("Seite {n} von {total}", "Von {total}: Seite {n}")
        )
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_malformed_braces_fail_even_if_the_field_name_survives(self):
        for value in ("{n} {", "{n} }", "{{n}}"):
            with self.subTest(value=value):
                self.folder.write("de", GERMAN.replace("{n} ausgewählt", value))
                code, out = self.run_check()
                self.assertEqual(code, 1, out)
                self.assertIn("placeholder status.n_selected", out)

    def test_an_extra_key_warns_without_failing(self):
        self.folder.write("de", GERMAN + 'menu.old_key = "Alt"\n')
        code, out = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("WARN", out)
        self.assertIn("extra       menu.old_key", out)

    def test_a_malformed_line_fails(self):
        self.folder.write("de", GERMAN + "menu.broken\n")
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("malformed   line 8: menu.broken", out)

    def test_the_source_file_is_checked_against_itself(self):
        self.folder.write("en", ENGLISH + 'menu.file = "Folder"\n')
        code, out = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("en.toml", out)
        self.assertIn("duplicate   menu.file  (lines 2, 7)", out)

    def test_quiet_prints_nothing(self):
        english, others = ck.load(self.folder.path)
        out = io.StringIO()
        code = ck.check(english, others, out=out, quiet=True)
        self.assertEqual((code, out.getvalue()), (0, ""))


class CommandLine(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.folder = Folder(self.tmp.name, {"en": ENGLISH, "de": GERMAN, "fr": GERMAN})

    def run_main(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ck.main(["--lang-dir", self.folder.path, *args])
        return code, out.getvalue(), err.getvalue()

    def test_a_whole_folder_passes(self):
        code, out, err = self.run_main()
        self.assertEqual((code, err), (0, ""), out)
        self.assertIn("de.toml", out)
        self.assertIn("fr.toml", out)

    def test_a_broken_file_exits_one(self):
        self.folder.write("fr", GERMAN.replace('menu.file = "Datei"', 'menu.file = ""'))
        code, out, _ = self.run_main()
        self.assertEqual(code, 1, out)
        self.assertIn("FAIL  fr.toml", out)
        self.assertIn("empty       menu.file", out)

    def test_lang_checks_one_file(self):
        self.folder.write("fr", GERMAN.replace('menu.file = "Datei"', 'menu.file = ""'))
        code, out, _ = self.run_main("--lang", "de")
        self.assertEqual(code, 0, out)
        self.assertNotIn("fr.toml", out)
        code, out, _ = self.run_main("--lang", "fr")
        self.assertEqual(code, 1, out)

    def test_no_baseline_fails_on_known_duplicates(self):
        ck.KNOWN_DUPLICATES.add(("de", "menu.file"))
        self.addCleanup(ck.KNOWN_DUPLICATES.discard, ("de", "menu.file"))
        self.folder.write("de", GERMAN + 'menu.file = "Datei"\n')
        self.assertEqual(self.run_main()[0], 0)
        self.assertEqual(self.run_main("--no-baseline")[0], 1)

    def test_quiet_prints_nothing_and_keeps_the_code(self):
        self.folder.write("fr", GERMAN.replace('menu.file = "Datei"', 'menu.file = ""'))
        code, out, _ = self.run_main("--quiet")
        self.assertEqual((code, out), (1, ""))

    def test_a_missing_folder_or_language_exits_two(self):
        code, _, err = self.run_main("--lang", "eo")
        self.assertEqual(code, 2)
        self.assertIn("no such language file: eo", err)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ck.main(["--lang-dir", os.path.join(self.folder.path, "nope")])
        self.assertEqual(code, 2)
        self.assertIn("no such folder", err.getvalue())


class ShippedFiles(unittest.TestCase):
    """The language files of this repository pass with the baseline."""

    def test_the_shipped_language_files_pass(self):
        here = os.path.dirname(os.path.abspath(__file__))
        lang_dir = os.path.join(here, "..", "..", "apps", "tracedraw", "lang")
        if not os.path.isdir(lang_dir):
            self.skipTest(f"no language files in {lang_dir}")
        english, others = ck.load(lang_dir)
        self.assertEqual(len(others) + 1, 24, "24 languages ship")
        out = io.StringIO()
        self.assertEqual(ck.check(english, others, out=out), 0, out.getvalue())


if __name__ == "__main__":
    unittest.main()
