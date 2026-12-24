//! Start a team, join one, and let somebody in: a few lines asked one after another, then the `mallee relay`
//! commands behind them. The recovery kit is shown here once and typed back, as on the command line.
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

#[cfg(test)]
use super::grouped;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use zeroize::Zeroizing;

use super::{LOOK, Person, Run, WARN, admit, named, pinned, relay, remote, two_rows, wrap};
use crate::view::{HOME_META, HOME_TEXT, home_key};

type Secret = Zeroizing<String>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Start,
    Join,
    Accept,
    Invite,
    LetIn,
    /// A thread of the team, and who reads it.
    NewThread,
    /// One invited to: accept, or fetch it once let in.
    OpenThread,
    /// Those who accepted, let in after their codes were seen.
    LetRead,
}

const TEAM: &str = "Team name (small letters)";
const THREAD: &str = "Thread name (small letters)";
const ACCOUNT: [&str; 4] = [
    "Relay machine, as ssh knows it (empty: this computer)",
    TEAM,
    "Your name (small letters)",
    "Password (15 characters or more)",
];

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Start => "Start a team",
            Kind::Join => "Join a team",
            Kind::Accept => "Accept an invitation",
            Kind::Invite => "Invite somebody",
            Kind::LetIn => "Let somebody in",
            Kind::NewThread => "New thread",
            Kind::OpenThread => "Open a thread you are invited to",
            Kind::LetRead => "Let them read",
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Kind::Start | Kind::Join => &ACCOUNT,
            Kind::Accept => &[TEAM],
            Kind::Invite => &[TEAM, "Their name"],
            Kind::LetIn => &[TEAM, "Their name", "Their code, as they sent it"],
            Kind::NewThread => &[TEAM, THREAD, "Who reads it besides you (their name)"],
            Kind::LetRead => &[],
            // (a member isn't told the others' codes by the relay: theirs comes from them)
            Kind::OpenThread => &[TEAM, THREAD, "Their code, as they sent it"],
        }
    }
}

enum Msg {
    Kit(Secret),
    /// What is to be done and to whom, shown before anything changes: the words and the codes in them.
    Look(Vec<Secret>, String, Vec<String>),
    Done(Result<String, String>),
}

enum Stage {
    Asking,
    Working,
    Kit { kit: Secret, typed: Secret, wrong: bool },
    /// Waiting for the second Enter, which does it for exactly these codes.
    Look { values: Vec<Secret>, said: String, codes: Vec<String>, since: Option<Instant> },
    Done(Result<String, String>),
}

pub(super) struct Setup {
    kind: Kind,
    values: Vec<Secret>,
    stage: Stage,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    /// The kit as typed back, to the thread that waits for it. Gone with the form, which ends the step.
    typed: Option<Sender<Secret>>,
}

impl Setup {
    pub(super) fn new(kind: Kind) -> Self {
        let (tx, rx) = mpsc::channel();
        Setup { kind, values: vec![Secret::default()], stage: Stage::Asking, rx, tx, typed: None }
    }

    /// The box for those waiting, all of whom the one Enter lets in: `rotate --admit` takes no fewer.
    pub(super) fn let_read(log: &str, waiting: &[Person]) -> Self {
        let mut said = String::new();
        for p in waiting {
            let name = named(&p.account, p.name.as_deref());
            said += &format!("{name} accepted your invitation to {log}.\nCompare with what {name} sees:\n{}\n\n", two_rows(&p.fingerprint));
        }
        said += "Enter lets them read what is written from now on.";
        let codes = waiting.iter().map(|p| p.fingerprint.clone()).collect();
        let mut form = Setup::new(Kind::LetRead);
        form.stage = Stage::Look { values: vec![Secret::new(log.into())], said, codes, since: None };
        form
    }

