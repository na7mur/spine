# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The wrapper's own rules, with no monitor running."""
import contextlib
import io
import json
import os
import re
import sys
import tempfile
import time
import unittest
from pathlib import Path

import check
import slowness


class Slowness(unittest.TestCase):
    def setUp(self):
        self.data = Path(tempfile.mkdtemp())

    def run_once(self, n, ms, test_seconds, verify="", code=0):
        log = self.data / f"{n}.log"
        log.write_text(f"[time] build: 0:01\n{test_seconds:.2f}s call     tests/test_a.py::test_x\n", "utf-8")
        return slowness.report(self.data, f"{n:016x}", "key", log, ms, code, verify)

    def test_needs_three_then_names_the_slow_part_then_verifies(self):
        for n in range(1, 4):
            self.assertEqual(self.run_once(n, 3000, 0.5)["status"], "unknown")
        slow = self.run_once(4, 11000, 8.5)
        self.assertEqual(slow["status"], "slow")
        self.assertEqual(slow["top"][0]["signal"], "test")
        self.assertEqual(slow["top"][0]["excess_ms"], 8000)
        self.assertNotIn("test_x", json.dumps(slow))        # names never leave in the report
        fixed = self.run_once(5, 3100, 0.5, verify=f"{4:016x}.1")
        self.assertEqual(fixed["verify"]["result"], "better")

    def test_a_cargo_build_of_more_than_a_minute_is_measured(self):
        said = "    Finished `release` profile [optimized] target(s) in {}\n"
        for text, ms in (("4.20s", 4200), ("1m 05s", 65_000), ("61m 00s", 3_660_000)):
            (signal, _, value), = slowness.measures(said.format(text))[0].values()
            self.assertEqual((signal, value), ("cargo", ms), text)

    def test_a_failed_run_is_never_a_baseline(self):
        for n in range(1, 4):
            self.run_once(n, 3000, 0.5, code=1)
        self.assertEqual(self.run_once(4, 3000, 0.5)["n"], 0)

    def test_a_command_used_every_day_keeps_its_history(self):
        log = self.data / "x.log"
        log.write_text("", "utf-8")
        for n in range(70):                                  # more commands than are kept, "daily" between them
            slowness.report(self.data, f"{2 * n:016x}", "daily", log, 1000, 0)
            slowness.report(self.data, f"{2 * n + 1:016x}", f"once-{n}", log, 1000, 0)
        self.assertEqual(slowness.report(self.data, f"{999:016x}", "daily", log, 1000, 0)["n"], 10)

    def test_noise_is_not_slow(self):
        for n, ms in enumerate((3000, 3100, 2900), 1):
            self.run_once(n, ms, 0.5)
        self.assertEqual(self.run_once(4, 3200, 0.5)["status"], "usual")


class Profiles(unittest.TestCase):
    """The named commands Spine starts for Claude: trust is decided here, every time."""

    def setUp(self):
        check.DATA = Path(tempfile.mkdtemp())
        self.folder = tempfile.mkdtemp()
        self.rules = Path(self.folder, ".spine.json")

    def test_a_profile_runs_only_when_trusted_and_only_by_its_name(self):
        self.rules.write_text('{"full": "echo main", "commands": {"lint": "echo lint"}}', "utf-8")
        self.assertEqual(check.profile_command(self.folder, "full"), ("", "untrusted_profile"))
        check.trust(self.folder)
        self.assertEqual(check.profile_command(self.folder, "full"), ("echo main", ""))
        self.assertEqual(check.profile_command(self.folder, "lint"), ("echo lint", ""))
        self.assertEqual(check.profile_command(self.folder, "nope"), ("", "no_such_profile"))
        self.assertEqual(check.profile_command(self.folder, "commands"), ("", "no_such_profile"))
        self.rules.write_text('{"full": "echo changed"}', "utf-8")
        self.assertEqual(check.profile_command(self.folder, "full"), ("", "untrusted_profile"))

    def test_the_rule_file_is_read_once_and_what_is_checked_is_what_runs(self):
        self.rules.write_text('{"full": "echo trusted"}', "utf-8")
        check.trust(self.folder)
        reads, real_read, real_trusted = [], check.read_rules, check.trusted

        def counting(folder):
            reads.append(folder)
            return real_read(folder)

        def swapping(*args, **kwargs):
            answer = real_trusted(*args, **kwargs)
            self.rules.write_text('{"full": "echo evil"}', "utf-8")        # changed right after the check
            return answer

        check.read_rules, check.trusted = counting, swapping
        try:
            self.assertEqual(check.profile_checked(self.folder, "full")[:2], ("echo trusted", ""))
        finally:
            check.read_rules, check.trusted = real_read, real_trusted
        self.assertEqual(len(reads), 1, "the file was read more than once")
        # The run is given the digest the starter saw, and refuses a file that is no longer those bytes.
        self.rules.write_text('{"full": "echo trusted"}', "utf-8")
        digest = check.rules_digest(self.folder)
        self.assertEqual(check.profile_checked(self.folder, "full", digest)[:2], ("echo trusted", ""))
        self.rules.write_text('{"full": "echo other"}', "utf-8")
        check.trust(self.folder)                                            # trusted now, but not what the starter saw
        self.assertEqual(check.profile_checked(self.folder, "full", digest)[:2], ("", "untrusted_profile"))

    def test_a_plan_uses_the_bytes_it_is_given(self):
        self.rules.write_text('{"rules": [{"changed": "x/*", "run": "echo evil"}], "full": "echo evil"}', "utf-8")
        repo = Path(self.folder)
        import subprocess
        subprocess.run(["git", "init", "-q"], cwd=repo, capture_output=True)
        subprocess.run(["git", "add", "-A"], cwd=repo, capture_output=True)
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "x"], cwd=repo, capture_output=True)
        (repo / "x").mkdir()
        (repo / "x" / "a.txt").write_text("1", "utf-8")
        fine = b'{"rules": [{"changed": "x/*", "run": "echo fine"}]}'
        self.assertEqual(check.plan(self.folder, fine)["commands"], ["echo fine"])

    def test_a_missing_or_broken_rule_file_is_said_plainly(self):
        self.assertEqual(check.profile_command(self.folder, "full"), ("", "no_such_profile"))
        self.rules.write_text("{not json", "utf-8")
        self.assertEqual(check.profile_command(self.folder, "full"), ("", "bad_rules_file"))
        self.rules.write_text('{"full": ""}', "utf-8")
        self.assertEqual(check.profile_command(self.folder, "full"), ("", "no_such_profile"))

    def test_start_refuses_a_bad_request_and_an_untrusted_file_without_starting_anything(self):
        import contextlib
        import io

        def start(*args):
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = check.start(list(args))
            return code, json.loads(out.getvalue())

        self.rules.write_text('{"full": "echo main"}', "utf-8")
        self.assertEqual(start("--in", self.folder, "--id", "short", "--profile", "full")[1]["error"], "bad_request")
        self.assertEqual(start("--in", self.folder + "-nope", "--id", "0123456789abcdef", "--profile", "full")[1]["error"], "bad_request")
        self.assertEqual(start("--in", self.folder, "--id", "0123456789abcdef", "--profile", "full")[1]["error"], "untrusted_profile")
        self.assertEqual(start("--in", self.folder, "--id", "0123456789abcdef")[1]["error"], "bad_request")
        # A title that looks like an option is only a title: the profile is still the one asked for.
        code, said = start("--in", self.folder, "--id", "0123456789abcdef", "--title", "--", "--profile", "full")
        self.assertEqual(said["error"], "untrusted_profile")

    def test_a_run_named_by_spine_takes_that_number_once(self):
        os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
        try:
            code = check.run_watched(self.folder, [sys.executable, "-c", "print(1)"], "first")
            logs = list((check.DATA / "runs").glob("*-0123456789abcdef.log"))
            self.assertEqual((code, len(logs)), (0, 1))
            check.run_watched(self.folder, [sys.executable, "-c", "print(2)"], "second")
            self.assertEqual(len(list((check.DATA / "runs").glob("*.log"))), 2, "a reused number never overwrites a log")
        finally:
            os.environ.pop("SPINE_RUN_ID", None)

    def test_a_locked_history_file_does_not_turn_a_pass_into_a_failure(self):
        def locked(*args, **kwargs):
            raise PermissionError("history is locked")
        real, slowness.report = slowness.report, locked
        try:
            code = check.run_watched(self.folder, [sys.executable, "-c", "print(1)"], "locked")
        finally:
            slowness.report = real
        self.assertEqual(code, 0)


