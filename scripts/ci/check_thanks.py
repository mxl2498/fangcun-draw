"""Check the Special thanks roster and its avatars (#212).

Usage:
  python3 scripts/ci/check_thanks.py [--thanks-rs FILE] [--assets-dir DIR]
      [--github] [--repo OWNER/NAME] [--quiet]

`apps/tracedraw/src/ui/thanks.rs` lists the people thanked in Help >
About and on the Welcome Screen's card: `ORIGINAL`, the contributors of
the original TraceDraw project, and `TEAM`, the people developing and
helping Fangcun Draw today. Each entry is a `Person { login, avatar }`
whose avatar is a 64 px PNG under `apps/tracedraw/assets/thanks/`,
embedded with `include_bytes!`. This script reads that file and checks:

  roster     `ORIGINAL` has 10 people and `TEAM` has 5 (EXPECTED below),
             the declared array length `[Person; N]` matches the entries,
             every entry has a login and an avatar, and no two people
             share a login (GitHub logins compared without case) or an
             avatar file.
  login      each login is a valid GitHub login: letters, digits and
             single hyphens, 1 to 39 characters, no hyphen at either end.
  avatar     each `include_bytes!` path leads to a file directly inside
             the avatars folder, which exists and is a PNG with an IHDR
             chunk of 64 x 64 and a correct checksum, ending in IEND.
  naming     the file follows `up-NN-<login>.png` for ORIGINAL and
             `team-NN-<login>.png` for TEAM (a warning, since the login
             may have been renamed); a file no entry uses is a warning.

`--github` also asks the GitHub contributors API for the repository's
contributors and prints who is missing from the roster and which member
of TEAM has no credited commit. It needs `GITHUB_TOKEN` (or `GH_TOKEN`)
in the environment: without it nothing is requested and a note says so.
The token is never printed, and the comparison only ever suggests: it
writes no file and does not change the exit code.

Exit code 0: the roster is complete and every avatar is a 64 x 64 PNG
(baseline warnings aside); 1: a check above failed; 2: the check could
not run (the source file or the avatars folder is missing).

Standard library only.
"""

import argparse
import collections
import json
import os
import re
import struct
import sys
import zlib
from urllib import error as urlerror
from urllib import request as urlrequest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
THANKS_RS = os.path.join(ROOT, "apps", "tracedraw", "src", "ui", "thanks.rs")

# The repository the roster thanks, for --github.
REPO = "mxl2498/fangcun-draw"

AVATAR_SIZE = 64
GROUPS = ("ORIGINAL", "TEAM")

# How many people each group holds. Update this and
# docs/fangcun/e46-thanks-roster.md together when the roster grows.
EXPECTED = {"ORIGINAL": 10, "TEAM": 5}

# The prefix of the avatar file names of each group.
PREFIX = {"ORIGINAL": "up", "TEAM": "team"}

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
PNG_IEND = b"\x00\x00\x00\x00IEND\xaeB`\x82"

# A GitHub login: letters, digits and single hyphens, no hyphen at either
# end, 39 characters at most.
LOGIN_RE = re.compile(r"^[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$")
LOGIN_MAX = 39

CONST_RE = re.compile(
    r"pub\s+const\s+(ORIGINAL|TEAM)\s*:\s*\[\s*Person\s*;\s*(\d+)\s*\]\s*=\s*\["
)
PERSON_RE = re.compile(r"Person\s*\{[^{}]*\}")
LOGIN_FIELD_RE = re.compile(r'\blogin\s*:\s*"([^"]*)"')
AVATAR_FIELD_RE = re.compile(r'\bavatar\s*:\s*include_bytes!\s*\(\s*"([^"]*)"\s*\)')

TIMEOUT = 20

Person = collections.namedtuple("Person", "group index login avatar line")


class RosterError(Exception):
    """The source file does not hold the two arrays this script reads."""


def read(path):
    with open(path, encoding="utf-8-sig") as f:
        return f.read()


