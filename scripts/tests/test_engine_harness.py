"""Classification must fail closed when the compiled native inventory changes."""
import importlib.util
import pathlib
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "engine_harness", pathlib.Path(__file__).parents[1] / "engine-harness.py"
)
harness = importlib.util.module_from_spec(spec)
spec.loader.exec_module(harness)


class InventoryTests(unittest.TestCase):
    def setUp(self):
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

    def test_empty_native_listing_is_rejected(self):
        with self.assertRaises(RuntimeError):
            self.inventory(set(), set())


class OutcomeTests(unittest.TestCase):
    def test_native_failure_status_is_preserved(self):
        self.assertEqual(harness.shell_status(101), 101)

    def test_signal_termination_uses_shell_convention(self):
        self.assertEqual(harness.shell_status(-9), 137)
        self.assertEqual(harness.outcome_for(-9, False, "", True), "infrastructure_failure")

    def test_specific_oracle_is_expected_failure(self):
        self.assertEqual(harness.outcome_for(101, True,
            "assertion `left != right` failed: published Confirmed", True), "expected_failure")

    def test_specific_f4_finding_is_expected_failure(self):
        self.assertEqual(harness.outcome_for(101, True,
            "pending item for vanished path A is still published", True), "expected_failure")

    def test_timeout_does_not_prove_a_known_defect(self):
        self.assertEqual(harness.outcome_for(101, True,
            "pending item for vanished path A; deadline expired", True), "inconclusive")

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


if __name__ == "__main__":
    unittest.main()