    /// What Enter does here, for the foot.
    pub(super) fn verb(&self) -> &'static str {
        match &self.stage {
            Stage::Look { .. } if self.kind == Kind::LetRead => "let them read",
            Stage::Look { .. } => "make and invite",
            Stage::Asking if self.values.len() < self.kind.fields().len() => "next",
            Stage::Asking => match self.kind {
                Kind::Start => "start",
                Kind::Join => "join",
                Kind::Accept => "get my code",
                Kind::Invite => "invite",
                Kind::LetIn => "let in",
                Kind::NewThread => "see their code",
                Kind::OpenThread => "accept",
                Kind::LetRead => "let them read",
            },
            Stage::Kit { .. } => "confirm",
            Stage::Working => "wait",
            Stage::Done(_) => "close",
        }
    }

    /// Whether to draw again.
    pub(super) fn tick(&mut self) -> bool {
        let mut again = false;
        while let Ok(msg) = self.rx.try_recv() {
            self.stage = match msg {
                Msg::Kit(kit) => Stage::Kit { kit, typed: Secret::default(), wrong: false },
                Msg::Look(values, said, codes) => Stage::Look { values, said, codes, since: None },
                Msg::Done(done) => Stage::Done(done),
            };
            again = true;
        }
        again
    }

    pub(super) fn done(&self) -> bool {
        matches!(self.stage, Stage::Done(_))
    }

    fn word(&mut self) -> Option<&mut Secret> {
        match &mut self.stage {
            Stage::Asking => self.values.last_mut(),
            Stage::Kit { typed, .. } => Some(typed),
            _ => None,
        }
    }

    pub(super) fn paste(&mut self, text: &str) {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(word) = self.word() {
            word.push_str(&line);
        }
    }

    /// false where the form is done with and goes.
    pub(super) fn key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Esc => return false,
            KeyCode::Char(c) => {
                if let Some(word) = self.word() {
                    word.push(c);
                }
            }
            KeyCode::Backspace => _ = self.word().and_then(|w| w.pop()),
            KeyCode::Enter => match &mut self.stage {
                Stage::Done(_) => return false,
                Stage::Working => {}
                // (an Enter pressed before the codes could be read was meant for the line before)
                Stage::Look { since, .. } if since.is_none_or(|at| at.elapsed() < LOOK) => {}
                Stage::Look { values, codes, .. } => {
                    let (kind, values, codes, tx) = (self.kind, std::mem::take(values), std::mem::take(codes), self.tx.clone());
                    self.stage = Stage::Working;
                    thread::spawn(move || {
                        let done = match kind {
                            Kind::LetRead => admit(values.first().map_or("", |v| v.as_str()), &codes, &relay)
                                .map(|()| "They read what is written from now on.".to_owned()),
                            _ => make(&values, &codes, &relay),
                        };
                        let _ = tx.send(Msg::Done(done));
                    });
                }
                Stage::Kit { kit, typed, wrong } => {
                    if typed.trim() != tail(kit) {
                        (*typed, *wrong) = (Secret::default(), true);
                        return true;
                    }
                    if let Some(to) = &self.typed {
                        let _ = to.send(kit.clone());
                    }
                    self.stage = Stage::Working;
                }
                Stage::Asking => {
                    // (only the relay machine may be left empty)
                    let empty = self.values.last().is_none_or(|v| v.trim().is_empty());
                    let may = matches!(self.kind, Kind::Start | Kind::Join) && self.values.len() == 1;
                    if empty && !may {
                        return true;
                    }
                    if self.values.len() < self.kind.fields().len() {
                        self.values.push(Secret::default());
                    } else {
                        self.go();
                    }
                }
            },
            _ => {}
        }
        true
    }

    fn go(&mut self) {
        self.stage = Stage::Working;
        let (kind, values, tx) = (self.kind, std::mem::take(&mut self.values), self.tx.clone());
        let (to, typed) = mpsc::channel();
        self.typed = Some(to);
        if kind == Kind::NewThread {
            thread::spawn(move || {
                let _ = tx.send(match look(&values, &relay) {
                    Ok((said, codes)) => Msg::Look(values, said, codes),
                    Err(why) => Msg::Done(Err(why)),
                });
            });
            return;
        }
        thread::spawn(move || {
            let ask = |kit: Secret| {
                tx.send(Msg::Kit(kit)).ok()?;
                typed.recv().ok()
            };
            let done = run(kind, &values, ask, &relay);
            let _ = tx.send(Msg::Done(done));
        });
    }

    pub(super) fn display(&mut self, width: usize, height: usize) -> Vec<Line<'static>> {
        let lines = self.lines(width);
        if let Stage::Look { since, .. } = &mut self.stage {
            if lines.len() > height || lines.iter().any(|line| line.width() > width) {
                *since = None;
                return vec![Line::styled("Enlarge the window to compare all codes.", WARN)];
            }
            since.get_or_insert_with(Instant::now);
        }
        lines
    }

    pub(super) fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let inner = width.saturating_sub(3);
        let title = Line::styled(format!("   {}", self.kind.title()), HOME_TEXT);
        let mut out = vec![title.clone(), Line::default()];
        let mut say = |text: &str, style: Style| out.extend(wrap(text, inner).into_iter().map(|l| Line::styled(format!("   {l}"), style)));
        let typing = |text: String| Line::from(vec![Span::styled("›  ", home_key()), Span::styled(text, HOME_TEXT), Span::styled("▏", HOME_META)]);
        match &self.stage {
            // the question stands in the line typed on till something is, then the title under it
            Stage::Asking => {
                let fields = self.kind.fields();
                let at = self.values.len() - 1;
                let value = self.values.last().map_or("", |v| v.as_str());
                let secret = fields[at].starts_with("Password");
                let shown = if secret { "•".repeat(value.chars().count()) } else { value.to_owned() };
                let mut first = typing(shown);
                if value.is_empty() {
                    first.spans.push(Span::styled(fields[at], HOME_META));
                }
                out = vec![first, Line::default(), title];
                if matches!(self.kind, Kind::Start | Kind::Join) {
                    let one = "A computer is signed in to one team's relay at a time.";
                    out.extend(wrap(one, inner).into_iter().map(|l| Line::styled(format!("   {l}"), HOME_META)));
                }
            }
            Stage::Working => say("Working…", HOME_META),
            Stage::Kit { kit, typed, wrong } => {
                say("Your recovery kit. It is shown once: write it down and keep it off this computer. It is what gets you back in if this computer is lost.", WARN);
                say(kit, HOME_TEXT);
                if *wrong {
                    say("Those are not its last 6 characters.", WARN);
                }
                say("Type its last 6 characters, to show you kept it:", HOME_META);
                out.push(typing(wrap(typed, inner).pop().unwrap_or_default()));
            }
            Stage::Look { said, .. } => say(said, HOME_TEXT),
            Stage::Done(done) => {
                match done {
                    Ok(said) => say(said, HOME_TEXT),
                    Err(why) => say(why, WARN),
                }
            }
        }
        out
    }
}

