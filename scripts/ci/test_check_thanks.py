"""Self-test of check_thanks.py on a temporary roster folder.

Usage: python3 scripts/ci/test_check_thanks.py

No network: the GitHub contributors answer is faked, and a test fails if
anything is requested without a token.
"""

import contextlib
import io
import os
import struct
import sys
import tempfile
import unittest
import zlib
from unittest import mock
from urllib import error as urlerror

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_thanks as ct

ORIGINAL = [
    ("archit995sipah-ai", "up-01-archit995sipah-ai.png"),
    ("ratmanz0000", "up-02-ratmanz0000.png"),
    ("muhammadawais052400", "up-03-muhammadawais052400.png"),
    ("HywelHarris", "up-04-hywelharris.png"),
    ("2CLC", "up-05-2clc.png"),
    ("miraimelodyrecords", "up-06-miraimelodyrecords.png"),
    ("tommywestbrook49", "up-07-tommywestbrook49.png"),
    ("johnreactor", "up-08-johnreactor.png"),
    ("CorelnaVeia", "up-09-corelnaveia.png"),
    ("corelsnake", "up-10-corelsnake.png"),
]

TEAM = [
    ("mxl2498", "team-01-mxl2498.png"),
    ("liaoyouyue", "team-02-liaoyouyue.png"),
    ("Yangguo688", "team-03-yangguo688.png"),
    ("huazi8023007-ui", "team-04-huazi8023007-ui.png"),
    ("arjunbattula17", "team-05-arjunbattula17.png"),
]


def png(width=64, height=64, colour=(0x20, 0x40, 0x80, 0xFF)):
    """A valid PNG of the given size, RGBA."""
    raw = b"".join(b"\x00" + bytes(colour) * width for _ in range(height))

    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


def roster_source(original, team, declared=None):
    """A thanks.rs-like source holding the two arrays."""
    declared = declared or {}

    def block(name, people):
        rows = "\n".join(
            "    Person {\n"
            f'        login: "{login}",\n'
            f'        avatar: include_bytes!("../../assets/thanks/{name_}"),\n'
            "    },"
            for login, name_ in people
        )
        return f"pub const {name}: [Person; {declared.get(name, len(people))}] = [\n{rows}\n];\n"

    return (
        "//! A test roster.\n"
        "pub struct Person {\n    pub login: &'static str,\n"
        "    pub avatar: &'static [u8],\n}\n\n"
        + block("ORIGINAL", original)
        + "\n"
        + block("TEAM", team)
        + "\n// https://github.com/tracedraw/tracedraw is only a comment.\n"
    )


class Folder:
    """A temporary checkout: src/ui/thanks.rs and assets/thanks/*.png."""

    def __init__(self, root):
        self.root = root
        self.src = os.path.join(root, "src", "ui", "thanks.rs")
        self.assets = os.path.join(root, "assets", "thanks")
        os.makedirs(os.path.dirname(self.src), exist_ok=True)
        os.makedirs(self.assets, exist_ok=True)
        self.write_source(roster_source(ORIGINAL, TEAM))
        for _, name in ORIGINAL + TEAM:
            self.write_avatar(name, png())

    def write_source(self, text):
        with open(self.src, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)

    def write_avatar(self, name, data):
        with open(os.path.join(self.assets, name), "wb") as f:
            f.write(data)

    def remove_avatar(self, name):
        os.remove(os.path.join(self.assets, name))


