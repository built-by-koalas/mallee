//! What counts as proof: how a check's end is read, what an agent's report says, and what may be kept of either.
/// How a command ended.
pub(super) struct Ran {
    /// None when a signal or the time limit ended it, or its terminal went
    pub exit: Option<i32>,
    pub timed_out: bool,
    pub seconds: u64,
    pub output: String,
}

#[derive(Debug, PartialEq)]
pub(super) enum Verdict {
    Pass,
    /// the work is wrong: back to the step that made it
    Fail(String),
    /// it proves nothing either way: the person decides what next
    Unclear(String),
}

/// The regression on the base with the test alone. It must fail, and fail by running.
pub(super) fn on_base(name: &str, ran: &Ran) -> Verdict {
    if ran.timed_out { return Verdict::Unclear(format!("{name} ran out of time on the base")); }
    if let Some(why) = broken(ran) { return Verdict::Unclear(format!("{name} on the base {why}")); }
    if ran.exit == Some(0) { return Verdict::Fail(format!("{name} passes without the fix, so it does not show the problem")); }
    // A test that cannot be built fails for want of the fix, not because of the bug.
    let said = ran.output.to_lowercase();
    // ponytail: the usual tools' words. One not here is taken as a real failure, and its output is shown at Accept.
    const UNBUILT: &[&str] = &["could not compile", "failed to compile", "compilation failed", "build failed", "setup failed", "syntaxerror", "modulenotfounderror", "cannot find module", "error collecting", "command not found"];
    if let Some(w) = UNBUILT.iter().find(|w| said.contains(**w)) { return Verdict::Unclear(format!("{name} on the base did not get as far as a test ({w})")); }
    Verdict::Pass
}

/// A check on the fix.
pub(super) fn on_fix(name: &str, ran: &Ran) -> Verdict {
    if ran.timed_out { return Verdict::Fail(format!("{name} ran out of time")); }
    if let Some(why) = broken(ran) { return Verdict::Unclear(format!("{name} {why}")); }
    match ran.exit { Some(0) => Verdict::Pass, code => Verdict::Fail(format!("{name} failed (exit {})", code.unwrap_or(-1))) }
}

fn broken(ran: &Ran) -> Option<String> {
    match ran.exit {
        None => Some("was cut off".into()),
        Some(code @ (126 | 127)) => Some(format!("could not be run (exit {code})")),
        Some(_) => (tests_run(&ran.output) == Some(0)).then(|| "ran no tests".into()),
    }
}