def blank_comments(src):
    """`src` with `//` and `/* */` comments turned into spaces, so that a
    commented-out entry is not read and every offset, and so every line
    number, stays where it was. String literals are left alone."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == '"':
            i += 1
            while i < n and src[i] != '"':
                i += 2 if src[i] == "\\" else 1
            i += 1
        elif src.startswith("//", i):
            while i < n and src[i] != "\n":
                out[i] = " "
                i += 1
        elif src.startswith("/*", i):
            depth = 1
            out[i] = out[i + 1] = " "
            i += 2
            while i < n and depth:
                if src.startswith("/*", i):
                    depth += 1
                    out[i] = out[i + 1] = " "
                    i += 2
                elif src.startswith("*/", i):
                    depth -= 1
                    out[i] = out[i + 1] = " "
                    i += 2
                else:
                    if src[i] != "\n":
                        out[i] = " "
                    i += 1
        else:
            i += 1
    return "".join(out)


def line_of(src, offset):
    return src.count("\n", 0, offset) + 1


def parse_roster(src):
    """([Person], {group: declared length}) of a thanks.rs source."""
    text = blank_comments(src)
    people, declared, found = [], {}, []
    for m in CONST_RE.finditer(text):
        group, count = m.group(1), int(m.group(2))
        end = text.find("];", m.end())
        if end < 0:
            raise RosterError(f"line {line_of(src, m.start())}: {group} has no closing ]")
        body = text[m.end() : end]
        found.append(group)
        declared[group] = count
        entries = list(PERSON_RE.finditer(body))
        for i, entry in enumerate(entries, 1):
            login = LOGIN_FIELD_RE.search(entry.group())
            avatar = AVATAR_FIELD_RE.search(entry.group())
            line = line_of(src, m.end() + entry.start())
            people.append(
                Person(
                    group,
                    i,
                    login.group(1) if login else None,
                    avatar.group(1) if avatar else None,
                    line,
                )
            )
    missing = [g for g in GROUPS if g not in found]
    if missing:
        raise RosterError(
            "no "
            + " and no ".join(f"`pub const {g}: [Person; N]`" for g in missing)
            + ": is this the right file?"
        )
    return people, declared


def read_png(path):
    """The bytes of a file, or OSError."""
    with open(path, "rb") as f:
        return f.read()


def png_problem(data):
    """Why `data` is not a 64 x 64 PNG, or None when it is one."""
    if not data.startswith(PNG_SIGNATURE):
        return "not a PNG (the signature is missing)"
    if len(data) < 33:
        return f"too short for a PNG header ({len(data)} bytes)"
    length, kind = struct.unpack(">I4s", data[8:16])
    if kind != b"IHDR" or length != 13:
        return f"the first chunk is {kind.decode('latin-1')!r} of {length} bytes, not IHDR"
    width, height = struct.unpack(">II", data[16:24])
    if (width, height) != (AVATAR_SIZE, AVATAR_SIZE):
        return f"is {width} x {height} px, not {AVATAR_SIZE} x {AVATAR_SIZE}"
    (crc,) = struct.unpack(">I", data[29:33])
    if crc != zlib.crc32(data[12:29]) & 0xFFFFFFFF:
        return "the IHDR checksum is wrong (the file is damaged)"
    if not data.endswith(PNG_IEND):
        return "does not end with an IEND chunk (the file is cut short)"
    return None


def alpha_problem(data):
    """Why the PNG has no transparent corners, or None."""
    colour = data[25]
    if colour not in (4, 6):
        return f"has colour type {colour}, so no alpha channel and square corners"
    return None


class Report:
    """What the check found: failures, warnings and notes."""

    def __init__(self):
        self.failures = []
        self.warnings = []
        self.notes = []
        self.status = {}

    def fail(self, who, text):
        self.failures.append(f"{who}: {text}" if who else text)

    def warn(self, who, text):
        self.warnings.append(f"{who}: {text}" if who else text)

    def note(self, text):
        self.notes.append(text)


def name_of(person):
    """`ORIGINAL[3] HywelHarris` in a message."""
    return f"{person.group}[{person.index}] {person.login or '(no login)'}"


def validate(people, declared, assets_dir, thanks_dir, report):
    """Check the roster against the policy and the avatar files."""
    for group in GROUPS:
        members = [p for p in people if p.group == group]
        want = EXPECTED[group]
        if declared[group] != len(members):
            report.fail(
                group,
                f"declares [Person; {declared[group]}] but has {len(members)} entries",
            )
        if len(members) != want:
            report.fail(
                group,
                f"has {len(members)} people, the roster is {want}"
                f" (update EXPECTED in scripts/ci/check_thanks.py and"
                " docs/fangcun/e46-thanks-roster.md if that is intended)",
            )

    seen_login = {}
    seen_avatar = {}
    for person in people:
        who = name_of(person)
        login = person.login
        if not login:
            report.fail(who, "has no `login`")
        else:
            if not (1 <= len(login) <= LOGIN_MAX and LOGIN_RE.match(login)):
                report.fail(who, f"{login!r} is not a GitHub login")
            else:
                key = login.lower()
                if key in seen_login:
                    report.fail(
                        who,
                        f"the login {login} is already in the roster at line"
                        f" {seen_login[key].line}",
                    )
                else:
                    seen_login[key] = person
        if not person.avatar:
            report.fail(who, "has no `avatar: include_bytes!(...)`")
            continue
        if "\\" in person.avatar:
            report.fail(who, f"write the avatar path with forward slashes: {person.avatar}")
            continue
        target = os.path.normpath(
            person.avatar
            if os.path.isabs(person.avatar)
            else os.path.join(thanks_dir, person.avatar)
        )
        if os.path.normcase(os.path.dirname(target)) != os.path.normcase(assets_dir):
            report.fail(
                who,
                f"avatar {person.avatar} is not a file of {os.path.relpath(assets_dir)}",
            )
            continue
        name = os.path.basename(target)
        if os.path.normcase(target) in seen_avatar:
            report.fail(
                who,
                f"the avatar {name} is already used by"
                f" {name_of(seen_avatar[os.path.normcase(target)])}",
            )
        else:
            seen_avatar[os.path.normcase(target)] = person
        if not os.path.isfile(target):
            report.fail(who, f"the avatar file is missing: {os.path.relpath(target)}")
            report.status[person] = "missing"
            continue
        data = read_png(target)
        problem = png_problem(data)
        if problem:
            report.fail(who, f"{os.path.relpath(target)} {problem}")
            report.status[person] = "not a 64 x 64 PNG"
        else:
            report.status[person] = f"{AVATAR_SIZE} x {AVATAR_SIZE} PNG"
            no_alpha = alpha_problem(data)
            if person.login and no_alpha:
                report.warn(who, f"{name} {no_alpha}")
        expect = f"{PREFIX[person.group]}-{person.index:02d}-{(login or '').lower()}.png"
        if login and name.lower() != expect:
            report.warn(who, f"the avatar file {name} does not follow the name {expect}")

    for name in sorted(os.listdir(assets_dir)):
        path = os.path.join(assets_dir, name)
        if os.path.isfile(path) and os.path.normcase(path) not in seen_avatar:
            report.warn(None, f"{os.path.relpath(path)} is not used by any person")


# ---------------------------------------------------------------- GitHub

def fetch_contributors(repo, token, timeout=TIMEOUT):
    """([(login, contributions)]) of a repository, from the GitHub API."""
    url = f"https://api.github.com/repos/{repo}/contributors?per_page=100&anon=0"
    request = urlrequest.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "User-Agent": "fangcun-thanks-check",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    with urlrequest.urlopen(request, timeout=timeout) as answer:
        data = json.load(answer)
    if not isinstance(data, list):
        raise ValueError("the answer of the API is not a list")
    return [
        (entry.get("login") or "", int(entry.get("contributions") or 0))
        for entry in data
        if isinstance(entry, dict)
    ]


def compare_contributors(contributors, people, repo, report):
    """Note who the roster misses and who has no commit, for --github."""
    known = {p.login.lower(): p.login for p in people if p.login}
    team = {p.login.lower(): p.login for p in people if p.login and p.group == "TEAM"}
    listed = {}
    for login, contributions in contributors:
        if login and login.lower() not in listed:
            listed[login.lower()] = (login, contributions)
    report.note(f"GitHub contributors of {repo}: {len(listed)} login(s) listed")
    extra = [listed[key] for key in sorted(listed) if key not in known]
    if extra:
        report.note(
            "not in ORIGINAL or TEAM: "
            + ", ".join(f"{login} ({n} commit{'' if n == 1 else 's'})" for login, n in extra)
        )
        report.note("  add them to TEAM with their 64 x 64 avatar, then run this check again")
    silent = [team[key] for key in sorted(team) if key not in listed]
    if silent:
        report.note("in TEAM, no commit credited to the login: " + ", ".join(silent))
        report.note(
            "  GitHub lists the commits of the default branch only: a pull request"
            " merged by another account is credited to that account"
        )


def github_notes(people, repo, token, fetch, report):
    if not token:
        report.note(
            "GITHUB_TOKEN (or GH_TOKEN) is not set: the comparison with the GitHub"
            " contributors is skipped, nothing was requested"
        )
        return
    try:
        contributors = fetch(repo, token)
    except urlerror.HTTPError as e:
        report.note(
            f"the GitHub API answered {e.code} for {repo} ({e.reason}): the comparison"
            " with the contributors is skipped"
        )
        return
    except urlerror.URLError as e:
        report.note(
            f"the GitHub API could not be reached ({e.reason}): the comparison with the"
            " contributors is skipped"
        )
        return
    except (OSError, ValueError) as e:
        report.note(
            f"the answer of the GitHub API could not be read ({type(e).__name__}): the"
            " comparison with the contributors is skipped"
        )
        return
    compare_contributors(contributors, people, repo, report)


# ---------------------------------------------------------------- the check

def shown(path):
    """`path` relative to the working folder, for a message."""
    try:
        return os.path.relpath(path)
    except ValueError:
        return path


def check(thanks_rs, assets_dir, github=False, repo=REPO, token=None, fetch=None,
          out=sys.stdout, quiet=False):
    """Check the roster; the exit code (0 when nothing failed)."""
    def say(text=""):
        if not quiet:
            print(text, file=out)

    report = Report()
    assets_dir = os.path.abspath(assets_dir)
    try:
        people, declared = parse_roster(read(thanks_rs))
    except RosterError as e:
        say(f"FAIL: {shown(thanks_rs)}: {e}")
        return 1
    validate(people, declared, assets_dir, os.path.dirname(os.path.abspath(thanks_rs)), report)
    if github:
        github_notes(people, repo, token, fetch or fetch_contributors, report)

    say(f"Special thanks: {shown(thanks_rs)}")
    say(f"Avatars: {shown(assets_dir)}")
    for group, title in (
        ("ORIGINAL", "contributors of the original TraceDraw project"),
        ("TEAM", "people developing and helping Fangcun Draw"),
    ):
        say()
        say(f"{group}: {len([p for p in people if p.group == group])} people, {title}")
        for person in people:
            if person.group == group:
                say(
                    f"  {person.index:>2}. @{person.login or '?':<24}"
                    f" {report.status.get(person, '-')}"
                )
    for label, items in (("FAIL", report.failures), ("WARN", report.warnings)):
        if items:
            say()
            for text in items:
                say(f"{label}: {text}")
    if report.notes:
        say()
        for text in report.notes:
            say(f"  {text}")
    say()
    if report.failures:
        say(
            f"FAIL: {len(report.failures)} problem(s) in the Special thanks roster."
            " Every entry needs a GitHub login and a 64 x 64 PNG avatar inside the"
            " avatars folder: see the lines above."
        )
        return 1
    warn = f"; {len(report.warnings)} warning(s) above" if report.warnings else ""
    say(
        f"OK: {len(people)} people ({', '.join(f'{g} {EXPECTED[g]}' for g in GROUPS)}),"
        f" each with a {AVATAR_SIZE} x {AVATAR_SIZE} PNG avatar, no duplicate login{warn}."
    )
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(
        description=__doc__.split("\n")[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument(
        "--thanks-rs",
        default=THANKS_RS,
        help=f"the source file of the roster (default: {shown(THANKS_RS)})",
    )
    ap.add_argument(
        "--assets-dir",
        help="the folder of the avatars (default: ../../assets/thanks of the source file)",
    )
    ap.add_argument(
        "--github",
        action="store_true",
        help="also compare the roster with the GitHub contributors (needs GITHUB_TOKEN)",
    )
    ap.add_argument("--repo", default=REPO, help=f"owner/name for --github (default: {REPO})")
    ap.add_argument("--quiet", action="store_true", help="print nothing, only the exit code")
    a = ap.parse_args(argv)
    thanks_rs = a.thanks_rs
    assets_dir = a.assets_dir or os.path.normpath(
        os.path.join(os.path.dirname(os.path.abspath(thanks_rs)), "..", "..", "assets", "thanks")
    )
    assets_dir = os.path.abspath(assets_dir)
    for path, what in ((thanks_rs, "source file"), (assets_dir, "avatars folder")):
        if not os.path.exists(path):
            print(f"error: no such {what}: {shown(path)}", file=sys.stderr)
            return 2
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    try:
        return check(
            thanks_rs,
            assets_dir,
            a.github,
            a.repo,
            token,
            out=sys.stdout,
            quiet=a.quiet,
        )
    except OSError as e:
        where = shown(getattr(e, "filename", "") or "")
        print(f"error: {e.strerror or e}: {where}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
