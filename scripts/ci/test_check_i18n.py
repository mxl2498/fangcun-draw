"""Offline checks for check_i18n.py using small, temporary catalogs."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import check_i18n


class CatalogTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        for code in check_i18n.languages():
            self.write(code, 'label = "Name"\nlabel.count = "{n} tasks for {ref}"\n')

    def write(self, code, text):
        (self.folder / f"{code}.toml").write_text(text, encoding="utf-8")

    def run_check(self, expected=1):
        result = subprocess.run(
            [sys.executable, check_i18n.__file__, "--lang-dir", str(self.folder)],
            cwd=self.folder, capture_output=True, encoding="utf-8",
        )
        self.assertEqual(result.returncode, expected, result.stderr)
        return result.stderr

    def test_order_comments_escaped_quotes_and_local_keys(self):
        self.write("uk", r'''
# {comment}
[ignored]
label.count = "{ref} # \"{n}\"" # mt
label = "a = b"
local.extra = "Extra"
''')
        self.assertEqual(self.run_check(0), "")

    def test_missing_key_and_file(self):
        self.write("pt-BR", 'label = "Name"')
        (self.folder / "zh-TW.toml").unlink()
        errors = self.run_check()
        self.assertIn("pt-BR.toml: missing label.count (en.toml:2)", errors)
        self.assertIn("zh-TW.toml", errors)

    def test_duplicate_keys_even_in_english_or_with_identical_values(self):
        for code in ("en", "hu"):
            with (self.folder / f"{code}.toml").open("a", encoding="utf-8") as out:
                out.write('label = "Name"\n')
        errors = self.run_check()
        for code in ("en", "hu"):
            self.assertIn(f"{code}.toml:3: label: duplicate key, first defined on line 1", errors)

    def test_crlf_and_bare_carriage_return_match_rust_lines(self):
        path = self.folder / "hu.toml"
        text = b'label = "Name"\r\nlabel.count = "{n} {ref}"\r\n'
        path.write_bytes(text)
        self.assertEqual(self.run_check(0), "")
        path.write_bytes(text.replace(b"\r\n", b"\r"))
        self.assertIn("hu.toml: missing label.count", self.run_check())

    def test_blank_strings_and_broken_quotes(self):
        self.write("ko", 'label = ""\nlabel.count = " \\n "\nextra = "cut off')
        errors = self.run_check()
        self.assertIn("ko.toml:1: label: empty value", errors)
        self.assertIn("ko.toml:2: label.count: empty value", errors)
        self.assertIn("ko.toml:3: extra: expected", errors)

    def test_missing_renamed_repeated_and_unbalanced_placeholders(self):
        self.write("fr", 'label = "{extra}"\nlabel.count = "{n} {n} {name}"')
        self.write("de", 'label = "Name"\nlabel.count = "{n} {ref"')
        errors = self.run_check()
        self.assertIn("fr.toml:1: label: placeholders ['{extra}'], expected []", errors)
        self.assertIn("fr.toml:2: label.count: placeholders ['{name}', '{n}', '{n}']", errors)
        self.assertIn("expected ['{n}', '{ref}'] (en.toml:2)", errors)
        self.assertIn("de.toml:2: label.count: unmatched placeholder braces", errors)

    def test_formula_examples_keep_all_braces(self):
        for code in check_i18n.languages():
            self.write(code, 'formula.syntax = "{i=1} {x} {x} {…}"')
        self.write("zh-CN", 'formula.syntax = "{…} {x} {i=1}"')
        errors = self.run_check()
        self.assertIn("zh-CN.toml:1: formula.syntax:", errors)
        self.assertIn("expected ['{i=1}', '{x}', '{x}', '{…}']", errors)


if __name__ == "__main__":
    unittest.main()