/// The codes of the computers the team's owner let in under that name.
fn codes_of(team: &str, name: &str, relay: Run) -> Result<Vec<String>, String> {
    let codes: Vec<String> = at(team, &["org", "devices", team], "", relay)?
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|d| d["account"] == name && d["approved"] == true)
        .filter_map(|d| d["fingerprint"].as_str().map(str::to_owned))
        .collect();
    if codes.is_empty() {
        return Err(format!("Nobody called {name} is in the team {team} yet. Invite them and let them in first."));
    }
    Ok(codes)
}

/// Changes nothing: what the second Enter would do, in words, and the codes it would do it for.
fn look(values: &[Secret], relay: Run) -> Result<(String, Vec<String>), String> {
    let [team, thread, name] = [0, 1, 2].map(|i| values.get(i).map_or("", |v| v.trim()));
    let codes = codes_of(team, name, relay)?;
    let shown = codes.iter().map(|c| two_rows(c)).collect::<Vec<_>>().join("\n\n");
    let said = format!("{name} will read {team}/{thread}, and you.\nCompare with what {name} sees:\n{shown}\n\nEnter makes it and invites them.");
    Ok((said, codes))
}

fn make(values: &[Secret], codes: &[String], relay: Run) -> Result<String, String> {
    let [team, thread, name] = [0, 1, 2].map(|i| values.get(i).map_or("", |v| v.trim()));
    at(team, &["thread", "create", team, thread], "", relay)?;
    at(team, &["membership", "init", team, thread], "", relay)?;
    at(team, &["thread", "share", team, thread, "account", name], "", relay)?;
    for code in codes {
        at(team, &["membership", "invite", team, thread, name, code], "", relay)?;
    }
    let _ = at(team, &["sync", &format!("{team}/{thread}")], "", relay);
    let mine = at(team, &["roster", "fingerprint"], "", relay)?;
    Ok(format!(
        "{team}/{thread} is made. Tell {name} to press o, and send them your code:\n{}\n\nOpen it once they have accepted, to let them read.",
        two_rows(mine.trim())
    ))
}

