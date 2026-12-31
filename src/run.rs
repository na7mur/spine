// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! One watched log: what step it is on, how long is left, and what went wrong.
use crate::crash::{Crash, Tracker};
use crate::history::{junit_cases, History};
use crate::re;
use crate::tally::Tally;
use crate::text::{self, clean, cut, median, round, skip, span};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const ERROR: &str = r"^fatal: |^error(\[E\d+\])?:|^FAILED |^FAIL  |^Traceback |SystemExit|was not found|is missing|^ERROR[: ]|panicked at|^test result: FAILED|^PyInstaller failed|MemoryError|No space left|^Diff in |Windows fatal exception|Fatal Python error";
const NOISE: &str = r"^\s*$|^\d+ INFO:|^\s+\^|^\s*~|CategoryInfo|^\s+\+ \.\.\.|DeprecationWarning|^\s*lt\.|^qt\.|WARNING: Failed to collect submodules|failed during activation|^PASS  |^SKIP  |^Adding imports:";
/// Failures of other tools: npm, TypeScript, .NET and MSVC, gcc, CMake, Gradle, Go, Docker, make, git.
const GENERIC: &str = r"^npm (?:ERR!|error)(?:\s|$)|^error TS\d+|: (?:fatal )?error (?:TS|CS|C|LNK|MSB)\d+|: error: |^Build FAILED|^FAILURE: Build failed|^BUILD FAILED|^CMake Error|^--- FAIL:|^ERROR \[|^Tests:\s+[1-9]\d* failed|^make(?:\[\d+\])?: \*\*\* |^panic: |^Unhandled exception";
/// The words that mean a run failed.  check.py keeps the very same list: test_spine.py fails if the two differ.
const FAILURE: &str = r"^error\[E\d+\]:|^error: (?:could not compile|test failed|aborting)|^npm (?:ERR!|error)(?:\s|$)|^error TS\d+|: (?:fatal )?error (?:TS|CS|C|LNK|MSB)\d+|^--- FAIL:|^Tests:\s+[1-9]\d* failed|^Build FAILED|^FAILURE: Build failed|^BUILD FAILED|^FAIL \[|^FAIL  |^FAILED |^test result: FAILED|^Summary \[.*\b[1-9]\d* failed|^make(?:\[\d+\])?: \*\*\* |^CMake Error|^panic: |^Unhandled exception|^\S+:\d+:\d+: (?:fatal )?error: |^error: (?:failed to|linking|linker|subprocess)|^\s*Tests\s+[1-9]\d* failed|^Failed!\s+- Failed:\s*[1-9]|^\[ERROR\] Tests run:.*(?:Failures|Errors): [1-9]|^FAIL\t";
/// A PowerShell error record.  The same words in documentation, or in the NativeCommandError wrapper, are not one.
const POWERSHELL_ERROR: &str = r"^\s*\+?\s*FullyQualifiedErrorId\s*:\s*\S";
/// A test runner's closing line, whole: a count quoted inside other words is not one.
const SUMMARY: &str = r"^(?:=+ )?(?:\d+ [A-Za-z ]+?(?:, )?)+ in [\d.]+s(?: \([^)]*\))?(?: =+)?$|^(?:=+ )?no tests ran in [\d.]+s|^test result: ";
/// The most lines kept around the errors of a run, and the most problems waiting to be told.
const CONTEXT: usize = 400;
const PENDING: usize = 200;
const ANSI: &str = r"\x1b\[[0-9;?]*[ -/]*[@-~]";
const SOFT: &str =
    r"^fatal: |^Traceback |SystemExit|was not found|is missing|^ERROR[: ]|panicked at";

/// The first panic a Rust program printed: what it said and "file:line".  The message is on the next line; before Rust
/// 1.73 it stood in quotes before the place.
fn rust_panic(log: &str) -> Option<(String, String)> {
    let name = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or(p).to_string();
    let now =
        re!(r"(?m)^\s*thread '.*' (?:\(\d+\) )?panicked at ([^'\s].*?):(\d+):\d+:\s*\n[ \t]*(.+)$")
            .captures(log)
            .map(|c| (c[3].to_string(), format!("{}:{}", name(&c[1]), &c[2])));
    let (said, at) = now.or_else(|| {
        re!(r"(?m)^\s*thread '.*' panicked at '(.+)', (.+?):(\d+):\d+")
            .captures(log)
            .map(|c| (c[1].to_string(), format!("{}:{}", name(&c[2]), &c[3])))
    })?;
    let said = if said.starts_with("note: run with") {
        "it gave no message".to_string()
    } else {
        cut(said.trim(), 160).to_string()
    };
    Some((said, at))
}

/// An exit code that says how a program broke off, in words: Windows' own codes (Python shows them unsigned, others
/// negative) and, on other systems, the signal (-11, or 139 from a shell).
fn broke_off(code: i64) -> Option<&'static str> {
    Some(match code {
        -4 | 132 => "crashed: it used an instruction this processor does not have",
        -6 | 134 => "aborted: it ended itself after a fatal error",
        -8 | 136 => "crashed: it divided by zero",
        -9 | 137 => "was killed from outside, often because memory ran out",
        -11 | 139 => "crashed: it used memory that is not its own",
        _ => match u32::try_from(code)
            .ok()
            .or_else(|| i32::try_from(code).ok().map(|c| c as u32))?
        {
            0xC000_0005 => "crashed: it used memory that is not its own",
            0xC000_001D => "crashed: it used an instruction this processor does not have",
            0xC000_007B => {
                "did not start: a DLL it needs is for another kind of program (32 and 64 bit mixed)"
            }
            0xC000_0094 => "crashed: it divided by zero",
            0xC000_00FD => {
                "crashed: it ran out of stack, usually a function that calls itself without end"
            }
            0xC000_0135 => "did not start: a DLL it needs was not found",
            0xC000_0139 => "did not start: a DLL it needs is another version",
            0xC000_013A => "was stopped with Ctrl+C or by closing its window",
            0xC000_0142 => "did not start: a DLL it needs failed to load",
            0xC000_0374 => "crashed: it damaged its own memory",
            0xC000_0409 => "aborted: it ended itself after a fatal error",
            _ => return None,
        },
    })
}

/// "0xC0000005", or "signal 11".
fn code_name(code: i64) -> String {
    match code {
        -64..=-1 => format!("signal {}", -code),
        129..=192 => format!("signal {}", code - 128),
        _ => format!("0x{:08X}", code as u32),
    }
}

