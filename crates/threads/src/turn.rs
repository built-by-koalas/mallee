//! A turn of a conversation, as every agent's is read into: what was asked, said, thought and run.

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Todo {
    #[serde(alias = "content", alias = "step")]
    pub text: String,
    pub status: TodoStatus,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    #[serde(alias = "inProgress")]
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Deserialize, Serialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Turn {
    pub n: u64,
    pub kind: String,
    /// when, as mallee gives it (RFC 3339)
    pub at: String,
    pub text: String,
    pub status: String,
    /// An explicit user rejection in the result. A declined tool alone names no actor.
    #[serde(skip)]
    pub refused_by_user: bool,
    pub options: Vec<String>,
    pub from: String,
    pub to: String,
    /// a command run (its whole text), or what a command in the agent answered
    pub note: String,
    /// what a tool gave back: its last lines, and how many it had in all
    pub output: String,
    pub lines: u64,
    /// how long the tool took, in ms (0 where unknown)
    pub took: u64,
    /// what the reply took, on its last turn, where the agent says (claude, pi)
    // boxed: most turns have none, and every turn held 88 bytes for it
    pub usage: Option<Box<Usage>>,
    /// a tool's name, as the agent called it; and the file it read, wrote or edited, or of a patch
    /// to several, each
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// of a question, what was chosen once it was; of an answer, the n of the question it answers
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answer: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub question: u64,
    /// of a question: which others it was asked with, what its choices mean, and which of them the answer is
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asking: Option<Box<Asking>>,
    /// of a commit the agent made (kind commit): its short hash and its subject
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub subject: String,
    /// of an edit or a write: the lines it put in (trimmed, none blank), for asking a line where it came from
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wrote: Vec<String>,
    /// of an edit: what it changed as the agent's own hunks say ("@@ -1,5 +1,5 @@" then " ", "-", "+" lines), where its transcript keeps them (claude)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub patch: String,
    /// Full (+, −) counts when the reader kept only part of a patch. Most turns are not edits.
    #[serde(rename = "cut", skip_serializing_if = "Option::is_none")]
    pub truncated_patch_totals: Option<Box<(u64, u64)>>,
    /// of a command: the agent's own words for it, as its call gives them, which its approval may show under it
    #[serde(skip)]
    pub described: Option<Box<str>>,
    /// of a command: the folder its call names, where it names one
    #[serde(skip)]
    pub folder: Option<Box<str>>,
    /// how long a thought took, in seconds, where the agent says (opencode)
    #[serde(skip_serializing_if = "is_zero")]
    pub seconds: u64,
    /// the plan it gives the person to approve, whole, where the agent says one is (never a to-do list)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Box<str>>,
    /// A progress update, never a plan for approval. An empty list clears the last task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todos: Option<Vec<Todo>>,
}

impl Turn {
    /// A call that was cut before it gave anything: it is not said to have run.
    pub fn stopped(&mut self) {
        self.status = "interrupted".into();
        self.refused_by_user = false;
        if let Some(what) = self.text.strip_prefix("Ran ") {
            self.text = format!("Stopped {what}");
        }
    }
}

impl Turn {
    pub fn is_edit(&self) -> bool {
        matches!(self.kind.as_str(), "tool" | "did")
            && (!self.patch.is_empty() || !self.wrote.is_empty() || self.text.starts_with("Edited ") || self.text.starts_with("Wrote "))
    }

    /// The full command where recorded, otherwise the one-line tool description.
    pub fn shell_command(&self) -> Option<&str> {
        if !matches!(self.kind.as_str(), "tool" | "did") { return None; }
        let short = self.text.strip_prefix("Ran ")?;
        Some(if self.note.is_empty() { short } else { &self.note })
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// What a question says besides its words and its choices, so that no view guesses it from them.
#[derive(Deserialize, Serialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Asking {
    /// the call it was asked by: the same for every question asked together
    #[serde(skip_serializing_if = "String::is_empty")]
    pub call: String,
    /// which one of them it is, from 1, and how many they are
    pub place: usize,
    pub of: usize,
    /// what each choice means, in the order of `options`, "" where it says nothing; none where no choice does
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// it takes several choices
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub many: bool,
    /// once answered: the choices picked, by their number from 1, and what was said in the person's own words
    /// (neither where the record doesn't tell them apart: then only `answer` says it)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<usize>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub own: String,
}

#[derive(Deserialize, Serialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Usage {
    /// claude's reply id: several entries of one reply each say it so far
    pub message: String,
    pub model: String,
    #[serde(rename = "in")]
    pub input: u64,
    pub out: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost: f64,
    /// how many tokens the model can hold, where the agent says it itself (codex); 0 where it doesn't
    #[serde(skip_serializing_if = "is_zero")]
    pub window: u64,
}

/// Seconds since 1970 of an RFC 3339 time, as mallee writes them
/// ("2026-11-30T10:00:04.123Z" or with an offset); None when it is not one.
pub fn seconds(at: &str) -> Option<i64> {
    let b = at.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| at.get(r)?.parse::<i64>().ok();
    let (y, m, d, hh, mm, ss) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // days from 1970-01-01 to y-m-d (Howard Hinnant's days_from_civil)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    // the offset, after any fraction
    let rest = &at[19..];
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let off = match rest.as_bytes().first() {
        Some(b'+') | Some(b'-') if rest.len() >= 6 => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            sign * (rest[1..3].parse::<i64>().ok()? * 3600 + rest[4..6].parse::<i64>().ok()? * 60)
        }
        _ => 0,
    };
    Some(days * 86400 + hh * 3600 + mm * 60 + ss - off)
}

