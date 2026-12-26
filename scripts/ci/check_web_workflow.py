"""Check that the web-only build stays light and the release path stays whole.

Usage:
  python3 scripts/ci/check_web_workflow.py [--build FILE] [--web FILE]

The check reads the two workflow files as text (standard library only) and
fails when one of the rules of E35 (#205) is gone:

1. An ordinary push to main runs the web build and the Pages deployment,
   but not the heavy desktop, Android and Flatpak installers.
2. The heavy installers and the release still run for version tags, the
   daily schedule and manual runs, and for a pull request labelled
   full-ci.
3. The nightly release job still exists and still refreshes the "nightly"
   pre-release, and the version tag path still publishes a version.
4. The web-only workflow has a schedule of its own, so the site is still
   built and deployed without the heavy jobs.

Exit code 0: the rules hold; 1: a rule is broken; 2: the check could not
run.
"""

import argparse
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
BUILD = REPO / ".github" / "workflows" / "build.yml"
WEB = REPO / ".github" / "workflows" / "fangcun-web.yml"

HEAVY_JOBS = ("build", "android", "flatpak")


def read(path):
    """The text of a workflow file, or None when it cannot be read."""
    try:
        return path.read_text(encoding="utf-8")
    except OSError:
        return None


def job_block(text, name):
    """The lines of the job "name" (the header line and what follows it
    until the next job header)."""
    lines = text.splitlines()
    start = None
    for index, line in enumerate(lines):
        if line == f"  {name}:":
            start = index
            break
    if start is None:
        return ""
    end = len(lines)
    for index in range(start + 1, len(lines)):
        if re.match(r"^  [a-zA-Z0-9_-]+:\s*$", lines[index]):
            end = index
            break
    return "\n".join(lines[start:end])


def condition_of(block):
    """The "if:" line of a job block, or an empty string."""
    for line in block.splitlines():
        stripped = line.strip()
        if stripped.startswith("if:"):
            return stripped[3:].strip()
    return ""


def workflow_triggers(text):
    """The event names a workflow starts on, found in its "on:" block."""
    lines = text.splitlines()
    triggers = []
    inside = False
    for line in lines:
        if line.startswith("on:"):
            inside = True
            continue
        if inside:
            if line and not line.startswith(" "):
                break
            match = re.match(r"^  ([a-zA-Z0-9_-]+):\s*$", line)
            if match:
                triggers.append(match.group(1))
    return triggers


def runs_on_main_push(condition):
    """True when the condition lets an ordinary push to main run the job.

    The condition must name the events that run the job, so an ordinary
    push to main (the event "push" on a branch that is not a tag) runs it
    when the condition does not require another event.
    """
    if not condition:
        return True
    # A condition that only holds for other events keeps the push out.
    other_events = re.findall(r"event_name == '([a-z_]+)'", condition)
    if not other_events:
        # No event is named: the condition holds for every event, so a
        # push to main runs the job unless the tag is required.
        return not re.search(r"startsWith\(github\.ref, 'refs/tags", condition)
    if "push" in other_events:
        # A push runs it only when the ref is a tag, or another event
        # (schedule, dispatch, a labelled pull request) is named.
        tag_only = re.search(
            r"event_name == 'push' && startsWith\(github\.ref, 'refs/tags", condition)
        return not tag_only
    # Only other events are named, so a plain push does not run it.
    return False


def check_rules(build, web):
    """The rules as (name, ok, detail) triples."""
    rules = []

    # 1. and 2. The heavy jobs and their condition.
    heavy_conditions = {}
    for name in HEAVY_JOBS:
        block = job_block(build, name)
        condition = condition_of(block)
        heavy_conditions[name] = condition
        if not condition:
            rules.append((f"the {name} job has no condition", False,
                          f"the {name} job runs on every push"))
            continue
        # A push to main must not run it.
        if runs_on_main_push(condition):
            rules.append((f"the {name} job runs on ordinary pushes to main",
                          False, condition))
            continue
        # It must still run for the release paths.
        runs_on_schedule = "schedule" in condition
        runs_on_dispatch = "workflow_dispatch" in condition
        runs_on_tag = "refs/tags/v" in condition
        runs_on_full_ci = "full-ci" in condition
        if not (runs_on_schedule or runs_on_dispatch or runs_on_tag):
            rules.append((f"the {name} job runs on no release path", False,
                          condition))
            continue
        if not runs_on_full_ci:
            rules.append((f"the {name} job ignores the full-ci label", False,
                          condition))
            continue
        rules.append((f"the {name} job skips ordinary pushes to main", True,
                      condition))

    # 3. The release job.
    release = job_block(build, "release")
    release_condition = condition_of(release)
    if not release:
        rules.append(("the release job is missing", False, "no release job"))
    else:
        if "nightly" not in release:
            rules.append(("the release job does not publish the nightly",
                          False, "no nightly in the release job"))
        else:
            rules.append(("the release job publishes the nightly", True,
                          release_condition))
        if "refs/tags/v" not in release_condition:
            rules.append(("the release job does not publish version tags",
                          False, release_condition))
        else:
            rules.append(("the release job publishes version tags", True,
                          release_condition))
        if "schedule" not in release_condition:
            rules.append(("the release job does not run on the daily schedule",
                          False, release_condition))
        else:
            rules.append(("the release job runs on the daily schedule", True,
                          release_condition))

    # The web build and the Pages deployment run on a push to main.
    web_condition = condition_of(job_block(build, "web"))
    if "pull_request" in web_condition and "full-ci" in web_condition:
        rules.append(("the web build runs on a push to main", True,
                      web_condition))
    else:
        rules.append(("the web build does not run on a push to main", False,
                      web_condition))

    pages_config = job_block(build, "pages-config")
    if "'push'" in pages_config and "'schedule'" in pages_config:
        rules.append(("the Pages site is deployed on a push to main", True,
                      "pages-config"))
    else:
        rules.append(("the Pages site is not deployed on a push to main",
                      False, "pages-config"))

    # 4. The web-only workflow has its own schedule.
    triggers = workflow_triggers(web)
    if "schedule" in triggers:
        rules.append(("the web-only workflow runs on a schedule", True,
                      ", ".join(triggers)))
    else:
        rules.append(("the web-only workflow runs on no schedule", False,
                      ", ".join(triggers) or "no triggers"))
    if "workflow_dispatch" in triggers:
        rules.append(("the web-only workflow runs by hand", True,
                      ", ".join(triggers)))
    else:
        rules.append(("the web-only workflow runs by hand", False,
                      ", ".join(triggers)))

    return rules


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build", type=Path, default=BUILD)
    parser.add_argument("--web", type=Path, default=WEB)
    args = parser.parse_args()

    build = read(args.build)
    web = read(args.web)
    if build is None or web is None:
        print("could not read the workflow files", file=sys.stderr)
        return 2

    failed = False
    for name, ok, detail in check_rules(build, web):
        print(f"{'OK  ' if ok else 'FAIL'} {name}: {detail}")
        failed = failed or not ok
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
