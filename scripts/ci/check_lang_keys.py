"""Check the interface language files against the English source (#213).

Usage:
  python3 scripts/ci/check_lang_keys.py [--lang-dir DIR] [--source CODE]
      [--lang CODE ...] [--no-baseline] [--quiet]

Every `apps/tracedraw/lang/<code>.toml` file is read the way
`apps/tracedraw/src/i18n.rs` reads it: a flat `key = "value"` subset of
TOML, one entry per line, with `#` comments, blank lines and `[table]`
lines skipped and `\\"`, `\\\\`, `\\n` escapes (a byte order mark and CRLF
line ends are tolerated, and anything after the closing quote, such as
`# mt`, is a comment). Key names contain dots, so the files are read line
by line here too, not with a TOML parser.

Each translation is compared with `en.toml`:

  missing      a key of `en.toml` is not in the translation (the program
               then shows the English text).
  duplicate    a key is given more than once; the last line wins.
  empty        a value is blank; the program would show an empty label.
  placeholder  the `{name}` fields of a value differ from those of the
               English text (`{n}`, `{ref}`, `{dir}`, `{mm}`, ...); the
               arguments of `trf` then land in the wrong place or are
               shown as they are written.
  extra        the translation has a key `en.toml` does not (a renamed or
               misspelt key: the real one is reported missing as well).
  malformed    a line that is neither blank, a comment, a `[table]` line
               nor `key = "value"`; the program skips such a line, so its
               key reads as missing.

Exit code 0: no problem; 1: a check above failed; 2: the check could not
run (a missing folder or file, an unreadable file, no English source).

KNOWN_DUPLICATES lists the duplicate keys the shipped files already have.
They are reported as baseline warnings and do not fail the check, so a
change that adds a new duplicate fails without also demanding the old
ones be fixed. Remove an entry from the list when its file is fixed;
`--no-baseline` makes every duplicate fail. KNOWN_EMPTY and
KNOWN_PLACEHOLDERS do the same for the other two checks (both are empty
today: the shipped files have no blank value and no wrong placeholder).

`extra` never fails: an unused key costs a few bytes, and a translation
that lost a key is reported missing anyway. The keys listed as extra are
printed so that they can be tidied up.

Standard library only.
"""

import argparse
import collections
import os
import sys

LANG_DIR = os.path.join("apps", "tracedraw", "lang")
SOURCE = "en"

# Duplicate keys the shipped files already have, as `(code, key)`. Found
# by this check on the language files of #213.
KNOWN_DUPLICATES = {
    ("en", "options.open_grid_panel_tip"),
    ("hu", "github.repository"),
    ("hu", "options.open_grid_panel_tip"),
    ("ko", "options.open_grid_panel_tip"),
}

# Blank values the shipped files already have, as `(code, key)`.
KNOWN_EMPTY = set()

# Placeholder differences the shipped files already have, as
# `(code, key)`.
KNOWN_PLACEHOLDERS = set()

# The escapes the parser understands; any other `\x` is kept as written.
ESCAPES = {"n": "\n", '"': '"', "\\": "\\"}

MALFORMED = "malformed"


def read_text(path):
    """A language file as text: a BOM dropped, line ends as `\n`."""
    with open(path, "rb") as f:
        data = f.read()
    return data.decode("utf-8-sig").replace("\r\n", "\n").replace("\r", "\n")


def value_of(rest):
    """The value of `"text"  # comment`, decoded as i18n.rs decodes it."""
    body = rest[1:]
    out = []
    i = 0
    while i < len(body):
        c = body[i]
        if c == "\\":
            nxt = body[i + 1] if i + 1 < len(body) else ""
            if nxt in ESCAPES:
                out.append(ESCAPES[nxt])
            elif nxt:
                out.append("\\" + nxt)
            i += 2
            continue
        if c == '"':
            break
        out.append(c)
        i += 1
    return "".join(out)