class Check(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.folder = Folder(self.tmp.name)
        self.addCleanup(self.restore_env)

    def restore_env(self):
        for key in ("GITHUB_TOKEN", "GH_TOKEN"):
            os.environ.pop(key, None)

    def run_check(self, *args, token=None, assets=True):
        """(exit code, printed text, printed errors) of main()."""
        argv = ["--thanks-rs", self.folder.src]
        if assets:
            argv += ["--assets-dir", self.folder.assets]
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=False):
            for key in ("GITHUB_TOKEN", "GH_TOKEN"):
                os.environ.pop(key, None)
            if token:
                os.environ["GITHUB_TOKEN"] = token
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = ct.main(argv + list(args))
        return code, out.getvalue(), err.getvalue()

    # ------------------------------------------------------------ the pass

    def test_a_complete_roster_passes(self):
        code, out, err = self.run_check()
        self.assertEqual((code, err), (0, ""), out)
        self.assertIn("ORIGINAL: 10 people", out)
        self.assertIn("TEAM: 5 people", out)
        self.assertIn("@archit995sipah-ai        64 x 64 PNG", out)
        self.assertIn("OK: 15 people (ORIGINAL 10, TEAM 5)", out)

    def test_the_assets_folder_defaults_to_the_source_place(self):
        code, out, err = self.run_check(assets=False)
        self.assertEqual(code, 0, err)
        self.assertIn("64 x 64 PNG", out)

    # ------------------------------------------------------------ the roster

    def test_a_missing_avatar_file_fails(self):
        self.folder.remove_avatar("up-05-2clc.png")
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("FAIL: ORIGINAL[5] 2CLC: the avatar file is missing", out)
        self.assertIn("missing", out.lower())

    def test_an_avatar_of_another_size_fails(self):
        self.folder.write_avatar("team-02-liaoyouyue.png", png(48, 48))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("is 48 x 48 px, not 64 x 64", out)
        self.assertIn("TEAM[2] liaoyouyue", out)

    def test_an_avatar_that_is_not_a_png_fails(self):
        self.folder.write_avatar("up-01-archit995sipah-ai.png", b"<html>404</html>")
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("not a PNG (the signature is missing)", out)

    def test_a_damaged_or_cut_short_png_fails(self):
        good = png()
        self.folder.write_avatar("up-02-ratmanz0000.png", good[:-12])
        self.folder.write_avatar("up-03-muhammadawais052400.png", good[:29] + b"\x00\x00\x00\x00" + good[33:])
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("does not end with an IEND chunk", out)
        self.assertIn("the IHDR checksum is wrong", out)

    def test_a_duplicate_login_fails(self):
        team = TEAM[:-1] + [("mxl2498", "team-05-arjunbattula17.png")]
        self.folder.write_source(roster_source(ORIGINAL, team))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("TEAM[5] mxl2498: the login mxl2498 is already in the roster at line", out)

    def test_logins_are_compared_without_case(self):
        team = TEAM[:-1] + [("MXL2498", "team-05-arjunbattula17.png")]
        self.folder.write_source(roster_source(ORIGINAL, team))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("is already in the roster", out)

    def test_a_login_that_github_would_refuse_fails(self):
        for login in ("-bad", "bad-", "two--hyphens", "with space", "dot.ted", "a" * 40):
            team = TEAM[:-1] + [(login, "team-05-arjunbattula17.png")]
            self.folder.write_source(roster_source(ORIGINAL, team))
            code, out, _ = self.run_check()
            self.assertEqual(code, 1, f"{login}\n{out}")
            self.assertIn("is not a GitHub login", out, login)

    def test_two_people_with_one_avatar_fail(self):
        team = TEAM[:-1] + [("arjunbattula17", "team-01-mxl2498.png")]
        self.folder.write_source(roster_source(ORIGINAL, team))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("the avatar team-01-mxl2498.png is already used by TEAM[1] mxl2498", out)

    def test_a_person_without_avatar_or_login_fails(self):
        src = roster_source(ORIGINAL, TEAM).replace(
            '        avatar: include_bytes!("../../assets/thanks/team-05-arjunbattula17.png"),\n',
            "",
        )
        self.folder.write_source(src)
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("has no `avatar: include_bytes!(...)`", out)
        src = roster_source(ORIGINAL, TEAM).replace('login: "mxl2498",', "")
        self.folder.write_source(src)
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("has no `login`", out)

    def test_a_count_the_policy_does_not_allow_fails(self):
        # A sixth person, with the array length saying six.
        team = TEAM + [("newcomer", "team-06-newcomer.png")]
        self.folder.write_avatar("team-06-newcomer.png", png())
        self.folder.write_source(roster_source(ORIGINAL, team))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("TEAM: has 6 people, the roster is 5", out)

    def test_a_declared_length_that_does_not_match_fails(self):
        self.folder.write_source(roster_source(ORIGINAL, TEAM[:-1], {"TEAM": 5}))
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("TEAM: declares [Person; 5] but has 4 entries", out)

    def test_a_roster_that_is_not_there_fails(self):
        self.folder.write_source('pub fn profile_url(name: &str) -> String { String::new() }\n')
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("no `pub const ORIGINAL: [Person; N]`", out)

    def test_a_commented_out_person_is_not_counted(self):
        src = roster_source(ORIGINAL, TEAM).replace(
            "    Person {\n",
            "    // Person { login: \"ghost\", avatar: include_bytes!(\"x.png\") },\n    Person {\n",
            1,
        )
        self.folder.write_source(src)
        code, out, _ = self.run_check()
        self.assertEqual(code, 0, out)

    # ------------------------------------------------------------ the avatars

    def test_an_avatar_outside_the_folder_fails(self):
        src = roster_source(ORIGINAL, TEAM).replace(
            '"../../assets/thanks/up-01-archit995sipah-ai.png"', '"../../other/up-01.png"'
        )
        self.folder.write_source(src)
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("is not a file of", out)

    def test_a_subfolder_avatar_fails(self):
        os.makedirs(os.path.join(self.folder.assets, "old"), exist_ok=True)
        with open(os.path.join(self.folder.assets, "old", "up-01.png"), "wb") as f:
            f.write(png())
        src = roster_source(ORIGINAL, TEAM).replace(
            '"../../assets/thanks/up-01-archit995sipah-ai.png"',
            '"../../assets/thanks/old/up-01.png"',
        )
        self.folder.write_source(src)
        code, out, _ = self.run_check()
        self.assertEqual(code, 1, out)
        self.assertIn("is not a file of", out)

    def test_a_file_name_off_the_convention_warns(self):
        os.rename(
            os.path.join(self.folder.assets, "up-04-hywelharris.png"),
            os.path.join(self.folder.assets, "up-04-someone-else.png"),
        )
        self.folder.write_source(
            roster_source(
                [o if o[0] != "HywelHarris" else ("HywelHarris", "up-04-someone-else.png") for o in ORIGINAL],
                TEAM,
            )
        )
        code, out, _ = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("WARN: ORIGINAL[4] HywelHarris: the avatar file up-04-someone-else.png", out)
        self.assertIn("does not follow the name up-04-hywelharris.png", out)

    def test_a_file_no_entry_uses_warns(self):
        self.folder.write_avatar("up-11-left-over.png", png())
        code, out, _ = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("WARN:", out)
        self.assertIn("up-11-left-over.png is not used by any person", out)

    def test_an_avatar_without_transparency_warns(self):
        # The same PNG written as truecolour (colour type 2) without alpha.
        raw = b"".join(b"\x00" + b"\x20\x40\x80" * 64 for _ in range(64))

        def chunk(kind, data):
            return (
                struct.pack(">I", len(data))
                + kind
                + data
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
            )

        flat = (
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw))
            + chunk(b"IEND", b"")
        )
        self.folder.write_avatar("team-03-yangguo688.png", flat)
        code, out, _ = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("has colour type 2, so no alpha channel", out)

    # ------------------------------------------------------------ the paths

    def test_a_missing_source_or_folder_cannot_run(self):
        out, errs = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(errs):
            code = ct.main(["--thanks-rs", os.path.join(self.folder.root, "nope.rs")])
        self.assertEqual(code, 2)
        self.assertIn("no such source file", errs.getvalue())
        errs = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(errs):
            code = ct.main(
                ["--thanks-rs", self.folder.src, "--assets-dir", os.path.join(self.folder.root, "nope")]
            )
        self.assertEqual(code, 2)
        self.assertIn("no such avatars folder", errs.getvalue())

    def test_quiet_prints_nothing_and_keeps_the_code(self):
        self.folder.remove_avatar("up-05-2clc.png")
        code, out, _ = self.run_check("--quiet")
        self.assertEqual((code, out), (1, ""))


