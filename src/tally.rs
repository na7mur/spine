// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! How many tests ran and failed by the runner's own closing lines.  Counting result lines as they go by misses the
//! runners that print none, and takes a skipped test for a passed one.  Only for showing: it decides nothing.
use crate::re;

#[derive(Default)]
pub struct Tally {
    pub ran: usize,
    pub failed: usize,
    /// unittest's "Ran 5 tests", until its OK or FAILED line.
    unittest: Option<usize>,
    /// Files pytest could not load: its closing line counts them as errors, and they are not tests.
    unloaded: usize,
}

impl Tally {
    /// `summary`: the line is a whole pytest or cargo result.
    pub fn feed(&mut self, line: &str, summary: bool) {
        let count = |re: &regex::Regex| -> usize {
            re.captures_iter(line)
                .filter_map(|c| c.get(1)?.as_str().parse::<usize>().ok())
                .sum()
        };
        if let Some(c) = re!(r"^Ran (\d+) tests? in [\d.]+s").captures(line) {
            self.unittest = c[1].parse().ok();
        } else if let Some(ran) = self
            .unittest
            .filter(|_| re!(r"^(?:OK|FAILED)(?: \(.*\))?$").is_match(line))
        {
            self.unittest = None;
            self.ran += ran.saturating_sub(count(re!(r"\bskipped=(\d+)")));
            // "expected failures" are passes, and a pass nobody expected is a failure.
            self.failed += count(re!(
                r"(?:\(|, )(?:failures|errors|unexpected successes)=(\d+)"
            ));
        } else if let Some(c) =
            re!(r"^!+ Interrupted: (\d+) errors? during collection !+$").captures(line)
        {
            self.unloaded = c[1].parse().unwrap_or(0);
        } else if summary || re!(r"^Tests:\s+\d.*\btotal$|^Tests\s+\d.*\(\d+\)$").is_match(line) {
            let unloaded = std::mem::take(&mut self.unloaded);
            let failed = count(re!(r"\b(\d+) (?:failed|errors?)\b")).saturating_sub(unloaded);
            self.failed += failed;
            self.ran += failed + count(re!(r"\b(\d+) (?:passed|xfailed|xpassed)\b"));
        } else if let Some(c) = re!(r"^(?:#|\u{2139}) (pass|fail) (\d+)$").captures(line) {
            let n = c[2].parse().unwrap_or(0);
            self.ran += n;
            if &c[1] == "fail" {
                self.failed += n;
            }
        }
    }
}