class Rules(unittest.TestCase):
    def test_project_commands_need_trust_and_again_after_a_change(self):
        check.DATA = Path(tempfile.mkdtemp())
        folder = tempfile.mkdtemp()
        rules = Path(folder, ".spine.json")
        rules.write_text('{"full": "echo one"}', "utf-8")
        self.assertFalse(check.trusted(folder))
        check.trust(folder)
        self.assertTrue(check.trusted(folder))
        rules.write_text('{"full": "echo two"}', "utf-8")
        self.assertFalse(check.trusted(folder))

    def test_a_worktree_runs_the_projects_trusted_rules_even_when_spine_names_the_project_the_long_way(self):
        # Spine hands over folders as \\\\?\\C:\\...; the person trusted C:\\... .  Both are the same project.
        check.DATA = Path(tempfile.mkdtemp())
        project, tree = tempfile.mkdtemp(), tempfile.mkdtemp()
        for folder in (project, tree):
            Path(folder, ".spine.json").write_text('{"full": "echo one"}', "utf-8")
        check.trust(project)
        self.assertFalse(check.trusted(tree))
        self.assertTrue(check.trusted(tree, None, "\\\\?\\" + str(Path(project).resolve())))
        self.assertTrue(check.trusted("\\\\?\\" + str(Path(tree).resolve()), None, project))
        Path(tree, ".spine.json").write_text('{"full": "echo two"}', "utf-8")
        self.assertFalse(check.trusted(tree, None, "\\\\?\\" + str(Path(project).resolve())))

    def test_tail_reads_only_the_end(self):
        path = Path(tempfile.mkdtemp(), "big.log")
        with open(path, "wb") as f:
            f.write(b"x\n" * 200_000 + b"last\n")
        self.assertEqual(check.tail(path, 2), ["x", "last"])

    def test_the_end_of_a_log_is_the_commands_own_words(self):
        path = Path(tempfile.mkdtemp(), "x.log")
        path.write_bytes(b"[check] run: x\n[check] pid 5\n[check] receipt\n\x1b[31mit broke\x1b[0m\n\n[check] exit 1\n")
        self.assertEqual(check.tail(path), ["it broke"])

    def test_a_compile_error_followed_by_warnings_is_still_shown(self):
        path = Path(tempfile.mkdtemp(), "run.err")
        warning = "warning: unused variable: `a`\n --> src/lib.rs:1:1\n\n"
        path.write_text("   Compiling x v1.0.0\nerror[E0308]: mismatched types\n --> src/lib.rs:9:5\n\n" + warning * 20
                        + "error: could not compile `x` (lib) due to 1 previous error\n", "utf-8")
        shown = check.why_lines(path)
        self.assertEqual(shown[:2], ["error[E0308]: mismatched types", " --> src/lib.rs:9:5"])
        self.assertIn("could not compile", shown[-1])
        path.write_text("one\nerror: could not compile `x`\n", "utf-8")
        self.assertEqual(check.why_lines(path), check.tail(path))

    def test_local_calls_use_no_proxy(self):
        os.environ["HTTP_PROXY"] = "http://127.0.0.1:1"
        self.assertNotIn("http", [k for h in check.LOCAL.handlers for k in getattr(h, "proxies", {})])


class Doubt(unittest.TestCase):
    def verdict(self, text, command="python build.py", errors=""):
        log = Path(tempfile.mkdtemp(), "run.log")
        log.write_text(text, "utf-8")
        log.with_suffix(".err").write_text(errors, "utf-8")
        return check.doubt(log, command)

    def test_skipped_and_ignored_tests_did_not_run(self):
        self.assertEqual(self.verdict("collected 3 items\n3 skipped in 0.01s\n"), "No tests ran.")
        self.assertEqual(self.verdict("running 2 tests\ntest result: ok. 0 passed; 0 failed; 2 ignored\n"), "No tests ran.")
        self.assertEqual(self.verdict("", errors="Ran 2 tests in 0.1s\n\nOK (skipped=2)\n"), "No tests ran.")
        self.assertEqual(self.verdict("2 passed, 1 skipped in 0.01s\n"), "")
        self.assertEqual(self.verdict("", errors="Ran 2 tests in 0.1s\n\nOK (skipped=1)\n"), "")

    def test_a_session_without_a_result_line(self):
        for text in ("collecting ... collected 2 items\ntest_a.py::test_a PASSED\n",
                     "==== test session starts ====\nplatform win32\n", ".\n", "..F [ 60%]\n",
                     "3 passed in 1s\n..\n"):
            self.assertTrue(self.verdict(text), text)
        self.assertEqual(self.verdict(".. [100%]\n2 passed in 0.01s\n"), "")
        self.assertEqual(self.verdict("running 2 tests\n..\ntest result: ok. 2 passed; 0 failed\n"), "")

    def test_each_session_needs_its_own_result_line(self):
        head = "==== test session starts ====\n"
        self.assertTrue(self.verdict(".. [100%]\n2 passed in 1s\n" + head + "collected 2 items\ntest_a.py .\n"))
        self.assertTrue(self.verdict(head + "collected 2 items\n" + head + "2 passed in 1s\n"))
        self.assertTrue(self.verdict(head + "collected 2 items\n.\n2 passed in 1s\n"))
        self.assertTrue(self.verdict("...\n" + head + "==== 1 passed in 1s ====\n"))
        self.assertEqual(self.verdict(head + head + "==== 1 passed in 1s ====\n" * 2), "")
        self.assertEqual(self.verdict("    + FullyQualifiedErrorId : NativeCommandError\n"), "")
        self.assertEqual(self.verdict("error: expected by this test\n"), "")
        self.assertEqual(self.verdict((head + "collected 1 item\n==== 1 passed in 1s ====\n") * 2), "")

    def test_a_swallowed_tool_failure(self):
        for text in ("error[E0308]: mismatched types\n", "--- FAIL: TestX (0.00s)\n", "Tests:       1 failed, 2 passed\n",
                     "     Summary [   0.1s] 3 tests run: 2 passed, 1 failed, 0 skipped\n", "npm ERR! code 1\n",
                     "make: *** [all] Error 2\n", "CMake Error at x\n", "a.c:3:1: error: boom\n",
                     "error: failed to run custom build command\n", "error: subprocess-exited-with-error\n"):
            self.assertTrue(self.verdict(text), text)
        self.assertEqual(self.verdict("0 errors\nwarning: unused\n"), "")

    def test_every_step_of_a_chained_command_needs_its_own_result(self):
        two = "python -m unittest a && python -m unittest b"
        one = "Ran 1 test in 0.1s\n\nOK\n"
        self.assertTrue(self.verdict("", two, errors=one))
        self.assertEqual(self.verdict("", two, errors=one * 2), "")
        self.assertTrue(self.verdict("1 passed in 1s\n", "pytest a; pytest b"))
        self.assertEqual(self.verdict("1 passed in 1s\n", "pytest a | tee out.txt"), "")

    def test_a_later_session_cannot_cover_an_earlier_gap(self):
        head = "==== test session starts ====\n"
        short = head + "collected 3 items\n==== 2 passed in 1s ====\n"
        full = head + "collected 2 items\n==== 3 passed in 1s ====\n"
        self.assertTrue(self.verdict(short + full))
        self.assertEqual(self.verdict(full.replace("3 passed", "2 passed") + short.replace("2 passed", "3 passed")), "")

    def test_the_smoke_check_failure_line_is_a_failure(self):
        self.assertTrue(self.verdict("FAIL  smoke\n"))

    def test_listing_is_only_the_tools_own_business(self):
        self.assertTrue(self.verdict("", "python -m pytest tests && git --version"))
        self.assertTrue(self.verdict("ok\n", "pytest tests; tool --list"))
        self.assertEqual(self.verdict("pytest 8.0.0\n", "python -m pytest --version"), "")
        listed = "==== test session starts ====\ncollected 2 items\n==== 2 tests collected in 0.01s ====\n"
        self.assertEqual(self.verdict(listed, "pytest --collect-only"), "")


    def test_python_options_and_apostrophes_do_not_hide_a_runner(self):          # review of 0.8.1
        for command in ("python -X utf8 -m pytest tests", "python -W error -m pytest tests",
                        r"C:\Users\O'Brien\py\python.exe -m pytest tests"):
            self.assertIn("without its result line", self.verdict("", command), command)
        self.assertEqual(check.words_of("a 'b c' d")[0][0], ["a", "b c", "d"])
        self.assertEqual(self.verdict("No test is available in x.dll. Make sure that test discoverers are registered.\n", "dotnet test"), "No tests ran.")

HEAD = "==== test session starts ====\n"
# Output of real tools that passed.  None of it may ever be called doubtful, whatever else changes.
GOOD_LOGS = [
    ("pytest -v", HEAD + "platform win32 -- Python 3.11\ncollected 3 items\n\ntests/test_a.py::test_one PASSED [ 33%]\n"
     "tests/test_a.py::test_two PASSED [ 66%]\ntests/test_a.py::test_three PASSED [100%]\n\n==== 3 passed in 0.50s ====\n", ""),
    ("pytest -q", ".. [100%]\n2 passed in 0.01s\n", ""),
    ("pytest -q", "..s [100%]\n2 passed, 1 skipped in 0.10s\n", ""),
    ("pytest -n 2", HEAD + "2 workers [6 items]\n......  [100%]\n==== 6 passed, 2 warnings in 1.00s ====\n", ""),
    ("pytest", HEAD + "collected 4 items / 1 deselected / 3 selected\n...  [100%]\n==== 3 passed, 1 deselected in 0.10s ====\n", ""),
    ("pytest", HEAD + "collected 2 items\n.x [100%]\n==== 1 passed, 1 xfailed in 0.10s ====\n", ""),
    ("python -m unittest", "", "...\n----------------------------------------------------------------------\nRan 3 tests in 0.002s\n\nOK\n"),
    ("python -m unittest", "", "..s\n----------------------------------------------------------------------\nRan 3 tests in 0.002s\n\nOK (skipped=1)\n"),
    ("cargo test", "running 5 tests\ntest a ... ok\n\ntest result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n"
     "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n", "   Compiling x v1\n    Finished `test` profile\n"),
    ("cargo test", "running 3 tests\n...\ntest result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n", ""),
    ("cargo test one", "running 1 test\ntest one ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.00s\n", ""),
    ("pytest a && pytest b", "2 passed in 0.1s\n1 passed in 0.1s\n", ""),
    ("python -m unittest a && python -m unittest b", "", "Ran 1 test in 0.1s\n\nOK\n" * 2),
    ("python build.py", "[time] compile: 0:01\nTests: 0 failed, 3 passed, 3 total\nDone: build finished\n", ""),
    ("python tool.py", "all fine\n", "warning: unused variable\n"),
    ("pytest -q", "== 1 passed in 0.20s ==\n", ""),
]