class GitHub(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.folder = Folder(self.tmp.name)
        self.requests = []
        self.answer = []

    def fetch(self, repo, token, timeout=0):
        self.requests.append((repo, token))
        return self.answer

    def run_github(self, token=None, answer=None, fetch=None):
        if answer is not None:
            self.answer = answer
        argv = [
            "--thanks-rs",
            self.folder.src,
            "--assets-dir",
            self.folder.assets,
            "--github",
        ]
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=False):
            for key in ("GITHUB_TOKEN", "GH_TOKEN"):
                os.environ.pop(key, None)
            if token is not None:
                os.environ["GITHUB_TOKEN"] = token
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                with mock.patch.object(ct, "fetch_contributors", fetch or self.fetch):
                    code = ct.main(argv)
        return code, out.getvalue() + err.getvalue()

    def test_without_a_token_nothing_is_requested(self):
        code, out = self.run_github(token=None)
        self.assertEqual(code, 0, out)
        self.assertEqual(self.requests, [])
        self.assertIn("GITHUB_TOKEN (or GH_TOKEN) is not set", out)
        self.assertIn("nothing was requested", out)

    def test_gh_token_is_read_as_well(self):
        self.answer = [("mxl2498", 3)]
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, {"GH_TOKEN": "t"}, clear=False):
            os.environ.pop("GITHUB_TOKEN", None)
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                with mock.patch.object(ct, "fetch_contributors", self.fetch):
                    code = ct.main(
                        ["--thanks-rs", self.folder.src, "--assets-dir", self.folder.assets, "--github"]
                    )
        self.assertEqual(code, 0, out.getvalue())
        self.assertEqual(self.requests, [(ct.REPO, "t")])

    def test_the_comparison_suggests_and_never_fails(self):
        self.answer = [("mxl2498", 12), ("newcomer", 3), ("Other-Person", 1)]
        code, out = self.run_github(token="secret-token-value")
        self.assertEqual(code, 0, out)
        self.assertIn("GitHub contributors of mxl2498/fangcun-draw: 3 login(s) listed", out)
        self.assertIn("not in ORIGINAL or TEAM: newcomer (3 commits), Other-Person (1 commit)", out)
        self.assertIn(
            "in TEAM, no commit credited to the login: arjunbattula17, huazi8023007-ui,"
            " liaoyouyue, Yangguo688",
            out,
        )
        self.assertNotIn("secret-token-value", out)
        self.assertEqual(self.requests, [(ct.REPO, "secret-token-value")])

    def test_an_upstream_contributor_is_not_suggested(self):
        self.answer = [(login, 1) for login, _ in ORIGINAL + TEAM]
        code, out = self.run_github(token="t")
        self.assertEqual(code, 0, out)
        self.assertNotIn("not in ORIGINAL or TEAM", out)
        self.assertNotIn("no commit credited", out)

    def test_a_refused_request_is_explained(self):
        def refuse(repo, token, timeout=0):
            raise urlerror.HTTPError("https://api.github.com/x", 403, "rate limit", {}, None)

        code, out = self.run_github(token="secret-token-value", fetch=refuse)
        self.assertEqual(code, 0, out)
        self.assertIn("the GitHub API answered 403", out)
        self.assertNotIn("secret-token-value", out)

    def test_an_unreachable_api_is_explained(self):
        def offline(repo, token, timeout=0):
            raise urlerror.URLError("getaddrinfo failed")

        code, out = self.run_github(token="secret-token-value", fetch=offline)
        self.assertEqual(code, 0, out)
        self.assertIn("could not be reached", out)
        self.assertNotIn("secret-token-value", out)

    def test_a_bad_answer_is_explained(self):
        def rubbish(repo, token, timeout=0):
            raise ValueError("not json")

        code, out = self.run_github(token="t", fetch=rubbish)
        self.assertEqual(code, 0, out)
        self.assertIn("could not be read", out)

    def test_the_request_carries_the_token_in_the_header_only(self):
        request = None

        class Answer(io.BytesIO):
            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

        def fake_urlopen(req, timeout=0):
            nonlocal request
            request = req
            return Answer(b'[{"login": "mxl2498", "contributions": 7}, {"login": "x", "contributions": 1}]')

        with mock.patch.object(ct.urlrequest, "urlopen", fake_urlopen):
            got = ct.fetch_contributors("mxl2498/fangcun-draw", "secret-token-value")
        self.assertEqual(got, [("mxl2498", 7), ("x", 1)])
        self.assertIn("/repos/mxl2498/fangcun-draw/contributors", request.full_url)
        self.assertEqual(request.get_header("Authorization"), "Bearer secret-token-value")
        self.assertNotIn("secret-token-value", request.full_url)