/// How cargo names a test, as people read it: a documentation test is "FILE - ITEM (line N)".
fn cargo_test(name: &str) -> String {
    match re!(r"^(\S+) - (?:(.+?) )?\(line (\d+)\)(?: - .+)?$").captures(name) {
        Some(c) => {
            let item = c
                .get(2)
                .map_or(String::new(), |i| format!(" {}", i.as_str()));
            format!("doc test{item} ({}:{})", &c[1], &c[3])
        }
        None => name.split(" - ").next().unwrap_or(name).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(lines: &[&str]) -> Run {
        let h = History::default();
        let mut run = Run::new(Path::new("x.log"), Some(1_797_000_000.0));
        for line in lines {
            run.feed(&h, line, false, 1_797_000_001.0);
        }
        run
    }

    #[test]
    fn a_crashed_powershell_step_shows_its_own_error_with_file_and_line() {
        // Real PowerShell 7 output of a build script that threw, colours and all.
        let why = fed(&[
            "\x1b[31;1mException: \x1b[0mC:\\kit\\tools\\build-windows.ps1:25\x1b[0m",
            "\x1b[36;1mLine |\x1b[0m",
            "\x1b[36;1m  25 | \x1b[0m . DE -ne 0) { \x1b[36;1mthrow \"$what failed\"\x1b[0m .",
            "\x1b[36;1m     | \x1b[31;1m               ~~~~~~~~~~~~~~~~~~~~~\x1b[0m",
            "\x1b[36;1m     | \x1b[31;1mSettings check failed (exit code 3). Nothing was built.\x1b[0m",
        ])
        .diagnose()
        .0;
        assert!(why.contains("Settings check failed (exit code 3)"), "{why}");
        assert!(why.contains("build-windows.ps1:25"), "{why}");
        let five = fed(&[
            "Build step failed: no disk space",
            "At C:\\kit\\tools\\pack.ps1:9 char:3",
            "+   throw \"x\"",
        ])
        .diagnose()
        .0;
        assert!(
            five.contains("no disk space") && five.contains("pack.ps1:9"),
            "{five}"
        );
    }

    #[test]
    fn a_node_test_a_python_test_and_a_formatting_check_are_named() {
        let node = fed(&[
            "\u{2716} failing tests:",
            "",
            "test at tests\\pickers.test.mjs:260:1",
            "\u{2716} real core: the quality choice survives a restart (15652.1591ms)",
            "  page.waitForFunction: Timeout 15000ms exceeded.",
            "[check] exit 1",
        ])
        .diagnose()
        .0;
        assert!(
            node.contains("1 test(s) failed")
                && node.contains("the quality choice survives a restart (pickers.test.mjs:260)"),
            "{node}"
        );
        // Node's runner writes TAP when its output is not a console, as under check.py.
        let tap = fed(&[
            "TAP version 13",
            "# Subtest: group",
            "    # Subtest: inner fine",
            "    ok 1 - inner fine",
            "    # Subtest: inner broken",
            "    not ok 2 - inner broken",
            "      ---",
            "      type: 'test'",
            "      location: '/work/a.test.js:7:3'",
            "      failureType: 'testCodeFailure'",
            "      error: |-",
            "        Expected values to be strictly equal:",
            "        ",
            "        1 !== 2",
            "      code: 'ERR_ASSERTION'",
            "      ...",
            "    # Subtest: inner also broken",
            "    not ok 3 - inner also broken",
            "      ---",
            "      location: 'C:\\work\\a.test.js:9:3'",
            "      error: 'boom'",
            "      ...",
            "    1..3",
            "not ok 1 - group",
            "  ---",
            "  type: 'suite'",
            "  location: '/work/a.test.js:5:1'",
            "  failureType: 'subtestsFailed'",
            "  error: '2 subtests failed'",
            "  ...",
            "not ok 2 - later # SKIP not on this system",
            "not ok 3 - plain",
            "1..3",
            "[check] exit 1",
        ]);
        let why = tap.diagnose().0;
        assert!(
            why.contains("3 test(s) failed") && why.contains("First: inner broken (a.test.js:7)"),
            "{why}"
        );
        let lines = tap.key_lines().join("\n");
        assert!(
            lines.contains("FAILED inner also broken (a.test.js:9)")
                && lines.contains("FAILED plain")
                && lines.contains("Expected values to be strictly equal:")
                && lines.contains("boom")
                && !lines.contains("group")
                && !lines.contains("subtests failed"),
            "{lines}"
        );
        let py = fed(&[
            "FAIL: test_every_file_names_the_same_version (test_spine.Versions.test_every_file_names_the_same_version)",
            "AssertionError: Lists differ",
            "FAILED (failures=1)",
        ])
        .diagnose()
        .0;
        assert!(
            py.contains("First: test_every_file_names_the_same_version"),
            "{py}"
        );
        let fmt = fed(&[
            "Diff in \\\\?\\C:\\kit\\app\\tools\\src\\lib.rs:186:",
            " #[tauri::command]",
            "[check] exit 1",
        ])
        .diagnose()
        .0;
        assert!(
            fmt.contains("Formatting is not tidy") && fmt.contains("src/lib.rs:186"),
            "{fmt}"
        );
    }

    #[test]
    fn an_old_rust_compiler_is_said_plainly() {
        let why = fed(&[
            "error: rustc 1.90.0 is not supported by the following packages:",
            "  tauri@2.13.1 requires rustc 1.92",
        ])
        .diagnose()
        .0;
        assert!(
            why.contains("too old") && why.contains("1.90.0") && why.contains("1.92"),
            "{why}"
        );
    }

    #[test]
    fn a_program_that_will_not_start_names_the_installer_start_and_the_way_out() {
        let why = fed(&["The system cannot execute the specified program."]).diagnose();
        assert!(why.0.contains("started by an installer"), "{}", why.0);
        assert!(why.1.contains("Restart Spine"), "{}", why.1);
    }

    #[test]
    fn only_a_rust_log_is_called_rust() {
        // W7: any line starting "error:" used to be shown as "Rust did not compile".
        let plain = fed(&["error: auth failed for user bob"]).diagnose().0;
        assert!(!plain.contains("Rust"), "{plain}");
        assert!(plain.contains("auth failed"), "{plain}");
        for rust in [
            vec!["error[E0308]: mismatched types"],
            vec!["error: expected one of `;`", " --> src/main.rs:3:5"],
            vec![
                "   Compiling serde v1.0.0",
                "error: could not compile `app`",
            ],
        ] {
            let why = fed(&rust).diagnose().0;
            assert!(why.starts_with("Rust did not compile"), "{rust:?}: {why}");
        }
    }

    #[test]
    fn a_failed_test_is_named_when_the_code_compiled() {
        // cargo test: the code compiled, one test failed.  It used to say "Rust did not compile: test failed, ...".
        let why = fed(&[
            "   Compiling spine v0.9.2 (C:\\work\\spine)",
            "    Finished `test` profile [unoptimized + debuginfo] target(s) in 4.20s",
            "     Running unittests src\\main.rs",
            "running 2 tests",
            "test window::tests::fits ... ok",
            "test window::tests::the_mark_is_centred ... FAILED",
            "",
            "failures:",
            "",
            "---- window::tests::the_mark_is_centred stdout ----",
            "thread 'window::tests::the_mark_is_centred' panicked at src/window.rs:2542:9:",
            "the mark is +3.0px from the middle",
            "",
            "failures:",
            "    window::tests::the_mark_is_centred",
            "",
            "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s",
            "",
            "error: test failed, to rerun pass `--bin spine`",
        ])
        .diagnose();
        assert!(!why.0.contains("did not compile"), "{}", why.0);
        assert!(
            why.0.contains("window::tests::the_mark_is_centred"),
            "{}",
            why.0
        );
        assert!(why.0.contains("1 test"), "{}", why.0);
    }

    #[test]
    fn a_compile_error_in_a_test_build_is_still_a_compile_error() {
        let why = fed(&[
            "   Compiling spine v0.9.2 (C:\\work\\spine)",
            "error[E0599]: no method named `ink_per_row` found",
            " --> src\\window.rs:2524:47",
            "error: could not compile `spine` (bin \"spine\" test) due to 1 previous error",
        ])
        .diagnose()
        .0;
        assert!(
            why.starts_with("Rust did not compile: no method named"),
            "{why}"
        );
    }

    #[test]
    fn a_lint_is_not_called_a_compile_error() {
        // Real clippy output, shortened.
        let clippy = fed(&[
            "    Checking clip v0.1.0 (C:\\work\\clip)",
            "error: unneeded `return` statement",
            " --> src\\lib.rs:1:51",
            "  |",
            "  = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.90.0/index.html#needless_return",
            "  = note: `-D clippy::needless-return` implied by `-D warnings`",
            "error: could not compile `clip` (lib) due to 1 previous error",
        ])
        .diagnose()
        .0;
        assert_eq!(
            clippy,
            "Clippy found a problem: unneeded `return` statement (src\\lib.rs:1:51)"
        );
        let rustc = fed(&[
            "   Compiling lint v0.1.0 (C:\\work\\lint)",
            "error: unused variable: `y`",
            " --> src\\lib.rs:1:17",
            "  = note: `-D unused-variables` implied by `-D warnings`",
            "error: could not compile `lint` (lib) due to 1 previous error",
        ])
        .diagnose()
        .0;
        assert!(
            rustc.starts_with("A warning counts as an error here: unused variable: `y`"),
            "{rustc}"
        );
        // A real compile error wins, wherever a lint is printed.
        let both = fed(&[
            "    Checking clip v0.1.0 (C:\\work\\clip)",
            "error[E0425]: cannot find function `missing` in this scope",
            " --> src\\lib.rs:2:30",
            "warning: unneeded `return` statement",
            "  = note: `#[warn(clippy::needless_return)]` on by default",
            "error: could not compile `clip` (lib) due to 1 previous error",
        ])
        .diagnose()
        .0;
        assert!(
            both.starts_with("Rust did not compile: cannot find"),
            "{both}"
        );
    }

    #[test]
    fn a_panic_a_build_script_and_a_link_error_say_what_and_where() {
        for (at, message) in [
            (
                "thread 'main' (15343) panicked at src\\main.rs:1:77:",
                "disk full",
            ),
            ("thread 'main' panicked at src/main.rs:1:77:", "disk full"),
            (
                "thread 'main' panicked at 'disk full', src\\main.rs:1:77",
                "",
            ),
        ] {
            let why = fed(&["     Running `target\\debug\\app.exe`", at, message])
                .diagnose()
                .0;
            assert_eq!(why, "A Rust program panicked: disk full (main.rs:1)");
        }
        let script = fed(&[
            "   Compiling buildrs v0.1.0 (C:\\work\\buildrs)",
            "error: failed to run custom build command for `buildrs v0.1.0 (C:\\work\\buildrs)`",
            "Caused by:",
            "  process didn't exit successfully: `C:\\work\\target\\debug\\build\\buildrs-1\\build-script-build` (exit code: 101)",
            "  --- stderr",
            "  thread 'main' (15416) panicked at build.rs:1:58:",
            "  the SDK folder is missing: set FOO_SDK",
        ])
        .diagnose()
        .0;
        assert_eq!(
            script,
            "The build script of buildrs failed: the SDK folder is missing: set FOO_SDK (build.rs:1)"
        );
        let link = fed(&[
            "   Compiling app v0.1.0 (C:\\work\\app)",
            "error: linking with `link.exe` failed: exit code: 1120",
            "  = note: app.o : error LNK2019: unresolved external symbol not_there referenced in function main",
            "error: could not compile `app` (bin \"app\") due to 1 previous error",
        ])
        .diagnose()
        .0;
        assert!(
            link.starts_with(
                "Rust compiled but did not link: unresolved external symbol not_there"
            ),
            "{link}"
        );
        let held = fed(&[
            "   Compiling app v0.1.0 (C:\\work\\app)",
            "error: failed to remove file `C:\\work\\target\\debug\\app.exe`",
            "Caused by:",
            "  Access is denied. (os error 5)",
        ])
        .diagnose()
        .0;
        assert_eq!(
            held,
            "Cargo could not replace app.exe: it is probably still running."
        );
    }

    #[test]
    fn a_crash_is_said_in_words() {
        let crash = |before: &[&str], how: &str| {
            let last = format!("  process didn't exit successfully: `C:\\work\\target\\debug\\deps\\app-1.exe` ({how})");
            let mut lines = vec!["   Compiling app v0.1.0 (C:\\work\\app)"];
            lines.extend(before);
            lines.extend([
                "error: test failed, to rerun pass `--lib`",
                "Caused by:",
                &last,
            ]);
            fed(&lines).diagnose()
        };
        let all = crash(
            &["running 2 tests"],
            "exit code: 0xc0000005, STATUS_ACCESS_VIOLATION",
        );
        assert_eq!(all.0, "The test program crashed: it used memory that is not its own (0xC0000005, STATUS_ACCESS_VIOLATION).");
        assert!(all.1.contains("--test-threads=1"), "{}", all.1);
        let one = crash(
            &[
                "running 2 tests",
                "test a::fine ... ok",
                "test a::boom ... ",
            ],
            "exit code: 0xc0000005, STATUS_ACCESS_VIOLATION",
        );
        assert!(one.0.ends_with(", in a::boom."), "{}", one.0);
        let deep = crash(
            &["thread 'a::deep' (17145) has overflowed its stack"],
            "signal: 6, SIGABRT: process abort signal",
        );
        assert!(
            deep.0.contains("ran out of stack") && deep.0.ends_with(", in a::deep."),
            "{}",
            deep.0
        );
        let run = fed(&["error: process didn't exit successfully: `\"C:\\my work\\target\\debug\\app.exe\" --fast` (exit code: 0xc0000135, STATUS_DLL_NOT_FOUND)"]);
        assert!(
            run.diagnose()
                .0
                .starts_with("app.exe did not start: a DLL it needs was not found"),
            "{}",
            run.diagnose().0
        );
        // The same codes with no tool to name them: Python shows them unsigned, others negative, and signals elsewhere.
        for (exit, said) in [
            (
                "3221225477",
                "crashed: it used memory that is not its own (0xC0000005)",
            ),
            (
                "-1073741819",
                "crashed: it used memory that is not its own (0xC0000005)",
            ),
            (
                "-11",
                "crashed: it used memory that is not its own (signal 11)",
            ),
            (
                "137",
                "was killed from outside, often because memory ran out (signal 9)",
            ),
        ] {
            let why = fed(&["working", &format!("[check] exit {exit}")])
                .diagnose()
                .0;
            assert_eq!(why, format!("The command {said}."));
        }
        for exit in ["1", "2", "101", "-1", "127"] {
            let why = fed(&["working", &format!("[check] exit {exit}")])
                .diagnose()
                .0;
            assert!(
                why.starts_with("A step stopped with an error"),
                "{exit}: {why}"
            );
        }
    }

    #[test]
    fn documentation_and_should_panic_tests_are_named() {
        let run = fed(&[
            "running 3 tests",
            "test src\\lib.rs - Cart::add (line 2) ... FAILED",
            "test src\\lib.rs - (line 9) - compile fail ... FAILED",
            "test cart::empty - should panic ... FAILED",
            "---- src\\lib.rs - Cart::add (line 2) stdout ----",
            "---- cart::empty stdout ----",
            "test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        ]);
        assert_eq!(
            run.failed_tests,
            [
                "doc test Cart::add (src\\lib.rs:2)",
                "doc test (src\\lib.rs:9)",
                "cart::empty"
            ]
        );
    }

    #[test]
    fn a_crashed_script_shows_its_own_error_with_file_and_line() {
        let py = fed(&[
            "[check] run: python tools\\build.py",
            "Traceback (most recent call last):",
            "  File \"C:\\work\\tools\\build.py\", line 40, in <module>",
            "    main()",
            "  File \"C:\\work\\tools\\build.py\", line 12, in main",
            "    return int(\"x\")",
            "ValueError: invalid literal for int() with base 10: 'x'",
        ])
        .diagnose()
        .0;
        assert_eq!(py, "Python stopped with an error: ValueError: invalid literal for int() with base 10: 'x' (build.py:12)");
        let node = fed(&[
            "node C:\\w\\a.js",
            "Error: boom",
            "    at run (C:\\w\\a.js:3:9)",
            "    at Object.<anonymous> (C:\\w\\a.js:7:1)",
        ])
        .diagnose()
        .0;
        assert_eq!(node, "Node stopped with an error: Error: boom (a.js:3)");
    }

    /// The same, on the error stream, where scripts write theirs.
    fn failed(errors: &[&str], exit: i64) -> Run {
        let h = History::default();
        let mut run = Run::new(Path::new("x.log"), Some(1_797_000_000.0));
        for line in errors {
            run.feed(&h, line, true, 1_797_000_001.0);
        }
        run.feed(&h, &format!("[check] exit {exit}"), false, 1_797_000_001.0);
        run
    }

    #[test]
    fn a_long_python_trace_is_read_to_its_end() {
        let mut lines = vec!["Traceback (most recent call last):".to_string()];
        for n in 1..12 {
            lines.push(format!("  File \"C:\\work\\ship.py\", line {n}, in f"));
            lines.push("    return f(n - 1)".into());
            lines.push("           ^^^^^^^^".into());
        }
        lines.push(
            "  File \"C:\\Programs\\Python311\\Lib\\json\\decoder.py\", line 355, in raw_decode"
                .into(),
        );
        lines.push("    raise JSONDecodeError(\"Expecting value\", s, err.value)".into());
        lines.push("json.decoder.JSONDecodeError: Expecting value: line 1 column 1".into());
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let run = failed(&lines, 1);
        assert_eq!(
            run.diagnose().0,
            "Python stopped with an error: json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (ship.py:11)"
        );
        let shown = run.key_lines();
        assert!(
            shown.last().is_some_and(|l| l.contains("JSONDecodeError")),
            "{shown:?}"
        );
        assert!(!shown.iter().any(|l| l.contains("^^^")), "{shown:?}");
        // The module that is missing is named however long the trace is.
        let mut missing = lines[..34].to_vec();
        missing.push("ModuleNotFoundError: No module named 'left_pad'");
        let why = failed(&missing, 1).diagnose().0;
        assert_eq!(why, "Python is missing the module left_pad.");
        let unread = failed(
            &[
                "  File \"C:\\work\\a.py\", line 1",
                "    x = (1,",
                "        ^",
                "SyntaxError: '(' was never closed",
            ],
            1,
        );
        assert_eq!(
            unread.diagnose().0,
            "Python stopped with an error: SyntaxError: '(' was never closed (a.py:1)"
        );
    }

    #[test]
    fn a_trace_that_was_only_printed_changes_no_verdict() {
        for trace in [
            vec![
                "Traceback (most recent call last):",
                "  File \"a.py\", line 1, in f",
                "ValueError: handled",
            ],
            vec!["Error: handled", "    at run (C:\\w\\a.js:3:9)"],
            vec!["'x' is not recognized as an internal or external command,"],
        ] {
            let run = fed(&[&trace[..], &["5 passed in 1.00s"]].concat());
            assert_eq!(run.verdict_from_log(), State::Passed, "{trace:?}");
        }
    }

    #[test]
    fn an_error_far_above_the_end_gives_way_to_a_later_one() {
        let mut lines = vec![
            "Traceback (most recent call last):",
            "  File \"a.py\", line 1, in f",
            "ValueError: handled",
        ];
        lines.extend(["working"; 60]);
        assert!(failed(&lines, 1).diagnose().0.contains("handled"));
        lines.push("error: disk full");
        let why = failed(&lines, 1).diagnose().0;
        assert_eq!(why, "An error line: disk full");
    }

    #[test]
    fn a_line_that_only_looks_like_pytests_changes_no_verdict_and_no_reason() {
        let line = "ERROR worker.py::run - retrying";
        let run = fed(&[line, "5 passed in 1.00s"]);
        assert_eq!(run.verdict_from_log(), State::Passed);
        assert_eq!(run.tests_failed(), 0);
        assert!(!run.reports_failure());
        let run = failed(
            &[
                "ERROR loader.py - retrying",
                "Traceback (most recent call last):",
                "  File \"C:\\w\\a.py\", line 3, in f",
                "ValueError: bad",
            ],
            1,
        );
        assert_eq!(
            run.diagnose().0,
            "Python stopped with an error: ValueError: bad (a.py:3)"
        );
    }

    #[test]
    fn two_files_that_do_not_load_do_not_swap_their_reasons() {
        let why = |first: &str| {
            fed(&[
                "E   NameError: name 'x' is not defined",
                "E   SyntaxError: invalid syntax",
                first,
                "ERROR t/test_b.py",
                "2 errors in 0.11s",
            ])
            .diagnose()
            .0
        };
        assert_eq!(
            why("ERROR t/test_a.py"),
            "A test file could not be loaded: t/test_a.py"
        );
        assert_eq!(
            why("ERROR t/test_a.py - NameError: name 'x' is not defined"),
            "A test file could not be loaded: t/test_a.py (NameError: name 'x' is not defined)"
        );
    }

    #[test]
    fn a_shells_remark_gives_way_to_a_compilers_error() {
        let h = History::default();
        let run = |errors: &[&str], out: &[&str]| {
            let mut run = Run::new(Path::new("x.log"), Some(1_797_000_000.0));
            for line in errors {
                run.feed(&h, line, true, 1_797_000_001.0);
            }
            for line in out {
                run.feed(&h, line, false, 1_797_000_001.0);
            }
            run.feed(&h, "[check] exit 1", false, 1_797_000_001.0);
            run
        };
        let lost = "'vswhere.exe' is not recognized as an internal or external command,";
        let real = "a.cpp(3): error C2065: 'x': undeclared identifier";
        assert_eq!(run(&[lost], &[real]).diagnose().0, format!("Error: {real}"));
        // The line that only says a command failed is no better reason.
        let repeats =
            "a.targets(5,5): error MSB3073: The command \"vswhere.exe\" exited with code 9009.";
        assert_eq!(
            run(&[lost], &[repeats]).diagnose().0,
            "A program was not found: vswhere.exe"
        );
        let warned =
            "./build.sh: line 5: warning: command substitution: ignored null byte in input";
        assert!(!run(&[warned], &[]).diagnose().0.contains("shell"));
    }

    #[test]
    fn the_lines_shown_belong_to_the_reason_given() {
        let mut lines = vec![
            "error[E0308]: mismatched types",
            "  --> src/lib.rs:3:5",
            "error: could not compile `x` (lib) due to 1 previous error",
            "Traceback (most recent call last):",
        ];
        for _ in 0..5 {
            lines.push("  File \"C:\\w\\build.py\", line 9, in step");
            lines.push("    run(command)");
        }
        lines.push(
            "subprocess.CalledProcessError: Command 'cargo' returned non-zero exit status 101.",
        );
        let run = failed(&lines, 1);
        assert!(run.diagnose().0.starts_with("Rust did not compile"));
        let shown = run.key_lines().join("\n");
        assert!(shown.contains("E0308"), "{shown}");
    }

    #[test]
    fn thousands_of_error_lines_keep_the_first_and_do_not_pile_up() {
        let lines: Vec<String> = (0..3000)
            .map(|n| format!("error: thing {n} broke"))
            .collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let run = failed(&lines, 1);
        assert!(run.context.len() <= CONTEXT);
        assert_eq!(run.diagnose().0, "An error line: thing 0 broke");
    }

    #[test]
    fn a_place_far_above_a_node_error_is_not_its_place() {
        let inside = "    at Module._load (node:internal/modules/cjs/loader:1443:12)";
        let mut lines = vec!["checking src/a.ts:12"];
        lines.extend(["working"; 20]);
        lines.extend(["Error: ENOENT: no such file", inside]);
        assert_eq!(
            failed(&lines, 1).diagnose().0,
            "Node stopped with an error: Error: ENOENT: no such file"
        );
    }

    #[test]
    fn a_library_is_known_wherever_python_is_installed() {
        for library in [
            r"C:\miniconda3\Lib\subprocess.py",
            r"C:\Users\me\anaconda3\envs\web\Lib\subprocess.py",
            r"C:\hostedtoolcache\windows\Python\3.11.9\x64\Lib\subprocess.py",
            r"C:\uv\python\cpython-3.12.4-windows-x86_64-none\Lib\subprocess.py",
            r"C:\Program Files\WindowsApps\PythonSoftwareFoundation.Python.3.11_3.11_x64__q\Lib\subprocess.py",
            "/usr/lib/python3.12/subprocess.py",
        ] {
            let last = format!("  File \"{library}\", line 571, in run");
            let run = failed(
                &[
                    "Traceback (most recent call last):",
                    "  File \"C:\\w\\lib\\a.py\", line 3, in f",
                    &last,
                    "ValueError: bad",
                ],
                1,
            );
            assert!(run.diagnose().0.ends_with("(a.py:3)"), "{library}");
        }
    }

    #[test]
    fn expected_failures_are_not_failed_tests() {
        for (ran, end, counts) in [
            ("Ran 1 test in 0.000s", "OK (expected failures=1)", (1, 0)),
            (
                "Ran 4 tests in 0.000s",
                "FAILED (failures=1, expected failures=2)",
                (4, 1),
            ),
            (
                "Ran 2 tests in 0.000s",
                "FAILED (unexpected successes=1)",
                (2, 1),
            ),
        ] {
            let mut run = failed(&[ran, "", end], 0);
            run.state = State::Ended;
            assert_eq!(run.counts(), counts, "{end}");
        }
    }

    #[test]
    fn a_node_crash_is_named_from_nodes_real_output() {
        // Real output of Node 24, shortened.
        let inside = "    at Module._load (node:internal/modules/cjs/loader:1443:12)";
        for (lines, why) in [
            (
                vec![
                    "node:internal/modules/package_json_reader:301",
                    "  throw new ERR_MODULE_NOT_FOUND(packageName, fileURLToPath(base), null);",
                    "        ^",
                    "",
                    "Error [ERR_MODULE_NOT_FOUND]: Cannot find package 'nopkg' imported from C:\\w\\a.mjs",
                    inside,
                    "    at ModuleJob.syncLink (node:internal/modules/esm/module_job:276:33) {",
                    "  code: 'ERR_MODULE_NOT_FOUND'",
                    "}",
                ],
                "Error [ERR_MODULE_NOT_FOUND]: Cannot find package 'nopkg' imported from C:\\w\\a.mjs",
            ),
            (
                vec![
                    "Error: Cannot find module './missing'",
                    "Require stack:",
                    "- C:\\w\\a.js",
                    inside,
                    inside,
                    "    at Object.<anonymous> (C:\\w\\a.js:4:1)",
                    "    at Module._compile (node:internal/modules/cjs/loader:1929:14) {",
                ],
                "Error: Cannot find module './missing' (a.js:4)",
            ),
            (
                vec![
                    "C:\\w\\a.js:7",
                    "const x = ;",
                    "          ^",
                    "",
                    "SyntaxError: Unexpected token ';'",
                    inside,
                ],
                "SyntaxError: Unexpected token ';' (a.js:7)",
            ),
            (
                vec![
                    "TypeError: x is not a function",
                    "    at C:\\w\\node_modules\\lib\\i.js:2:3",
                    "    at async file:///C:/w/a.mjs:9:1",
                ],
                "TypeError: x is not a function (a.mjs:9)",
            ),
        ] {
            let run = failed(&[&lines[..], &["", "Node.js v24.20.0"]].concat(), 1);
            assert_eq!(
                run.diagnose().0,
                format!("Node stopped with an error: {why}")
            );
            assert!(!run.key_lines().is_empty());
        }
        // The same first line in a Java trace is not Node's.
        let java = failed(&["Error: boom", "    at app.Main.run(Main.java:12)"], 1);
        assert!(!java.diagnose().0.contains("Node"));
    }

    #[test]
    fn a_failing_command_in_powershell_is_named() {
        let seven = failed(
            &[
                "\x1b[31;1mGet-Item: \x1b[0mC:\\w\\run.ps1:2\x1b[0m",
                "\x1b[36;1mLine |\x1b[0m",
                "\x1b[36;1m   2 | \x1b[0m \x1b[36;1mGet-Item C:\\nofile\\x\x1b[0m",
                "\x1b[36;1m     | \x1b[31;1m ~~~~~~~~~~~~~~~~~~~~\x1b[0m",
                "\x1b[36;1m     | \x1b[31;1mCannot find path 'C:\\nofile\\x' because it does not exist.\x1b[0m",
            ],
            1,
        );
        assert_eq!(
            seven.diagnose().0,
            "PowerShell stopped with an error: Cannot find path 'C:\\nofile\\x' because it does not exist. (run.ps1:2)"
        );
        // Windows PowerShell breaks a long message, and leaves the space at the break.
        let five = failed(
            &[
                "something before it",
                "nosuch : The term 'nosuch' is not recognized as the name of a ",
                "cmdlet. Check the spelling of the name.",
                "At C:\\w\\run.ps1:1 char:1",
                "+ nosuch",
                "    + FullyQualifiedErrorId : CommandNotFoundException",
            ],
            1,
        );
        assert_eq!(
            five.diagnose().0,
            "PowerShell stopped with an error: nosuch : The term 'nosuch' is not recognized as the name of a cmdlet. Check the spelling of the name. (run.ps1:1)"
        );
    }

    #[test]
    fn a_program_that_is_not_there_is_named() {
        let cmd = failed(
            &[
                "'tsc' is not recognized as an internal or external command,",
                "operable program or batch file.",
            ],
            1,
        );
        assert_eq!(cmd.diagnose().0, "A program was not found: tsc");
        let bash = failed(&["bash: line 1: tsc: command not found"], 127).diagnose();
        assert_eq!(bash.0, "A shell command stopped: tsc: command not found");
        assert!(bash.1.contains("PATH"), "{}", bash.1);
        let script = failed(&["/c/my work/go.sh: line 3: tsc: command not found"], 127).diagnose();
        assert_eq!(
            script.0,
            "A shell script stopped: tsc: command not found (go.sh:3)"
        );
    }

    #[test]
    fn tests_of_the_same_name_or_beginning_are_each_counted() {
        let run = failed(
            &[
                "FAIL: test_add_two (test_u.A.test_add_two)",
                "FAIL: test_add (test_u.A.test_add)",
                "FAIL: test_add (test_u.A.test_add) (i=2)",
                "FAIL: test_add (test_u.B.test_add)",
                "Ran 9 tests in 0.001s",
                "FAILED (failures=4, skipped=2)",
            ],
            1,
        );
        assert_eq!(
            run.failed_tests,
            ["test_add_two", "test_add", "test_add (B)"]
        );
    }

    #[test]
    fn a_finished_run_shows_its_runners_own_totals() {
        for (lines, ran, bad) in [
            (vec!["Ran 9 tests in 0.1s", "OK (skipped=2)"], 7, 0),
            (
                vec!["Ran 9 tests in 0.1s", "FAILED (failures=1, errors=2)"],
                9,
                3,
            ),
            (
                vec!["..s.F [100%]", "1 failed, 3 passed, 1 skipped in 0.10s"],
                4,
                1,
            ),
            (vec!["# tests 5", "# pass 3", "# fail 2"], 5, 2),
            (
                vec!["Tests:       1 failed, 2 skipped, 4 passed, 7 total"],
                5,
                1,
            ),
            (vec!["      Tests  1 failed | 4 passed (5)"], 5, 1),
            (
                vec![
                    "test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out",
                    "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out",
                ],
                7,
                1,
            ),
        ] {
            let run = fed(&[&lines[..], &["[check] exit 1"]].concat());
            let said = run.snapshot(&History::default(), 1_797_000_002.0);
            assert_eq!(said["tests"]["done"], ran, "{lines:?}");
            assert_eq!(said["tests"]["failed"], bad, "{lines:?}");
        }
    }

    #[test]
    fn a_broken_setup_and_a_file_that_does_not_load_are_named() {
        let setup = fed(&[
            "E       RuntimeError: no db",
            "ERROR t/test_fix.py::test_a - RuntimeError: no db",
            "1 error in 0.08s",
            "[check] exit 1",
        ]);
        assert_eq!(
            setup.diagnose().0,
            "1 test(s) failed. First: t/test_fix.py::test_a"
        );
        let load = fed(&[
            "E     File \"C:\\w\\t\\test_syn.py\", line 1",
            "E   SyntaxError: invalid syntax",
            "ERROR t/test_syn.py",
            "!!!!!!!!!!!!! Interrupted: 1 error during collection !!!!!!!!!!!!!",
            "1 error in 0.18s",
            "[check] exit 2",
        ]);
        assert_eq!(
            load.diagnose().0,
            "A test file could not be loaded: t/test_syn.py (SyntaxError: invalid syntax)"
        );
        assert_eq!(
            load.snapshot(&History::default(), 1_797_000_002.0)["tests"]["failed"],
            0
        );
        let module = fed(&[
            "E   ModuleNotFoundError: No module named 'left_pad'",
            "ERROR t/test_imp.py",
            "1 error in 0.18s",
            "[check] exit 2",
        ]);
        assert_eq!(
            module.diagnose().0,
            "Python is missing the module left_pad."
        );
    }

    #[test]
    fn a_chained_python_error_shows_the_last_one() {
        let why = fed(&[
            "Traceback (most recent call last):",
            "  File \"C:\\w\\a.py\", line 3, in first",
            "KeyError: 'x'",
            "",
            "During handling of the above exception, another exception occurred:",
            "",
            "Traceback (most recent call last):",
            "  File \"C:\\w\\a.py\", line 9, in second",
            "RuntimeError: gave up",
        ])
        .diagnose()
        .0;
        assert_eq!(
            why,
            "Python stopped with an error: RuntimeError: gave up (a.py:9)"
        );
    }

    #[test]
    fn another_tools_words_do_not_interrupt_a_build_with_steps() {
        let run = fed(&["=== Building ===", "fatal: not a git repository"]);
        assert!(run.pending.iter().all(|p| p.severity == "warning"));
    }

    #[test]
    fn a_wrapped_command_reports_them_at_once() {
        let run = fed(&[
            "[check] run: typecheck",
            "src/a.ts(1,1): error TS2322: wrong",
        ]);
        assert!(run.pending.iter().any(|p| p.severity == "error"));
    }

    #[test]
    fn step_times_follow_the_planned_order() {
        let h = History::default();
        let mut run = Run::new(Path::new("x.log"), Some(1_797_000_000.0));
        run.plan = vec!["compile".into(), "tests".into(), "package".into()];
        run.feed(&h, "[time] compile: 0:12", false, 1_797_000_001.0);
        assert_eq!(run.current_stage_in(&h), "tests");
    }

    #[test]
    fn words_inside_a_wrapped_run_do_not_end_it() {
        let run = fed(&[
            "[check] run: t",
            "[check] receipt",
            "Done: inner",
            "[check] exit 0",
            "FullyQualifiedErrorId",
        ]);
        assert_eq!(run.state, State::Running);
    }

    #[test]
    fn a_log_is_a_pass_only_when_it_ends_clean() {
        assert_eq!(
            fed(&["5 passed in 1.00s"]).verdict_from_log(),
            State::Passed
        );
        assert_eq!(
            fed(&["2 passed, 1 error in 1.00s"]).verdict_from_log(),
            State::Stopped
        );
        assert_eq!(
            fed(&["5 passed in 1.00s", "starting the next thing"]).verdict_from_log(),
            State::Ended
        );
    }

    #[test]
    fn an_error_only_summary_is_never_a_pass() {
        assert_eq!(
            fed(&["==== 1 error in 0.50s ====", "Done: all good"]).state,
            State::Unsure
        );
        assert_eq!(
            fed(&["4 passed in 1.00s", "1 error in 0.50s"]).verdict_from_log(),
            State::Stopped
        );
    }

    #[test]
    fn a_swallowed_compile_error_is_never_a_pass() {
        let run = fed(&["error[E0308]: mismatched types"]);
        assert!(run.saw_failure);
        assert!(!fed(&["Compiling x v1.0.0", "Finished"]).saw_failure);
    }

    #[test]
    fn harmless_error_words_do_not_fail_a_run() {
        for line in [
            "prog: error: the following arguments are required",
            "fatal: not a git repository",
            "error: expected by this test",
            "    + FullyQualifiedErrorId : NativeCommandError",
        ] {
            assert!(!fed(&[line]).saw_failure, "{line}");
        }
        assert_eq!(
            fed(&["error[E0308]: mismatched types", "Done: build finished"]).state,
            State::Unsure
        );
    }

    #[test]
    fn smoke_and_tool_failures_still_count() {
        for line in [
            "FAIL  window opens",
            "make: *** [all] Error 2",
            "panic: boom",
        ] {
            assert!(fed(&[line]).saw_failure, "{line}");
        }
        // Expected words inside a build with steps stay a warning.
        assert!(!fed(&["=== Building ===", "npm ERR! expected"]).saw_failure);
    }

    #[test]
    fn an_unfinished_last_line_is_not_a_clean_end() {
        let mut run = fed(&["5 passed in 1.00s"]);
        assert_eq!(run.verdict_from_log(), State::Passed);
        run.out.partial = b"Traceback".to_vec();
        assert_eq!(run.verdict_from_log(), State::Ended);
    }

    #[test]
    fn done_after_a_failed_test_is_not_a_pass() {
        assert_eq!(
            fed(&["FAILED tests/a.py::t - boom", "Done: all good"]).state,
            State::Unsure
        );
    }

    #[test]
    fn the_wrappers_log_name_alone_promises_a_receipt() {
        let run = Run::new(
            Path::new("check-20261216-010203-0123456789abcdef.log"),
            Some(1.0),
        );
        assert!(run.receipted);
    }

    #[test]
    fn a_utf16_log_reads_as_lines() {
        let path = std::env::temp_dir().join(format!("spine-utf16-{}.log", std::process::id()));
        let bytes: Vec<u8> = "\u{feff}one \u{4e2d}\r\ntwo\r\nhalf"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(std::fs::write(&path, bytes).is_ok());
        let mut tail = Tail::new(path.clone());
        assert_eq!(
            tail.read(),
            vec!["one \u{4e2d}".to_string(), "two".to_string()]
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_run_without_steps_still_shows_activity() {
        let run = fed(&[
            "[check] run: search",
            "collected 4 items",
            "tests/a.py::one PASSED [ 25%]",
            "tests/a.py::two FAILED [ 50%]",
        ]);
        assert_eq!(run.counter(), "2 of 4 tests");
        assert_eq!(run.test_percent(), 50);
        assert_eq!(run.last_line, "tests/a.py::two FAILED [ 50%]");
    }

    #[test]
    fn a_done_line_passes_the_run() {
        let run = fed(&["[time] compile: 0:12", "Done: all good"]);
        assert_eq!(run.state, State::Passed);
    }

    // ---- the outside reviews' watched-log findings (R3) -------------------------------------------------------------

    /// A real file for a watched log, written to in steps like a build would.
    struct Scratch {
        dir: PathBuf,
        run: Run,
        h: History,
        at: f64,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("spine-r3-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let run = Run::new(&dir.join("build.log"), Some(1_797_000_000.0));
            Scratch {
                dir,
                run,
                h: History::default(),
                at: 1_797_000_001.0,
            }
        }
        fn put(&self, file: &str, text: &str, append: bool) {
            use std::io::Write;
            let path = self.dir.join(file);
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(append)
                .truncate(!append)
                .open(path)
                .unwrap();
            f.write_all(text.as_bytes()).unwrap();
        }
        fn out(&mut self, text: &str) -> &mut Scratch {
            self.put("build.log", text, true);
            self
        }
        fn err(&mut self, text: &str) -> &mut Scratch {
            self.put("build.err", text, true);
            self
        }
        fn read(&mut self) -> State {
            self.at += 1.0;
            self.run.read(&self.h, self.at);
            self.run.state
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn done_failed_is_not_success() {
        let mut s = Scratch::new("done-failed");
        s.out("[time] compile: 0:12\npackage cancelled\nDone: FAILED\n");
        assert_ne!(s.read(), State::Passed);
    }

    #[test]
    fn a_failure_after_done_takes_the_pass_back() {
        // In the same read, and in a later one.
        let mut s = Scratch::new("later-failure");
        s.out("preparing package\nDone: prepare\nFAILED tests/test_pack.py::test_zip - missing archive\n");
        assert_ne!(s.read(), State::Passed);
        let mut s = Scratch::new("later-failure-2");
        s.out("preparing package\nDone: prepare\n");
        assert_eq!(s.read(), State::Passed);
        s.out("FAILED tests/test_pack.py::test_zip - missing archive\n");
        assert_ne!(s.read(), State::Passed);
        assert!(
            std::mem::take(&mut s.run.revoked),
            "the monitor is told to say it again"
        );
    }

    #[test]
    fn an_error_on_stderr_beats_the_stdout_footer() {
        let mut s = Scratch::new("stderr-late");
        s.out("compile started\nchecking artifacts\nDone: build finished\n");
        s.err("error[E0308]: mismatched types\n");
        assert_ne!(s.read(), State::Passed);
    }

    #[test]
    fn two_invocations_in_one_file_do_not_share_the_first_verdict() {
        let mut s = Scratch::new("two-runs");
        s.out("run A\n1 passed in 0.10s\n");
        s.read();
        s.run.state = s.run.verdict_from_log(); // what the monitor does when the log goes quiet
        assert_eq!(s.run.state, State::Passed);
        s.out("run B\n1 failed in 0.10s\n");
        assert_ne!(s.read(), State::Passed);
    }

    #[test]
    fn a_copied_exit_line_does_not_end_a_run() {
        let run = fed(&[
            "loading an older transcript",
            "[check] exit 0 from the previous build",
            "current tests still running",
        ]);
        assert_eq!(run.state, State::Running);
    }

    #[test]
    fn a_field_name_is_not_a_powershell_error() {
        let run = fed(&[
            "rendering diagnostic documentation",
            "Field name: FullyQualifiedErrorId",
            "1 passed in 0.10s",
        ]);
        assert_eq!(run.state, State::Running);
        assert!(!run.saw_failure);
        assert!(fed(&["    + FullyQualifiedErrorId : PathNotFound,Get-Item"]).saw_failure);
    }

    #[test]
    fn a_banner_does_not_excuse_a_real_failure_before_done() {
        assert_ne!(
            fed(&["=== Building ===", "BUILD FAILED", "Done: build finished"]).state,
            State::Passed
        );
        // A step that finished after the words shows they were only output.
        assert_eq!(
            fed(&[
                "[time] compile: 0:01",
                "npm ERR! expected, on purpose",
                "[time] tests: 0:02",
                "Done: ok"
            ])
            .state,
            State::Passed
        );
    }

    #[test]
    fn a_count_in_prose_is_not_a_result() {
        let run = fed(&[
            "starting test environment",
            "environment aborted before collection",
            "Previous run: 28 passed in 1.20s",
        ]);
        assert_eq!(run.verdict_from_log(), State::Ended);
    }

    #[test]
    fn one_passed_test_of_twelve_is_not_a_pass() {
        let run = fed(&[
            "collected 12 items",
            "tests/test_a.py::test_one PASSED [  8%]",
            "1 passed in 0.10s",
        ]);
        assert_eq!(run.verdict_from_log(), State::Ended);
        let all = fed(&[
            "collected 4 items / 1 deselected / 3 selected",
            "3 passed, 1 deselected in 0.10s",
        ]);
        assert_eq!(all.verdict_from_log(), State::Passed);
    }

    #[test]
    fn a_failed_summary_survives_fifty_later_ones() {
        let mut lines = vec!["1 failed in 0.01s".to_string()];
        lines.extend((0..60).map(|i| format!("1 passed in 0.{i:02}s")));
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(fed(&lines).verdict_from_log(), State::Stopped);
    }

    #[test]
    fn failure_marks_after_a_timing_line_still_count() {
        let run = fed(&[
            "[time] tests: 0:12",
            "running integration suite",
            "..F. [100%]",
            "Done: build finished",
        ]);
        assert_ne!(run.state, State::Passed);
    }

    #[test]
    fn a_heading_does_not_make_a_test_log_a_build() {
        let run = fed(&[
            "=== tests ===",
            "tests/test_a.py::test_ok PASSED [100%]",
            "1 passed in 0.10s",
        ]);
        assert!(!run.timed());
        assert_eq!(run.verdict_from_log(), State::Passed);
    }

    #[test]
    fn a_finished_unittest_run_is_a_pass() {
        let ok = fed(&[
            "----------------------------------------------------------------------",
            "Ran 1 test in 0.001s",
            "",
            "OK",
        ]);
        assert_eq!(ok.verdict_from_log(), State::Passed);
        let bad = fed(&["Ran 2 tests in 0.001s", "FAILED (failures=1)"]);
        assert_eq!(bad.verdict_from_log(), State::Stopped);
        assert_eq!(
            fed(&["Ran 1 test in 0.001s"]).verdict_from_log(),
            State::Ended
        );
        assert_eq!(
            fed(&["Ran 2 tests in 0.001s", "OK (skipped=2)"]).verdict_from_log(),
            State::Ended
        );
    }

    #[test]
    fn colour_and_progress_frames_do_not_hide_an_error() {
        let run = fed(&[
            "compiling",
            "\u{1b}[31merror[E0308]: mismatched types\u{1b}[0m",
            "1 passed in 0.10s",
        ]);
        assert_eq!(run.verdict_from_log(), State::Stopped);
        let mut s = Scratch::new("cr");
        s.out("building module\r\nprogress 80%\rBUILD FAILED\r\n1 passed in 0.10s\r\n");
        s.read();
        assert_eq!(s.run.verdict_from_log(), State::Stopped);
    }

    #[test]
    fn a_wide_banner_is_still_a_summary() {
        let wide = format!("{0} 1 passed in 0.10s {0}", "=".repeat(205));
        let run = fed(&[
            "collected 1 item",
            "tests/test_a.py::test_ok PASSED [100%]",
            &wide,
        ]);
        assert_eq!(run.verdict_from_log(), State::Passed);
    }

    #[test]
    fn a_line_that_was_dropped_for_size_never_proves_a_clean_end() {
        let mut s = Scratch::new("long");
        s.out("starting first stage\n1 passed in 0.10s\n");
        s.out(&format!("error[E0308]: {}", "x".repeat(1_000_001)));
        s.read();
        assert_eq!(s.run.verdict_from_log(), State::Ended);
    }

    #[test]
    fn a_wide_log_cut_inside_a_character_keeps_its_alignment() {
        let path = std::env::temp_dir().join(format!("spine-wide-{}.log", std::process::id()));
        let mut units: Vec<u16> = vec![0xFEFF];
        units.extend("mail queue\r\n".encode_utf16());
        units.push(u16::from(b'F'));
        units.extend(std::iter::repeat_n(u16::from(b'x'), 500_000));
        units.push(u16::from(b'M'));
        let mut bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        bytes.pop(); // the writer has put down only the first byte of the "M"
        std::fs::write(&path, &bytes).unwrap();
        let mut tail = Tail::new(path.clone());
        assert_eq!(tail.read(), vec!["mail queue".to_string()]);
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let rest: Vec<u8> = std::iter::once(0u8)
            .chain("AILED packet\r\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        f.write_all(&rest).unwrap();
        let more = tail.read();
        assert!(more.iter().all(|l| !l.starts_with("FAILED")), "{more:?}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_log_started_over_does_not_inherit_the_old_failure() {
        let mut s = Scratch::new("restart");
        s.out("old run compiling several components\nerror[E0308]: mismatched types\n");
        s.read();
        s.put("build.log", "1 passed in 0.10s\n", false);
        s.read();
        assert_eq!(s.run.verdict_from_log(), State::Passed);
    }

    #[test]
    fn an_old_error_file_is_not_this_runs() {
        let mut s = Scratch::new("stale-err");
        s.err("FAILED tests/test_old.py::test_a\n");
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(s.dir.join("build.err"))
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        s.run = Run::new(&s.dir.join("build.log"), Some(text::now()));
        s.out("collected 1 item\n1 passed in 0.10s\n");
        s.read();
        assert_eq!(s.run.verdict_from_log(), State::Passed);
    }

    #[test]
    fn a_wall_clock_jump_does_not_change_how_long_a_log_was_quiet() {
        let mut s = Scratch::new("clockjump");
        s.out("preparation\n");
        s.read();
        s.out("more output\n");
        s.at = text::now();
        s.read();
        let steady = s.run.silence(text::now());
        assert!(steady < 5.0, "just grew: {steady}");
        // The PC's clock jumps a day forward, then a day back: the log was not quiet for a day, nor is it from the future.
        let day = 86_400.0;
        assert!(s.run.silence(text::now() + day) < 5.0, "forward jump");
        assert!(s.run.silence(text::now() - day) < 5.0, "backward jump");
        // Before the first look only the wall clock exists, and a quiet log is then judged by it.
        s.run.pretend_quiet(300.0);
        assert!(s.run.silence(text::now()) >= 299.0);
    }

    #[test]
    fn live_growth_is_never_aged_by_an_old_file_time() {
        let mut s = Scratch::new("growth");
        s.out("preparation\n");
        s.read();
        s.out("starting tests\n1 passed in 0.10s\n");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(240);
        std::fs::File::options()
            .write(true)
            .open(s.dir.join("build.log"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        s.at = text::now();
        s.read();
        assert!(
            s.run.last_output >= s.at - 1.0,
            "{} vs {}",
            s.run.last_output,
            s.at
        );
    }

    #[test]
    fn a_big_backlog_is_not_judged_before_it_is_read() {
        let mut s = Scratch::new("backlog");
        let pad = "p".repeat(3_999_981);
        s.out(&format!(
            "{pad}\n1 passed in 0.10s\nerror[E0308]: mismatched types\n"
        ));
        s.read();
        assert!(s.run.unread(), "bytes are still waiting");
        s.read();
        assert!(!s.run.unread());
    }

    #[test]
    fn a_file_written_over_with_the_same_size_is_a_new_run() {
        let mut s = Scratch::new("same-size");
        s.out("run A\n1 passed in 0.10s\n");
        s.read();
        s.run.state = s.run.verdict_from_log();
        assert_eq!(s.run.state, State::Passed);
        s.put("build.log", "run B\n1 failed in 0.10s\n", false);
        s.read();
        assert_eq!(s.run.verdict_from_log(), State::Stopped);
    }

    #[test]
    fn a_longer_file_written_over_is_a_new_run_and_keeps_its_identity() {
        let mut s = Scratch::new("longer");
        s.out("run A\n1 passed in 0.10s\n");
        s.read();
        s.run.state = s.run.verdict_from_log();
        let created = s.run.created;
        s.put(
            "build.log",
            "error[E0308]: mismatched types\nrun B has more text than run A had\n2 passed in 0.10s\n",
            false,
        );
        s.read();
        assert_eq!(s.run.created, created);
        assert!(s.run.reports_failure());
        assert_eq!(s.run.verdict_from_log(), State::Stopped);
    }

    #[test]
    fn a_banner_log_with_another_tools_failure_is_never_a_pass() {
        let run = fed(&["=== Tests ===", "error TS2322: bad", "5 passed in 1.00s"]);
        assert_ne!(run.verdict_from_log(), State::Passed);
        let run = fed(&[
            "=== Build ===",
            "npm ERR! code ELIFECYCLE",
            "5 passed in 1.00s",
        ]);
        assert_ne!(run.verdict_from_log(), State::Passed);
    }

    #[test]
    fn a_receipt_that_is_cut_is_not_ready() {
        let s = Scratch::new("receipt");
        s.put("build.done", "{}", false);
        assert!(!s.run.receipt_ready());
        s.put("build.done", r#"{"exit":0,"out":10,"err":0}"#, false);
        assert!(s.run.receipt_ready());
    }

    #[test]
    fn a_line_of_data_is_not_a_set_of_failed_tests() {
        let run = fed(&["printing 16-bit mask", "FFFF", "1 passed in 0.10s"]);
        assert_eq!(run.verdict_from_log(), State::Passed);
        assert!(fed(&["..F. [100%]"]).tests_failed() > 0);
    }

    #[test]
    fn two_sessions_in_one_log_need_two_results() {
        let run = fed(&[
            "==== test session starts ====",
            "==== test session starts ====",
            "test_a.py::test_a PASSED [ 20%]",
            "==== 1 passed in 0.10s ====",
        ]);
        assert_eq!(run.verdict_from_log(), State::Ended);
    }

    #[test]
    fn the_wrappers_own_header_is_not_the_commands_output() {
        let run = fed(&[
            "[check] run: build: error TS1234",
            "[check] pid 5",
            "[check] title build: error TS1234",
            "[check] receipt",
        ]);
        assert!(!run.saw_failure);
        let run = fed(&["[check] receipt", "error TS1234: real"]);
        assert!(run.saw_failure);
    }

    #[test]
    fn real_passing_logs_still_pass() {
        let pytest_v = [
            "==== test session starts ====",
            "platform win32 -- Python 3.11",
            "collected 3 items",
            "tests/a.py::one PASSED [ 33%]",
            "tests/a.py::two PASSED [ 66%]",
            "tests/a.py::three PASSED [100%]",
            "",
            "==== 3 passed in 0.50s ====",
        ];
        assert_eq!(fed(&pytest_v).verdict_from_log(), State::Passed);
        assert_eq!(
            fed(&[".. [100%]", "2 passed in 0.01s"]).verdict_from_log(),
            State::Passed
        );
        assert_eq!(
            fed(&[
                "running 5 tests",
                "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
            ])
            .verdict_from_log(),
            State::Passed
        );
        assert_eq!(
            fed(&[
                "[time] compile: 0:05",
                "[time] tests: 0:08",
                "[time] package: 0:03",
                "Done: build finished"
            ])
            .state,
            State::Passed
        );
        assert_eq!(
            fed(&[
                "=== Building ===",
                "[time] compile: 0:05",
                "Compiling x v1.0.0",
                "warning: unused import",
                "Done: build finished"
            ])
            .state,
            State::Passed
        );
        assert_eq!(
            fed(&[
                "collecting ... collected 4 items",
                "...F [100%]",
                "==== 3 passed, 1 failed in 0.10s ===="
            ])
            .verdict_from_log(),
            State::Stopped
        );
        assert_eq!(
            fed(&[
                "collected 3 items",
                "...  [100%]",
                "==== 2 passed, 1 skipped, 2 warnings in 0.10s ===="
            ])
            .verdict_from_log(),
            State::Passed
        );
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Running,
    Passed,
    Stopped,
    Ended,
    /// Exit code 0, but something says the tests did not all pass or run.
    Unsure,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Passed => "passed",
            State::Stopped => "stopped",
            State::Ended => "ended",
            State::Unsure => "unsure",
        }
    }
}

/// Something to put in the incident log.
#[derive(Default, Clone)]
pub struct Problem {
    pub category: String,
    pub severity: String,
    pub reason: String,
    pub next: String,
    pub step: String,
    pub lines: Vec<String>,
    /// Set when an earlier incident of this category turned out harmless.
    pub resolve: Option<String>,
}

/// Reads only what was added, and closes the file again at once so a build can always delete it.
pub struct Tail {
    pub path: PathBuf,
    pub offset: u64,
    partial: Vec<u8>,
    /// The file starts with a UTF-16 mark: Some(true) for big endian.
    wide: Option<bool>,
    /// The file was replaced by a shorter one since the last look: what follows is a new run.
    pub restarted: bool,
    /// A line too long to keep was dropped: nothing after it can prove the output ended clean.
    pub lost: bool,
    /// Still inside the end of a line that was dropped.
    skipping: bool,
    /// A fingerprint of the last bytes read: a same-size file with other bytes was written over.
    mark: u64,
}

/// A progress bar redraws its line with a bare carriage return: each redraw is a line of its own.
fn frames(text: String) -> Vec<String> {
    if text.contains('\r') {
        text.split('\r').map(str::to_string).collect()
    } else {
        vec![text]
    }
}

fn powershell_error(line: &str) -> bool {
    re!(POWERSHELL_ERROR).is_match(line) && !line.contains("NativeCommandError")
}

fn decode(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw).replace('\0', "");
    s.trim_start_matches('\u{feff}')
        .trim_end_matches('\r')
        .to_string()
}

impl Tail {
    fn new(path: PathBuf) -> Self {
        Tail {
            path,
            offset: 0,
            partial: Vec::new(),
            wide: None,
            restarted: false,
            lost: false,
            skipping: false,
            mark: 0,
        }
    }

    /// The last few bytes before the read position, as one number.
    fn fingerprint(&self) -> Option<u64> {
        let want = self.offset.min(256);
        let mut bytes = vec![0u8; want as usize];
        let read = std::fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset - want))?;
            f.read_exact(&mut bytes)
        });
        if read.is_err() {
            return None;
        }
        Some(bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        }))
    }

    /// Bytes that are in the file and not read yet.
    pub fn unread(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|m| m.len() > self.offset)
    }

    /// What is in the file now belongs to someone else: only what is written from here on counts.
    fn skip_to_end(&mut self) {
        self.offset = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        self.mark = self.fingerprint().unwrap_or(0);
    }

    fn read(&mut self) -> Vec<String> {
        let Ok(size) = std::fs::metadata(&self.path).map(|m| m.len()) else {
            return vec![];
        };
        // Shorter, or the bytes already read changed (even if it is now longer): written over, a new run.
        // A fingerprint that cannot be read this time (a sharing violation) is no evidence of anything.
        if size < self.offset
            || (self.offset > 0 && self.fingerprint().is_some_and(|f| f != self.mark))
        {
            self.offset = 0;
            self.partial.clear();
            self.wide = None;
            self.lost = false;
            self.skipping = false;
            self.restarted = true;
        }
        if size == self.offset {
            return vec![];
        }
        let mut data = std::mem::take(&mut self.partial);
        let got = std::fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset))?;
            f.take(4_000_000).read_to_end(&mut data)
        });
        self.offset += got.unwrap_or(0) as u64;
        if let Some(f) = self.fingerprint() {
            self.mark = f;
        }
        if self.offset == data.len() as u64 && data.len() >= 2 {
            self.wide = match data[..2] {
                [0xFF, 0xFE] => Some(false),
                [0xFE, 0xFF] => Some(true),
                _ => None,
            };
        }
        let Some(big) = self.wide else {
            let mut lines: Vec<&[u8]> = data.split(|&b| b == b'\n').collect();
            self.partial = lines.pop().unwrap_or_default().to_vec();
            if self.skipping {
                if lines.is_empty() {
                    self.partial.clear(); // still the end of the dropped line
                } else {
                    lines.remove(0);
                    self.skipping = false;
                }
            }
            // A "line" with no end in sight (a binary file, a runaway progress bar) must not grow for ever.
            if self.partial.len() > 1_000_000 {
                self.partial.clear();
                self.lost = true;
                self.skipping = true;
            }
            return lines.into_iter().flat_map(|l| frames(decode(l))).collect();
        };
        // Two bytes to a unit: split after the last whole line break and keep the rest for next time.
        let unit = |p: &[u8]| {
            if big {
                u16::from_be_bytes([p[0], p[1]])
            } else {
                u16::from_le_bytes([p[0], p[1]])
            }
        };
        let end = data
            .chunks_exact(2)
            .rposition(|p| unit(p) == 10)
            .map_or(0, |i| (i + 1) * 2);
        self.partial = data.split_off(end);
        let units: Vec<u16> = data.chunks_exact(2).map(unit).collect();
        let text = String::from_utf16_lossy(&units);
        let mut lines: Vec<String> = text
            .split_terminator('\n')
            .map(|l| {
                l.trim_start_matches('\u{feff}')
                    .trim_end_matches('\r')
                    .to_string()
            })
            .collect();
        if self.skipping && !lines.is_empty() {
            lines.remove(0);
            self.skipping = false;
        }
        // Too long to keep: drop it, but keep the one stray byte of a half-written character, so the rest lines up.
        if self.partial.len() > 1_000_000 || (self.skipping && self.partial.len() > 1) {
            let stray = self.partial.len() % 2;
            self.partial = self.partial.split_off(self.partial.len() - stray);
            self.lost = true;
            self.skipping = true;
        }
        lines.into_iter().flat_map(frames).collect()
    }

    /// The unfinished last line, when the writer has said it is done.
    fn rest(&mut self) -> Option<String> {
        let left = std::mem::take(&mut self.partial);
        (!left.is_empty() && self.wide.is_none()).then(|| decode(&left))
    }
}