/// What is typed to show that the kit was kept.
fn tail(kit: &str) -> &str {
    kit.char_indices().rev().nth(5).map_or(kit, |(at, _)| &kit[at..])
}

/// `args` to `mallee relay`, at the team's relay.
fn at(team: &str, args: &[&str], input: &str, relay: Run) -> Result<String, String> {
    let at = remote(team, relay);
    let args: Vec<&str> = args.iter().copied().chain(at.iter().map(String::as_str)).collect();
    relay(&args, input)
}

/// `roster init`, whose kit is shown here and typed back.
fn enroll(exe: &Path, print: &str, at: Vec<String>, ask: impl FnOnce(Secret) -> Option<Secret>) -> Result<(), String> {
    let mut child = Command::new(exe)
        .args(["relay", "roster", "init", print, "--kit-pipe"])
        .args(at)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut kit = Secret::default();
    // Held open until the child has ended: it says a word more after the kit is saved, and dies on a closed pipe.
    let mut said = child.stdout.take().map(BufReader::new);
    let read = said.as_mut().map(|out| out.read_line(&mut kit));
    if let (Some(Ok(n)), Some(mut to)) = (read, child.stdin.take())
        && n > 0
    {
        match ask(Secret::new(kit.trim_end().to_owned())) {
            Some(typed) => _ = writeln!(to, "{}", typed.trim()),
            None => _ = child.kill(),
        }
    }
    if let Some(out) = &mut said {
        let _ = std::io::copy(out, &mut std::io::sink());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("the kit was not saved").to_owned())
}

/// The device of this account whose code is the one they sent. Spaces and capitals don't count.
fn device(listed: &str, name: &str, code: &str) -> Option<String> {
    let plain = |s: &str| s.chars().filter(char::is_ascii_hexdigit).collect::<String>().to_ascii_lowercase();
    let code = plain(code);
    (code.len() == 64).then_some(())?;
    listed.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).find_map(|d| {
        (d["account"] == name && plain(d["fingerprint"].as_str()?) == code).then(|| d["device"].as_str().map(str::to_owned))?
    })
}

