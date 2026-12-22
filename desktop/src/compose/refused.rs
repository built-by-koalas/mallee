//! A question that can't be answered from this window, and where it can. The thread and the Inbox say the same.
use crate::machines::tilde;
use mallee::{
    asks::{unread, visible},
    mux::Pane,
    remote::quote,
    sub::Question,
};

pub(crate) struct Refused {
    /// Where it is answered, then the steps. Not why: it can be all on the screen and still not be taken here.
    pub says: String,
    /// The first step, to paste in a terminal.
    pub command: String,
}

/// None for one that takes an answer here. A stream's request comes whole, whatever its words are.
pub(crate) fn refused(p: &Pane, q: &Question) -> Option<Refused> {
    if q.verified() && (q.request.is_some() || !unread(&p.agent, &q.asks)) {
        return None;
    }
    let command = match p.cwd.as_str() {
        "" => "mallee".into(),
        dir => format!("cd {} && mallee", quote(dir)),
    };
    Some(Refused { says: format!("This request is answered in {}'s own terminal. {} and choose Answer in Terminal.", p.agent, open(p)), command })
}

fn open(p: &Pane) -> String {
    let at = if p.cwd.is_empty() { String::new() } else { format!(" in {}", visible(&tilde(&p.cwd))) };
    format!("Run mallee{at}, open this conversation")
}

/// Where to look when it waits for something no window can read: a sign-in, or opencode asking why it was told no.
pub(crate) fn waits(p: &Pane) -> String {
    format!("{} waits for you in its own terminal. {} and press Ctrl+\\ to see it.", p.agent, open(p))
}

#[test]
fn a_question_not_shown_whole_says_where_it_is_answered() {
    let ask = |agent: &str, text: &str, options: &[&str]| {
        let p = Pane { agent: agent.into(), cwd: "/src/kim's shop".into(), ..Default::default() };
        let options = options.iter().map(|o| o.to_string()).collect();
        let asks = mallee::types::Asks { text: text.into(), options, prompt: Some("a".into()), ..Default::default() };
        (p, Question { asks, request: None, custom: false })
    };
    let (p, mut q) = ask("codex", "Allow shop to run tool \"refund\"?", &["Allow", "Allow for this session", "Cancel"]);
    let r = refused(&p, &q).unwrap();
    assert_eq!(r.says, "This request is answered in codex's own terminal. Run mallee in /src/kim's shop, open this conversation and choose Answer in Terminal.");
    assert_eq!(r.command, r"cd '/src/kim'\''s shop' && mallee");
    let nowhere = refused(&Pane { cwd: String::new(), ..p.clone() }, &q).unwrap();
    assert!(nowhere.says.contains("terminal. Run mallee, open") && nowhere.command == "mallee");
    assert_eq!(waits(&p), "codex waits for you in its own terminal. Run mallee in /src/kim's shop, open this conversation and press Ctrl+\\ to see it.");
    q.request = Some("r".into());
    assert!(refused(&p, &q).is_none(), "a stream's");

    let (p, mut q) = ask("codex", "Which suite?", &["Unit", "All"]);
    assert!(refused(&p, &q).is_none());
    q.asks.prompt = None;
    assert!(refused(&p, &q).is_some(), "one that can't be verified");
    let (p, mut q) = ask(
        "codex",
        "Would you like to run the following command?\n$ ls",
        &["Yes, proceed", "No, and tell Codex what to do differently"],
    );
    (q.asks.numbered, q.asks.drawn) = (true, q.asks.text.clone());
    assert!(refused(&p, &q).is_some(), "whole, and still codex's own");
    let (p, mut q) = ask("opencode", "Allow $ ls", &["Allow once", "Always allow", "Reject"]);
    (q.asks.across, q.asks.drawn) = (true, "△ Permission required\n$ ls".into());
    assert!(refused(&p, &q).is_some(), "it offers more than this once");
    q.asks.options.remove(1);
    assert!(refused(&p, &q).is_none(), "this once or not");
}