/// How many tests a run says it ran. None when it gives no count: a plain script, or a tool that prints none.
/// Only a tool's own summary lines count, so a path, a warning or `collected 12 items` is not taken for tests.
pub(super) fn tests_run(output: &str) -> Option<u64> {
    let (mut ran, mut total, mut skipped, mut none) = (None::<u64>, None::<u64>, 0u64, false);
    for line in output.lines() {
        let low = line.trim().trim_matches(|c: char| "=#│ℹ─ \t".contains(c)).to_lowercase();
        none |= ["no tests ran", "no tests to run", "no tests found", "no tests were found", "no test files", "no tests collected", "no tests executed"].iter().any(|s| low.contains(s));
        // go: `ok  	shop/cart	0.12s`, one per package
        if let ["ok" | "fail", _, time, ..] = line.to_lowercase().split('\t').map(str::trim).collect::<Vec<_>>()[..]
            && (time == "(cached)" || time.strip_suffix('s').is_some_and(|t| t.parse::<f64>().is_ok())) && !low.contains("[no tests to run]")
        {
            ran = Some(ran.unwrap_or(0) + 1);
            continue;
        }
        if low.starts_with("--- pass:") || low.starts_with("--- fail:") { ran = Some(ran.unwrap_or(0) + 1); continue; }
        let mut rest = low.as_str();
        // `Summary [ 0.1s] 3 tests run: …` and `[  PASSED  ] 3 tests.`
        if let Some((_, after)) = ["summary [", "[  passed", "[  failed", "[====="].iter().any(|p| rest.starts_with(p)).then(|| rest.split_once(']')).flatten() { rest = after.trim(); }
        let gtest = low.starts_with("[  passed") || low.starts_with("[  failed");
        for p in ["test result: ok.", "test result: failed.", "passed!  -", "failed!  -", "tests:", "tests ", "ok (", "executed", "ran"] { rest = rest.strip_prefix(p).unwrap_or(rest).trim(); }
        let words: Vec<&str> = rest.split_whitespace().map(|w| w.trim_matches(|c: char| ",;.:()".contains(c))).collect();
        let count = |i: usize| words.get(i).and_then(|w| w.parse::<u64>().ok());
        let outcome = |w: &str| ["passed", "failed", "passing", "failing", "pass", "fail"].contains(&w);
        // The line opens with its counts: `3 passed, 1 failed`, `pass 3`, `Failed: 0, Passed: 3`.
        let forward = count(0).is_some();
        let backward = words.first().is_some_and(|w| outcome(w)) && count(1).is_some();
        if forward || backward {
            for i in 0..words.len().saturating_sub(1) {
                let (n, w) = if forward { (count(i), words[i + 1]) } else { (count(i + 1), words[i]) };
                let Some(n) = n else { continue };
                if outcome(w) { ran = Some(ran.unwrap_or(0) + n); }
                if ["skipped", "skips", "pending", "ignored", "deselected"].contains(&w) { skipped += n; }
            }
        }
        if gtest && let Some(n) = count(0) { ran = Some(ran.unwrap_or(0) + n); }
        // Tools that give a total only: `Ran 3 tests in 0.1s`, `3 examples, 0 failures`, `Tests run: 3, Failures: 0`.
        let whole = if let Some(n) = low.strip_prefix("tests run:") { n.split(',').next().and_then(|n| n.trim().parse().ok()) }
            else if low.starts_with("running ") && low.contains(" test") { low.split(' ').nth(1).and_then(|n| n.parse().ok()) }
            else if low.starts_with("ran ") || low.starts_with("executed ") || low.starts_with("ok (") || low.starts_with("[=====") || words.get(1).is_some_and(|w| ["examples", "example", "runs"].contains(w)) && low.contains("failure") { count(0) }
            else { None };
        if let Some(n) = whole { total = Some(total.unwrap_or(0) + n); }
        if let Some((_, n)) = low.split_once("skipped=").or_else(|| low.starts_with("tests run:").then(|| low.split_once("skipped: ")).flatten()) {
            skipped += n.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
        }
    }
    ran.or(total.map(|t| t.saturating_sub(skipped))).or((none || skipped > 0).then_some(0))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Said { Pass, Fail, Unsure }

/// The end of an agent's reply, as its prompt asks for it.
#[derive(Debug, PartialEq)]
pub(super) struct Report {
    /// None when it did not say
    pub said: Option<Said>,
    pub summary: String,
    pub evidence: Vec<String>,
    /// all it said before that
    pub body: String,
}

pub(super) const FORM: &str = "End your reply with these lines, exactly in this form:\nResult: pass, fail or unsure\nSummary: one line on what you found or did\nEvidence: a file path or note that shows it (one line each, leave out when there is none)";

pub(super) fn report(reply: &str) -> Report {
    let lines: Vec<&str> = reply.lines().collect();
    let field = |l: &str, name: &str| -> Option<String> {
        let l = l.trim().trim_matches(['*', '`', '-', ' ']);
        let (key, value) = l.split_once(':')?;
        key.trim_matches(['*', ' ']).eq_ignore_ascii_case(name).then(|| value.trim().trim_matches(['*', '`', ' ']).to_owned())
    };
    let at = lines.iter().rposition(|l| field(l, "Result").is_some());
    let (body, tail) = lines.split_at(at.unwrap_or(lines.len()));
    let said = tail.first().and_then(|l| field(l, "Result")).and_then(|v| match v.trim_end_matches('.').to_lowercase().as_str() {
        "pass" => Some(Said::Pass),
        "fail" => Some(Said::Fail),
        "unsure" => Some(Said::Unsure),
        _ => None,
    });
    let summary = tail.iter().find_map(|l| field(l, "Summary")).unwrap_or_default();
    Report { said, summary, evidence: tail.iter().filter_map(|l| field(l, "Evidence")).filter(|e| !e.is_empty()).collect(), body: body.join("\n").trim().to_owned() }
}

/// The last lines of a log, for a row.
pub(super) fn excerpt(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    lines[lines.len().saturating_sub(20)..].iter().map(|l| l.chars().take(300).collect::<String>()).collect::<Vec<_>>().join("\n")
}

const HIDDEN: &str = "[redacted]";

fn sensitive(name: &str) -> bool {
    let n = name.to_lowercase();
    ["secret", "token", "password", "passwd", "api_key", "apikey", "api-key", "private_key", "access_key", "credential", "authorization"].iter().any(|w| n.contains(w))
}

/// Text without the secrets it can be seen to carry. Run on everything before it is written down.
// ponytail: known shapes, named values and this process's own secret variables. A bare secret of no known shape stays.
pub(super) fn redact(text: &str) -> String {
    let own = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, v)| sensitive(k) && v.len() >= 8).map(|(_, v)| v);
    redact_with(text, own)
}

