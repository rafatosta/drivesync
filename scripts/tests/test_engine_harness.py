"""Classification must fail closed when the compiled native inventory changes."""
import importlib.util
import pathlib
import tempfile
import sys
import os
import subprocess
import io
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "engine_harness", pathlib.Path(__file__).parents[1] / "engine-harness.py"
)
harness = importlib.util.module_from_spec(spec)
spec.loader.exec_module(harness)


class InventoryTests(unittest.TestCase):
    def setUp(self):
        issues = patch.object(harness, "ISSUES", {"F4": "unresolved_fixture"})
        resolved = patch.object(harness, "RESOLVED", set())
        issues.start()
        resolved.start()
        self.addCleanup(issues.stop)
        self.addCleanup(resolved.stop)
        self.known = {harness.PREFIX + "scenarios::known_issues::" + name for name in harness.ISSUES.values()}
        self.regular = harness.PREFIX + "fixture_suite_regular"
        self.extended = harness.PREFIX + "fixture_suite_extended"
        self.all = self.known | {self.regular, self.extended}

    def inventory(self, all_tests, ignored):
        with patch.object(harness, "listing", side_effect=[all_tests, ignored]):
            return harness.inventory("unused")

    def test_complete_union_is_disjoint_and_excludes_known(self):
        suites = self.inventory(self.all, self.known)
        self.assertEqual(suites["complete"], {self.regular, self.extended})
        self.assertFalse(suites["regular"] & suites["extended"])

    def test_new_unclassified_test_is_rejected(self):
        with self.assertRaises(RuntimeError):
            self.inventory(self.all | {harness.PREFIX + "new_test"}, self.known)

    def test_accidentally_ignored_regular_test_is_rejected(self):
        with self.assertRaises(RuntimeError):
            self.inventory(self.all, self.known | {self.regular})

    def test_missing_known_issue_is_rejected(self):
        with self.assertRaises(RuntimeError):
            self.inventory(self.all - {next(iter(self.known))}, self.known)

    def test_resolved_selector_must_be_a_nonignored_regular_regression(self):
        with patch.object(harness, "ISSUES", {"F4": "fixture_suite_regular"}), patch.object(harness, "RESOLVED", {"F4"}):
            regression = harness.PREFIX + "scenarios::known_issues::fixture_suite_regular"
            suites = self.inventory({self.regular, self.extended, regression}, set())
            self.assertEqual(suites["regressions"], {regression})
            self.assertFalse(suites["known"])
            with self.assertRaises(RuntimeError):
                self.inventory({self.regular, self.extended, regression}, {regression})

    def test_empty_native_listing_is_rejected(self):
        with self.assertRaises(RuntimeError):
            self.inventory(set(), set())


class OutcomeTests(unittest.TestCase):
    def test_native_failure_status_is_preserved(self):
        self.assertEqual(harness.shell_status(101), 101)

    def test_signal_termination_uses_shell_convention(self):
        self.assertEqual(harness.shell_status(-9), 137)
        self.assertEqual(harness.outcome_for(-9, False, "", True), "infrastructure_failure")

    def test_retired_published_oracle_is_not_a_known_issue(self):
        self.assertEqual(harness.outcome_for(101, True,
            "assertion `left != right` failed: published Confirmed", True), "inconclusive")

    def test_specific_f4_finding_is_expected_failure(self):
        self.assertEqual(harness.outcome_for(101, True,
            "pending item for vanished path A is still published", True), "expected_failure")

    def test_timeout_does_not_prove_a_known_defect(self):
        self.assertEqual(harness.outcome_for(101, True,
            "pending item for vanished path A; deadline expired", True), "inconclusive")

    def test_oracle_from_another_issue_is_inconclusive(self):
        for issue in ("F2", "F4", "F5"):
            self.assertEqual(harness.outcome_for(101, True,
                "assertion `left != right` failed: published Confirmed", True, issue), "inconclusive")

    def test_generic_assertion_is_inconclusive(self):
        self.assertEqual(harness.outcome_for(101, True, "assertion failed", True), "inconclusive")

    def test_success_is_unexpected_for_known_issue(self):
        self.assertEqual(harness.outcome_for(0, True, "", True), "unexpected_pass")

    def test_invalid_completion_is_infrastructure_failure(self):
        self.assertEqual(harness.outcome_for(0, False, "running 0 tests", True), "infrastructure_failure")

    def test_spawn_failure_is_infrastructure_failure(self):
        self.assertEqual(harness.outcome_for(101, True, "child spawn failed", True), "infrastructure_failure")

    def test_regular_failure_remains_a_failure(self):
        self.assertEqual(harness.outcome_for(101, True, "assertion failed", False), "failed")


