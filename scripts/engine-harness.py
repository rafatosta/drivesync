#!/usr/bin/env python3
"""Select native libtest suites; compile once before starting any child processes."""
import argparse
import json
import pathlib
import re
import subprocess
import sys
import time

PREFIX = "connection::harness::"
ISSUES = {
    "F1": "published_convergence_is_withdrawn_while_an_upload_is_in_flight",
    "F2": "emptied_directory_trash_should_converge",
    "F3": "published_convergence_is_withdrawn_during_an_unresolved_conflict",
    "F4": "a_concurrent_rename_and_addition_leaves_no_stale_pending_item",
    "F5": "a_lost_upload_start_should_recover_and_converge",
}


def listing(binary, *flags):
    output = subprocess.check_output([binary, PREFIX, "--list", *flags], text=True)
    return {line.removesuffix(": test") for line in output.splitlines() if line.endswith(": test")}


def inventory(binary):
    all_tests = listing(binary)
    ignored = listing(binary, "--ignored")
    known = {PREFIX + "scenarios::known_issues::" + name for name in ISSUES.values()}
    regular = {name for name in all_tests if name.endswith("_suite_regular")}
    extended = {name for name in all_tests if name.endswith("_suite_extended")}
    if ignored != known or all_tests != regular | extended | known or regular & extended:
        raise RuntimeError(f"Invalid classification: unclassified={all_tests - regular - extended - known}, ignored={ignored}")
    if not regular or not extended or not known <= all_tests:
        raise RuntimeError("Empty or incomplete suite")
    return {"regular": regular, "extended": extended, "complete": regular | extended, "known": known}


def shell_status(returncode):
    """Preserve native statuses and conventional shell status for signal termination."""
    return 128 - returncode if returncode < 0 else returncode


def outcome_for(returncode, valid, output, known):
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
    specific = ("assertion `left != right` failed: published" in output or
                "pending item for vanished path" in output)
    uncertain = any(marker in output.lower() for marker in (
        "timed out", "timeout", "deadline", "spawn failed", "collection failed",
    ))
    return "expected_failure" if specific and not uncertain else "inconclusive"


def main():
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
        selected = suites[args.mode]
        if args.selection:
            if args.selection not in ISSUES:
                parser.error("known selection must be F1, F2, F3, F4 or F5")
            selected = {name for name in selected if name.endswith("::" + ISSUES[args.selection])}
    if not selected:
        raise RuntimeError("Refusing a zero-test execution")
    # libtest schedules concurrency and supervises scenarios. This wrapper only selects names.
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
        if args.mode == "known":
            command.append("--ignored")
        started = time.monotonic()
        run = subprocess.run(command, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        seconds = time.monotonic() - started
        print(run.stdout, end="", flush=True)
        counts = re.findall(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored", run.stdout)
        valid = len(counts) == 1 and sum(map(int, counts[0][:2])) == len(names) and counts[0][2] == "0"
        outcome = outcome_for(run.returncode, valid, run.stdout, args.mode == "known")
        if run.returncode or not valid or args.mode == "known":
            exit_code = shell_status(run.returncode) or 1
        result = {"tests": names, "seconds": round(seconds, 3), "returncode": run.returncode, "outcome": outcome}
        if args.mode == "known":
            result["issue"] = next(issue for issue, name in ISSUES.items() if names[0].endswith("::" + name))
        results.append(result)
        print(json.dumps(result), flush=True)
        if args.output:
            args.output.with_suffix(f".{index}.log").write_text(run.stdout)
            args.output.write_text(json.dumps({"build_seconds": round(build_seconds, 3), "threads": args.threads, "results": results}, indent=2) + "\n")
    return exit_code


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"Harness suite infrastructure failure: {error}", file=sys.stderr)
        sys.exit(2)