/// Text without terminal escapes and control characters, but for newlines and tabs: they can hide a secret from
/// `redact`, or words from who reads them.
fn plain(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text.chars().peekable());
    while let Some(c) = rest.next() {
        let kind = match c {
            '\u{1b}' => match rest.peek() { Some(k @ ('[' | ']' | 'P' | 'X' | '^' | '_')) => { let k = *k; rest.next(); k } Some(' '..='~') => '(', _ => continue },
            '\u{9b}' => '[',
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => ']',
            '\n' | '\t' => { out.push(c); continue; }
            c if c.is_control() => continue,
            c => { out.push(c); continue; }
        };
        // To its end, and never past the line: one that is cut off hides no more than that.
        while let Some(c) = rest.next_if(|c| *c != '\n') {
            let over = match kind {
                '[' => ('@'..='~').contains(&c),
                '(' => ('0'..='~').contains(&c),
                _ => c == '\u{7}' || c == '\u{9c}' || c == '\u{1b}' && rest.next_if_eq(&'\\').is_some(),
            };
            if over { break; }
        }
    }
    out
}

fn redact_with(text: &str, own: impl Iterator<Item = String>) -> String {
    let mut text = plain(text);
    for value in own { text = text.replace(&value, HIDDEN); }
    let (mut out, mut key) = (vec![], false);
    for line in text.split('\n') {
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            out.push(HIDDEN.to_owned());
            key = !line.contains("-----END");
        } else if key {
            key = !line.contains("-----END");
        } else {
            out.push(redact_line(line));
        }
    }
    out.join("\n")
}

/// `name=value`, `"name": "a value"`, `?name=value&`, `--name value` and `Bearer value`, their values taken out by place.
fn redact_line(line: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || "_-.".contains(c);
    let (mut out, mut rest) = (String::new(), line);
    while !rest.is_empty() {
        let start = rest.find(part).unwrap_or(rest.len());
        out += &rest[..start];
        rest = &rest[start..];
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        out += word;
        rest = after;
        let bearer = word.eq_ignore_ascii_case("bearer");
        if !bearer && !sensitive(word) { continue; }
        // up to the value: a closing quote, one separator, spaces
        let quote = after.starts_with(['"', '\'']) as usize;
        let mut gap = &after[quote..];
        let spaces = |s: &str| s.len() - s.trim_start_matches([' ', '\t']).len();
        let lead = spaces(gap);
        let sign = gap[lead..].chars().next().filter(|c| "=:".contains(*c));
        let flag = word.starts_with("--") && sign.is_none() && lead > 0;
        if sign.is_none() && !(bearer || flag) || sign == Some(':') && gap[lead..].starts_with("://") { continue; }
        gap = &gap[lead + sign.is_some() as usize..];
        gap = &gap[spaces(gap)..];
        out += &after[..after.len() - gap.len()];
        rest = gap;
        // `Authorization: Basic abc`: the scheme is not the secret
        for scheme in ["bearer ", "basic ", "token "] {
            if gap.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme)) { out += &gap[..scheme.len()]; rest = &gap[scheme.len()..]; }
        }
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => { out.push(q); rest = &rest[1..]; rest.find(q).unwrap_or(rest.len()) }
            _ => rest.find(|c: char| c.is_whitespace() || "&,;\"'".contains(c)).unwrap_or(rest.len()),
        };
        // punctuation alone is prose or code: `Unexpected token: }`
        if rest[..value].chars().any(char::is_alphanumeric) { out += HIDDEN; } else { out += &rest[..value]; }
        rest = &rest[value..];
    }
    out.split_inclusive(char::is_whitespace).map(|w| { let bare = w.trim_end(); redact_word(bare) + &w[bare.len()..] }).collect()
}