def parse(text):
    """([(key, value, line)], [malformed lines]) of a language file."""
    entries = []
    malformed = []
    for line_no, line in enumerate(text.split("\n"), 1):
        line = line.strip()
        if not line or line.startswith("#") or line.startswith("["):
            continue
        if "=" not in line:
            malformed.append((line_no, line))
            continue
        key, rest = line.split("=", 1)
        rest = rest.strip()
        if not rest.startswith('"'):
            malformed.append((line_no, line))
            continue
        entries.append((key.strip(), value_of(rest), line_no))
    return entries, malformed


def placeholders(value):
    """The `{name}` fields of a value, sorted, as the i18n tests list them."""
    return sorted(
        part.split("}", 1)[0] for part in value.split("{")[1:] if "}" in part
    )


def fields(names):
    """`{n} {status}` of a list of field names; `(none)` when empty."""
    return " ".join("{" + name + "}" for name in names) or "(none)"


class File:
    """A language file as parsed: its entries, its keys and its lines."""

    def __init__(self, code, path):
        self.code = code
        self.path = path
        self.entries, self.malformed = parse(read_text(path))
        self.table = {}
        self.lines = collections.defaultdict(list)
        for key, value, line_no in self.entries:
            self.table[key] = value
            self.lines[key].append(line_no)
        self.duplicates = {k: v for k, v in self.lines.items() if len(v) > 1}

    def where(self, key):
        """`(line 12)` or `(lines 12, 40)` of a key."""
        lines = self.lines[key]
        word = "line" if len(lines) == 1 else "lines"
        return f"({word} {', '.join(map(str, lines))})"


class Report:
    """The problems of one file, grouped by kind."""

    KINDS = ("missing", "duplicate", "empty", "placeholder", "extra", MALFORMED)

    def __init__(self, code):
        self.code = code
        self.failed = collections.OrderedDict((k, []) for k in self.KINDS)
        self.warned = collections.OrderedDict((k, []) for k in self.KINDS)

    def fail(self, kind, text):
        self.failed[kind].append(text)

    def warn(self, kind, text):
        self.warned[kind].append(text)

    def failures(self):
        return sum(len(v) for v in self.failed.values())

    def warnings(self):
        return sum(len(v) for v in self.warned.values())

    def rows(self):
        """(kind, text, is a warning) for each problem, by kind."""
        for kind in self.KINDS:
            for text in self.failed[kind]:
                yield kind, text, False
            for text in self.warned[kind]:
                yield kind, text, True


def known(baseline, keys, code, key):
    """Whether (code, key) is an entry of the baseline list `keys`."""
    return baseline and (code, key) in keys


def compare(english, other, baseline=True):
    """The Report of one file (a translation, or the source itself)."""
    report = Report(other.code)
    for key in sorted(english.table):
        if key not in other.table:
            report.fail("missing", key)
    for key in sorted(other.table):
        if key not in english.table:
            report.warn("extra", f"{key}  {other.where(key)}")
    for key in sorted(other.duplicates):
        text = f"{key}  {other.where(key)}"
        if known(baseline, KNOWN_DUPLICATES, other.code, key):
            report.warn("duplicate", text + "  [known, baseline]")
        else:
            report.fail("duplicate", text)
    for key in sorted(other.table):
        got = other.table[key]
        if not got.strip():
            text = f"{key}  {other.where(key)}"
            if known(baseline, KNOWN_EMPTY, other.code, key):
                report.warn("empty", text + "  [known, baseline]")
            else:
                report.fail("empty", text)
        if key not in english.table:
            continue
        want_f, got_f = placeholders(english.table[key]), placeholders(got)
        if want_f != got_f:
            text = f"{key}  en {fields(want_f)} -> {fields(got_f)}  {other.where(key)}"
            if known(baseline, KNOWN_PLACEHOLDERS, other.code, key):
                report.warn("placeholder", text + "  [known, baseline]")
            else:
                report.fail("placeholder", text)
    for line_no, line in other.malformed:
        report.fail(MALFORMED, f"line {line_no}: {line[:80]}")
    return report