class SupervisionTests(unittest.TestCase):
    def test_external_timeout_is_explicit_in_json_and_shell_status(self):
        with tempfile.TemporaryDirectory() as directory:
            target = pathlib.Path(directory) / "result.json"
            build = SimpleNamespace(returncode=0, stdout=harness.json.dumps({
                "reason": "compiler-artifact", "executable": "/unused",
                "target": {"name": "drivesync_engine"}}))
            with patch.object(sys, "argv", ["engine-harness", "regular", "--output", str(target)]), \
                 patch.object(harness.subprocess, "run", return_value=build), \
                 patch.object(harness, "inventory", return_value={"regular": {"fixture"}}), \
                 patch.object(harness, "supervise", return_value=(-9, "partial output", True, 1.0)), \
                 patch.object(sys, "stdout", io.StringIO()):
                self.assertEqual(harness.main(), 124)
            result = harness.json.loads(target.read_text())["results"][0]
            self.assertEqual(result["outcome"], "external_timeout")
            self.assertTrue(result["external_timeout"])
            self.assertIsNone(result["counts"])

    def test_resolved_selection_runs_without_ignore_and_preserves_success(self):
        name = harness.PREFIX + "scenarios::known_issues::" + harness.ISSUES["F4"]
        build = SimpleNamespace(returncode=0, stdout=harness.json.dumps({
            "reason": "compiler-artifact", "executable": "/unused",
            "target": {"name": "drivesync_engine"}}))
        with patch.object(sys, "argv", ["engine-harness", "known", "F4"]), \
             patch.object(harness.subprocess, "run", return_value=build), \
             patch.object(harness, "inventory", return_value={"known": set(), "regressions": {name}}), \
             patch.object(harness, "supervise", return_value=(0, "test result: ok. 1 passed; 0 failed; 0 ignored", False, 1.0)) as run, \
             patch.object(sys, "stdout", io.StringIO()):
            self.assertEqual(harness.main(), 0)
            self.assertNotIn("--ignored", run.call_args.args[0])

    def test_budget_respects_native_waves(self):
        self.assertEqual(harness.execution_limit(96, 8), 7380)
        self.assertEqual(harness.execution_limit(1, 8), 670)

    def test_native_status_and_incremental_log(self):
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory) / "native.log"
            status, output, forced, _ = harness.supervise(
                [sys.executable, "-c", "print('evidence', flush=True); raise SystemExit(101)"], 5, log)
            self.assertEqual(status, 101)
            self.assertEqual(log.read_text(), output)
            self.assertIn("evidence", output)
            self.assertFalse(forced)

    def test_successful_parent_cannot_hide_live_descendants(self):
        status, output, forced, _ = harness.supervise(
            [sys.executable, "-c", "import subprocess; subprocess.Popen(['sleep','30'])"], 5)
        self.assertEqual(status, 0)
        self.assertFalse(forced)
        self.assertIn("residual process group forcibly terminated", output)
        self.assertEqual(harness.outcome_for(status, True, output, False), "infrastructure_failure")

    def test_unrelated_process_survives_timeout(self):
        unrelated = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        try:
            _, _, forced, _ = harness.supervise(
                [sys.executable, "-c", "import time; time.sleep(30)"], 0.1)
            self.assertTrue(forced)
            self.assertIsNone(unrelated.poll())
        finally:
            unrelated.terminate()
            unrelated.wait()

    def test_term_resistant_child_is_killed(self):
        status, output, forced, elapsed = harness.supervise(
            [sys.executable, "-c", "import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); print('ready',flush=True); time.sleep(30)"], 0.3)
        self.assertTrue(forced)
        self.assertEqual(status, -9)
        self.assertIn("ready", output)
        self.assertLess(elapsed, 5)

    def test_timeout_preserves_output_and_kills_descendant(self):
        with tempfile.TemporaryDirectory() as directory:
            pidfile = pathlib.Path(directory) / "pid"
            code = ("import subprocess,time,pathlib; "
                    "p=subprocess.Popen(['sleep','60']); "
                    f"pathlib.Path({str(pidfile)!r}).write_text(str(p.pid)); "
                    "print('before timeout',flush=True); time.sleep(60)")
            _, output, forced, elapsed = harness.supervise([sys.executable, "-c", code], 0.3)
            self.assertTrue(forced)
            self.assertIn("before timeout", output)
            self.assertLess(elapsed, 5)
            pid = int(pidfile.read_text())
            status = pathlib.Path(f"/proc/{pid}/stat")
            try:
                state = status.read_text().split()[2]
            except FileNotFoundError:
                state = None  # The child was reaped between termination and observation.
            self.assertIn(state, (None, "Z"))


if __name__ == "__main__":
    unittest.main()