/// A URL's user and password, and keys known by their shape.
fn redact_word(word: &str) -> String {
    let mut word = word.to_owned();
    if let Some((scheme, rest)) = word.split_once("://") {
        let host = rest.split(['/', '?']).next().unwrap_or_default();
        if let Some(at) = host.rfind('@') { word = format!("{scheme}://{HIDDEN}{}", &rest[at..]); }
    }
    const SHAPES: &[&str] = &["sk-", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xapp-", "AKIA", "ASIA", "AIza", "eyJ", "npm_"];
    for shape in SHAPES {
        let mut from = 0;
        while let Some(at) = word[from..].find(shape).map(|i| i + from) {
            let end = word[at..].find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c))).map_or(word.len(), |e| at + e);
            // the start of a word of its own, not "task-"
            if word[..at].ends_with(|c: char| c.is_alphanumeric()) || end - at < shape.len() + 12 { from = at + shape.len(); continue; }
            word.replace_range(at..end, HIDDEN);
            from = at + HIDDEN.len();
        }
    }
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(exit: i32, output: &str) -> Ran { Ran { exit: Some(exit), timed_out: false, seconds: 1, output: output.into() } }
    fn unclear(v: &Verdict) -> bool { matches!(v, Verdict::Unclear(_)) }
    fn fails(v: &Verdict) -> bool { matches!(v, Verdict::Fail(_)) }

    #[test]
    fn a_regression_must_fail_on_the_base_by_running() {
        assert_eq!(on_base("r", &ran(1, "running 1 test\ntest result: FAILED. 0 passed; 1 failed")), Verdict::Pass);
        assert_eq!(on_base("r", &ran(1, "")), Verdict::Pass, "a tool that counts nothing is taken at its exit");
        assert!(fails(&on_base("r", &ran(0, "1 passed"))), "it does not show the problem");
        for (exit, output) in [(101, "error: could not compile `shop`"), (127, "./check: not found"), (126, ""), (5, "collected 0 items\nno tests ran in 0.01s"), (0, "running 0 tests\n0 passed; 0 failed; 9 filtered out"), (1, "SyntaxError: invalid syntax")] {
            assert!(unclear(&on_base("r", &ran(exit, output))), "{exit} {output}");
        }
        assert!(unclear(&on_base("r", &Ran { exit: None, timed_out: false, seconds: 1, output: String::new() })));
        assert!(unclear(&on_base("r", &Ran { exit: None, timed_out: true, seconds: 1, output: String::new() })));
    }

    #[test]
    fn green_needs_tests_that_ran() {
        assert_eq!(on_fix("s", &ran(0, "running 0 tests\n0 passed; 0 failed\nrunning 3 tests\n3 passed; 0 failed")), Verdict::Pass);
        assert_eq!(on_fix("s", &ran(0, "ok")), Verdict::Pass);
        for none in ["running 0 tests", "testing: warning: no tests to run\nPASS", "# tests 0\n# pass 0", "No tests found, exiting with code 0", "0 passing (2ms)"] {
            assert!(unclear(&on_fix("s", &ran(0, none))), "{none}");
        }
        assert!(fails(&on_fix("s", &ran(1, "2 passed, 1 failed"))));
        assert!(fails(&on_fix("s", &Ran { exit: None, timed_out: true, seconds: 60, output: String::new() })));
        assert!(unclear(&on_fix("s", &ran(127, ""))) && unclear(&on_fix("s", &Ran { exit: None, timed_out: false, seconds: 1, output: String::new() })));
    }

    #[test]
    fn only_a_summary_says_tests_ran() {
        let none = ["collected 12 items / 12 deselected\n\n===== 12 deselected in 0.01s =====", "collected 12 items\nno tests ran in 0.01s", "warning: src/foo-1-test.rs\nrunning 0 tests\ntest result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 9 filtered out",
            "Tests:       4 skipped, 4 total", "Ran 0 tests in 0.000s\n\nOK", "Ran 2 tests in 0.000s\n\nOK (skipped=2)", "0 examples, 0 failures", "Tests run: 0, Failures: 0, Errors: 0, Skipped: 0", "testing: warning: no tests to run\nPASS\nok  \tshop\t0.1s [no tests to run]", "[==========] 0 tests from 0 test suites ran. (0 ms total)\n[  PASSED  ] 0 tests.", "Passed!  - Failed:     0, Passed:     0, Skipped:     2, Total:     2", "Summary [   0.01s] 0 tests run: 0 passed, 9 skipped", "No test files found, exiting with code 0"];
        for text in none { assert_eq!(tests_run(text), Some(0), "{text}"); }
        for (text, n) in [("==== 3 passed, 1 failed, 2 deselected in 0.1s ====", 4), ("test result: ok. 3 passed; 0 failed; 1 ignored", 3), ("Tests:       1 failed, 3 passed, 4 total", 4), (" Tests  3 passed (3)", 3), ("  3 passing (2ms)\n  1 failing", 4), ("# tests 3\n# pass 3\n# fail 0", 3),
            ("Ran 3 tests in 0.1s\n\nOK (skipped=1)", 2), ("3 examples, 0 failures, 1 pending", 2), ("?   \tshop/a\t[no test files]\nok  \tshop/b\t0.12s", 1), ("[  PASSED  ] 3 tests.", 3), ("Passed!  - Failed:     0, Passed:     3, Skipped:     0", 3), ("Summary [   0.01s] 3 tests run: 3 passed, 9 skipped", 3), ("Tests run: 3, Failures: 0, Errors: 0, Skipped: 1", 2)] {
            assert_eq!(tests_run(text), Some(n), "{text}");
        }
        for silent in ["", "ok", "12 tests are slow", "collected 12 items", "fix 1 test, then 2 pass"] { assert_eq!(tests_run(silent), None, "{silent}"); }
    }

    #[test]
    fn a_report_is_read_from_its_last_lines_only() {
        let r = report("Result: fail is what I saw first.\n\nThen it worked.\n\n**Result:** pass\nSummary: A came back.\nEvidence: proof/a.txt\nEvidence: `proof/b.png`");
        assert_eq!((r.said, r.summary.as_str(), r.evidence), (Some(Said::Pass), "A came back.", vec!["proof/a.txt".into(), "proof/b.png".into()]));
        assert!(r.body.ends_with("Then it worked."));
        for none in ["All good, it passes.", "Result: probably pass", "Result: pass, fail or unsure", ""] { assert_eq!(report(none).said, None, "{none}"); }
    }

    #[test]
    fn escapes_hide_no_secret_and_are_not_kept() {
        let clean = |t: &str| redact_with(t, std::iter::empty());
        assert_eq!(clean("Authorization: \u{1b}[1mBear\u{1b}[32mer\u{1b}[0m \u{1b}[4mabc.def-ghi\u{1b}[0m end"), "Authorization: Bearer [redacted] end");
        for (text, want) in [("\u{1b}]0;a title\u{7}one\r\n\ttwo", "one\n\ttwo"), ("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"), ("a\u{8}b\u{9b}31mc\u{1b}(Bd\u{1b}7e", "abcde"), ("\u{1b}]never ends\nnext", "\nnext"), ("naïve ❯ 日本", "naïve ❯ 日本")] {
            assert_eq!(clean(text), want, "{text:?}");
        }
    }

    #[test]
    fn secrets_are_taken_out_and_the_rest_is_kept() {
        let text = "API_TOKEN=abcdef123456 ok\nAuthorization: Bearer abc.def-ghi\n\"password\": \"hunter2222\",\nhttps://me:pw@example.com/x\nkey sk-ant-api03-abcdefghijklmnop done\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\nmine: my-own-value\n";
        let out = redact_with(text, ["my-own-value".to_string()].into_iter());
        for gone in ["abcdef123456", "abc.def-ghi", "hunter2222", "me:pw", "sk-ant", "MIIE", "my-own-value"] { assert!(!out.contains(gone), "{gone}: {out}"); }
        assert!(out.contains("API_TOKEN=") && out.contains(" ok\n") && out.contains("@example.com/x") && out.contains(" done"));
        for (text, want) in [("GET https://x.io/a?api_key=abcdef123456&page=2", "GET https://x.io/a?api_key=[redacted]&page=2"), ("password=\"a b c\" next", "password=\"[redacted]\" next"), ("secret=secret", "secret=[redacted]"), ("token=token123", "token=[redacted]"), ("login --password hunter2 now", "login --password [redacted] now"), ("Authorization: Basic abc", "Authorization: Basic [redacted]"), ("API_KEY = 'x y'", "API_KEY = '[redacted]'")] {
            let out = redact_with(text, std::iter::empty());
            assert_eq!(out, want);
            assert_eq!(redact_with(&out, std::iter::empty()), want, "the same again");
        }
        for kept in ["Unexpected token: }", "task-1234567890abcdef", "3 passed; 0 failed", "src/a.rs:12: expected 3", "https://example.com/a@b", "the token is spent"] { assert_eq!(redact_with(kept, std::iter::empty()), kept); }
    }
}