fn run(kind: Kind, values: &[Secret], ask: impl FnOnce(Secret) -> Option<Secret>, relay: Run) -> Result<String, String> {
    let v: Vec<&str> = values.iter().map(|v| v.trim()).collect();
    match (kind, v.as_slice()) {
        (Kind::Start | Kind::Join, &[machine, team, name, _]) => {
            // (as typed: a password may begin or end with a space)
            let password = values[3].as_str();
            // The machine typed is the one used. A team's name already another's is said, not passed over.
            match pinned(team, relay) {
                Some(there) if there != machine => {
                    return Err(format!(
                        "This computer already knows a team {team} on {there}. Nothing was changed. Type that machine, or remove it first: mallee relay remote remove {team}"
                    ));
                }
                Some(_) => {}
                None if !machine.is_empty() => _ = relay(&["remote", "add", team, machine], "")?,
                None => {}
            }
            // An account made before is signed in to; the login says what is wrong where neither works.
            let _ = at(team, &["signup", name, "--password-stdin"], password, relay);
            at(team, &["login", name, "--password-stdin"], password, relay)?;
            let roster = at(team, &["roster", "list"], "", relay)?;
            if roster.contains("\"revision\":0") {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                enroll(&exe, at(team, &["roster", "fingerprint"], "", relay)?.trim(), remote(team, relay), ask)?;
            }
            if kind == Kind::Join {
                return Ok(format!("Tell whoever started the team your name: {name}\nWhen they have invited you, press c."));
            }
            at(team, &["org", "create", team], "", relay)?;
            Ok(format!(
                "The team {team} is made. Tell the others the relay machine and the team's name.\nPress i to invite each by name, and l to let them in with the code they send."
            ))
        }
        (Kind::Accept, &[team]) => {
            at(team, &["org", "accept", team], "", relay)?;
            let code = at(team, &["roster", "fingerprint"], "", relay)?;
            Ok(format!("Send this code to whoever started the team, by a way you both trust:\n{}", two_rows(code.trim())))
        }
        (Kind::Invite, &[team, name]) => {
            at(team, &["org", "invite", team, name], "", relay)?;
            Ok(format!("{name} is invited. They choose Accept an invitation (c), then send you their code."))
        }
        (Kind::OpenThread, &[team, thread, code]) => {
            let log = format!("{team}/{thread}");
            // (already let in: it only has to be fetched)
            if at(team, &["sync", &log], "", relay).is_ok() {
                return Ok(format!("{log} is open to you. It is on the list."));
            }
            let code: String = code.split_whitespace().collect();
            at(team, &["membership", "accept", team, thread, &code], "", relay)
                .map_err(|why| format!("{why}\nIf you have accepted already, wait to be let in and press o again."))?;
            Ok(format!("Accepted. When they have let you in, press o again to fetch {log}."))
        }
        (Kind::LetIn, &[team, name, code]) => {
            let listed = at(team, &["org", "devices", team], "", relay)?;
            let device = device(&listed, name, code).ok_or_else(|| {
                format!("That code is not {name}'s computer as the relay has it. Nobody was let in. Ask them for it again.")
            })?;
            at(team, &["org", "approve", team, name, &device], "", relay)?;
            Ok(format!("{name} is in."))
        }
        _ => Err("something is missing".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typed_machine_is_never_passed_over_for_a_pinned_one() {
        let asked = std::cell::RefCell::new(Vec::new());
        let pinned = |args: &[&str], _: &str| {
            asked.borrow_mut().push(args.join(" "));
            Ok(if args == ["remote", "list"] { "cafe\tcafe-box\torigin\n".to_owned() } else { String::new() })
        };
        let values: Vec<Secret> = ["shop-box", "shop", "bo", "a password long enough"].map(|v| Secret::new(v.into())).into();
        run(Kind::Join, &values, |_| None, &pinned).unwrap();
        let asked = asked.borrow();
        assert!(asked.iter().any(|a| a == "remote add shop shop-box"), "{asked:#?}");
        assert!(!asked.iter().any(|a| a.contains("cafe")), "{asked:#?}");
        // a team's name that is already another machine's is said, and nothing is signed in to
        let other = |args: &[&str], _: &str| Ok(if args == ["remote", "list"] { "shop\told-box\to\n".to_owned() } else { String::new() });
        assert!(run(Kind::Join, &values, |_| None, &other).unwrap_err().contains("old-box"));
    }

    #[test]
    fn the_last_six_of_the_kit_show_it_was_kept() {
        let mut form = Setup::new(Kind::Join);
        let (to, sent) = mpsc::channel();
        form.typed = Some(to);
        form.stage = Stage::Kit { kit: Secret::new("mallee1.abc.QrStUvWx".into()), typed: Secret::default(), wrong: false };
        form.paste("xxxxxx");
        form.key(KeyCode::Enter);
        assert!(sent.try_recv().is_err() && form.lines(60).iter().any(|l| l.to_string().contains("Those are not")));
        form.paste("StUvWx");
        form.key(KeyCode::Enter);
        assert_eq!(sent.try_recv().unwrap().as_str(), "mallee1.abc.QrStUvWx");
    }

    #[test]
    fn clipped_codes_cannot_be_confirmed() {
        let mut form = Setup::new(Kind::NewThread);
        form.stage = Stage::Look { values: vec![], said: "one\ntwo".into(), codes: vec![], since: Some(Instant::now() - LOOK) };
        form.display(60, 3);
        assert!(form.key(KeyCode::Enter));
        assert!(matches!(form.stage, Stage::Look { since: None, .. }));
        form.display(60, 4);
        assert!(matches!(form.stage, Stage::Look { since: Some(_), .. }));
    }

    #[test]
    fn a_thread_is_made_only_after_the_readers_codes_were_shown_and_for_exactly_those() {
        let asked = std::cell::RefCell::new(Vec::new());
        let code = "ab".repeat(32);
        let relay = |args: &[&str], _: &str| {
            asked.borrow_mut().push(args.join(" "));
            Ok(if args[..2] == ["org", "devices"] {
                format!("{{\"kind\":\"device\",\"account\":\"bo\",\"device\":\"K\",\"approved\":true,\"fingerprint\":\"{code}\"}}\n{{\"kind\":\"device\",\"account\":\"bo\",\"device\":\"L\",\"approved\":false,\"fingerprint\":\"{}\"}}", "cd".repeat(32))
            } else if args[0] == "sync" {
                return Err("not yours yet".into());
            } else {
                String::new()
            })
        };
        let values: Vec<Secret> = ["shop", "till", "bo"].map(|v| Secret::new(v.into())).into();
        let (said, codes) = look(&values, &relay).unwrap();
        assert!(said.contains(&two_rows(&code)) && !said.contains(&two_rows(&"cd".repeat(32))), "{said}");
        assert!(!asked.borrow().iter().any(|a| a.starts_with("thread ") || a.starts_with("membership ")), "nothing yet");
        make(&values, &codes, &relay).unwrap();
        let did: Vec<String> = asked.borrow().iter().filter(|a| a.starts_with("thread ") || a.starts_with("membership ")).cloned().collect();
        assert_eq!(did, ["thread create shop till", "membership init shop till", "thread share shop till account bo", &format!("membership invite shop till bo {code}")]);
        // the one invited accepts for the code its inviter sent, typed by hand, and for no other
        asked.borrow_mut().clear();
        let typed: Vec<Secret> = ["shop", "till", &grouped(&code)].map(|v| Secret::new(v.into())).into();
        run(Kind::OpenThread, &typed, |_| None, &relay).unwrap();
        assert!(asked.borrow().contains(&format!("membership accept shop till {code}")));
    }

    /// As `roster init` does: the kit, then a word more once it has the kit back.
    #[test]
    fn a_saved_kit_is_said_to_be_saved_though_more_is_printed_after_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let stand_in = dir.path().join("mallee");
        std::fs::write(&stand_in, "#!/bin/sh\necho mallee1.kit\nread typed\n[ \"$typed\" = mallee1.kit ] || exit 3\necho 'compare this fingerprint'\n").unwrap();
        std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(enroll(&stand_in, "print", Vec::new(), Some), Ok(()));
    }

    #[test]
    fn a_form_asks_each_line_in_turn_hides_the_password_and_only_their_code_lets_in() {
        let mut form = Setup::new(Kind::Join);
        form.key(KeyCode::Enter); // (the machine may be empty)
        form.key(KeyCode::Enter); // (the team may not)
        assert_eq!(form.values.len(), 2);
        for word in ["shop", "bo"] {
            form.paste(word);
            form.key(KeyCode::Enter);
        }
        form.paste("plum jam");
        let shown: String = form.lines(60).iter().map(Line::to_string).collect();
        assert!(shown.contains("••••••••") && !shown.contains("plum"), "{shown}");

        let print = "ab12".repeat(16);
        let listed = format!(r#"{{"kind":"device","account":"bo","device":"KEY","approved":false,"fingerprint":"{print}"}}"#);
        assert_eq!(device(&listed, "bo", &grouped(&print).to_uppercase()).as_deref(), Some("KEY"));
        assert_eq!(device(&listed, "cy", &print), None);
        assert_eq!(device(&listed, "bo", &"cd34".repeat(16)), None);
        assert_eq!(device(&listed, "bo", &print[..60]), None);
    }
}