class Parsing(unittest.TestCase):
    def test_roster_parsing_reads_both_groups(self):
        people, declared = ct.parse_roster(roster_source(ORIGINAL, TEAM))
        self.assertEqual(declared, {"ORIGINAL": 10, "TEAM": 5})
        self.assertEqual(len(people), 15)
        self.assertEqual(people[0].group, "ORIGINAL")
        self.assertEqual(people[0].login, "archit995sipah-ai")
        self.assertEqual(people[0].avatar, "../../assets/thanks/up-01-archit995sipah-ai.png")
        self.assertEqual(people[-1].group, "TEAM")
        self.assertEqual(people[-1].login, "arjunbattula17")

    def test_comments_do_not_hide_or_add_entries(self):
        src = roster_source(ORIGINAL, TEAM).replace(
            "pub const TEAM",
            '// pub const TEAM: [Person; 9] = [];\nconst URL: &str = "https://github.com/x";\n'
            "/* Person { login: \"ghost\", avatar: include_bytes!(\"a.png\") }, */\n"
            "pub const TEAM",
        )
        people, declared = ct.parse_roster(src)
        self.assertEqual(len(people), 15)
        self.assertEqual(declared["TEAM"], 5)

    def test_line_numbers_point_at_the_entry(self):
        people, _ = ct.parse_roster(roster_source(ORIGINAL, TEAM))
        lines = [p.line for p in people]
        self.assertEqual(lines, sorted(lines))
        src = roster_source(ORIGINAL, TEAM).split("\n")
        # The entry's line is its `Person {` line, the login right below it.
        self.assertIn("Person {", src[people[0].line - 1])
        self.assertIn('login: "%s"' % people[0].login, src[people[0].line])

    def test_a_group_without_a_closing_bracket_is_an_error(self):
        with self.assertRaises(ct.RosterError):
            ct.parse_roster('pub const ORIGINAL: [Person; 10] = [\n    Person { login: "a"')

    def test_png_problems(self):
        self.assertIsNone(ct.png_problem(png()))
        self.assertIn("not a PNG", ct.png_problem(b""))
        self.assertIn("too short", ct.png_problem(b"\x89PNG\r\n\x1a\n"))
        self.assertIn("not IHDR", ct.png_problem(b"\x89PNG\r\n\x1a\n" + b"\x00\x00\x00\x0dIHDX" + b"0" * 40))
        self.assertIn("48 x 48", ct.png_problem(png(48, 48)))
        self.assertIn("checksum", ct.png_problem(png()[:29] + b"nope" + png()[33:]))
        self.assertIn("IEND", ct.png_problem(png()[:-4]))


class ShippedFiles(unittest.TestCase):
    """The roster of this repository passes."""

    def test_the_shipped_roster_passes(self):
        here = os.path.dirname(os.path.abspath(__file__))
        thanks_rs = os.path.join(here, "..", "..", "apps", "tracedraw", "src", "ui", "thanks.rs")
        if not os.path.isfile(thanks_rs):
            self.skipTest(f"no {thanks_rs}")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = ct.main(["--thanks-rs", thanks_rs])
        self.assertEqual(code, 0, out.getvalue())
        self.assertIn("OK: 15 people", out.getvalue())


if __name__ == "__main__":
    unittest.main()
