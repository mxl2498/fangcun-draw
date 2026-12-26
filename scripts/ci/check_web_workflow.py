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

The conditions of the jobs are read as expressions and worked out for
the events they must hold for, so a condition that no longer says what it
used to say is caught even when the words are still there.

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

# The events a rule is worked out for.
MAIN_PUSH = {"event_name": "push", "ref": "refs/heads/main", "labels": []}
TAG_PUSH = {"event_name": "push", "ref": "refs/tags/v0.3.1", "labels": []}
SCHEDULE = {"event_name": "schedule", "ref": "refs/heads/main", "labels": []}
DISPATCH = {"event_name": "workflow_dispatch", "ref": "refs/heads/main", "labels": []}
PR_PLAIN = {"event_name": "pull_request", "ref": "refs/pull/1/merge", "labels": []}
PR_FULL_CI = {"event_name": "pull_request", "ref": "refs/pull/1/merge", "labels": ["full-ci"]}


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


def schedule_crons(text):
    """The cron lines of the "schedule:" block of a workflow, if it has
    one."""
    lines = text.splitlines()
    crons = []
    inside = False
    for line in lines:
        if re.match(r"^  schedule:\s*$", line):
            inside = True
            continue
        if inside:
            if line and not line.startswith("    "):
                break
            match = re.search(r"cron:\s*[\"'](.+?)[\"']", line)
            if match:
                crons.append(match.group(1))
    return crons


def holds(condition, event):
    """Whether the condition of a job is true for the event.

    The condition is a GitHub expression. It is turned into Python and
    worked out with the event's values, so the answer says what the job
    would do, not what its words look like. None comes back when the
    condition cannot be read.
    """
    if not condition:
        return True
    expression = condition
    # The functions of GitHub come first, before the values they read.
    expression = re.sub(
        r"startsWith\(\s*github\.ref\s*,\s*'([^']*)'\s*\)",
        r"__startswith(__ref, '\1')",
        expression,
    )
    expression = re.sub(
        r"contains\(\s*github\.event\.pull_request\.labels\.\*\.name\s*,\s*'([^']*)'\s*\)",
        r"__contains(__labels, '\1')",
        expression,
    )
    # The values of the event.
    expression = expression.replace("github.event_name", "__event")
    expression = expression.replace("github.ref", "__ref")
    expression = expression.replace("inputs.release != ''", "__release")
    expression = expression.replace(
        "needs.pages-config.outputs.enabled == 'true'", "True"
    )
    # The operators of GitHub are those of JavaScript, not of Python.
    expression = expression.replace("||", " or ").replace("&&", " and ")
    expression = re.sub(r"!(?!=)", " not ", expression)
    # A function or a value this check does not know: the check then
    # cannot say what the job would do.
    if re.search(r"\b(contains|startsWith|endsWith|format)\s*\(", expression):
        return None
    if re.search(r"\bgithub\.", expression):
        return None
    values = {
        "__event": event["event_name"],
        "__ref": event["ref"],
        "__labels": event["labels"],
        "__release": False,
        "__contains": lambda hay, needle: needle in hay,
        "__startswith": lambda text, prefix: text.startswith(prefix),
    }
    try:
        return bool(eval(expression, {"__builtins__": {}}, values))
    except Exception:
        return None


def check_rules(build, web):
    """The rules as (name, ok, detail) triples."""
    rules = []

    # 1. The heavy jobs skip an ordinary push to main.
    for name in HEAVY_JOBS:
        block = job_block(build, name)
        condition = condition_of(block)
        result = holds(condition, MAIN_PUSH)
        if result is None:
            rules.append((f"the condition of the {name} job cannot be read",
                          False, condition))
            continue
        if result:
            rules.append((f"the {name} job runs on ordinary pushes to main",
                          False, condition))
            continue
        rules.append((f"the {name} job skips ordinary pushes to main", True,
                      condition))

    # 2. The heavy jobs still run for the release paths.
    for name in HEAVY_JOBS:
        condition = condition_of(job_block(build, name))
        if not condition:
            continue
        for label, event in (
            ("version tags", TAG_PUSH),
            ("the daily schedule", SCHEDULE),
            ("manual runs", DISPATCH),
            ("a full-ci pull request", PR_FULL_CI),
        ):
            result = holds(condition, event)
            if result is None:
                rules.append((f"the condition of the {name} job cannot be read",
                              False, condition))
                break
            if not result:
                rules.append((f"the {name} job does not run for {label}",
                              False, condition))
                break
        else:
            rules.append((f"the {name} job still runs for the release paths",
                          True, condition))

    # 3. The release job.
    release = job_block(build, "release")
    if not release:
        rules.append(("the release job is missing", False, "no release job"))
    else:
        release_condition = condition_of(release)
        if "nightly" not in release:
            rules.append(("the release job does not publish the nightly",
                          False, release_condition))
        else:
            rules.append(("the release job publishes the nightly", True,
                          release_condition))
        for label, event in (
            ("version tags", TAG_PUSH),
            ("the daily schedule", SCHEDULE),
        ):
            result = holds(release_condition, event)
            if result is None:
                rules.append(("the condition of the release job cannot be read",
                              False, release_condition))
                break
            if not result:
                rules.append((f"the release job does not run for {label}",
                              False, release_condition))
                break
        else:
            rules.append(("the release job still runs for the release paths",
                          True, release_condition))
        # A push to main must not publish a release any more.
        result = holds(release_condition, MAIN_PUSH)
        if result:
            rules.append(("the release job still runs on ordinary pushes to main",
                          False, release_condition))
        elif result is None:
            rules.append(("the condition of the release job cannot be read",
                          False, release_condition))
        else:
            rules.append(("the release job skips ordinary pushes to main", True,
                          release_condition))

    # 3. and 4. The web build and the Pages deployment run on a push to
    # main.
    web_condition = condition_of(job_block(build, "web"))
    result = holds(web_condition, MAIN_PUSH)
    if result:
        rules.append(("the web build runs on a push to main", True,
                      web_condition))
    elif result is None:
        rules.append(("the condition of the web job cannot be read", False,
                      web_condition))
    else:
        rules.append(("the web build does not run on a push to main", False,
                      web_condition))

    pages_config = job_block(build, "pages-config")
    pages_condition = condition_of(pages_config)
    result = holds(pages_condition, MAIN_PUSH)
    if result:
        rules.append(("the Pages site is deployed on a push to main", True,
                      pages_condition))
    elif result is None:
        rules.append(("the condition of pages-config cannot be read", False,
                      pages_condition))
    else:
        rules.append(("the Pages site is not deployed on a push to main",
                      False, pages_condition))

    # 5. Both workflows have a schedule of their own.
    build_crons = schedule_crons(build)
    if build_crons:
        rules.append(("the main workflow runs on a daily schedule", True,
                      ", ".join(build_crons)))
    else:
        rules.append(("the main workflow runs on no daily schedule", False,
                      "no schedule"))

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
