"""Self-test of check_web_workflow.py on small workflow files.

Usage: python3 scripts/ci/test_check_web_workflow.py

The tests are mutations of the expected workflows: each one breaks one
rule and the check has to say so.
"""

import os
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_web_workflow as cww

HEAVY = (
    "    # Skip ordinary pushes to main (E35, #205).\n"
    "    if: github.event_name == 'schedule' || github.event_name == 'workflow_dispatch'"
    " || (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v'))"
    " || (github.event_name == 'pull_request' && contains(github.event.pull_request.labels.*.name, 'full-ci'))\n"
)

LIGHT = (
    "    if: github.event_name != 'pull_request'"
    " || contains(github.event.pull_request.labels.*.name, 'full-ci')\n"
)

RELEASE = (
    "  release:\n"
    "    if: (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v'))"
    " || github.event_name == 'schedule'"
    " || (github.event_name == 'workflow_dispatch' && inputs.release != '')\n"
    "    needs: [build, web, android, flatpak]\n"
    "    steps:\n"
    "      - run: gh release create nightly\n"
)

PAGES = (
    "  pages-config:\n"
    "    if: github.ref == 'refs/heads/main' && (github.event_name == 'push'"
    " || github.event_name == 'schedule')\n"
    "  pages:\n"
    "    needs: pages-config\n"
    "    if: needs.pages-config.outputs.enabled == 'true'\n"
)


def build_text(heavy=HEAVY, flatpak=HEAVY, release=RELEASE, pages=PAGES,
               schedule='  schedule:\n    - cron: "17 2 * * *"\n'):
    return (
        "on:\n"
        "  push:\n"
        "    branches: [main]\n"
        + schedule +
        "jobs:\n"
        "  build:\n"
        "    needs: test\n" + heavy +
        "  flatpak:\n"
        "    needs: build\n" + flatpak +
        "  android:\n"
        "    needs: test\n" + heavy +
        "  web:\n"
        "    needs: test\n" + LIGHT +
        pages +
        release
    )


WEB_TEXT = (
    "on:\n"
    "  workflow_dispatch:\n"
    "  schedule:\n"
    "    - cron: \"23 2 * * *\"\n"
    "jobs:\n"
    "  web:\n"
    "    runs-on: ubuntu-latest\n"
)


def failures(rules):
    return [name for name, ok, _ in rules if not ok]


class WebWorkflowTest(unittest.TestCase):
    def rules(self, build=None, web=None):
        return cww.check_rules(build or build_text(), web or WEB_TEXT)

    def test_the_expected_workflows_pass(self):
        self.assertEqual(failures(self.rules()), [])

    def test_a_heavy_job_without_a_condition_fails(self):
        rules = self.rules(build=build_text(flatpak=""))
        self.assertIn("the flatpak job runs on ordinary pushes to main",
                      failures(rules))

    def test_a_heavy_job_that_runs_on_every_push_fails(self):
        rules = self.rules(build=build_text(
            heavy="    if: github.event_name != 'pull_request'\n"))
        self.assertIn("the build job runs on ordinary pushes to main",
                      failures(rules))

    def test_a_heavy_job_without_the_full_ci_label_fails(self):
        rules = self.rules(build=build_text(
            heavy=HEAVY.replace(
                " || (github.event_name == 'pull_request' && contains(github.event.pull_request.labels.*.name, 'full-ci'))",
                "")))
        self.assertIn("the build job does not run for a full-ci pull request",
                      failures(rules))

    def test_a_heavy_job_without_the_schedule_fails(self):
        rules = self.rules(build=build_text(
            heavy=HEAVY.replace("github.event_name == 'schedule' || ", "")))
        self.assertIn("the build job does not run for the daily schedule",
                      failures(rules))

    def test_a_heavy_job_without_the_tag_fails(self):
        rules = self.rules(build=build_text(
            heavy=HEAVY.replace(
                "(github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v'))",
                "(github.event_name == 'push' && github.ref == 'refs/heads/main')")))
        self.assertIn("the build job does not run for version tags",
                      failures(rules))

    def test_a_release_that_runs_on_every_push_fails(self):
        rules = self.rules(build=build_text(
            release="  release:\n    if: github.event_name == 'push'\n"
                    "    steps:\n      - run: gh release create nightly\n"))
        self.assertIn("the release job still runs on ordinary pushes to main",
                      failures(rules))

    def test_a_release_without_the_nightly_fails(self):
        rules = self.rules(build=build_text(
            release="  release:\n    if: github.event_name == 'schedule'\n"))
        self.assertIn("the release job does not publish the nightly",
                      failures(rules))

    def test_a_release_without_the_version_tag_fails(self):
        rules = self.rules(build=build_text(
            release="  release:\n    if: github.event_name == 'schedule'\n"
                    "    steps:\n      - run: gh release create nightly\n"))
        self.assertIn("the release job does not run for version tags",
                      failures(rules))

    def test_pages_without_the_push_fails(self):
        rules = self.rules(build=build_text(
            pages="  pages-config:\n    if: github.event_name == 'schedule'\n"
                  "  pages:\n    needs: pages-config\n"))
        self.assertIn("the Pages site is not deployed on a push to main",
                      failures(rules))

    def test_a_web_workflow_without_a_schedule_fails(self):
        rules = self.rules(web="on:\n  workflow_dispatch:\njobs:\n  web:\n"
                               "    runs-on: ubuntu-latest\n")
        self.assertIn("the web-only workflow runs on no schedule",
                      failures(rules))

    def test_the_main_workflow_without_a_schedule_fails(self):
        rules = self.rules(build=build_text(schedule=""))
        self.assertIn("the main workflow runs on no daily schedule",
                      failures(rules))

    def test_a_web_build_that_does_not_run_on_a_push_fails(self):
        rules = self.rules(build=build_text().replace(
            LIGHT,
            "    if: github.event_name == 'pull_request'\n"))
        self.assertIn("the web build does not run on a push to main",
                      failures(rules))

    def test_the_workflow_triggers_are_read(self):
        self.assertEqual(cww.workflow_triggers(WEB_TEXT),
                         ["workflow_dispatch", "schedule"])

    def test_the_schedule_crons_are_read(self):
        self.assertEqual(cww.schedule_crons(WEB_TEXT), ["23 2 * * *"])
        self.assertEqual(cww.schedule_crons(build_text()), ["17 2 * * *"])

    def test_a_job_block_stops_at_the_next_job(self):
        block = cww.job_block(build_text(), "web")
        self.assertIn("if: github.event_name != 'pull_request'", block)
        self.assertNotIn("pages-config", block)

    def test_the_check_fails_on_a_workflow_without_a_release(self):
        text = build_text().replace("  release:\n", "  other:\n")
        rules = self.rules(build=text)
        self.assertIn("the release job is missing", failures(rules))

    def test_a_condition_that_cannot_be_read_is_reported(self):
        rules = self.rules(build=build_text(
            heavy="    if: github.event_name == 'schedule' && format('{0}', github.ref)\n"))
        self.assertIn("the condition of the build job cannot be read",
                      failures(rules))

    def test_the_events_are_worked_out(self):
        condition = ("github.event_name == 'schedule'"
                     " || (github.event_name == 'push'"
                     " && startsWith(github.ref, 'refs/tags/v'))")
        self.assertTrue(cww.holds(condition, cww.SCHEDULE))
        self.assertTrue(cww.holds(condition, cww.TAG_PUSH))
        self.assertFalse(cww.holds(condition, cww.MAIN_PUSH))
        self.assertFalse(cww.holds(condition, cww.PR_PLAIN))


if __name__ == "__main__":
    unittest.main()