#[derive(Default)]
pub struct Outlook {
    pub current: String,
    pub in_stage: f64,
    pub left: f64,
    pub low: f64,
    pub high: f64,
    pub unknown: Vec<String>,
    pub over: String,
    pub usual: Option<f64>,
}

pub struct Run {
    pub path: PathBuf,
    pub out: Tail,
    err: Tail,
    pub created: f64,
    pub id: String,
    pub kind: &'static str,
    pub backlog: bool,
    /// Finished step times, in the order they were printed.
    pub times: Vec<(String, f64)>,
    stage_start: Option<f64>,
    pub state: State,
    pub ended: Option<f64>,
    pub last_output: f64,
    pub done: usize,
    pub bad: usize,
    pub partial_done: usize,
    partial_bad: usize,
    percent: u32,
    failed_tests: Vec<String>,
    /// The first place `cargo fmt --check` wants changed, "file:line".
    fmt_diff: Option<String>,
    /// The first rustc or clippy error is being read; and, once its notes say so, that it is a lint made an error.
    first_error: Option<bool>,
    lint: Option<&'static str>,
    /// A cargo test whose line is still open: with one test at a time, the one that is running.
    test_open: Option<String>,
    /// A script's own error, followed on each stream (output, errors) by itself.
    crash: [Tracker; 2],
    /// What the test runners said at their end.
    tally: Tally,
    /// pytest's "ERROR ..." lines, until its closing line says that they are pytest's: any program can print such a line.
    pytest_errors: Vec<String>,
    /// The first pytest file that could not be loaded, and why when that is known.
    not_loaded: Option<(String, String)>,
    /// unittest's full names of the tests that failed: two classes may have a test of the same name.
    unit_failed: Vec<String>,
    /// What the command ended with, from its receipt.
    exit_code: Option<i64>,
    /// A Node test's "test at file:line" line, kept until the name that follows it.
    node_at: Option<String>,
    /// Node's closing "failing tests:" list has begun: only the names in it count.
    node_failing: bool,
    /// A TAP "not ok" line waiting for its block: the name, and where the block says it is.  A group's own line
    /// (`type: 'suite'`) is dropped, because the tests inside it are the failures.
    tap_open: Option<(String, Option<String>)>,
    /// The line after a TAP block's `error: |-` is the reason.
    tap_reason_next: bool,
    guessed: Vec<String>,
    pub crates: u64,
    pub crate_name: String,
    phase: usize,
    phase_name: &'static str,
    smoke: usize,
    /// A junit file the project writes, from its profile: names and times of its tests.
    pub junit_file: Option<PathBuf>,
    /// The steps a build goes through, from the project's profile.
    pub plan: Vec<String>,
    errors: Vec<String>,
    warnings: Vec<String>,
    context: Vec<String>,
    after: i32,
    recent: [VecDeque<String>; 2],
    after_stream: bool,
    pub summary: Vec<String>,
    skipped: Vec<String>,
    pub cpu: Vec<u32>,
    warned: usize,
    pub is_build: bool,
    pub pending: Vec<Problem>,
    final_said: (String, String),
    asserts: Vec<String>,
    /// Found already old: log it without popping up.
    pub quiet: bool,
    /// Ended only because the log went quiet, not by a receipt or a last line: more output reopens it.
    pub gave_up: bool,
    /// The last read reopened it.  Taken by the monitor.
    pub reopened: bool,
    /// It has been reopened before, so a short silence no longer ends it.
    pub woke: bool,
    /// The name of a command run through check.py: its own past times give the estimate.
    pub task: Option<String>,
    /// The Claude session that started it, when check.py was told.
    pub session: String,
    /// What to call it in plain words, from check.py: "Spine \u{b7} Build", not the command.
    pub title: Option<String>,
    pub project: Option<String>,
    /// A project's own error patterns (profiles.json).
    pub extra: Vec<regex::Regex>,
    /// The newest thing the run wrote, for a run whose steps say little.
    last_line: String,
    /// The line written before it, so the window can show two.
    prev_line: String,
    /// How many tests the runner said it would run.
    expected: usize,
    /// The wrapper promised to write `<log>.done` when the command really ends.
    pub receipted: bool,
    /// The wrapper's process, so a killed one does not stay "running" for ever.
    pub wrapper: u32,
    /// A compile error, a failed test or another tool's failure was seen in the output.
    saw_failure: bool,
    /// Why a pass is not proven.
    doubt: String,
    /// A pass was taken back by output that came later: the monitor must report it again.
    pub revoked: bool,
    /// The wrapper's own lines at the top are over: whatever follows is the command's.
    header_done: bool,
    /// The newest meaningful line was a whole test result.
    last_summary: bool,
    /// Another tool's failure words were printed in a build with steps, and no step has finished since.
    possible_open: bool,
    /// A unittest `Ran N tests` line waiting for its OK: (tests, seconds).
    unit_ran: Option<(usize, String)>,
    /// pytest sessions that said they started and have not said they ended.
    sessions_open: usize,
    /// When the log last grew, by a clock that cannot jump.
    last_growth: Option<std::time::Instant>,
}