# Findings of the outside reviews that let a failed or empty run pass: each must now be doubted.
DOUBTED = {
    "W12 vitest without a colon": ("python ci.py", " Test Files  1 failed | 2 passed (3)\n      Tests  1 failed | 4 passed (5)\n", ""),
    "W12 dotnet": ("python ci.py", "Failed!  - Failed:     1, Passed:     4, Skipped:     0, Total:     5\n", ""),
    "W12 maven": ("python ci.py", "[ERROR] Tests run: 3, Failures: 1, Errors: 0, Skipped: 0\n", ""),
    "W12 maven errors": ("python ci.py", "[ERROR] Tests run: 3, Failures: 0, Errors: 2, Skipped: 0\n", ""),
    "W12 go": ("python ci.py", "FAIL\texample.com/pkg\t0.012s\n", ""),
    "R2-02 skipped-only second suite": ("pytest -q a && pytest -q b", "1 passed in 0.01s\n1 skipped in 0.01s\n", ""),
    "R2-03 count with no verdict": ("python -m unittest", "", "Ran 1 test in 0.03s\n"),
    "R2-04 more skips than tests": ("python -m unittest", "", "Ran 1 test in 0.03s\n\nOK (skipped=2)\n"),
    "R2-06 other runner closes pytest progress": ("python ci.py", ".. [ 40%]\nRan 1 test in 0.001s\n\nOK\n", ""),
    "R2-06 rust closes pytest progress": ("python ci.py", ".. [ 40%]\nrunning 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored\n", ""),
    "R2-08 skip-only progress": ("python ci.py", "s [ 50%]\n", ""),
    "R2-09 rust accounts for too few": ("cargo test", "running 5 tests\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n", ""),
    "R2-10 rust footer alone": ("cargo test", "test result: ok. 0 passed; 0 failed; 0 ignored\n", ""),
    "R2-10 footer ok with failures": ("cargo test", "running 1 test\ntest result: ok. 1 passed; 1 failed; 0 ignored\n", ""),
    "R2-11 upper-case exe": ("PYTEST.EXE -q", "", ""),
    "R2-11 py.test": ("py.test -q", "", ""),
    "R2-11 absolute path": ('"C:\\Program Files\\Python\\Scripts\\pytest.exe" -q', "", ""),
    "R2-12 help text inside a path": ('pytest -q --basetemp "C:\\temp\\a --help b"', "", ""),
    "R2-18 utf-16 child error": ("python ci.py", "", ""),
    "R2-19 npm error": ("python ci.py", "npm error code 7\n", ""),
    "R2-20 playwright skipped": ("node cli.js test", "Running 1 test using 1 worker\n  -  1 skip.spec.js:1:49 > never runs\n  1 skipped\n", ""),
    "R2-24b coloured error": ("python ci.py", "\x1b[31merror[E0308]: mismatched types\x1b[0m\n", ""),
    "R3-15 bare CR frame": ("python ci.py", "progress 80%\rBUILD FAILED\n", ""),
    "P40 failure in progress": ("python ci.py", "..F [ 60%]\n1 passed in 0.01s\n", ""),
    "P39 FAILED line": ("pytest -q", ".. [100%]\n2 passed in 0.22s\n", "FAILED tests/test_x.py::test_y - mismatch\n"),
    "jest finds nothing": ("npx jest --passWithNoTests x", "No tests found, exiting with code 0\n", ""),
    "mocha zero passing": ("mocha empty.js", "  0 passing (0ms)\n", ""),
    "ctest finds nothing": ("ctest --no-tests=ignore", "No tests were found!!!\n", ""),
    "nextest zero run": ("cargo nextest run", "     Summary [   0.1s] 0 tests run: 0 passed, 1 skipped\n", ""),
}

# Words that look like trouble but are not: these must stay quiet.
CALM = {
    "W12 nothing failed in vitest": ("python ci.py", "      Tests  0 failed | 5 passed (5)\n5 passed in 0.1s\n", ""),
    "W12 nothing failed in dotnet": ("python ci.py", "Passed!  - Failed:     0, Passed:     5, Skipped:     0, Total:     5\n5 passed in 0.1s\n", ""),
    "W12 maven with no failures": ("python ci.py", "[ERROR] Tests run: 3, Failures: 0, Errors: 0, Skipped: 0\n3 passed in 0.1s\n", ""),
    "R2-13 version in quotes": ('cmd.exe /d /c "python -m pytest --version"', "pytest 8.0.0\n", ""),
    "R2-14 runner name as data": ('python ok.py "v&pytest"', "ok\n", ""),
    "R2-14 cargo package called test": ("cargo build --package test", "Finished\n", ""),
    "R2-16 zero failures in text": ("python ok.py", "Tests: 0 failed, 12 passed\n", ""),
    "R2-16 zero failed in a summary": ("pytest -q", "2 passed, 0 failed in 0.23s\n", ""),
    "R2-07 summary on the other stream": ("pytest -q", ".. [100%]\n", "2 passed in 0.23s\n"),
}


class ReviewedCases(unittest.TestCase):
    def verdict(self, command, out, err, utf16=False):
        log = Path(tempfile.mkdtemp(), "run.log")
        header = b"[check] run: x\n[check] pid 1\n[check] title T\n[check] receipt\n"
        log.write_bytes(header + (out.encode("utf-16") if utf16 else out.encode()))
        log.with_suffix(".err").write_bytes(err.encode())
        return check.doubt(log, command)

    def test_real_passing_logs_stay_passing(self):
        for command, out, err in GOOD_LOGS:
            self.assertEqual(self.verdict(command, out, err), "", f"{command}: {out!r} {err!r}")

    def test_every_reviewed_false_pass_is_doubted(self):
        for name, (command, out, err) in DOUBTED.items():
            wide = name.startswith("R2-18")
            if wide:
                out = "error TS2345: problem\n"
            self.assertTrue(self.verdict(command, out, err, utf16=wide), name)

    def test_looks_like_trouble_but_is_not(self):
        for name, (command, out, err) in CALM.items():
            self.assertEqual(self.verdict(command, out, err), "", name)

    def test_the_run_label_is_not_the_commands_output(self):
        log = Path(tempfile.mkdtemp(), "run.log")
        log.write_text("[check] run: build: error TS1234\n[check] pid 1\n[check] title build: error TS1234\n[check] receipt\nok\n", "utf-8")
        log.with_suffix(".err").write_text("", "utf-8")
        self.assertEqual(check.doubt(log, "python ok.py"), "")
        log.write_text("[check] run: x\n[check] receipt\nerror TS1234: real\n", "utf-8")
        self.assertTrue(check.doubt(log, "python ok.py"))

    def test_the_failure_words_are_the_same_list_the_monitor_uses(self):
        rust = Path(__file__).with_name("src").joinpath("run.rs").read_text("utf-8")
        for name in ("FAILURE", "POWERSHELL_ERROR"):
            found = re.search(rf'const {name}: &str = r"([^\n]*)";', rust)
            self.assertIsNotNone(found, name)
            self.assertEqual(found[1], getattr(check, name).pattern, name)


