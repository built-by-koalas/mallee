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
        Some(_) => no_tests(&ran.output).then(|| "ran no tests".into()),
    }
}

/// Whether a test tool says it ran none. One that gives no counts is taken at its exit code.
fn no_tests(output: &str) -> bool {
    let text = output.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    const AFTER: &[&str] = &["test", "tests", "passed", "failed", "passing", "failing", "pass", "fail", "items", "item", "examples", "specs"];
    let (mut some, mut none) = (false, false);
    for pair in words.windows(2) {
        let count = if AFTER.contains(&pair[1]) { pair[0].parse::<u64>() } else if ["tests", "pass", "fail"].contains(&pair[0]) { pair[1].parse() } else { continue };
        match count { Ok(0) => none = true, Ok(_) => some = true, Err(_) => {} }
    }
    const SAID: &[&str] = &["no tests ran", "no tests to run", "no tests found", "no tests were found", "no test files"];
    !some && (none || SAID.iter().any(|s| text.contains(s)))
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

fn redact_with(text: &str, own: impl Iterator<Item = String>) -> String {
    let mut text = text.to_owned();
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

fn redact_line(line: &str) -> String {
    let mut out = String::new();
    // the value of a named secret comes next, past a separator
    let mut next = false;
    for word in line.split_inclusive(char::is_whitespace) {
        let bare = word.trim_end();
        let space = &word[bare.len()..];
        let plain = bare.trim_matches(['"', '\'', ',', ';']);
        if next && !plain.is_empty() {
            let scheme = ["bearer", "basic", "token"].contains(&plain.to_lowercase().as_str());
            if scheme || plain == "=" || plain == ":" { out += word; continue; }
            next = false;
            if plain.len() >= 6 { out += HIDDEN; out += space; continue; }
        }
        out += &redact_word(bare);
        out += space;
        next = ["bearer"].contains(&plain.to_lowercase().as_str()) || sensitive(plain) && (bare.ends_with([':', '=']) || plain.trim_end_matches(['"', '\'']).ends_with([':', '=']));
    }
    out
}

fn redact_word(word: &str) -> String {
    // name=value, "name":"value", --name=value
    if let Some(i) = word.find(['=', ':']) && sensitive(&word[..i]) && !word[i..].starts_with("://") {
        let value = word[i + 1..].trim_matches(['"', '\'', ',', ';']);
        if value.len() >= 6 { return word.replacen(value, HIDDEN, 1); }
    }
    // scheme://user:password@host
    if let Some((scheme, rest)) = word.split_once("://") {
        let host = rest.split('/').next().unwrap_or_default();
        if let Some(at) = host.rfind('@') { return format!("{scheme}://{HIDDEN}{}", &rest[at..]); }
    }
    const SHAPES: &[&str] = &["sk-", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xapp-", "AKIA", "ASIA", "AIza", "eyJ", "npm_"];
    for shape in SHAPES {
        let Some(at) = word.find(shape) else { continue };
        // the start of a word of its own, not "task-"
        if word[..at].ends_with(|c: char| c.is_alphanumeric()) { continue; }
        let end = word[at..].find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c))).map_or(word.len(), |e| at + e);
        if end - at >= shape.len() + 12 { return format!("{}{HIDDEN}{}", &word[..at], &word[end..]); }
    }
    word.to_owned()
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
    fn a_report_is_read_from_its_last_lines_only() {
        let r = report("Result: fail is what I saw first.\n\nThen it worked.\n\n**Result:** pass\nSummary: A came back.\nEvidence: proof/a.txt\nEvidence: `proof/b.png`");
        assert_eq!((r.said, r.summary.as_str(), r.evidence), (Some(Said::Pass), "A came back.", vec!["proof/a.txt".into(), "proof/b.png".into()]));
        assert!(r.body.ends_with("Then it worked."));
        for none in ["All good, it passes.", "Result: probably pass", "Result: pass, fail or unsure", ""] { assert_eq!(report(none).said, None, "{none}"); }
    }

    #[test]
    fn secrets_are_taken_out_and_the_rest_is_kept() {
        let text = "API_TOKEN=abcdef123456 ok\nAuthorization: Bearer abc.def-ghi\n\"password\": \"hunter2222\",\nhttps://me:pw@example.com/x\nkey sk-ant-api03-abcdefghijklmnop done\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\nmine: my-own-value\n";
        let out = redact_with(text, ["my-own-value".to_string()].into_iter());
        for gone in ["abcdef123456", "abc.def-ghi", "hunter2222", "me:pw", "sk-ant", "MIIE", "my-own-value"] { assert!(!out.contains(gone), "{gone}: {out}"); }
        assert!(out.contains("API_TOKEN=") && out.contains(" ok\n") && out.contains("@example.com/x") && out.contains(" done"));
        for kept in ["Unexpected token: }", "task-1234567890abcdef", "3 passed; 0 failed", "src/a.rs:12: expected 3", "https://example.com/a@b"] { assert_eq!(redact_with(kept, std::iter::empty()), kept); }
    }
}
