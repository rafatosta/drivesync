#!/usr/bin/env python3
"""Select native libtest suites; compile once before starting any child processes."""
import argparse
import json
import math
import os
import signal
import tempfile
import datetime
import pathlib
import re
import subprocess
import sys
import time

PREFIX = "connection::harness::"
ISSUES = {
    "F4": "gated_parent_change_during_creation_retires_obsolete_work_suite_regular",
}
# Resolved selectors execute ordinary gated regressions without --ignored.
RESOLVED = {"F4"}


def listing(binary, *flags):
    output = subprocess.check_output([binary, PREFIX, "--list", *flags], text=True)
    return {line.removesuffix(": test") for line in output.splitlines() if line.endswith(": test")}


def inventory(binary):
    all_tests = listing(binary)
    ignored = listing(binary, "--ignored")
    known = {PREFIX + "scenarios::known_issues::" + name for issue, name in ISSUES.items() if issue not in RESOLVED}
    regressions = {PREFIX + "scenarios::known_issues::" + name for issue, name in ISSUES.items() if issue in RESOLVED}
    regular = {name for name in all_tests if name.endswith("_suite_regular")}
    extended = {name for name in all_tests if name.endswith("_suite_extended")}
    if ignored != known or all_tests != regular | extended | known or regular & extended or known & (regular | extended):
        raise RuntimeError(f"Invalid classification: unclassified={all_tests - regular - extended - known}, ignored={ignored}")
    if not regular or not extended or not known <= all_tests or not regressions <= regular:
        raise RuntimeError("Empty or incomplete suite")
    return {"regular": regular, "extended": extended, "complete": regular | extended, "known": known, "regressions": regressions}


def shell_status(returncode):
    """Preserve native statuses and conventional shell status for signal termination."""
    return 128 - returncode if returncode < 0 else returncode


def outcome_for(returncode, valid, output, known, issue=None):
    if not valid or returncode not in (0, 101):
        return "infrastructure_failure"
    if any(marker in output for marker in (
        "Harness infrastructure:", "child spawn failed", "test executable path",
        "test output reader completes",
    )):
        return "infrastructure_failure"
    if not known:
        return "passed" if returncode == 0 else "failed"
    if returncode == 0:
        return "unexpected_pass"
    # Only a specific violated oracle is positive evidence. Timeouts never match.
    pending = "pending item for vanished path" in output
    specific = pending and issue in (None, "F4")
    uncertain = any(marker in output.lower() for marker in (
        "timed out", "timeout", "deadline", "spawn failed", "collection failed",
    ))
    return "expected_failure" if specific and not uncertain else "inconclusive"


def execution_limit(count, threads):
    """Allow every native scheduling wave its full scenario and shutdown budget."""
    return math.ceil(count / threads) * 610 + 60


def active_group_members(group):
    members = []
    for path in pathlib.Path("/proc").glob("[0-9]*/stat"):
        try:
            record = path.read_text()
            fields = record[record.rfind(")") + 2:].split()
            if int(fields[2]) == group and fields[0] != "Z":
                members.append(int(path.parent.name))
        except (OSError, ValueError):
            continue
    return members


def supervise(command, seconds, log_path=None):
    """Stream output to disk and bound only this invocation's process group."""
    started = time.monotonic()
    forced = False
    with (open(log_path, "w+") if log_path else tempfile.TemporaryFile(mode="w+")) as log:
        child = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT,
                                 start_new_session=True)
        try:
            child.wait(timeout=max(0, started + seconds - time.monotonic()))
        except subprocess.TimeoutExpired:
            forced = True
        finally:
            residual = active_group_members(child.pid) if child.poll() is not None else []
            if forced:
                log.write("\nHarness supervision: external deadline expired; terminating invocation group\n")
            elif residual:
                log.write(f"\nHarness infrastructure: residual process group forcibly terminated: {residual}\n")
            elif sys.exc_info()[0] is not None:
                log.write("\nHarness supervision: interrupted; terminating invocation group\n")
            log.flush()
            # Also retire descendants left behind by a normally exited parent.
            try:
                os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                child.wait(timeout=2)
            except subprocess.TimeoutExpired:
                pass
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
        log.flush()
        log.seek(0)
        output = log.read()
    return child.returncode, output, forced, time.monotonic() - started


class RunInterrupted(Exception):
    """A termination signal received by the wrapper."""