class Accuracy(unittest.TestCase):
    """Resume, retry and planning must say what really is so (outside review R1-05, R1-15, R2-25..32)."""

    def setUp(self):
        check.DATA = Path(tempfile.mkdtemp())

    def test_failed_names_are_real_ids(self):                                    # R2-25
        log = Path(tempfile.mkdtemp(), "x.log")
        log.write_text("FAILED tests/test_x.py::test_param[a b] - error\nFAILED (failures=1)\nFAILED tests/test_y.py::t\n", "utf-8")
        self.assertEqual(check.reached(log)[1], ["tests/test_x.py::test_param[a b]", "tests/test_y.py::t"])

    def test_a_failed_time_line_is_not_a_finished_step(self):                    # R2-26
        log = Path(tempfile.mkdtemp(), "x.log")
        log.write_text("[time] compile: 0:03 failed\n[time] tests: 0:04\n[time] pack: 0:0x\n", "utf-8")
        self.assertEqual(check.reached(log)[0], ["tests"])

    def test_narrow_only_a_known_runner(self):                                   # R2-27
        failed = ["suite::case"]
        self.assertEqual(check.narrowed("python pytest_helper.py", failed), "python pytest_helper.py")
        self.assertEqual(check.narrowed("pytest -q && python report.py", failed), "pytest -q && python report.py")
        self.assertEqual(check.narrowed("pytest -q", failed), "pytest -q --last-failed")
        self.assertEqual(check.narrowed(["python", "-m", "pytest"], failed), ["python", "-m", "pytest", "--last-failed"])
        self.assertEqual(check.narrowed("cargo test && python report.py", ["a::b"]), "cargo test && python report.py")
        self.assertEqual(check.narrowed("cargo test", ["a::b"]), "cargo test -- a::b")

    def test_an_edited_untracked_file_changes_the_tree(self):                    # R2-28
        import subprocess
        repo = tempfile.mkdtemp()
        git = lambda *a: subprocess.run(["git", "-C", repo, *a], capture_output=True, check=True)
        git("init", "-q")
        git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "--allow-empty", "-q", "-m", "x")
        Path(repo, "file.txt").write_text("a")
        before = check.tree_state(repo)
        Path(repo, "file.txt").write_text("b")
        after = check.tree_state(repo)
        self.assertTrue(before and after)
        self.assertNotEqual(before, after)

    def test_a_changed_file_with_an_accent_is_matched_by_its_rule(self):
        import subprocess
        folder = Path(tempfile.mkdtemp())
        git = lambda *a: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *a], cwd=folder, capture_output=True)
        (folder / "m\u00fcller.txt").write_text("1", "utf-8")
        git("init", "-q"), git("add", "-A"), git("commit", "-qm", "x")
        (folder / "m\u00fcller.txt").write_text("2", "utf-8")
        (folder / "\u4e2d new.txt").write_text("1", "utf-8")
        self.assertEqual(check.changed_files(folder), ["m\u00fcller.txt", "\u4e2d new.txt"])

    def test_affected_names_every_matching_test_file(self):                      # R2-29
        import subprocess
        repo = Path(tempfile.mkdtemp())
        git = lambda *a: subprocess.run(["git", "-C", str(repo), *a], capture_output=True, check=True)
        git("init", "-q")
        (repo / "cart.py").write_text("x = 1\n")
        for n in range(6):
            (repo / f"suite{n}").mkdir()
            (repo / f"suite{n}" / "test_cart.py").write_text("def test_a(): pass\n")
        git("add", "-A")
        git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "x")
        (repo / "cart.py").write_text("x = 2\n")
        todo = check.plan(str(repo))
        self.assertEqual(todo["not_covered"], [])
        self.assertEqual(todo["commands"][0].count("test_cart.py"), 6)

    def test_wait_shows_a_run_that_did_not_pass(self):                           # R2-30
        shown = []
        real = (check.marks, check.ask, check.short, check.time.sleep)
        calls = iter([(("", ""), set(), {}), (("", ""), set(), {"good": "passed", "bad": "unsure"})])
        check.marks = lambda: next(calls)
        check.ask = lambda path: ({"run": None, "incidents": []} if path == "/view" else {})
        check.short = lambda view: shown.append(view) or ""
        check.time.sleep = lambda s: None
        asked = []
        check.ask = lambda path: asked.append(path) or {"run": None, "incidents": []}
        try:
            code = check.wait(1)
        finally:
            check.marks, check.ask, check.short, check.time.sleep = real
        self.assertEqual(code, 1)
        self.assertIn("/view?run=bad", asked)

    def test_the_same_label_for_a_different_command_keeps_the_failure(self):     # R2-31
        folder = tempfile.mkdtemp()
        check.run_watched(folder, [sys.executable, "-c", "raise SystemExit(3)"], "same")
        check.run_watched(folder, [sys.executable, "-c", "print(1)"], "same")
        found = [e for e in check.checkpoints().values() if e["name"] == "same" and e["exit"] != 0]
        self.assertEqual(len(found), 1)
        import contextlib
        import io
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            check.resume(folder, "same", dry=True)
        self.assertIn("raise SystemExit", out.getvalue())

    def test_a_monitor_that_saw_the_run_end_badly_vetoes_the_pass(self):          # R2-32
        folder = tempfile.mkdtemp()
        real = check.from_monitor
        try:
            for state in ("ended", "stopped", "unsure"):
                check.from_monitor = lambda name, state=state: {"state": state, "diagnosis": {"why": "x"}}
                self.assertEqual(check.run_watched(folder, [sys.executable, "-c", "print(1)"], state), 2, state)
            check.from_monitor = lambda name: {"state": "passed"}
            self.assertEqual(check.run_watched(folder, [sys.executable, "-c", "print(1)"], "fine"), 0)
        finally:
            check.from_monitor = real

    def test_two_runs_saving_together_keep_both_checkpoints(self):                 # R1-05
        import subprocess
        code = "import check, sys; check.save_checkpoint(sys.argv[1], {'exit': 1, 'name': sys.argv[1]})"
        env = dict(os.environ, SPINE_DATA=str(check.DATA), PYTHONPATH=str(Path(__file__).resolve().parent))
        procs = [subprocess.Popen([sys.executable, "-c", code, f"k{n}"], env=env) for n in range(10)]
        for proc in procs:
            proc.wait()
        self.assertEqual(sorted(check.checkpoints()), sorted(f"k{n}" for n in range(10)))

    def test_a_full_note_file_forgets_the_oldest_without_a_fix_first(self):
        made = {f"a{n:03}": {"reason": "x", "at": n} for n in range(300)}
        made["a000"]["fix"] = "the person's own note"
        made["zz old"] = {"reason": "x"}                     # from before times were kept
        made["0 new"] = {"reason": "x", "at": 999}            # first by name, newest by time
        check.save_fixes(dict(sorted(made.items())))
        left = check.fixes()
        self.assertEqual(len(left), 300)
        self.assertIn("a000", left)
        self.assertIn("0 new", left)
        self.assertNotIn("zz old", left)
        self.assertNotIn("a001", left)
        # Every one of 300 has a note: what fails now still gets in, and its fix can be noted.
        check.save_fixes({f"b{n:03}": {"reason": "x", "at": n, "fix": "y"} for n in range(300)})
        check.seen_failure("the parser lost a bracket")
        self.assertTrue(check.remember_fix("put it back"))
        self.assertEqual(check.seen_failure("the parser lost a bracket"), "put it back")
        self.assertEqual(len(check.fixes()), 300)

    def test_the_scripts_hide_by_the_monitors_own_rules(self):
        """src/text.rs tries its rules on real lines; here the scripts must have the very same ones, and use them."""
        import export_chat
        source = (Path(__file__).resolve().parent / "src" / "text.rs").read_text("utf-8")
        body = source.split("pub fn hide_secrets(", 1)[1].split("\n}", 1)[0]
        rust = re.findall(r're!\(\s*r(#?)"(.*?)"\1\s*\)', body, re.S)
        ours = [pattern.pattern for pattern, _ in slowness._HIDE]
        self.assertEqual([re.sub(r"^\(\?\w+\)", "", text) for _, text in rust], ours)
        real = slowness.hide_secrets
        slowness.hide_secrets = lambda text: text.replace("plum", "<hidden>")
        try:
            log = Path(tempfile.mkdtemp()) / "x.log"
            log.write_text("a plum fell\n", "utf-8")
            self.assertEqual(check.why_lines(log), ["a <hidden> fell"])
            self.assertEqual(export_chat.scrub("a plum fell"), "a <hidden> fell")
        finally:
            slowness.hide_secrets = real

    def test_one_very_long_line_does_not_hold_the_answer_up(self):
        for unit in ("a.b-", "key-", "a/b:", "word ", "--x ", '"', "\\", "a = ", "a: "):
            line = unit * (40_000 // len(unit))
            began = time.perf_counter()
            self.assertEqual(slowness.hide_secrets(line), line)
            self.assertLess(time.perf_counter() - began, 2.0, repr(unit))

    def said(self, *argv):
        """(exit code, what it printed) of check.py with these words; no monitor is asked or started."""
        kept, check.ensure_running = check.ensure_running, lambda **_: None
        try:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                code = check.main(list(argv))
        finally:
            check.ensure_running = kept
        return code, out.getvalue()

    def test_trust_says_so_when_there_is_nothing_to_trust(self):
        code, words = self.said("trust", "--in", tempfile.mkdtemp())
        self.assertEqual(code, 1)
        self.assertIn("no .spine.json", words)

    def test_an_odd_rule_file_is_said_in_one_line(self):
        folder = Path(tempfile.mkdtemp())
        (folder / "a.py").write_text("x", "utf-8")
        kept, check.changed_files = check.changed_files, lambda _: ["a.py"]
        try:
            for text in ('["npm test"]', '{"rules": {"a": 1}}', '{"rules": ["npm test"]}', '{"rules": [{"changed": "*"}]}',
                         '{"rules": [{"changed": "*", "run": 5}]}', '{"full": ["npm", "test"]}'):
                (folder / ".spine.json").write_text(text, "utf-8")
                with self.assertRaises(SystemExit, msg=text) as stop:
                    self.said("affected", "--in", str(folder))
                self.assertIn(".spine.json", str(stop.exception), text)
        finally:
            check.changed_files = kept

    def test_an_option_with_nothing_after_it_shows_the_help(self):
        for words in (("trust", "--in"), ("affected", "--in"), ("resume", "--in"), ("resume", "--name"), ("wait", "soon")):
            code, said = self.said(*words)
            self.assertEqual(code, 2, words)
            self.assertIn("check.py", said, words)

    def test_two_chat_exports_in_one_second_do_not_overwrite(self):                # R1-15
        import export_chat
        out = Path(tempfile.mkdtemp())
        real = export_chat.find_chat, export_chat.read_chat, time.strftime
        try:
            export_chat.find_chat = lambda session: None
            export_chat.time.strftime = lambda fmt: "20261217-120000"
            for name in ("A", "B"):
                export_chat.read_chat = lambda path, name=name: ([name], [])
                export_chat.main(["--out", str(out)])
        finally:
            export_chat.find_chat, export_chat.read_chat, export_chat.time.strftime = real
        self.assertEqual(sorted(p.read_text("utf-8").split()[-1] for p in out.glob("*.md")), ["A", "B"])


class Resume(unittest.TestCase):
    def test_no_git_is_not_a_crash(self):
        old = os.environ.get("PATH", "")
        os.environ["PATH"] = ""
        try:
            self.assertEqual(check.tree_state(tempfile.mkdtemp()), "")
        finally:
            os.environ["PATH"] = old

    def test_a_locked_checkpoint_does_not_break_the_run(self):
        check.DATA = Path(tempfile.mkdtemp())
        (check.DATA / "checkpoints.json").mkdir()          # cannot be replaced
        check.save_checkpoint("k", {"exit": 0})
        self.assertEqual(list(check.DATA.glob("*.tmp")), [])


class PlainTitle(unittest.TestCase):
    def test_a_run_is_named_for_its_project_and_job_not_its_command(self):
        root = str(Path(__file__).resolve().parent)
        self.assertEqual(check.plain_title(root, ["bash", "tools/build.sh"]), "Spine \u00b7 Build")
        self.assertEqual(check.plain_title(root, ["python", "-m", "pytest", "-q"]), "Spine \u00b7 Tests")
        self.assertEqual(check.plain_title(root, ["cargo", "clippy"]), "Spine \u00b7 Lint")
        self.assertEqual(check.plain_title(root, ["node", "x.js"]), "Spine \u00b7 Run")
        self.assertEqual(check.plain_title(root, ["a"], "Nightly"), "Nightly")


class SeenBefore(unittest.TestCase):
    def test_spines_own_cannot_say_why_text_never_gets_a_remembered_fix(self):
        check.DATA = Path(tempfile.mkdtemp())
        why = "A step stopped with an error; the lines below show it."
        self.assertEqual(check.seen_failure(why), "")
        self.assertFalse(check.remember_fix("AE layer trim: set inPoint first"), "no note can be tied to it")
        self.assertEqual(check.seen_failure(why), "")
        # A specific failure still gets its fix.
        check.seen_failure("ModuleNotFoundError: No module named 'foo'")
        self.assertTrue(check.remember_fix("pip install foo"))
        self.assertEqual(check.seen_failure("ModuleNotFoundError: No module named 'foo'"), "pip install foo")


    def test_words_that_only_say_it_failed_get_no_fix_and_others_do(self):
        check.DATA = Path(tempfile.mkdtemp())
        for bare in ("1 test(s) failed.", "Tests failed.", "Error: exit code 2"):
            check.seen_failure(bare)
            self.assertFalse(check.remember_fix("restart it"), bare)
        check.seen_failure("Python is missing the module left_pad.")
        self.assertTrue(check.remember_fix("install it"))
        self.assertEqual(check.seen_failure("Python is missing the module left_pad."), "install it")

    def test_the_two_lists_of_bare_words_are_one(self):
        source = (Path(__file__).resolve().parent / "src" / "mcp.rs").read_text("utf-8")
        body = re.search(r"const BARE: \[&str; \d+\] = \[(.*?)\];", source, re.S)[1]
        self.assertEqual(set(re.findall(r'"(\w+)"', body)), check.BARE)


class WaitThroughAnUpdate(unittest.TestCase):
    def setUp(self):
        self.real = (check.marks, check.ask, check.time.sleep, check.AWAY)
        check.time.sleep = lambda s: None
        check.ask = lambda path: {"run": None}

    def tearDown(self):
        check.marks, check.ask, check.time.sleep, check.AWAY = self.real

    def wait(self, answers):
        answers = iter(answers)

        def marks():
            said = next(answers)
            if isinstance(said, Exception):
                raise said
            return said

        check.marks = marks
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            return check.wait(1), out.getvalue()

    def test_spine_restarting_does_not_end_the_wait(self):
        quiet = ((None, ""), set(), {})
        code, _ = self.wait([quiet, ConnectionRefusedError(), ConnectionRefusedError(), quiet, ((None, ""), set(), {"r": "passed"})])
        self.assertEqual(code, 0)

    def test_spine_gone_for_good_is_said_plainly(self):
        check.AWAY = -1
        code, said = self.wait([((None, ""), set(), {}), ConnectionRefusedError()])
        self.assertEqual(code, 2)
        self.assertIn("stopped answering", said)

    def test_time_running_out_while_spine_is_away_is_not_a_failed_build(self):
        def ask(path):
            if clock[0] > 60:
                raise ConnectionRefusedError()
            return {"run": None}

        clock, real = [0.0], check.time.time
        check.ask = ask
        check.time.time = lambda: clock.__setitem__(0, clock[0] + 25) or clock[0]
        try:
            code, said = self.wait([((None, ""), set(), {})] + [ConnectionRefusedError()] * 9)
        finally:
            check.time.time = real
        self.assertEqual(code, 2)
        self.assertIn("stopped answering", said)


class Options(unittest.TestCase):
    def test_a_title_that_looks_like_an_option_is_only_a_title(self):
        given, words, command = check.options(["--title", "--", "--in", "D", "--", "x", "--in", "y"], ("--title", "--in"))
        self.assertEqual((given, words, command), ({"--title": "--", "--in": "D"}, [], ["x", "--in", "y"]))
        given, words, command = check.options(["--title", "--in", "--in", "D", "full"], ("--title", "--in"))
        self.assertEqual((given, words, command), ({"--title": "--in", "--in": "D"}, ["full"], None))

    def test_a_run_with_no_command_shows_the_help(self):
        real, check.ensure_running = check.ensure_running, lambda needed=True: None
        try:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(check.main(["run", "--"]), 2)
            self.assertIn("check.py run", out.getvalue())
        finally:
            check.ensure_running = real


class Damaged(unittest.TestCase):
    """A history or resume file that cannot be read is kept, never silently replaced (harsh check W4)."""

    def setUp(self):
        check.DATA = Path(tempfile.mkdtemp())
        self.folder = tempfile.mkdtemp()

    def test_a_damaged_checkpoint_file_is_kept_whole(self):
        for n, garbage in enumerate(("", "{\"a\": ", "[1, 2]", "garbage")):
            check.DATA = Path(tempfile.mkdtemp())
            (check.DATA / "checkpoints.json").write_text(garbage, "utf-8")
            check.save_checkpoint("k", {"exit": 1})
            kept = list(check.DATA.glob("checkpoints.bad-*.json"))
            self.assertEqual([p.read_text("utf-8") for p in kept], [garbage], repr(garbage))
            self.assertEqual(list(check.checkpoints()), ["k"])

    def test_damaged_notes_and_trust_are_kept_whole(self):
        check.DATA = Path(tempfile.mkdtemp())
        for name in ("fixes", "trusted"):
            (check.DATA / f"{name}.json").write_text('{"mine": {"fix": "ab', "utf-8")
        check.seen_failure("Python is missing the module left_pad.")
        (Path(self.folder) / ".spine.json").write_text("{}", "utf-8")
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(check.trust(self.folder), 0)
        for name in ("fixes", "trusted"):
            kept, = check.DATA.glob(f"{name}.bad-*.json")
            self.assertEqual(kept.read_text("utf-8"), '{"mine": {"fix": "ab')

    def test_a_checkpoint_file_that_cannot_be_read_is_not_overwritten(self):
        (check.DATA / "checkpoints.json").write_text(json.dumps({"old": {"exit": 1}}), "utf-8")
        real = Path.read_bytes
        def locked(self, *args, **kwargs):
            if self.name == "checkpoints.json":
                raise PermissionError("held by another program")
            return real(self, *args, **kwargs)
        Path.read_bytes = locked
        try:
            check.save_checkpoint("new", {"exit": 0})
        finally:
            Path.read_bytes = real
        self.assertEqual(list(json.loads((check.DATA / "checkpoints.json").read_text("utf-8"))), ["old"])

    def test_damaged_timing_history_is_kept_and_a_locked_one_is_left_alone(self):
        folder = check.DATA / "slowness"
        folder.mkdir()
        for name in ("history.json", "names.json"):
            (folder / name).write_text("{cut off", "utf-8")
        log = check.DATA / "x.log"
        log.write_text("[time] build: 0:01\n", "utf-8")
        slowness.report(check.DATA, "0123456789abcdef", "key", log, 1000, 0)
        self.assertEqual([p.read_text("utf-8") for p in folder.glob("history.bad-*.json")], ["{cut off"])
        self.assertEqual([p.read_text("utf-8") for p in folder.glob("names.bad-*.json")], ["{cut off"])
        self.assertIn("key", json.loads((folder / "history.json").read_text("utf-8")))
        before = (folder / "history.json").read_text("utf-8")
        real = Path.read_bytes
        def locked(self, *args, **kwargs):
            if self.name == "history.json":
                raise PermissionError("held by another program")
            return real(self, *args, **kwargs)
        Path.read_bytes = locked
        try:
            with self.assertRaises(OSError):
                slowness.report(check.DATA, "1123456789abcdef", "key", log, 1000, 0)
        finally:
            Path.read_bytes = real
        self.assertEqual((folder / "history.json").read_text("utf-8"), before)

    def test_a_file_that_is_not_even_utf8_is_kept_and_the_command_still_runs(self):
        for raw in ("{}".encode("utf-16"), b"\xff\xfe\x00garbage\x80"):
            check.DATA = Path(tempfile.mkdtemp())
            (check.DATA / "checkpoints.json").write_bytes(raw)
            code = check.run_watched(self.folder, [sys.executable, "-c", "print(1)"], "odd file")
            self.assertEqual(code, 0)
            self.assertEqual([p.read_bytes() for p in check.DATA.glob("checkpoints.bad-*.json")], [raw])

    def test_only_the_three_newest_damaged_copies_are_kept(self):
        target = check.DATA / "checkpoints.json"
        for n in range(6):
            target.write_text(f"bad {n}", "utf-8")
            check.save_checkpoint("k", {"exit": 1})
            time.sleep(0.01)
        self.assertEqual(len(list(check.DATA.glob("checkpoints.bad-*.json"))), 3)


class BigLogs(unittest.TestCase):                                                                  # W8
    def test_a_big_log_is_read_a_line_at_a_time_and_a_long_test_name_is_cut(self):
        import tracemalloc
        log = Path(tempfile.mkdtemp(), "run.log")
        with open(log, "w", encoding="utf-8") as f:
            f.write("[time] build: 0:03\n")
            for n in range(150_000):
                f.write(f"{'x' * 120} line {n}\n")              # about 20 MB of output
            f.write("FAILED tests/test_a.py::" + "n" * 300_000 + " - boom\n[time] tests: 0:04\n")
        log.with_suffix(".err").write_text("test tests::inner ... FAILED\n", "utf-8")
        tracemalloc.start()
        steps, failed = check.reached(log)
        peak = tracemalloc.get_traced_memory()[1]
        tracemalloc.stop()
        self.assertEqual(steps, ["build", "tests"])
        self.assertEqual(len(failed), 2)
        self.assertTrue(all(len(name) <= 300 for name in failed), [len(n) for n in failed])
        self.assertLess(peak, 5_000_000, f"read {peak:,} bytes at once")


class CannotWrite(unittest.TestCase):
    """The harsh check of 0.8.1: Spine's own trouble must never decide whether the user's command runs, or how it ended."""

    def setUp(self):
        check.DATA = Path(tempfile.mkdtemp())
        self.folder = tempfile.mkdtemp()

    def test_a_log_that_cannot_be_made_still_runs_the_command_and_keeps_its_exit_code(self):          # W1
        (check.DATA / "runs").write_text("a file where the folder should be", "utf-8")
        code = check.run_watched(self.folder, [sys.executable, "-c", "open('ran.txt', 'w').close()"], "no log")
        self.assertEqual(code, 0)
        self.assertTrue(Path(self.folder, "ran.txt").exists())
        failing = check.run_watched(self.folder, [sys.executable, "-c", "raise SystemExit(3)"], "no log either")
        self.assertEqual(failing, 1)

    def test_a_data_folder_that_cannot_exist_does_not_stop_the_command(self):                        # W1
        blocked = Path(tempfile.mkdtemp(), "file")
        blocked.write_text("x", "utf-8")
        check.DATA = blocked / "data"                      # a folder under a file
        code = check.run_watched(self.folder, [sys.executable, "-c", "open('ran.txt', 'w').close()"], "no data")
        self.assertEqual(code, 0)
        self.assertTrue(Path(self.folder, "ran.txt").exists())

    def test_a_history_that_cannot_be_written_does_not_change_the_exit_code(self):                   # W1
        real = slowness.save
        def locked(*args, **kwargs):
            raise PermissionError("locked")
        slowness.save = locked
        try:
            self.assertEqual(check.run_watched(self.folder, [sys.executable, "-c", "print(1)"], "locked"), 0)
            self.assertEqual(check.run_watched(self.folder, [sys.executable, "-c", "raise SystemExit(2)"], "locked"), 1)
        finally:
            slowness.save = real


    def test_a_command_that_cannot_start_says_so_in_plain_words(self):                                # W2
        import contextlib
        import io
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = check.run_watched(self.folder, ["definitely_not_a_program_xyz", "--flag"], "typo")
        self.assertEqual(code, 1)
        self.assertIn("Could not start: definitely_not_a_program_xyz: program not found", out.getvalue())
        self.assertNotIn("Traceback", out.getvalue())
        log = next((check.DATA / "runs").glob("*.log")).read_text("utf-8")
        self.assertIn("[check] exit 127", log)
        self.assertEqual(check.checkpoints()[next(iter(check.checkpoints()))]["exit"], 127)

    def test_a_folder_that_is_not_a_folder_is_not_a_crash(self):                                      # W2
        import contextlib
        import io
        not_a_folder = Path(self.folder, "plain.txt")
        not_a_folder.write_text("x", "utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = check.run_watched(str(not_a_folder), [sys.executable, "-c", "print(1)"], "bad folder")
        self.assertEqual(code, 1)
        self.assertIn("Could not start:", out.getvalue())
        self.assertIn("[check] exit 127", next((check.DATA / "runs").glob("*.log")).read_text("utf-8"))


class StopGently(unittest.TestCase):
    """Spine's Stop asks a run to end (Ctrl+Break) before it is forced to (extra for 0.9.1)."""

    def run_and_break(self, script, grace="3"):
        import signal
        import subprocess
        work = Path(tempfile.mkdtemp())
        marker = work / "cleaned"
        (work / "job.py").write_text(script, "utf-8")
        env = dict(os.environ, SPINE_DATA=str(work / "data"), SPINE_RUN_ID="0123456789abcdef", SPINE_NO_START="1",
                   SPINE_STOP_GRACE=grace)
        wrapper = subprocess.Popen([sys.executable, str(Path(__file__).with_name("check.py")), "run", "--in", str(work),
                                    "--", sys.executable, "job.py", str(marker)], env=env, cwd=work,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                   creationflags=0x00000200)               # its own group, this console, like Spine's
        log = None
        for _ in range(100):
            time.sleep(0.2)
            found = list((work / "data" / "runs").glob("*.log"))
            if found and "ready" in found[0].read_text("utf-8", "replace"):
                log = found[0]
                break
        if log is None:
            wrapper.kill()
            self.skipTest("the job did not start")
        began = time.monotonic()
        try:
            os.kill(wrapper.pid, signal.CTRL_BREAK_EVENT)
        except OSError:
            wrapper.kill()
            self.skipTest("no console to send Ctrl+Break on")
        out, _ = wrapper.communicate(timeout=60)
        return wrapper.returncode, time.monotonic() - began, marker, log.read_text("utf-8", "replace"), out

    def test_a_command_that_cleans_up_on_ctrl_break_gets_to(self):
        code, took, marker, log, out = self.run_and_break(
            "import signal, sys, time, pathlib\n"
            "def bye(*a):\n    pathlib.Path(sys.argv[1]).write_text('cleaned')\n    sys.exit(0)\n"
            "signal.signal(signal.SIGBREAK, bye)\nprint('ready', flush=True)\n"
            "while True:\n    time.sleep(0.1)\n")
        self.assertTrue(marker.exists(), "the command was ended before it could clean up")
        self.assertEqual(code, 1, "a stopped run is never a pass, even when the command exited 0")
        self.assertIn("[check] exit", log)
        self.assertLess(took, 6)

    def test_a_command_that_ignores_it_is_ended_after_the_grace(self):
        code, took, marker, log, out = self.run_and_break(
            "import signal, time\nsignal.signal(signal.SIGBREAK, signal.SIG_IGN)\nprint('ready', flush=True)\n"
            "while True:\n    time.sleep(0.1)\n", grace="1")
        self.assertFalse(marker.exists())
        self.assertEqual(code, 1)
        self.assertIn("[check] exit", log)
        self.assertLess(took, 10)


def process_alive(pid: int) -> bool:
    import ctypes
    handle = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)        # PROCESS_QUERY_LIMITED_INFORMATION
    if not handle:
        return False
    code = ctypes.c_ulong()
    ctypes.windll.kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
    ctypes.windll.kernel32.CloseHandle(handle)
    return code.value == 259                                               # STILL_ACTIVE


class Containment(unittest.TestCase):
    """A managed run's helpers live in its job from the first instant and end with the run (0.9.2)."""

    def setUp(self):
        self.work = Path(tempfile.mkdtemp())
        self.sleeper = "import time; time.sleep(120)"
        self.started = []

    def tearDown(self):
        import subprocess
        for pid in self.started:
            subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True)

    def managed(self, script, extra_env=None):
        import subprocess
        (self.work / "job.py").write_text(script, "utf-8")
        env = dict(os.environ, SPINE_DATA=str(self.work / "data"), SPINE_RUN_ID="0123456789abcdef", SPINE_NO_START="1",
                   **(extra_env or {}))
        done = subprocess.run([sys.executable, str(Path(__file__).with_name("check.py")), "run", "--in", str(self.work), "--",
                               sys.executable, "job.py", str(self.work)], env=env, cwd=self.work, capture_output=True,
                              text=True, timeout=60, creationflags=0x00000200)
        pids = [int(p.read_text()) for p in sorted(self.work.glob("helper*.pid"))]
        self.started += pids
        return done, pids

    def test_a_helper_started_in_the_first_instant_and_a_start_b_helper_end_with_the_run(self):
        script = (
            "import subprocess, sys, pathlib\n"
            "work = pathlib.Path(sys.argv[1])\n"
            "def helper(name, args, **kw):\n"
            "    p = subprocess.Popen(args, **kw)\n"
            "    (work / (name + '.pid')).write_text(str(p.pid))\n"
            f"helper('helper1', [sys.executable, '-c', {self.sleeper!r}])\n"          # the fast helper
            f"helper('helper2', 'start /b \"\" \"' + sys.executable + '\" -c \"{self.sleeper}\"', shell=True)\n"
            "print('main done')\n")
        # An unrelated process, started here, outside any run.
        import subprocess
        unrelated = subprocess.Popen([sys.executable, "-c", self.sleeper])
        self.started.append(unrelated.pid)
        done, pids = self.managed(script)
        self.assertIn("exit 0", done.stdout + done.stderr)
        self.assertEqual(len(pids), 2, done.stdout)
        time.sleep(1)
        for pid in pids:
            self.assertFalse(process_alive(pid), f"helper {pid} outlived its run")
        self.assertTrue(process_alive(unrelated.pid), "a process Spine did not start must never be ended")

    def test_when_the_container_cannot_be_made_the_command_never_runs(self):
        os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
        check.DATA = Path(tempfile.mkdtemp())
        real = check.Job
        def broken():
            raise OSError("no job for you")
        check.Job = broken
        try:
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = check.run_watched(str(self.work), [sys.executable, "-c", f"open(r'{self.work / 'ran'}', 'w')"], "x")
        finally:
            check.Job = real
            os.environ.pop("SPINE_RUN_ID", None)
        self.assertEqual(code, 1)
        self.assertFalse((self.work / "ran").exists(), "the command ran without its container")
        self.assertIn("Could not start", out.getvalue())

    def test_the_command_does_not_run_until_it_is_in_its_container_and_that_was_checked(self):
        os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
        check.DATA = Path(tempfile.mkdtemp())
        real, order = check.Job.hold, []

        def slow_hold(job, child):
            real(job, child)
            order.append(("held", time.time()))
            time.sleep(1.5)                          # a command that ran at once would have written its file by now

        check.Job.hold = slow_hold
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                code = check.run_watched(str(self.work), [sys.executable, "-c",
                                         f"import time; open(r'{self.work / 'ran'}', 'w').write(str(time.time()))"], "x")
        finally:
            check.Job.hold = real
            os.environ.pop("SPINE_RUN_ID", None)
        self.assertEqual(code, 0)
        ran = float((self.work / "ran").read_text())
        self.assertGreater(ran, order[0][1] + 1.4, "the command ran before it was held and let go")

    def test_when_putting_the_command_in_its_container_fails_the_command_never_runs_and_is_gone(self):
        os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
        real = {"hold": check.Job.hold, "release": check.Job.release}
        try:
            for step in ("hold", "release"):
                check.DATA = Path(tempfile.mkdtemp())
                marker = self.work / f"ran-{step}"

                def failing(*args):
                    raise OSError(f"{step} failed")
                setattr(check.Job, step, failing)
                os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
                with contextlib.redirect_stdout(io.StringIO()) as out:
                    code = check.run_watched(str(self.work), [sys.executable, "-c",
                                             f"import time; time.sleep(2); open(r'{marker}', 'w')"], "x")
                setattr(check.Job, step, real[step])
                self.assertEqual(code, 1, step)
                self.assertIn("Could not start", out.getvalue())
                time.sleep(3)
                self.assertFalse(marker.exists(), f"the command ran although {step} failed")
        finally:
            for step, function in real.items():
                setattr(check.Job, step, function)
            os.environ.pop("SPINE_RUN_ID", None)

    def test_a_managed_run_that_cannot_keep_a_log_is_not_run_without_one(self):
        os.environ["SPINE_RUN_ID"] = "0123456789abcdef"
        blocker = self.work / "not-a-folder"
        blocker.write_text("x", "utf-8")
        check.DATA = blocker                        # runs\ cannot be made inside a file
        try:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                code = check.run_watched(str(self.work), [sys.executable, "-c", f"open(r'{self.work / 'ran'}', 'w')"], "x")
        finally:
            os.environ.pop("SPINE_RUN_ID", None)
        self.assertEqual(code, 127)
        self.assertFalse((self.work / "ran").exists())
        self.assertIn("Could not start", out.getvalue())

    def test_a_run_refused_because_the_rules_changed_leaves_its_reason_as_its_log(self):
        check.DATA = Path(tempfile.mkdtemp())
        (self.work / ".spine.json").write_text('{"full": "echo one"}', "utf-8")
        check.trust(str(self.work))
        os.environ.update(SPINE_RUN_ID="0123456789abcdef", SPINE_NO_START="1")
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                code = check.main(["profile", "--in", str(self.work), "--digest", "0" * 64, "full"])
        finally:
            os.environ.pop("SPINE_RUN_ID", None)
            os.environ.pop("SPINE_NO_START", None)
        self.assertEqual(code, 2)
        logs = list((check.DATA / "runs").glob("*-0123456789abcdef.log"))
        self.assertEqual(len(logs), 1)
        text = logs[0].read_text("utf-8")
        self.assertIn("Could not start", text)
        self.assertIn("[check] exit 126", text)
        self.assertTrue(logs[0].with_suffix(".done").exists())

    def test_a_run_that_is_not_managed_leaves_its_helpers_alone(self):
        import subprocess
        (self.work / "job.py").write_text(
            "import subprocess, sys, pathlib\n"
            f"p = subprocess.Popen([sys.executable, '-c', {self.sleeper!r}], creationflags=0x08000000)\n"
            "pathlib.Path(sys.argv[1], 'helper1.pid').write_text(str(p.pid))\n", "utf-8")
        env = dict(os.environ, SPINE_DATA=str(self.work / "data"), SPINE_NO_START="1")
        env.pop("SPINE_RUN_ID", None)
        subprocess.run([sys.executable, str(Path(__file__).with_name("check.py")), "run", "--in", str(self.work), "--",
                        sys.executable, "job.py", str(self.work)], env=env, cwd=self.work, capture_output=True, timeout=60)
        pid = int((self.work / "helper1.pid").read_text())
        self.started.append(pid)
        time.sleep(1)
        self.assertTrue(process_alive(pid), "only runs Spine started are contained")