impl Run {
    pub fn new(path: &Path, created: Option<f64>) -> Run {
        // Windows separators, however the path was written down.
        #[cfg(windows)]
        let path = PathBuf::from(path.to_string_lossy().replace('/', "\\"));
        #[cfg(windows)]
        let path = path.as_path();
        let created = created
            .or_else(|| {
                std::fs::metadata(path)
                    .ok()
                    .and_then(|m| text::epoch_of(m.created()))
            })
            .unwrap_or_else(text::now);
        let (_, mo, d, h, mi, s) = crate::win::local(created);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Run {
            path: path.to_path_buf(),
            out: Tail::new(path.to_path_buf()),
            err: Tail::new(path.with_extension("err")),
            created,
            id: format!("{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{stem}"),
            kind: "build",
            backlog: true,
            times: vec![],
            stage_start: None,
            state: State::Running,
            ended: None,
            last_output: created,
            done: 0,
            bad: 0,
            partial_done: 0,
            partial_bad: 0,
            percent: 0,
            failed_tests: vec![],
            fmt_diff: None,
            first_error: None,
            lint: None,
            test_open: None,
            crash: Default::default(),
            tally: Tally::default(),
            pytest_errors: vec![],
            not_loaded: None,
            unit_failed: vec![],
            exit_code: None,
            node_at: None,
            node_failing: false,
            tap_open: None,
            tap_reason_next: false,
            guessed: vec![],
            crates: 0,
            crate_name: String::new(),
            phase: 0,
            phase_name: "",
            smoke: 0,
            junit_file: None,
            plan: vec![],
            errors: vec![],
            warnings: vec![],
            context: vec![],
            after: 0,
            recent: [VecDeque::new(), VecDeque::new()],
            after_stream: false,
            summary: vec![],
            skipped: vec![],
            cpu: vec![],
            warned: 0,
            is_build: false,
            pending: vec![],
            final_said: (String::new(), String::new()),
            asserts: vec![],
            quiet: false,
            gave_up: false,
            session: String::new(),
            reopened: false,
            woke: false,
            task: None,
            title: None,
            project: None,
            extra: vec![],
            last_line: String::new(),
            prev_line: String::new(),
            expected: 0,
            // The wrapper's own log names promise a receipt, even to a monitor that starts watching late.
            receipted: re!(r"^check-\d{8}-\d{6}-[0-9a-f]{16}$").is_match(&stem),
            wrapper: 0,
            saw_failure: false,
            doubt: String::new(),
            revoked: false,
            header_done: false,
            last_summary: false,
            possible_open: false,
            unit_ran: None,
            sessions_open: 0,
            last_growth: None,
        }
    }

