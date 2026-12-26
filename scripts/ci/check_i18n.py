#!/usr/bin/env python3
"""Check the editor's flat language files offline, before compiling the app."""

import argparse
import re
import sys
from pathlib import Path


APP = Path(__file__).resolve().parents[2] / "apps" / "tracedraw"
VALUE = re.compile(r'"((?:[^"\\]|\\.)*)"\s*(?:#.*)?')
ESCAPES = {"n": "\n", '"': '"', "\\": "\\"}


def languages():
    """Use the desktop roster, including translations fetched by the browser."""
    source = (APP / "src/i18n.rs").read_text(encoding="utf-8")
    roster = re.search(r"pub const LANGUAGES[^;]*;\s*(\d+)\s*]\s*=\s*\[(.*?)];", source, re.S)
    if roster:
        codes = re.findall(r'\(\s*"([^"]+)"\s*,', roster[2])
        if len(codes) == len(set(codes)) == int(roster[1]) and "en" in codes:
            return codes
    raise ValueError("cannot read the language list in apps/tracedraw/src/i18n.rs")


def read_catalog(path, errors):
    # The app treats dotted keys as literal names, not TOML tables.
    entries = {}
    try:
        # Rust str.lines() splits at LF and CRLF, never at a lone CR.
        text = path.read_bytes().decode("utf-8")
    except (OSError, UnicodeError) as error:
        errors.append(f"{path}: {error}")
        return None
    for line, raw in enumerate(text.split("\n"), 1):
        raw = raw.strip()
        if not raw or raw.startswith(("#", "[")):
            continue
        key, _, value = raw.partition("=")
        key = key.strip()
        where = f"{path}:{line}: {key}"
        match = VALUE.fullmatch(value.strip())
        if not key or not match:
            errors.append(f'{where}: expected key = "value"')
            continue
        if key in entries:
            errors.append(f"{where}: duplicate key, first defined on line {entries[key][0]}")
        value = match[1]
        if "\\" in value:
            value = re.sub(r'\\([n"\\])', lambda m: ESCAPES[m[1]], value)
        if not value.strip():
            errors.append(f"{where}: empty value")
        # Match the Rust placeholder test, including repeated names and
        # formula examples such as {i=1}. Translation may reorder them.
        slots = sorted(re.findall(r"\{[^{}]*\}", value))
        if len(slots) != value.count("{") or len(slots) != value.count("}"):
            errors.append(f"{where}: unmatched placeholder braces")
        entries.setdefault(key, (line, slots))
    return entries


def check(folder, codes):
    errors = []
    source = folder / "en.toml"
    english = read_catalog(source, errors)
    if english is None:
        return errors, 0
    if not english:
        errors.append(f"{source}: no English keys")
        return errors, 0
    for code in codes:
        if code == "en":
            continue
        path = folder / f"{code}.toml"
        translated = read_catalog(path, errors)
        if translated is None:
            continue
        # The app allows language-specific keys in addition to English.
        for key, (origin, expected) in english.items():
            if key not in translated:
                errors.append(f"{path}: missing {key} (en.toml:{origin})")
                continue
            line, actual = translated[key]
            if actual != expected:
                errors.append(
                    f"{path}:{line}: {key}: placeholders {actual}, "
                    f"expected {expected} (en.toml:{origin})"
                )
    return errors, len(english)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lang-dir", type=Path, default=APP / "lang")
    args = parser.parse_args()
    try:
        codes = languages()
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    errors, count = check(args.lang_dir, codes)
    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        return 1
    print(f"Checked {len(codes)} language files against {count} English keys.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