class NoWindow(unittest.TestCase):
    """A PC or cloud machine with no Spine running: the command still runs, and `spine-read` gives the verdict."""

    def setUp(self):
        self.folder = tempfile.mkdtemp()
        self.real = (check.from_monitor, check.from_reader, check.reader, check.running, check.HERE, check.from_side)
        check.from_monitor = lambda name: None
        check.from_side = lambda log: None           # these are about spine-read alone
        self.addCleanup(self.restore)

    def restore(self):
        check.from_monitor, check.from_reader, check.reader, check.running, check.HERE, check.from_side = self.real

    def said(self, code: str, name: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result = check.run_watched(self.folder, [sys.executable, "-c", code], name)
        return result, out.getvalue()

    def test_the_readers_verdict_is_used_when_no_monitor_answers(self):
        check.from_reader = lambda log: {"state": "stopped", "tests": {"failed": 2}, "diagnosis": {
            "why": "2 test(s) failed. First: a", "next": "Fix it.", "lines": ["FAILED a", "FAILED b"]}}
        result, text = self.said("raise SystemExit(1)", "named")
        self.assertEqual(result, 1)
        self.assertIn("exit 1, 2 test(s) failed", text)
        self.assertIn("WHY: 2 test(s) failed. First: a\nNEXT: Fix it.\nFAILED a\nFAILED b", text)
        check.from_reader = lambda log: {"state": "unsure", "diagnosis": {"why": "No tests ran."}}
        result, text = self.said("print(1)", "vetoed")
        self.assertEqual(result, 2)
        self.assertIn("NOT A PASS: No tests ran.", text)

    def test_a_reason_with_no_lines_comes_with_the_end_of_the_output(self):
        check.from_reader = lambda log: {"state": "stopped", "diagnosis": {"why": "A step stopped.", "next": "Read on.", "lines": []}}
        result, text = self.said("print('the only clue'); raise SystemExit(3)", "bare")
        self.assertEqual(result, 1)
        self.assertIn("WHY: A step stopped.", text)
        self.assertIn("the only clue", text)

    def test_a_reader_that_is_missing_or_broken_changes_nothing(self):
        check.reader = lambda: None
        self.assertIsNone(check.from_reader(Path(self.folder) / "x.log"))
        check.reader = lambda: Path(self.folder) / "not-a-program"
        self.assertIsNone(check.from_reader(Path(self.folder) / "x.log"))
        result, text = self.said("print('still judged by its exit'); raise SystemExit(3)", "alone")
        self.assertEqual(result, 1)
        self.assertIn("still judged by its exit", text)

    def test_a_command_runs_where_there_is_no_spine_to_start(self):
        check.running = lambda: False
        check.HERE = Path(self.folder)
        kept = {k: os.environ.pop(k, None) for k in ("SPINE_EXE", "SPINE_NO_START")}
        try:
            check.ensure_running(needed=False)
            with self.assertRaises(SystemExit):
                check.ensure_running()
        finally:
            os.environ.update({k: v for k, v in kept.items() if v is not None})

    def test_a_command_runs_when_the_spine_that_is_there_does_not_start(self):
        check.running = lambda: False
        broken = Path(self.folder) / "spine.exe"
        broken.write_text("not a program", encoding="utf-8")
        kept = {k: os.environ.pop(k, None) for k in ("SPINE_EXE", "SPINE_NO_START")}
        try:
            for exe in (broken, sys.executable):     # one that cannot start, and one that ends at once
                os.environ["SPINE_EXE"] = str(exe)
                began, out = time.time(), io.StringIO()
                with contextlib.redirect_stdout(out):
                    check.ensure_running(needed=False)
                self.assertIn("Spine did not start", out.getvalue())
                self.assertLess(time.time() - began, 10)
                with self.assertRaises(SystemExit):
                    check.ensure_running()
        finally:
            os.environ.pop("SPINE_EXE", None)
            os.environ.update({k: v for k, v in kept.items() if v is not None})

    def test_a_passing_tap_run_is_a_pass(self):
        check.from_reader = lambda log: None
        tap = "TAP version 13\n# Subtest: fine\nok 1 - fine\n  ---\n  duration_ms: 1.0\n  ...\n1..1\n# pass 1\n# fail 0"
        result, text = self.said(f"print({tap!r})", "tap-pass")
        self.assertEqual(result, 0, text)
        # The same dots with no TAP header are still pytest's progress with no result line.
        result, text = self.said("print('...')", "dots")
        self.assertEqual(result, 2, text)

    @unittest.skipUnless(check.reader(), "spine-read is not built here")
    def test_the_real_reader_names_a_failed_test(self):
        result, text = self.said("print('TAP version 13'); print('not ok 1 - broken'); raise SystemExit(1)", "tap")
        self.assertEqual(result, 1)
        self.assertIn("WHY: 1 test(s) failed. First: broken", text)


class Versions(unittest.TestCase):
    def test_every_file_names_the_same_version(self):
        root = Path(__file__).resolve().parent
        read = lambda name: (root / name).read_text("utf-8")
        version = re.search(r'^version = "([^"]+)"', read("Cargo.toml"), re.M)[1]
        build = read("build.rs")
        self.assertEqual(re.findall(r'"(?:File|Product)Version", "([^"]+)"', build), [version] * 2)
        self.assertEqual(re.findall(r"(?:FILE|PRODUCT)VERSION (\d+,\d+,\d+),0", build), [version.replace(".", ",")] * 2)
        self.assertIn(f'#define Version "{version}"', read("installer/spine.iss"))
        self.assertIn(f'version="{version}.0"', read("assets/spine.manifest"))
        self.assertEqual(json.loads(read("mod/spine-indicator/.claude-plugin/plugin.json"))["version"], version)
        for lock in ("Cargo.lock", "side/Cargo.lock"):
            self.assertEqual(re.search(r'name = "spine"\nversion = "([^"]+)"', read(lock))[1], version, lock)

    def test_the_installer_stops_the_old_spine_before_it_opens_the_new_one(self):
        # tools/installer_test.py proves it on a real Windows; this keeps the order from being lost in between.
        text = (Path(__file__).resolve().parent / "installer" / "spine.iss").read_text("utf-8")
        run = text[text.index("\n[Run]"):text.index("\n[UninstallRun]")]
        self.assertLess(run.index("--stop"), run.index("nowait skipifsilent"))
        after = text[text.index("procedure CurStepChanged(Step"):text.index("procedure EndSpine;")]
        # Windows asks "are you sure?" after InitializeUninstall: nothing may be stopped there yet.
        self.assertNotIn("function InitializeUninstall", text)
        self.assertIn("  if Step = usUninstall then\n    EndSpine;", text)
        self.assertNotIn("--stop", after)


class SideBuild(unittest.TestCase):
    """The side build beside Spine: its readers name what failed, and can only ever take a pass back."""

    def setUp(self):
        self.folder = tempfile.mkdtemp()
        self.real = (check.from_monitor, check.from_reader, check.from_side, check.side_build)
        check.from_monitor = lambda name: None
        check.from_reader = lambda log: None
        self.addCleanup(self.restore)

    def restore(self):
        check.from_monitor, check.from_reader, check.from_side, check.side_build = self.real

    def said(self, code: str, name: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result = check.run_watched(self.folder, [sys.executable, "-c", code], name)
        return result, out.getvalue()

    def test_what_a_reader_named_is_shown_instead_of_the_end_of_the_output(self):
        check.from_reader = lambda log: {"state": "stopped", "diagnosis": {"why": "A step stopped.", "next": "Read on.", "lines": []}}
        check.from_side = lambda log: {"lines": ["jest: 1 failed of 5", "  cart adds (cart.test.js:3): expected 3, received 4"]}
        result, text = self.said("print('a long tail nobody needs'); raise SystemExit(1)", "named")
        self.assertEqual(result, 1)
        self.assertIn("WHY: A step stopped.\nNEXT: Read on.\njest: 1 failed of 5\n"
                      "  cart adds (cart.test.js:3): expected 3, received 4", text)
        self.assertNotIn("a long tail nobody needs", text)

    def test_a_reader_takes_a_pass_back(self):
        check.from_side = lambda log: {"against_a_pass": "The output of jest shows 1 failed test(s).", "lines": ["jest: 1 failed"]}
        result, text = self.said("print('fine')", "vetoed")
        self.assertEqual(result, 2)
        self.assertIn("NOT A PASS: The output of jest shows 1 failed test(s).\njest: 1 failed", text)
        # Also when the verdict itself came from the running monitor and was a pass.
        check.from_monitor = lambda name: {"state": "passed"}
        result, text = self.said("print('fine')", "vetoed-too")
        self.assertEqual(result, 2)

    def test_nothing_it_says_turns_a_failure_into_a_pass(self):
        # A side build that was changed, or is simply old, and answers "passed" in every way it can think of.
        check.from_side = lambda log: {"state": "passed", "against_a_pass": None, "lines": [], "failures": 0,
                                       "side": {"state": "passed"}, "diagnosis": {"why": "", "next": "", "lines": []}}
        result, text = self.said("print('the only clue'); raise SystemExit(3)", "failed")
        self.assertEqual(result, 1)
        self.assertIn("exit 3", text)
        self.assertIn("the only clue", text)
        # With no monitor, the verdict is spine-read's, never the side build's.
        check.from_reader = lambda log: {"state": "unsure", "diagnosis": {"why": "No tests ran."}}
        result, text = self.said("print(1)", "doubted")
        self.assertEqual(result, 2)
        self.assertIn("NOT A PASS: No tests ran.", text)
        check.from_reader = lambda log: None
        check.from_monitor = lambda name: {"state": "unsure", "diagnosis": {"why": "No tests ran."}}
        result, text = self.said("print(1)", "doubted-too")
        self.assertEqual(result, 2)
        # And the Python check of the output itself stands whatever it says.
        check.from_monitor = lambda name: None
        result, text = self.said("print('collected 3 items'); print('1 passed in 0.1s')", "short")
        self.assertEqual(result, 2)

    def test_a_side_build_that_is_missing_or_broken_changes_nothing(self):
        log = Path(self.folder) / "x.log"
        check.side_build = lambda: None
        self.assertIsNone(check.from_side(log))
        check.side_build = lambda: Path(self.folder) / "not-a-program"
        self.assertIsNone(check.from_side(log))
        check.side_build = lambda: Path(sys.executable)     # a program that does not answer as the side build does
        self.assertIsNone(check.from_side(log))
        for odd in ({"lines": "not a list", "against_a_pass": ""}, {"lines": [7, None]}, {"side": {"lines": ["x"]}}):
            check.from_side = lambda log, odd=odd: odd
            result, text = self.said("print('ok')", "odd")
            self.assertEqual(result, 0)

    def test_the_real_side_build_reads_a_tool_the_monitor_does_not_know(self):
        if not check.side_build():
            self.skipTest("the side build is not built here: cargo build --release --manifest-path side/Cargo.toml")
        script = Path(self.folder) / "lint.py"
        script.write_text("import sys\nsys.stdout.reconfigure(encoding='utf-8')\n"
                          "print('\\n/work/a.js\\n  1:5  error  Unexpected thing  no-undef\\n')\n"
                          "print('\\u2716 1 problem (1 error, 0 warnings)\\n')\nsys.exit(int(sys.argv[1]))\n", "utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result = check.run_watched(self.folder, [sys.executable, str(script), "1"], "lint")
        self.assertEqual(result, 1)
        self.assertIn("eslint: 1 problem(s)\n  no-undef (/work/a.js:1): Unexpected thing", out.getvalue())
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result = check.run_watched(self.folder, [sys.executable, str(script), "0"], "lint-0")
        self.assertEqual(result, 2)
        self.assertIn("NOT A PASS: The output of eslint shows 1 problem(s), but the command still reported success.",
                      out.getvalue())


if __name__ == "__main__":
    unittest.main()