    /// The build prints step times: a heading alone does not make a log one.
    pub fn timed(&self) -> bool {
        !self.times.is_empty()
    }

    /// Bytes are waiting in either file: no verdict may be given until they are read.
    pub fn unread(&self) -> bool {
        self.out.unread() || self.err.unread()
    }

    /// Seconds without a new byte, by a clock that cannot jump; the wall clock only before the first look.
    pub fn silence(&self, wall: f64) -> f64 {
        match self.last_growth {
            Some(at) => at.elapsed().as_secs_f64(),
            None => wall - self.last_output,
        }
    }

    /// For tests and replays: the log has been quiet this long, by every clock.
    pub fn pretend_quiet(&mut self, seconds: f64) {
        self.last_output = text::now() - seconds;
        self.last_growth = None;
    }

    /// The file was replaced by a shorter one: this is a new run, with the same settings.
    fn start_over(&mut self, now: f64) {
        // The file keeps its creation time when it is written over, so the run keeps its identity.
        let mut fresh = Run::new(&self.path, Some(self.created));
        fresh.out = std::mem::replace(&mut self.out, Tail::new(PathBuf::new()));
        fresh.err = std::mem::replace(&mut self.err, Tail::new(PathBuf::new()));
        fresh.extra = std::mem::take(&mut self.extra);
        fresh.plan = std::mem::take(&mut self.plan);
        fresh.project = self.project.take();
        fresh.junit_file = self.junit_file.take();
        fresh.pending = std::mem::take(&mut self.pending);
        fresh.backlog = false;
        fresh.last_output = now;
        fresh.reopened = true;
        *self = fresh;
    }

    pub fn time(&self, name: &str) -> Option<f64> {
        self.times.iter().find(|(n, _)| n == name).map(|(_, t)| *t)
    }