/// An RFC 3339 time, UTC, of seconds since 1970 (the inverse of seconds()).
pub fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // Howard Hinnant's civil_from_days
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// How far the clock here is from UTC at that time, in seconds: a day or a limit's end on the other side of a change to
/// summer time has another offset than now. `date` is asked, for std doesn't say.
pub fn offset(at: i64) -> i64 {
    static ASKED: std::sync::Mutex<Option<std::collections::HashMap<i64, i64>>> = std::sync::Mutex::new(None);
    // (clocks change on a quarter of an hour, never within one)
    *ASKED.lock().unwrap().get_or_insert_default().entry(at.div_euclid(900)).or_insert_with(|| {
        let mut date = std::process::Command::new("date");
        if cfg!(target_os = "linux") { date.arg("-d").arg(format!("@{at}")) } else { date.arg("-r").arg(at.to_string()) };
        date.arg("+%z").output().ok().and_then(|o| zone(String::from_utf8_lossy(&o.stdout).trim())).unwrap_or(0)
    })
}

/// "+0530" in seconds.
fn zone(said: &str) -> Option<i64> {
    let (sign, digits) = said.split_at_checked(1)?;
    let n: i64 = digits.parse().ok().filter(|_| digits.len() == 4)?;
    let secs = (n / 100 * 60 + n % 100) * 60;
    match sign { "+" => Some(secs), "-" => Some(-secs), _ => None }
}

/// The day at that time here, counted from 1970.
pub fn clock_day(at: i64, offset: impl Fn(i64) -> i64) -> i64 { (at + offset(at)).div_euclid(86400) }

/// A time to come as a person says it: "16:59" today, "Wed 01:00" up to five days away, "26 Dec 16:59" from six on. `offset` is
/// `offset`, or a test's.
pub fn clock(at: i64, now: i64, offset: impl Fn(i64) -> i64) -> String {
    let (here, today) = (at + offset(at), clock_day(now, &offset));
    let (day, date) = (here.div_euclid(86400), rfc3339(here));
    let hour = &date[11..16];
    match day - today {
        0 => hour.into(),
        1..6 => format!("{} {hour}", ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][day.rem_euclid(7) as usize]),
        _ => {
            let month = date[5..7].parse::<usize>().unwrap_or(1);
            let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{} {} {hour}", date[8..10].trim_start_matches('0'), names[month - 1])
        }
    }
}

#[test]
fn a_time_is_said_by_the_clock_it_will_have_then() {
    let at = |t: &str| seconds(t).unwrap();
    assert_eq!([zone("+0530"), zone("-0500"), zone("EST")], [Some(19_800), Some(-18_000), None]);
    // summer time begins on Sunday the 29th, at one o'clock UTC
    let rome = |t: i64| if t < at("2026-03-29T01:00:00Z") { 3600 } else { 7200 };
    let now = at("2026-03-27T23:30:00Z"); // Saturday, 00:30 there
    for (t, said) in [("2026-03-28T22:00:00Z", "23:00"), ("2026-03-28T23:00:00Z", "Sun 00:00"), ("2026-03-30T10:00:00Z", "Mon 12:00"), ("2026-04-02T10:00:00Z", "Thu 12:00"), ("2026-04-03T10:00:00Z", "3 Apr 12:00")] {
        assert_eq!(clock(at(t), now, rome), said);
    }
}