def main():
    def interrupt(signum, _frame):
        raise RunInterrupted(signum)
    signal.signal(signal.SIGTERM, interrupt)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["list", "regular", "extended", "complete", "known", "scenario"])
    parser.add_argument("selection", nargs="?", help="F1–F5 for known; exact full name or unique substring for scenario")
    parser.add_argument("--threads", type=int, default=8)
    parser.add_argument("--measure-individual", action="store_true", help="Run selected tests separately for preliminary timing")
    parser.add_argument("--output", type=pathlib.Path, help="Write timing/result JSON and per-invocation native output")
    args = parser.parse_args()
    if args.threads < 1 or (args.selection and args.mode not in {"known", "scenario"}):
        parser.error("Invalid selection or thread count")
    root = pathlib.Path(__file__).resolve().parent.parent
    started = time.monotonic()
    build = subprocess.run(["cargo", "test", "-p", "drivesync-engine", "--lib", "--offline", "--no-run", "--message-format=json"], cwd=root, text=True, stdout=subprocess.PIPE)
    if build.returncode:
        return shell_status(build.returncode)
    binaries = [record["executable"] for line in build.stdout.splitlines() if (record := json.loads(line)).get("reason") == "compiler-artifact" and record.get("executable") and record["target"]["name"] == "drivesync_engine"]
    if len(binaries) != 1:
        raise RuntimeError(f"Expected one Engine test executable, got {binaries}")
    build_seconds = time.monotonic() - started
    binary = binaries[0]
    suites = inventory(binary)
    if args.mode == "list":
        for suite in ["regular", "extended", "known"]:
            print(f"{suite}: {len(suites[suite])}")
            print("\n".join(sorted(suites[suite])))
        return 0
    if args.mode == "scenario":
        if not args.selection:
            parser.error("scenario requires a selection")
        selected = {name for name in suites["complete"] if args.selection in name}
        if len(selected) != 1:
            parser.error(f"Selection must match exactly one non-ignored test, got {len(selected)}")
    else:
        selected = (suites["known"] | suites["regressions"]) if args.mode == "known" else suites[args.mode]
        if args.selection:
            if args.selection not in ISSUES:
                parser.error("known selection must be F1, F2, F3, F4 or F5")
            selected = {name for name in selected if name.endswith("::" + ISSUES[args.selection])}
    if not selected:
        raise RuntimeError("Refusing a zero-test execution")
    # Native libtest remains responsible for scheduling scenarios.
    if args.mode == "known":
        groups = [[name] for issue in ISSUES.values() for name in selected if name.endswith("::" + issue)]
    else:
        groups = [[name] for name in sorted(selected)] if args.measure_individual else [sorted(selected)]
    results = []
    exit_code = 0
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
    for index, names in enumerate(groups):
        command = [binary, *names, "--exact", f"--test-threads={args.threads}"]
        investigation = args.mode == "known" and names[0] in suites["known"]
        if investigation:
            command.append("--ignored")
        limit = execution_limit(len(names), args.threads)
        timestamp = datetime.datetime.now(datetime.timezone.utc).isoformat()
        returncode, output, forced, seconds = supervise(
            command, limit, args.output.with_suffix(f".{index}.log") if args.output else None)
        print(output, end="", flush=True)
        counts = re.findall(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored", output)
        valid = len(counts) == 1 and sum(map(int, counts[0][:2])) == len(names) and counts[0][2] == "0"
        issue = (next(issue for issue, name in ISSUES.items() if names[0].endswith("::" + name))
                 if args.mode == "known" else None)
        outcome = outcome_for(returncode, valid, output, investigation, issue)
        if forced:
            outcome = "external_timeout"
        if forced or returncode or not valid or outcome == "infrastructure_failure" or investigation:
            exit_code = 124 if forced else (shell_status(returncode) or (2 if outcome == "infrastructure_failure" else 1))
        result = {"tests": names, "seconds": round(seconds, 3), "returncode": returncode, "outcome": outcome, "external_timeout": forced, "limit_seconds": limit,
                  "forced_descendant_cleanup": "residual process group forcibly terminated" in output,
                  "started_utc": timestamp, "counts": list(map(int, counts[0])) if valid else None}
        if args.mode == "known":
            result["issue"] = issue
            result["resolved_regression"] = not investigation
        results.append(result)
        print(json.dumps(result), flush=True)
        if args.output:
            temporary = args.output.with_suffix(".tmp")
            temporary.write_text(json.dumps({"binary": binary, "build_seconds": round(build_seconds, 3), "threads": args.threads, "results": results}, indent=2) + "\n")
            temporary.replace(args.output)
    return exit_code


if __name__ == "__main__":
    try:
        sys.exit(main())
    except RunInterrupted as error:
        print("Harness suite terminated by signal; owned process group terminated; native logs preserved", file=sys.stderr)
        sys.exit(128 + error.args[0])
    except KeyboardInterrupt:
        print("Harness suite interrupted; owned process group terminated; native logs preserved", file=sys.stderr)
        sys.exit(130)
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"Harness suite infrastructure failure: {error}", file=sys.stderr)
        sys.exit(2)