    fn set_time(&mut self, name: &str, value: f64) {
        match self.times.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = value,
            None => self.times.push((name.to_string(), value)),
        }
    }

    /// How much of the log has been read.
    pub fn position(&self) -> u64 {
        self.out.offset + self.err.offset
    }

    pub fn read(&mut self, h: &History, now: f64) -> bool {
        let mut before = (self.out.offset, self.err.offset);
        // An error file left from an older run beside a new log is not this run's.
        if self.backlog && !self.receipted && self.err.offset == 0 {
            let old = std::fs::metadata(&self.err.path)
                .ok()
                .and_then(|m| text::epoch_of(m.modified()))
                .is_some_and(|written| written + 2.0 < self.created);
            if old {
                self.err.skip_to_end();
                before.1 = self.err.offset;
            }
        }
        let err = self.err.read();
        let out = self.out.read();
        if std::mem::take(&mut self.out.restarted) | std::mem::take(&mut self.err.restarted) {
            self.start_over(now);
            before = (0, 0);
        }
        // More output after the monitor gave up on it: it never ended.  Set before the lines are fed, so that a
        // last line among them still ends it.
        // A log that shrank was started over: that is not the old run speaking.
        if self.out.offset < before.0 || self.err.offset < before.1 {
            self.gave_up = false;
        }
        let grew = self.out.offset > before.0 || self.err.offset > before.1;
        // Any growth is the run speaking, a progress line with no end of line included.
        if grew && !self.backlog {
            self.last_output = now;
            self.last_growth = Some(std::time::Instant::now());
        }
        if self.gave_up && grew {
            self.gave_up = false;
            self.reopened = true;
            self.woke = true;
            self.quiet = false;
            self.state = State::Running;
            self.ended = None;
        }
        let stamp = [&self.out.path, &self.err.path]
            .iter()
            .filter_map(|p| {
                std::fs::metadata(p)
                    .ok()
                    .and_then(|m| text::epoch_of(m.modified()))
            })
            .fold(0.0, f64::max);
        let stamp = if stamp > 0.0 { stamp } else { now };
        if self.backlog {
            self.last_output = stamp;
        }
        // Output first: its [time] lines reset the step, and PyInstaller's progress (on the error stream) must survive.
        for line in &out {
            self.feed(h, line, false, now);
        }
        for line in &err {
            self.feed(h, line, true, now);
        }
        let partial_changed = self.read_partial(h);
        let any = !out.is_empty() || !err.is_empty();
        if (any || partial_changed) && !self.backlog {
            self.last_output = now;
        }
        // A pass is only as good as what came after it: output that contradicts it takes it back.
        if !self.receipted && self.state == State::Passed && self.reports_failure() {
            self.state = State::Unsure;
            self.doubt = "A failure was reported after this run was marked passed.".into();
            self.revoked = true;
            let (why, next) = self.diagnose();
            let lines = self.key_lines();
            self.problem("stopped", "error", &why, &next, lines);
        }
        if self.receipted && self.state == State::Running && self.settle(h, now) {
            self.backlog = false;
            return true;
        }
        self.backlog = false;
        if any && self.state == State::Stopped {
            let (why, next) = self.diagnose();
            let said = (why.clone(), self.failed_step());
            if said != self.final_said {
                self.final_said = said;
                let lines = self.key_lines();
                self.problem("stopped", "error", &why, &next, lines);
            }
        }
        any || partial_changed
    }

    /// A receipt is in place and complete: the next look settles the run.  One that is cut or empty is not.
    pub fn receipt_ready(&self) -> bool {
        let done: Value = std::fs::read(self.path.with_extension("done"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        done["exit"].as_i64().is_some()
            && done["out"].as_u64().is_some()
            && done["err"].as_u64().is_some()
    }

    /// Ends a wrapped run once its receipt is there and both streams have been read to the sizes it names.
    fn settle(&mut self, h: &History, now: f64) -> bool {
        let done: Value = std::fs::read(self.path.with_extension("done"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let (Some(code), Some(out), Some(err)) = (
            done["exit"].as_i64(),
            done["out"].as_u64(),
            done["err"].as_u64(),
        ) else {
            return false;
        };
        if self.out.offset < out || self.err.offset < err {
            return false;
        }
        if let Some(line) = self.out.rest() {
            self.feed(h, &line, false, now);
        }
        if let Some(line) = self.err.rest() {
            self.feed(h, &line, true, now);
        }
        let took = done["ms"].as_u64().map_or(0.0, |ms| ms as f64 / 1000.0);
        if let Some(task) = self.task.clone() {
            self.set_time(&task, took);
        }
        self.doubt = cut(done["doubt"].as_str().unwrap_or(""), 200).to_string();
        if code == 0 && self.doubt.is_empty() && self.reports_failure() {
            self.doubt =
                "The output shows a failure, but the command still reported success.".into();
        }
        self.state = match code {
            0 if self.doubt.is_empty() => State::Passed,
            0 => State::Unsure,
            _ => State::Stopped,
        };
        self.ended = Some(self.created + took);
        if self.state != State::Passed {
            let (why, next) = self.diagnose();
            let lines = self.key_lines();
            self.problem("stopped", "error", &why, &next, lines);
        }
        true
    }

    /// pytest -q leaves its dots on an open line, so an F shows there long before the line ends.
    fn read_partial(&mut self, h: &History) -> bool {
        let text = decode(&self.out.partial);
        let text = if re!(r"^[.FsxXE]+$").is_match(&text) {
            text
        } else {
            String::new()
        };
        let changed = text.len() != self.partial_done;
        self.partial_done = text.len();
        let marks: Vec<usize> = text.match_indices(['F', 'E']).map(|(i, _)| i).collect();
        for at in marks.iter().skip(self.partial_bad) {
            self.test_failed(h, self.done + at);
        }
        self.partial_bad = marks.len();
        changed
    }

    fn test_failed(&mut self, h: &History, index: usize) {
        // A position only names a test inside the full suite, not in a hand-picked run.
        let name = if self.is_build {
            h.names.get(index).cloned()
        } else {
            None
        };
        let lines = name.iter().map(|n| format!("Probably: {n}")).collect();
        if let Some(n) = name {
            self.guessed.push(n);
        }
        self.problem(
            "tests",
            "error",
            "A test failed.",
            "Wait for the end of the run for the exact name.",
            lines,
        );
    }

    fn own_pattern(&self, line: &str) -> bool {
        self.extra.iter().any(|p| p.is_match(line))
    }

    /// Another tool's error words inside a build that prints step times (a test may print them on purpose): only a warning
    /// unless the build then stops.
    fn merely_possible(&self, line: &str) -> bool {
        self.is_build
            && self.task.is_none()
            && !self.own_pattern(line)
            && re!(GENERIC).is_match(line)
            && !re!(ERROR).is_match(line)
    }

    /// Remembers the newest line, and counts tests where the runner prints one per line.
    fn activity(&mut self, line: &str) {
        let text = line.trim();
        if text.is_empty() || text.starts_with("[check]") {
            return;
        }
        self.last_summary = false;
        self.prev_line = std::mem::take(&mut self.last_line);
        self.last_line = cut(text, 200).to_string();
        if let Some(c) = re!(r"^(?:collecting[ .]*)?collected (\d+) items?").captures(text) {
            self.expected = c[1].parse().unwrap_or(0);
        }
        // pytest -v ("file::test PASSED [ 12%]") and cargo test ("test name ... ok").
        let one = re!(r"::.*\s(PASSED|FAILED|SKIPPED|ERROR|XFAIL|XPASS)(?:\s+\[\s*(\d+)%\])?$")
            .captures(text)
            .or_else(|| re!(r"^test .+ \.\.\. (ok|FAILED|ignored)()").captures(text));
        if let Some(c) = one {
            self.done += 1;
            if matches!(&c[1], "FAILED" | "ERROR") {
                self.bad += 1;
            }
            if let Some(p) = c.get(2).and_then(|p| p.as_str().parse().ok()) {
                self.percent = p;
            }
        }
    }

    /// A counter worth showing while there is no time estimate: "42 of 130 tests", "17 crates compiled".
    fn counter(&self) -> String {
        let done = self.done + self.partial_done;
        if done > 0 && self.expected > 0 {
            format!("{done} of {} tests", self.expected)
        } else if done > 0 {
            format!("{done} tests run")
        } else if self.crates > 0 {
            format!("{} crates, now {}", self.crates, self.crate_name)
        } else {
            String::new()
        }
    }

    /// How far the tests are, from the runner's own figures; 0 when it gives none.
    fn test_percent(&self) -> u32 {
        if self.percent > 0 {
            self.percent
        } else if self.expected > 0 {
            (100 * (self.done + self.partial_done).min(self.expected) / self.expected) as u32
        } else {
            0
        }
    }

    /// One of the wrapper's own lines at the top of its log.
    fn header(&mut self, line: &str, now: f64) {
        if line == "[check] receipt" {
            self.receipted = true;
            self.header_done = true;
        } else if let Some(pid) = line.strip_prefix("[check] pid ") {
            if self.wrapper == 0 {
                self.wrapper = pid.trim().parse().unwrap_or(0);
            }
        } else if let Some(id) = line.strip_prefix("[check] session ") {
            if self.session.is_empty() {
                self.session = cut(id.trim(), 80).to_string();
            }
        } else if let Some(words) = line.strip_prefix("[check] title ") {
            self.title = Some(cut(words.trim(), 60).to_string());
        } else if let Some(name) = line.strip_prefix("[check] run: ") {
            self.task = Some(cut(name.trim(), 60).replace('|', "/"));
            self.kind = "task";
            self.stage_start = (!self.backlog).then_some(now);
        }
    }

    pub fn feed(&mut self, h: &History, raw: &str, is_error: bool, now: f64) {
        let plain = re!(ANSI).replace_all(raw, "");
        let line: &str = &plain;
        // The top of a wrapped log is the wrapper's own: its words, a run's name included, are not the command's output.
        if !self.header_done && !is_error {
            if line.starts_with("[check] ") {
                self.header(line, now);
                return;
            }
            if !line.trim().is_empty() {
                self.header_done = true;
            }
        }
        // Only words no passing run prints.  PowerShell 5.1 wraps any stderr line in a NativeCommandError.
        // Another tool's words in a build with steps may be a test printing them on purpose.
        let wrapper_line = line.starts_with("[check] ");
        if !wrapper_line {
            self.crash[usize::from(is_error)].feed(line);
            let possible = re!(FAILURE).is_match(line) && self.merely_possible(line);
            self.possible_open |= possible;
            self.saw_failure |= (re!(FAILURE).is_match(line) && !possible)
                || self.own_pattern(line)
                || powershell_error(line);
        }
        self.activity(line);
        let dots = if is_error {
            None
        } else {
            re!(r"^([.FsxXE]+)(?:\s+\[\s*(\d+)%\])?\s*$").captures(line)
        };
        // A bare line of letters is only a progress line when it has a percentage or some dots among it.
        if let Some(d) =
            dots.filter(|d| d.get(2).is_some() || (d[1].len() > 3 && d[1].contains('.')))
        {
            if d[1].contains(['F', 'E']) {
                self.saw_failure = true;
            }
            if self.time("tests").is_none() {
                let chunk = &d[1];
                let marks: Vec<usize> = chunk.match_indices(['F', 'E']).map(|(i, _)| i).collect();
                for (i, at) in marks.iter().enumerate() {
                    if i >= self.partial_bad {
                        self.test_failed(h, self.done + at);
                    }
                }
                self.done += chunk.len();
                self.bad += marks.len();
                if let Some(p) = d.get(2) {
                    self.percent = p.as_str().parse().unwrap_or(0);
                }
            }
            self.partial_bad = 0;
            self.partial_done = 0;
            return;
        }
        if re!(r"^\d+ INFO: ").is_match(line) {
            let phases: [(&regex::Regex, &'static str); 5] = [
                (
                    re!("Running Analysis|checking Analysis"),
                    "analysing imports",
                ),
                (re!("Building PYZ"), "packing Python code"),
                (re!("Building PKG"), "packing files"),
                (re!("Building EXE"), "making the .exe"),
                (re!("Building COLLECT"), "collecting the app folder"),
            ];
            for (i, (pattern, name)) in phases.iter().enumerate() {
                if i >= self.phase && pattern.is_match(line) {
                    self.phase = i + 1;
                    self.phase_name = name;
                }
            }
            return;
        }
        if let Some(m) = re!(r"^\s*(?:Compiling|Checking) (\S+) (v\S+)").captures(line) {
            self.crates += 1;
            self.crate_name = format!("{} {}", &m[1], &m[2]);
            return;
        }
        if let Some(m) = re!(r"^\[time\] (.+?): (\d+):(\d+)").captures(line) {
            self.is_build = true;
            self.possible_open = false;
            let seconds =
                m[2].parse::<f64>().unwrap_or(0.0) * 60.0 + m[3].parse::<f64>().unwrap_or(0.0);
            self.set_time(&m[1], seconds);
            self.crate_name.clear();
            self.phase = 0;
            self.phase_name = "";
            self.smoke = 0;
            self.stage_start = (!self.backlog).then_some(now);
            return;
        }
        if re!(r"^=== .+ ===").is_match(line) {
            self.is_build = true;
        }
        let trimmed = line.trim();
        if re!(r"^=+ test session starts =+$").is_match(trimmed) {
            self.sessions_open += 1;
        }
        if re!(r"^(?:PASS|FAIL)  ").is_match(line) {
            self.smoke += 1;
        }
        let mut summary = None;
        if re!(SUMMARY).is_match(trimmed) {
            summary = Some(trimmed.trim_matches(['=', ' ']).to_string());
            if trimmed.starts_with('=') {
                self.sessions_open = self.sessions_open.saturating_sub(1);
            }
        } else if let Some(m) = re!(r"^Ran (\d+) tests? in ([\d.]+)s").captures(trimmed) {
            self.unit_ran = Some((m[1].parse().unwrap_or(0), m[2].to_string()));
        } else if let Some((tests, seconds)) = self.unit_ran.clone() {
            if trimmed == "OK" || trimmed.starts_with("OK (") {
                self.unit_ran = None;
                let skipped = re!(r"skipped=(\d+)")
                    .captures(trimmed)
                    .and_then(|c| c[1].parse::<usize>().ok())
                    .unwrap_or(0);
                if tests > skipped {
                    summary = Some(format!("{} passed in {seconds}s", tests - skipped));
                }
            } else if !trimmed.is_empty() {
                self.unit_ran = None; // FAILED (...) is a failure by its own words
            }
        }
        self.tally.feed(trimmed, re!(SUMMARY).is_match(trimmed));
        if let Some(text) = summary {
            // A failed result is remembered for good, whatever is later pushed out of the list.
            if re!(r"\b[1-9]\d* (failed|errors?)\b|FAILED").is_match(&text) {
                self.saw_failure = true;
            }
            if self.summary.len() >= 50 {
                self.summary.remove(0);
            }
            self.summary.push(text);
            self.last_summary = true;
        }
        if let Some(m) = re!(r"^SKIPPED \[\d+\] (.+)").captures(line) {
            if self.skipped.len() < 40 {
                self.skipped.push(cut(&m[1], 200).to_string());
            }
        }
        if line.starts_with("FAILED ")
            && !line.starts_with("FAILED (")
            && self.failed_tests.len() < 500
        {
            self.failed_tests.push(skip(line, 7).to_string());
        }
        // pytest's closing list: a test whose setup broke, or a file that could not be loaded at all.
        if re!(r"^ERROR \S+\.py(?:::.+| - .+)?$").is_match(line) && self.pytest_errors.len() < 500 {
            self.pytest_errors.push(skip(line, 6).to_string());
        } else if re!(SUMMARY).is_match(trimmed) {
            let listed = std::mem::take(&mut self.pytest_errors);
            if re!(r"\b[1-9]\d* errors?\b").is_match(trimmed) {
                self.pytest_listed(listed);
            }
        }
        // cargo test names a failure twice: "test a::b ... FAILED" and, after, "---- a::b stdout ----".
        // A documentation test's name has spaces: "src/lib.rs - add (line 2)".
        let cargo_name = re!(r"^test (\S+(?: - .+?)?) \.\.\. FAILED")
            .captures(line)
            .or_else(|| re!(r"^---- (\S+(?: - .+?)?) stdout ----$").captures(line))
            .map(|c| cargo_test(&c[1]));
        if let Some(name) = cargo_name {
            if self.failed_tests.len() < 500
                && !self
                    .failed_tests
                    .iter()
                    .any(|t| t.split(" - ").next() == Some(&name))
            {
                self.failed_tests.push(name);
            }
        }
        // The same runner with nobody watching writes TAP: "not ok 2 - name", then an indented block that says what
        // kind of line it was, where the test is and why it failed.  A test inside a group is indented too.
        let tap_line =
            re!(r"^(?:ok|not ok) \d+\b|^# |^\d+\.\.\d+$|^\.\.\.$|^\[check\] ").is_match(trimmed);
        let mut tap_name = None;
        if tap_line {
            self.tap_reason_next = false;
            if let Some((name, at)) = self.tap_open.take() {
                tap_name = Some(match at {
                    Some(at) => format!("{name} ({at})"),
                    None => name,
                });
            }
        }
        if let Some(c) = re!(r"^not ok \d+ - (.+?)(?: # .*)?$")
            .captures(trimmed)
            .filter(|c| !re!(r"(?i) # (?:skip|todo)\b").is_match(&c[0]))
        {
            self.tap_open = Some((c[1].to_string(), None));
        } else if self.tap_open.is_some() {
            if re!(r"^type: '?suite'?$|^failureType: '?subtestsFailed'?$").is_match(trimmed) {
                self.tap_open = None;
            } else if let Some(c) = re!(r"^location: '?(.+?):(\d+):\d+'?$").captures(trimmed) {
                let at = format!(
                    "{}:{}",
                    c[1].rsplit(['\\', '/']).next().unwrap_or(&c[1]),
                    &c[2]
                );
                if let Some(open) = self.tap_open.as_mut() {
                    open.1 = Some(at);
                }
            } else if let Some(c) = re!(r"^error: (.*)$").captures(trimmed) {
                let said = c[1].trim_matches(['\'', '"']);
                if said.starts_with(['|', '>']) {
                    self.tap_reason_next = true;
                } else if !said.is_empty() && self.asserts.len() < 20 {
                    self.asserts.push(cut(said, 300).to_string());
                }
            } else if self.tap_reason_next && !trimmed.is_empty() {
                self.tap_reason_next = false;
                if self.asserts.len() < 20 {
                    self.asserts.push(cut(trimmed, 300).to_string());
                }
            }
        }
        if let Some(name) = tap_name {
            self.saw_failure = true;
            if self.failed_tests.len() < 500 && !self.failed_tests.contains(&name) {
                self.failed_tests.push(name);
            }
        }
        // Python unittest ("FAIL: test_x (module.Class.test_x)") and Node's runner ("test at f.mjs:9:1" then "✖ name (12ms)").
        let other_name = if let Some(c) = re!(r"^(?:FAIL|ERROR): (\w+) \(([^)]*)\)").captures(line)
        {
            // The same test again is another of its subtests; the same name in another class is another test.
            let id = format!("{} {}", &c[1], &c[2]);
            if self.unit_failed.contains(&id) || self.unit_failed.len() >= 500 {
                None
            } else {
                self.unit_failed.push(id);
                let class = c[2].trim_end_matches(&format!(".{}", &c[1]));
                let class = class.rsplit('.').next().unwrap_or(class);
                Some(if self.failed_tests.iter().any(|t| *t == c[1]) {
                    format!("{} ({class})", &c[1])
                } else {
                    c[1].to_string()
                })
            }
        } else if let Some(c) = re!(r"^test at (.+?):(\d+):\d+$").captures(trimmed) {
            self.node_at = Some(format!(
                "{}:{}",
                c[1].rsplit(['\\', '/']).next().unwrap_or(&c[1]),
                &c[2]
            ));
            None
        } else if trimmed == "\u{2716} failing tests:" {
            self.node_failing = true;
            None
        } else if let Some(c) = re!(r"^✖ (.+?) \([\d.]+ms\)$")
            .captures(trimmed)
            .filter(|_| self.node_failing)
        {
            Some(match self.node_at.take() {
                Some(at) => format!("{} ({at})", &c[1]),
                None => c[1].to_string(),
            })
        } else {
            None
        };
        if let Some(name) = other_name {
            if self.failed_tests.len() < 500 && !self.failed_tests.contains(&name) {
                self.failed_tests.push(name);
            }
        }
        if let Some(c) = re!(r"^test (\S+) \.\.\.\s*$").captures(line) {
            self.test_open = Some(c[1].to_string());
        } else if self.test_open.is_some() && re!(r"^(?:ok|FAILED|test )").is_match(line) {
            self.test_open = None;
        }
        // Clippy, and rustc with -D warnings, print a lint as an error; the notes under it tell it from a compile error.
        if re!(r"^error(?:\[E\d+\])?: ").is_match(line) {
            self.first_error = Some(self.first_error.is_none());
        } else if line.starts_with("warning: ") {
            self.first_error = self.first_error.map(|_| false);
        } else if self.first_error == Some(true) && self.lint.is_none() {
            if re!(r"^\s+= (?:note|help): .*clippy").is_match(line) {
                self.lint = Some("Clippy found a problem");
            } else if re!(r"^\s+= note: .*`-D ").is_match(line) {
                self.lint = Some("A warning counts as an error here");
            }
        }
        if self.fmt_diff.is_none() {
            if let Some(c) = re!(r"^Diff in (.+?):(\d+):\s*$").captures(line) {
                let path = c[1].trim_start_matches(r"\\?\");
                let short: Vec<&str> = path.rsplit(['\\', '/']).take(3).collect();
                self.fmt_diff = Some(format!(
                    "{}:{}",
                    short.into_iter().rev().collect::<Vec<_>>().join("/"),
                    &c[2]
                ));
            }
        }
        if line.starts_with("E  ") && self.asserts.len() < 20 {
            self.asserts.push(cut(line, 300).to_string());
        }
        if let Some(words) = line.strip_prefix("Done: ") {
            // "Done: FAILED" is an answer, and not a good one.
            if re!(r"(?i)^(fail(ed|ure|s)?|error|cancell?ed|abort(ed)?)\b").is_match(words) {
                self.saw_failure = true;
                self.finish(State::Stopped, now);
                let (why, next) = self.diagnose();
                let lines = self.key_lines();
                self.problem("stopped", "error", &why, &next, lines);
            } else {
                self.finish(State::Passed, now);
            }
        }
        // Written by check.py when its command ends, alone on its line.
        if let Some(m) = re!(r"^\[check\] exit (-?\d+)\s*$").captures(line) {
            if let Some(task) = self.task.clone() {
                let ended = if self.backlog { self.last_output } else { now };
                self.set_time(&task, (ended - self.created).max(0.0));
            }
            self.exit_code = m[1].parse().ok();
            if &m[1] == "0" {
                self.finish(State::Passed, now);
            } else {
                self.finish(State::Stopped, now);
                let (why, next) = self.diagnose();
                let lines = self.key_lines();
                self.problem("stopped", "error", &why, &next, lines);
            }
        }
        if line.contains("Warning") || line.contains("WARNING") {
            self.warned += 1;
            if self.warnings.len() < 100 {
                self.warnings.push(cut(line, 200).to_string());
            }
        }

        if re!(NOISE).is_match(line) {
            return;
        }
        let stream = usize::from(is_error);
        let kept = cut(line, 300).to_string();
        if re!(ERROR).is_match(line)
            || re!(GENERIC).is_match(line)
            || self.own_pattern(line)
            || powershell_error(line)
        {
            if self.errors.len() < 60 {
                self.errors.push(kept.clone());
            }
            if self.context.is_empty()
                || (self.after <= 0
                    && !re!(SOFT).is_match(line)
                    && !self.merely_possible(line)
                    && self.context.len() < 40)
            {
                if self.context.is_empty() {
                    self.context = self.recent[stream].iter().cloned().collect();
                }
                self.keep_line(&kept);
                self.after = 8;
                self.after_stream = is_error;
            } else if is_error == self.after_stream {
                self.keep_line(&kept);
                self.after -= 1;
            }
            self.report(line, now);
        } else if self.after > 0 && is_error == self.after_stream {
            self.keep_line(&kept);
            self.after -= 1;
        }
        self.recent[stream].push_back(kept);
        while self.recent[stream].len() > 7 {
            self.recent[stream].pop_front();
        }
    }

    fn finish(&mut self, state: State, now: f64) {
        // A "Done:" or a stop word printed inside a wrapped run is just output: the receipt decides.
        if self.state == State::Running && !self.receipted {
            self.state = state;
            if state == State::Passed && self.reports_failure() {
                self.state = State::Unsure;
                self.doubt = "The log says done, but tests failed in it.".into();
            } else if state == State::Passed && self.possible_open {
                self.state = State::Unsure;
                self.doubt = "A failure message was printed and no step finished after it.".into();
            }
            self.ended = Some(if self.backlog { self.last_output } else { now });
        }
    }

    /// Every report looks through these lines, so thousands of error lines must not all be kept.
    fn keep_line(&mut self, line: &str) {
        if self.context.len() < CONTEXT {
            self.context.push(line.to_string());
        }
    }

    fn report(&mut self, line: &str, now: f64) {
        if powershell_error(line) {
            self.finish(State::Stopped, now);
            let (why, next) = self.diagnose();
            let lines = self.key_lines();
            self.problem("stopped", "error", &why, &next, lines);
            return;
        }
        if self.pending.len() >= PENDING {
            return; // it would be dropped: do not work it out
        }
        if re!(r"^error(\[E\d+\])?:").is_match(line) {
            let (why, next) = self.diagnose();
            let lines = self.key_lines();
            self.problem("compile", "error", &why, &next, lines);
        } else if line.starts_with("FAILED ") || line.starts_with("test result: FAILED") {
            let reason = if line.starts_with("FAILED") {
                format!("Test failed: {}", skip(cut(line, 200), 7))
            } else {
                "Rust tests failed.".to_string()
            };
            let lines = vec![cut(line, 300).to_string()];
            self.problem(
                "tests",
                "error",
                &reason,
                "Run the failed test alone 3 times: if it passes, the PC was busy.",
                lines,
            );
        } else if line.starts_with("FAIL  ") {
            let reason = format!("Smoke test check failed: {}", skip(line, 6));
            let lines = self.key_lines();
            self.problem(
                "smoke",
                "error",
                &reason,
                "Open the lines below; the built app does not work there.",
                lines,
            );
        } else if self.merely_possible(line) {
            let reason = format!("Possible problem: {}", cut(line, 160));
            let lines = self.key_lines();
            self.problem(
                "warning",
                "warning",
                &reason,
                "Nothing to do unless the build stops.",
                lines,
            );
        } else if re!(GENERIC).is_match(line) || self.own_pattern(line) {
            let reason = format!("Error: {}", cut(line.trim(), 160));
            let lines = self.key_lines();
            self.problem(
                "compile",
                "error",
                &reason,
                "Read the lines shown, or press Copy and paste them to Claude.",
                lines,
            );
        } else if re!(SOFT).is_match(line) || line.starts_with("Diff in ") {
            let reason = format!("Possible problem: {}", cut(line, 160));
            let lines = self.key_lines();
            self.problem(
                "warning",
                "warning",
                &reason,
                "Nothing to do unless the build stops.",
                lines,
            );
        }
    }

    fn problem(
        &mut self,
        category: &str,
        severity: &str,
        reason: &str,
        next: &str,
        mut lines: Vec<String>,
    ) {
        let step = if self.state == State::Stopped {
            self.failed_step()
        } else {
            self.current_stage()
        };
        lines.truncate(15);
        if self.pending.len() < PENDING {
            self.pending.push(Problem {
                category: category.into(),
                severity: severity.into(),
                reason: reason.into(),
                next: next.into(),
                step,
                lines,
                resolve: None,
            });
        }
    }

    /// For a log nobody wraps: a pass only when its own last words are a clean test result.
    pub fn verdict_from_log(&self) -> State {
        let bad = self.reports_failure();
        // A line still being written may be the start of anything, so it is never a clean end.
        let clean_end = self.out.partial.is_empty()
            && self.err.partial.is_empty()
            && !self.out.lost
            && !self.err.lost
            && self.sessions_open == 0
            && !self.possible_open
            && self.last_summary
            && self.summary.last().is_some_and(|s| {
                re!(r"\b[1-9]\d* passed\b").is_match(s) && self.accounted(s) >= self.expected
            });
        match (bad, clean_end) {
            (true, _) => State::Stopped,
            (_, true) => State::Passed,
            _ => State::Ended,
        }
    }

    /// The "ERROR ..." lines of a pytest run that counted errors: tests that broke before they began, and files that
    /// could not be loaded.
    fn pytest_listed(&mut self, listed: Vec<String>) {
        let (tests, files): (Vec<_>, Vec<_>) =
            listed.into_iter().partition(|l| l.contains(".py::"));
        let room = 500usize.saturating_sub(self.failed_tests.len());
        self.failed_tests.extend(tests.into_iter().take(room));
        if self.not_loaded.is_some() {
            return;
        }
        let Some(first) = files.first() else { return };
        let (file, said) = first.split_once(" - ").unwrap_or((first, ""));
        let mut said = said.to_string();
        // Without one there, the reason is on the "E" lines above; with more files those may be another file's.
        if said.is_empty() && files.len() == 1 {
            said = self
                .asserts
                .iter()
                .rev()
                .map(|l| l.trim_start_matches('E').trim())
                .find(|l| re!(r"^[\w.]*(?:Error|Exception|Warning|Exit)\b").is_match(l))
                .unwrap_or_default()
                .to_string();
        }
        self.not_loaded = Some((file.to_string(), said));
    }

    /// How many tests a result line accounts for, passed or not, skipped or left out.
    fn accounted(&self, summary: &str) -> usize {
        re!(r"(\d+) (?:passed|failed|errors?|skipped|xfailed|xpassed|deselected)\b")
            .captures_iter(summary)
            .filter_map(|c| c[1].parse::<usize>().ok())
            .sum()
    }

    /// A failed test, another tool's failure, or a result line that counts failures or errors.
    fn reports_failure(&self) -> bool {
        self.saw_failure
            || self.tests_failed() > 0
            || self
                .summary
                .iter()
                .any(|s| re!(r"\b[1-9]\d* (failed|errors?)\b|FAILED").is_match(s))
    }

    /// The script error the run ended on; what it wrote to its error stream comes first.
    fn crash(&self) -> Option<&Crash> {
        let near = || self.crash.iter().rev().filter_map(Tracker::near);
        // How far apart lines of two streams are is not known, so a shell's remark gives way to a compiler's error
        // wherever that is.
        near()
            .find(|c| !c.weak)
            .or_else(|| near().find(|_| self.placed_error().is_none()))
    }

    /// A compiler's or build tool's own error.  "MSB3073" only repeats that a command failed.
    fn placed_error(&self) -> Option<&String> {
        self.errors.iter().find(|e| {
            re!(r"^error TS\d+|: (?:fatal )?error (?:TS|CS|C|LNK|MSB)\d+|: error: |^CMake Error")
                .is_match(e)
                && !e.contains("error MSB3073")
        })
    }

    pub fn key_lines(&self) -> Vec<String> {
        let table = re!(r"^Where the time went|^  [A-Za-z][\w ]+\s+(\d\d:)?\d\d:\d\d\s*$");
        let kept: Vec<&String> = self.context.iter().filter(|x| !table.is_match(x)).collect();
        let first = kept
            .iter()
            .position(|x| re!(ERROR).is_match(x))
            .unwrap_or(0);
        let mut all: Vec<String> = self
            .failed_tests
            .iter()
            .take(4)
            .map(|t| format!("FAILED {t}"))
            .collect();
        all.extend(self.asserts.iter().take(6).cloned());
        // The end of a long trace, where the error itself is, is further down than the lines kept with its start.
        if all.is_empty() {
            if let Some(found) = self.crash() {
                // Only when the reason given is that error: the lines must belong to it.
                let missing = !found.lines.iter().all(|l| self.context.contains(l));
                let module = found.why.contains("No module named");
                if missing && (module || self.diagnose().0 == found.why) {
                    return found
                        .lines
                        .iter()
                        .map(|x| cut(x, 220).to_string())
                        .collect();
                }
            }
        }
        all.extend(kept.into_iter().skip(first.saturating_sub(2)).cloned());
        all.iter()
            .take(15)
            .map(|x| cut(x, 220).to_string())
            .collect()
    }

    pub fn recent_lines(&self) -> Vec<String> {
        self.recent[0]
            .iter()
            .chain(self.recent[1].iter())
            .cloned()
            .collect()
    }

    /// Which step broke.  A build prints a step's [time] line even when the step failed.
    pub fn failed_step(&self) -> String {
        if let Some(task) = &self.task {
            return task.clone();
        }
        if !self.failed_tests.is_empty() || self.bad > 0 {
            return "tests".into();
        }
        self.times
            .last()
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| self.current_stage())
    }

    /// A program that cargo started and that did not end by itself.  Cargo says only "test failed" about it, and the
    /// code or the signal in its last line.
    fn cargo_crash(&self, log: &str) -> Option<(String, String)> {
        let c = re!(r"process didn't exit successfully: `([^`]+)` \((?:exit (?:code|status): (0x[0-9a-fA-F]+)|signal: (\d+))(?:, (\w+))?")
            .captures(log)?;
        let code = match (c.get(2), c.get(3)) {
            (Some(hex), _) => i64::from_str_radix(&hex.as_str()[2..], 16).ok()?,
            (_, Some(signal)) => -signal.as_str().parse::<i64>().ok()?,
            _ => return None,
        };
        // A test that runs out of stack is named by its thread; else only a run with one test at a time leaves the name.
        let deep = re!(r"thread '([^']+)' (?:\(\d+\) )?has overflowed its stack")
            .captures(log)
            .map(|t| t[1].to_string());
        let how = broke_off(if deep.is_some() { 0xC000_00FD } else { code })?;
        let called = c
            .get(4)
            .map_or(String::new(), |n| format!(", {}", n.as_str()));
        let called = format!("{}{called}", code_name(code));
        if !re!(r"(?m)^error: (?:doc)?test failed").is_match(log) {
            let program = re!(r#"^["']([^"']+)["']|^(\S+)"#)
                .captures(&c[1])
                .and_then(|p| p.get(1).or(p.get(2)))
                .map_or("The program", |p| p.as_str());
            let program = program.rsplit(['\\', '/']).next().unwrap_or(program);
            return Some((
                format!("{program} {how} ({called})."),
                "Run it again on its own: the same end twice is a real fault, not a busy PC."
                    .into(),
            ));
        }
        Some(match deep.or_else(|| self.test_open.clone()) {
            Some(test) => (
                format!("The test program {how} ({called}), in {test}."),
                "Run that test alone and fix what it does last.".into(),
            ),
            None => (
                format!("The test program {how} ({called})."),
                "Run the tests one at a time (cargo test -- --test-threads=1): the last name printed is the test that does it.".into(),
            ),
        })
    }

    pub fn diagnose(&self) -> (String, String) {
        if !self.doubt.is_empty() {
            return (
                self.doubt.clone(),
                "Do not count this as a pass: run the whole check and read its result.".into(),
            );
        }
        let everything = self
            .errors
            .iter()
            .chain(self.context.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let has = |s: &str| everything.contains(s);
        let group = |re: &regex::Regex, i: usize| {
            re.captures(&everything)
                .and_then(|c| c.get(i))
                .map(|m| m.as_str().to_string())
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let tests_bad = !self.failed_tests.is_empty() || self.bad > 0;
        // Only a log with Rust's own marks is called Rust: a plain "error:" line belongs to any program.
        let rust = self.crates > 0
            || re!(
                r"(?m)^error\[E\d+\]|^\s*--> \S+:\d+|^error: (?:could not compile|aborting due to)"
            )
            .is_match(&everything);
        // The code compiled when there is no compile error of its own: cargo ends a failed test run with
        // "error: test failed, to rerun pass ..." and a failed test target with "error: 1 target failed", and neither
        // is a compile error.
        let compile_error = re!(
            r"(?m)^error\[E\d+\]|^error: aborting due to|^error: could not compile .* due to \d+ previous errors?|^error: (?:expected|cannot find|mismatched|unresolved)"
        )
        .is_match(&everything);
        let tests_failed_only = !compile_error
            && (tests_bad
                || self
                    .summary
                    .iter()
                    .any(|s| re!(r"\b[1-9]\d* failed\b").is_match(s)));
        let what = re!(r"(?m)^error(\[E\d+\])?: (.+)")
            .captures_iter(&everything)
            .map(|c| c[2].to_string())
            .find(|w| {
                !re!(r"^(?:test failed|\d+ targets? failed|process didn't exit)").is_match(w)
            });
        if let Some(c) =
            re!(r"rustc ([\d.]+) is not supported by the following packages").captures(&everything)
        {
            let newest = re!(r"requires rustc ([\d.]+)")
                .captures_iter(&everything)
                .map(|n| n[1].to_string())
                .max_by_key(|v| {
                    v.split('.')
                        .map(|p| p.parse::<u32>().unwrap_or(0))
                        .collect::<Vec<_>>()
                });
            let needs = newest
                .map(|n| format!(", and the project needs {n}"))
                .unwrap_or_default();
            return (
                format!("The Rust compiler is too old: rustc {}{needs}.", &c[1]),
                "Use a newer toolchain (for example set RUSTUP_TOOLCHAIN) and run it again.".into(),
            );
        }
        // The end of each stream as well: what matters may be further from the first error than the lines kept with it.
        let context = self.context.join("\n");
        let recent = self.recent_lines().join("\n");
        let panic = || rust_panic(&context).or_else(|| rust_panic(&recent));
        if !compile_error && !tests_bad {
            if let Some(found) = self
                .cargo_crash(&context)
                .or_else(|| self.cargo_crash(&recent))
            {
                return found;
            }
        }
        if let Some(what) = what.filter(|_| rust && !tests_failed_only) {
            let at = group(re!(r"--> (\S+:\d+)"), 1)
                .map(|w| format!(" ({w})"))
                .unwrap_or_default();
            if let Some(c) = re!(r"^failed to run custom build command for `(\S+)").captures(&what)
            {
                let said = panic()
                    .map(|(said, at)| format!("{said} ({at})"))
                    .or_else(|| {
                        re!(r"(?m)^\s*(error occurred.+)$")
                            .captures(&format!("{context}\n{recent}"))
                            .map(|e| cut(&e[1], 160).to_string())
                    });
                return (
                    match said {
                        Some(said) => format!("The build script of {} failed: {said}", &c[1]),
                        None => format!("The build script of {} failed.", &c[1]),
                    },
                    "Fix what it names and build again.".into(),
                );
            }
            if let Some(c) = re!(r"^failed to remove file `(?:.*[\\/])?([^\\/`]+)").captures(&what)
            {
                return (
                    format!(
                        "Cargo could not replace {}: it is probably still running.",
                        &c[1]
                    ),
                    "Close that program, then build again.".into(),
                );
            }
            if re!(r"^linking with ").is_match(&what) {
                if let Some(c) =
                    re!(r"LNK\d+: (.+)|(undefined (?:reference|symbol).+)").captures(&everything)
                {
                    let said = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
                    return (
                        format!("Rust compiled but did not link: {}", cut(said.trim(), 160)),
                        "A library is missing, or the program is still running. Fix that and build again.".into(),
                    );
                }
            }
            if let Some(lint) = self
                .lint
                .filter(|_| !re!(r"(?m)^error\[E\d+\]").is_match(&everything))
            {
                return (
                    format!("{lint}: {what}{at}"),
                    "Fix that line and run it again.".into(),
                );
            }
            return (
                format!("Rust did not compile: {what}{at}"),
                "Fix that file and build again.".into(),
            );
        }
        if tests_bad || tests_failed_only {
            let count = self.failed_tests.len().max(self.bad).max(self.tally.failed);
            let mut reason = if count > 0 {
                format!("{count} test(s) failed.")
            } else {
                "Tests failed.".into()
            };
            if let Some(first) = self.failed_tests.first() {
                reason += &format!(" First: {}", first.split(" - ").next().unwrap_or(first));
            }
            return (reason, "Run the failed test alone 3 times: if it passes, the PC was busy; if not, it is a real bug.".into());
        }
        if let Some(at) = &self.fmt_diff {
            return (
                format!("Formatting is not tidy: {at} (and maybe more)."),
                "Run cargo fmt, then run the check again.".into(),
            );
        }
        let crash = self.crash();
        let module = re!(r"No module named '([^']+)'");
        if let Some(module) = group(module, 1).or_else(|| {
            let found = module.captures(&crash?.why)?;
            Some(found[1].to_string())
        }) {
            return (
                format!("Python is missing the module {module}."),
                "Install it in the environment that runs this command.".into(),
            );
        }
        if let Some((file, said)) = &self.not_loaded {
            let said = match said.as_str() {
                "" => String::new(),
                said => format!(" ({})", cut(said, 160)),
            };
            return (
                format!("A test file could not be loaded: {file}{said}"),
                "Fix that file; none of its tests ran.".into(),
            );
        }
        if has("PyInstaller failed") {
            return pair(
                "PyInstaller could not package the app.",
                "Close the app if it is open, then rebuild.",
            );
        }
        // Windows' Redirection Guard, inherited from the installer that started Spine, refuses the links a tool such as
        // rustup's cargo is made of; cmd then says only this.
        if re!(r"(?i)the system cannot execute the specified program").is_match(&recent)
            || re!(r"(?i)the system cannot execute the specified program").is_match(&everything)
        {
            return (
                "A program would not start (\"The system cannot execute the specified program\"). Spine was probably started by an installer, and Windows then refuses linked programs such as cargo.".into(),
                "Restart Spine once (the service tool's restart, or Quit it and open it again), then run it again.".into(),
            );
        }
        if let Some(found) = crash {
            return (found.why.clone(), found.next.into());
        }
        if let Some((said, at)) = panic() {
            return (
                format!("A Rust program panicked: {said} ({at})"),
                "Fix the line named and run it again.".into(),
            );
        }
        if let Some((code, how)) = self.exit_code.and_then(|c| Some((c, broke_off(c)?))) {
            return (
                format!("The command {how} ({}).", code_name(code)),
                "Run it again on its own: the same end twice is a real fault, not a busy PC."
                    .into(),
            );
        }
        if let Some(first) = self.errors.iter().find(|e| {
            re!(GENERIC).is_match(e) || re!(r"^error: ").is_match(e) || self.own_pattern(e)
        }) {
            return (
                match first.trim().strip_prefix("error: ") {
                    Some(plain) => format!("An error line: {}", cut(plain, 160)),
                    None => format!("Error: {}", cut(first.trim(), 160)),
                },
                "Fix that and run it again.".into(),
            );
        }
        // Much was printed after it, so it is only the best guess left.
        let mut any = self.crash.iter().rev().filter_map(Tracker::any);
        if let Some(found) = any.find(|c| !c.weak) {
            return (found.why.clone(), found.next.into());
        }
        pair(
            "A step stopped with an error; the lines below show it.",
            "Read the lines shown, or press Copy and paste them to Claude.",
        )
    }

    /// The profile's steps, else the order of the last passed build.
    fn order(&self, h: Option<&History>) -> Vec<String> {
        if let Some(task) = &self.task {
            return vec![task.clone()];
        }
        let mut names = self.plan.clone();
        if names.is_empty() {
            names = h
                .and_then(|h| h.plans.get(self.project.as_deref().unwrap_or("")))
                .cloned()
                .unwrap_or_default();
        }
        for (step, _) in &self.times {
            if !names.contains(step) {
                names.push(step.clone());
            }
        }
        names
    }

    pub fn current_stage(&self) -> String {
        self.stage_in(self.order(None))
    }

    pub fn current_stage_in(&self, h: &History) -> String {
        self.stage_in(self.order(Some(h)))
    }

    fn stage_in(&self, order: Vec<String>) -> String {
        if let Some(task) = &self.task {
            return if self.time(task).is_none() {
                task.clone()
            } else {
                "finishing up".into()
            };
        }
        if (self.done > 0 || self.partial_done > 0) && self.time("tests").is_none() {
            return "tests".into();
        }
        let Some((last, _)) = self.times.last() else {
            return order.first().cloned().unwrap_or_else(|| "starting".into());
        };
        match order.iter().position(|n| n == last) {
            Some(i) if i + 1 < order.len() => order[i + 1].clone(),
            _ if self.state == State::Running
                && order.len() == self.times.len()
                && self.plan.is_empty() =>
            {
                "next step".into()
            }
            _ => "finishing up".into(),
        }
    }

    fn in_stage(&self, now: f64) -> f64 {
        match self.stage_start {
            Some(start) => (now - start).max(0.0),
            None => (now - self.created - self.times.iter().map(|(_, t)| t).sum::<f64>()).max(0.0),
        }
    }

    fn fraction_in_stage(&self, h: &History, stage: &str, now: f64) -> (Option<f64>, String) {
        if stage == "tests" {
            let done = self.done + self.partial_done;
            let total = h.names.len().max(done);
            let fraction = if self.percent > 0 && self.partial_done == 0 {
                Some(self.percent as f64 / 100.0)
            } else {
                (total > 0).then(|| done as f64 / total as f64)
            };
            let at = h
                .names
                .get(done)
                .map(|n| n.split("::").next().unwrap_or("").replace("tests.", ""));
            let at = at.map(|w| format!(" ({w})")).unwrap_or_default();
            return (fraction, format!("test {done} of about {total}{at}"));
        }
        if stage.contains("PyInstaller") && self.phase > 0 {
            return (
                Some(self.phase as f64 / 5.0),
                format!("PyInstaller part {} of 5: {}", self.phase, self.phase_name),
            );
        }
        if !self.crate_name.is_empty() && !stage.contains("test") {
            let total = h.crates.max(self.crates);
            let fraction = (h.crates > 0).then(|| self.crates as f64 / total as f64);
            return (
                fraction,
                format!("Rust crate {}: {}", self.crates, self.crate_name),
            );
        }
        if stage.contains("smoke") && self.smoke > 0 {
            return (None, format!("smoke check {}", self.smoke));
        }
        match h.usual(self.kind, stage) {
            Some(usual) if usual > 0.0 => (
                Some((self.in_stage(now) / usual).min(0.97)),
                "measured by usual time".into(),
            ),
            _ => (None, "no progress detail for this step".into()),
        }
    }

    pub fn outlook(&self, h: &History, now: f64) -> Outlook {
        let order = self.order(Some(h));
        let current = self.current_stage_in(h);
        let inside = self.in_stage(now);
        let (mut low, mut high, mut mid) = (0.0, 0.0, 0.0);
        let mut o = Outlook {
            in_stage: inside,
            ..Default::default()
        };
        let mut start = order.iter().position(|n| *n == current).unwrap_or(0);
        if current == "finishing up" {
            start = order.len();
        }
        for name in order.iter().skip(start) {
            let name = name.as_str();
            let samples = h.samples(self.kind, name);
            let Some(m) = median(&samples) else {
                o.unknown.push(name.to_string());
                continue;
            };
            let lo = samples.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if name != current {
                mid += m;
                low += lo;
                high += hi;
                continue;
            }
            o.usual = Some(m);
            if inside > m * 1.1 + 10.0 {
                o.over = format!(
                    "{current} is over its usual {} by {}",
                    span(m),
                    span(inside - m)
                );
            }
            let done = self.done + self.partial_done;
            let total = h.names.len();
            let left = if name == "tests"
                && total > 0
                && done as f64 > total as f64 * 0.1
                && inside > 60.0
            {
                if total > done {
                    inside * (total - done) as f64 / done as f64
                } else {
                    0.0
                }
            } else {
                let target = if inside <= m {
                    m
                } else {
                    hi.max(inside * 1.15)
                };
                (target - inside).max(0.0)
            };
            mid += left;
            low += if lo != hi {
                left.min((lo - inside).max(0.0))
            } else {
                left * 0.85
            };
            high += (left * 1.2).max(hi - inside);
        }
        let overhead = h
            .overhead
            .get(self.kind)
            .and_then(|v| median(v))
            .unwrap_or(0.0);
        if start < order.len() {
            mid += overhead;
            low += overhead;
            high += overhead;
        }
        o.current = current;
        o.left = mid;
        o.low = low;
        o.high = high;
        o
    }

    pub fn tests_failed(&self) -> usize {
        (self.bad + self.partial_bad).max(self.failed_tests.len())
    }

    /// Tests run and failed. A finished run has its runner's own totals; until then only what went by can be counted.
    pub fn counts(&self) -> (usize, usize) {
        let seen = (self.done + self.partial_done, self.tests_failed());
        if self.state != State::Running && self.tally.ran > 0 {
            return (self.tally.ran, seen.1.max(self.tally.failed));
        }
        seen
    }

    pub fn snapshot(&self, h: &History, now: f64) -> Value {
        let end = self.ended.unwrap_or(now);
        let o = self.outlook(h, now);
        let elapsed = (end - self.created).max(0.0);
        let broke = if self.state == State::Stopped {
            self.failed_step()
        } else {
            String::new()
        };
        let mut steps = vec![];
        for name in self.order(Some(h)) {
            let name = name.as_str();
            let usual = h.usual(self.kind, name);
            let time = self.time(name);
            if name == broke {
                steps.push(json!({"name": name, "state": "failed", "seconds": round(time.unwrap_or(0.0)), "usual": usual}));
            } else if let Some(t) = time {
                steps.push(
                    json!({"name": name, "state": "done", "seconds": round(t), "usual": usual}),
                );
            } else if name == o.current && self.state == State::Running {
                steps.push(json!({"name": name, "state": "now", "seconds": round(o.in_stage), "usual": usual}));
            } else {
                steps.push(json!({"name": name, "state": "todo", "seconds": null, "usual": usual}));
            }
        }
        let step = if broke.is_empty() {
            o.current.clone()
        } else {
            broke
        };
        let tests = self.counts();
        let mut data = json!({
            "last_line": self.last_line, "prev_line": self.prev_line, "counter": self.counter(),
            "id": self.id, "state": self.state.name(), "kind": self.kind, "log": self.path.to_string_lossy(),
            "started": self.created, "elapsed": round(elapsed),
            "step": step, "tests": {"done": tests.0, "failed": tests.1},
            "steps": steps, "quiet_for": round(now - self.last_output),
        });
        if let (Some(project), Some(map)) = (&self.project, data.as_object_mut()) {
            map.insert("project".into(), json!(project));
        }
        if self.state == State::Running {
            let (fraction, label) = self.fraction_in_stage(h, &o.current, now);
            let step_fraction = match o.usual {
                Some(u) if u > 0.0 => Some((o.in_stage / u).min(0.97)),
                _ => fraction,
            };
            if let Some(map) = data.as_object_mut() {
                let extra = json!({
                    "percent": round(100.0 * elapsed / (elapsed + o.left).max(1.0)), "left": round(o.left),
                    "finish": now + o.left, "finish_low": now + o.low, "finish_high": now + o.high,
                    "over": o.over, "unknown": o.unknown, "step_fraction": step_fraction,
                    "sub_fraction": fraction, "sub_label": label,
                });
                if let Value::Object(extra) = extra {
                    map.extend(extra);
                }
                // Nothing to estimate from (a new command, or a step never timed): say so rather than guess.
                if !o.unknown.is_empty()
                    || self
                        .task
                        .as_ref()
                        .is_some_and(|t| h.usual(self.kind, t).is_none())
                {
                    map.insert("percent".into(), json!(self.test_percent()));
                    map.insert("no_estimate".into(), json!(true));
                }
            }
        }
        data
    }

    /// Which test file is running and where in it, from the order of past runs.
    fn test_position(&self, h: &History) -> Option<Value> {
        if h.names.is_empty() {
            return None;
        }
        let at = (self.done + self.partial_done).min(h.names.len() - 1);
        let file = |i: usize| h.names[i].split("::").next().unwrap_or("");
        let (mut first, mut last) = (at, at);
        while first > 0 && file(first - 1) == file(at) {
            first -= 1;
        }
        while last + 1 < h.names.len() && file(last + 1) == file(at) {
            last += 1;
        }
        Some(
            json!({"file": file(at).replace("tests.", ""), "test": h.names[at].rsplit("::").next().unwrap_or(""),
                    "n": at - first + 1, "of": last - first + 1}),
        )
    }

    /// What the Copy button puts on the clipboard.
    pub fn summary_text(&self) -> String {
        let (why, next) = if self.state != State::Passed {
            self.diagnose()
        } else {
            Default::default()
        };
        let step = if self.state == State::Stopped {
            self.failed_step()
        } else {
            self.current_stage()
        };
        let mut out = vec![
            format!("Build checks: {}", self.state.name().to_uppercase()),
            format!("Step: {step}"),
            format!("Why: {why}"),
            format!("Next: {next}"),
            format!("Log: {}", self.path.to_string_lossy()),
        ];
        if !self.failed_tests.is_empty() {
            out.push("Failed tests:".into());
            out.extend(self.failed_tests.iter().map(|t| format!("  {t}")));
        }
        out.push("Lines around the first error:".into());
        out.extend(self.key_lines().iter().map(|x| format!("  {x}")));
        out.join("\n")
    }

    pub fn view(&self, h: &History, now: f64) -> Value {
        let mut data = self.snapshot(h, now);
        let mut extra = Map::new();
        let done = self.done + self.partial_done;
        extra.insert("test_total".into(), json!(h.names.len().max(done)));
        if self.state == State::Running && data["step"] == "tests" && self.is_build {
            extra.insert(
                "position".into(),
                self.test_position(h).unwrap_or(Value::Null),
            );
        }
        let from = self.failed_tests.len().saturating_sub(12);
        extra.insert("failed_tests".into(), json!(&self.failed_tests[from..]));
        let from = self.guessed.len().saturating_sub(8);
        let guessed: &[String] = if self.failed_tests.is_empty() {
            &self.guessed[from..]
        } else {
            &[]
        };
        extra.insert("guessed".into(), json!(guessed));
        if matches!(self.state, State::Stopped | State::Unsure) {
            let (why, next) = self.diagnose();
            extra.insert("diagnosis".into(), json!({"step": self.failed_step(), "why": why, "next": next, "lines": self.key_lines()}));
        }
        extra.insert("errors".into(), json!({"context": self.context.iter().take(40).collect::<Vec<_>>(),
                                              "all": self.errors.iter().take(25).collect::<Vec<_>>()}));
        let average = (!self.cpu.is_empty()).then(|| {
            round(self.cpu.iter().map(|&c| c as f64).sum::<f64>() / self.cpu.len() as f64)
        });
        let from = self.summary.len().saturating_sub(6);
        extra.insert("details".into(), json!({
            "warnings": self.warned, "warning_lines": self.warnings.iter().take(15).collect::<Vec<_>>(),
            "summaries": &self.summary[from..], "skipped": self.skipped, "cpu": self.cpu.last(), "cpu_average": average,
        }));
        let mut longest: Vec<&(String, f64)> = self.times.iter().collect();
        longest.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut slow = json!({
            "over": self.slow_spots(h),
            "longest": longest.iter().take(5).filter(|(_, t)| *t >= 1.0)
                .map(|(n, t)| json!({"name": n, "seconds": round(*t)})).collect::<Vec<_>>(),
        });
        if let Some(junit) = self.junit().filter(|_| self.state != State::Running) {
            let mut cases = junit_cases(&junit);
            cases.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
            if !cases.is_empty() {
                slow["tests"] = cases
                    .iter()
                    .take(8)
                    .map(
                        |(n, t)| json!({"name": n, "seconds": (t * 10.0).round_ties_even() / 10.0}),
                    )
                    .collect::<Vec<_>>()
                    .into();
            }
        }
        extra.insert("slow".into(), slow);
        extra.insert("summary".into(), json!(self.summary_text()));
        if let Some(map) = data.as_object_mut() {
            map.extend(extra);
        }
        clean(data)
    }

    pub fn junit(&self) -> Option<PathBuf> {
        let path = self.junit_file.clone()?;
        let written = text::epoch_of(std::fs::metadata(&path).ok()?.modified())?;
        (self.created < written && written < self.ended.unwrap_or_else(text::now) + 120.0)
            .then_some(path)
    }

    pub fn slow_spots(&self, h: &History) -> Vec<String> {
        self.times
            .iter()
            .filter_map(|(name, took)| {
                let usual = h.usual(self.kind, name).filter(|u| *u > 0.0)?;
                (*took > 1.5 * usual && took - usual > 20.0)
                    .then(|| format!("{name} took {}, usually {}", span(*took), span(usual)))
            })
            .collect()
    }

    pub fn slow_report(&self, h: &History) -> String {
        let mut out = vec![
            "# Slow spots".to_string(),
            format!(
                "Run: {}, {}, {}",
                text::stamp_minute(self.ended.unwrap_or_else(text::now)),
                self.state.name().to_uppercase(),
                self.kind
            ),
            String::new(),
            "## Slower than usual".into(),
        ];
        let spots = self.slow_spots(h);
        if spots.is_empty() {
            out.push("- nothing".into());
        }
        out.extend(spots.iter().map(|s| format!("- {s}")));
        out.push(String::new());
        out.push("## Longest steps".into());
        let mut longest: Vec<&(String, f64)> = self.times.iter().collect();
        longest.sort_by(|a, b| b.1.total_cmp(&a.1));
        out.extend(
            longest
                .iter()
                .take(6)
                .map(|(n, t)| format!("- {n}: {}", span(*t))),
        );
        if let Some(junit) = self.junit() {
            let mut cases = junit_cases(&junit);
            cases.sort_by(|a, b| b.1.total_cmp(&a.1));
            out.push(String::new());
            out.push("## Slowest tests".into());
            out.extend(
                cases
                    .iter()
                    .take(10)
                    .map(|(n, t)| format!("- {n}: {t:.1}s")),
            );
            out.push(String::new());
            out.push("## Tests slower than their own history".into());
            let slower: Vec<String> = cases
                .iter()
                .filter_map(|(n, t)| {
                    let u = median(h.tests.get(n)?)?;
                    (*t > 2.0 && *t > 1.5 * u).then(|| format!("- {n}: {t:.1}s, usually {u:.1}s"))
                })
                .take(10)
                .collect();
            if slower.is_empty() {
                out.push("- none".into());
            }
            out.extend(slower);
        }
        text::clean_names(&(out.join("\n") + "\n"))
    }

    /// Add a finished, watched run to the history (never for replays or old logs).
    pub fn record(&self, h: &mut History) {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let key = format!("{name}|{}", self.created as i64);
        if h.runs.contains(&key) {
            return;
        }
        let mut n = self.times.len();
        if self.state != State::Passed {
            n = n.saturating_sub(1);
        }
        for (step, took) in self.times.iter().take(n) {
            h.add(self.kind, step, *took);
        }
        if self.state == State::Passed && self.task.is_none() && !self.times.is_empty() {
            let order = self.times.iter().map(|(s, _)| s.clone()).collect();
            h.plans
                .insert(self.project.clone().unwrap_or_default(), order);
        }
        if let Some(junit) = self.junit() {
            h.add_junit(&junit);
        }
        if self.crates > 3 {
            h.crates = self.crates;
        }
        h.runs.push(key);
        h.save();
    }
}