def plural(n, word):
    """`1 key`, `2 keys`: a count with its word."""
    return f"{n} {word}" + ("" if n == 1 else "s")


def check(english, others, baseline=True, out=sys.stdout, quiet=False):
    """Check the source and the translations; the exit code of the check."""
    def say(text=""):
        if not quiet:
            print(text, file=out)

    reports = [compare(english, english, baseline)]
    reports += [compare(english, other, baseline) for other in others]
    failed = [r for r in reports if r.failures()]
    say(
        f"Language files: {plural(len(others), 'translation')} in"
        f" {os.path.dirname(english.path)}, {plural(len(english.table), 'key')} in"
        f" {os.path.basename(english.path)}"
    )
    say()
    for report in reports:
        state = "FAIL" if report.failures() else ("WARN" if report.warnings() else "OK")
        code = report.code + ".toml"
        count = ""
        if report.failures() or report.warnings():
            count = (
                f"  ({plural(report.failures(), 'problem')},"
                f" {plural(report.warnings(), 'baseline warning')})"
            )
        say(f"{state:<4}  {code:<14} {count}")
        for kind, text, _ in report.rows():
            say(f"        {kind:<11} {text}")
    say()
    if failed:
        say(
            f"FAIL: {plural(sum(r.failures() for r in failed), 'problem')} in"
            f" {plural(len(failed), 'file')}. Every translation carries the keys of"
            " en.toml, once each, with the placeholders of the English text: see the"
            " kinds listed above."
        )
        return 1
    known = sum(r.warnings() for r in reports)
    if known:
        say(
            f"OK: no new problem. {plural(known, 'known line')} of older files"
            " (duplicate, empty, placeholder or extra) are listed above as baseline"
            " warnings."
        )
    else:
        say(
            f"OK: all {plural(len(reports), 'language file')} match"
            f" {os.path.basename(english.path)}."
        )
    return 0


def load(lang_dir, source=SOURCE, langs=None):
    """(the English File, [the other Files])."""
    if not os.path.isdir(lang_dir):
        raise ValueError(f"no such folder: {lang_dir}")
    codes = sorted(
        name[: -len(".toml")]
        for name in os.listdir(lang_dir)
        if name.endswith(".toml") and len(name) > len(".toml")
    )
    if source not in codes:
        raise ValueError(f"{source}.toml is not in {lang_dir}")
    if langs:
        unknown = [c for c in langs if c not in codes]
        if unknown:
            raise ValueError(f"no such language file: {', '.join(unknown)}")
        codes = [c for c in codes if c in langs or c == source]
    english = File(source, os.path.join(lang_dir, f"{source}.toml"))
    others = [
        File(code, os.path.join(lang_dir, f"{code}.toml"))
        for code in codes
        if code != source
    ]
    return english, others


def main(argv=None):
    ap = argparse.ArgumentParser(
        description=__doc__.split("\n")[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument(
        "--lang-dir",
        default=LANG_DIR,
        help=f"the folder of the language files (default: {LANG_DIR})",
    )
    ap.add_argument(
        "--source", default=SOURCE, help=f"the source language (default: {SOURCE})"
    )
    ap.add_argument(
        "--lang",
        action="append",
        metavar="CODE",
        help="check this language only; given more than once, each of them",
    )
    ap.add_argument(
        "--no-baseline",
        action="store_true",
        help="also fail on the duplicate keys the shipped files already have",
    )
    ap.add_argument("--quiet", action="store_true", help="print nothing, only the exit code")
    a = ap.parse_args(argv)
    try:
        english, others = load(a.lang_dir, a.source, a.lang)
    except (ValueError, OSError, UnicodeDecodeError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    return check(english, others, not a.no_baseline, sys.stdout, a.quiet)


if __name__ == "__main__":
    sys.exit(main())
