//! Codex can attach a note to any option. Its number submits immediately, so
//! a note must move the cursor first, then open and verify the separate editor.
use super::{Asks, Reply, changes, same};
use crate::mux;
use std::{thread, time::Duration};

struct Card {
    question: Asks,
    note: Option<String>,
    editing: bool,
}

pub fn takes_note(a: &Asks) -> bool { a.own == "Tab" }

impl Card {
    fn shown(&self) -> Asks {
        let mut a = self.question.clone();
        if !self.editing && let Some(note) = &self.note && let Some(tab) = a.tabs.get_mut(a.tab) {
            a.text.push_str(&format!("\nAttached note (kept unless replaced)\n{note}"));
            tab.1 = true;
        }
        a
    }
}

pub(super) fn on_screen(screen: &str) -> Option<Asks> {
    card(screen).map(|c| c.shown())
}

fn card(screen: &str) -> Option<Card> {
    if !screen.contains("tab to add notes") && !screen.contains("tab or esc to clear notes") { return None; }
    let lines: Vec<_> = screen.trim_end().lines().map(str::trim).collect();
    let (head, step, total) = lines.iter().enumerate().rev().find_map(|(i, l)| {
        let (step, total) = l.strip_prefix("Question ")?.split_whitespace().next()?.split_once('/')?;
        Some((i, step.parse::<usize>().ok()?, total.parse::<usize>().ok()?))
    })?;
    if !(1..=64).contains(&total) || !(1..=total).contains(&step) { return None; }
    let body = &lines[head + 1..];
    let footer = body.iter().rposition(|l| l.starts_with("tab to add notes") || l.starts_with("tab or esc to clear notes"))?;
    let (mut body, hints) = body.split_at(footer);
    if hints.len() > 3 || !hints.iter().any(|l| l.contains("enter to submit"))
        || hints[1..].iter().any(|l| !l.starts_with('←') && !l.starts_with("enter to submit") && !l.starts_with("esc to interrupt")) { return None; }
    let note = if hints[0].starts_with("tab or esc") {
        let end = body.iter().rposition(|l| l.starts_with("────"))?;
        let top = body[..end].iter().rposition(|l| l.starts_with("────"))? + 1;
        let field = body[top..end].join(" ");
        body = &body[..top - 1];
        Some(field.strip_prefix("› ")?.split_whitespace().collect::<Vec<_>>().join(" "))
    } else { None };
    let first = body.iter().position(|l| l.trim_start_matches("› ").starts_with("1. "))?;
    let mut question = mallee_driver::asks::by("codex", &body[first..].join("\n"))?;
    if !question.numbered || !question.ticked.is_empty() { return None; }
    question.text = body[..first].join(" ").trim().to_owned();
    if question.text.is_empty() { return None; }
    for (option, note) in question.options.iter_mut().zip(question.notes.iter_mut()) {
        if let Some((name, detail)) = option.split_once("  ") {
            *note = format!("{} {note}", detail.trim()).trim().to_string();
            *option = name.to_owned();
        }
        // Mallee displays the configured note key in the question footer.
        if option == "None of the above" && let Some(text) = note.strip_suffix(" (tab)") {
            note.truncate(text.len());
        }
    }
    question.own = "Tab".into();
    if total > 1 {
        question.tabs = (1..=total).map(|i| (format!("Q{i}"), false)).collect();
        question.tab = step - 1;
    }
    // On a previously answered question, Codex shows the note but keeps focus in the list.
    let editing = note.is_some() && (total == 1 || !hints.iter().any(|l| l.contains("to navigate questions")));
    Some(Card { question, note, editing })
}

/// Whether a note is being written, where Escape only leaves its field.
pub(super) fn noting(screen: &str) -> bool { card(screen).is_some_and(|c| c.editing) }

pub(super) fn reply(prompt: &super::Prompt<'_>, expected: &Asks, reply: &Reply) -> Result<(), String> {
    let pane = prompt.pane;
    let before = card(&mux::capture(pane)).filter(|c| super::same_content(&c.shown(), expected))
        .ok_or("The Codex question changed. Check Terminal.")?;
    if before.editing { return Err("Finish the open note in Terminal".into()); }
    let (choice, text) = match reply {
        Reply::Choices(ns) => {
            let n = changes(expected, ns)?[0];
            if n > 9 { return Err("Choose this option in Terminal".into()); }
            return prompt.answer(&[&n.to_string()], false);
        }
        Reply::Note(n, text) => (*n, text),
        Reply::Words(text) => {
            let n = expected.options.iter().position(|s| s == "None of the above").ok_or("Choose an option for this note")?;
            (n as u64 + 1, text)
        }
    };
    changes(expected, &[choice])?;
    if text.trim().is_empty() { return Err("Type a note first".into()); }
    if text.chars().any(|c| c.is_control() && !c.is_ascii_whitespace()) {
        return Err("Remove control characters from the note".into());
    }
    let at = before.question.selected;
    if at != choice {
        prompt.keys(&vec![if at < choice { "Down" } else { "Up" }; choice.abs_diff(at) as usize], false)?;
    }
    let wait = |editing: bool, note: Option<&str>| -> Result<(), String> {
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(70));
            if let Some(c) = card(&mux::capture(pane)) {
                if !same(&c.question, &before.question) { break; }
                if c.question.selected == choice && c.editing == editing && c.note.as_deref() == note { return Ok(()); }
            }
        }
        Err("Check the selected option and note in Terminal".into())
    };
    if at != choice { wait(false, before.note.as_deref())?; }
    prompt.keys(&["Tab"], at != choice)?;
    if let Some(previous) = before.note.as_deref() {
        wait(true, Some(previous))?;
        prompt.keys(&["C-u"], true)?;
    }
    wait(true, Some("Add notes"))?;
    prompt.paste(text, true)?;
    wait(true, Some(&text.split_whitespace().collect::<Vec<_>>().join(" ")))?;
    prompt.answer(&["Enter"], true)
}

#[test]
fn wrapped_question_and_note_stay_separate_from_options() {
    let screen = "  Question 1/2 (2 unanswered)
  Which colour for the text?
  Do you have a preference?

  › 1. Red                More detail on why
                          red might work.
    2. Blue               Use blue.
    3. None of the above  Optionally, add
                          details in notes
                          (tab)

  tab to add notes | enter to submit answer
  ←/→ to navigate questions | esc to interrupt";
    let a = on_screen(screen).unwrap();
    assert_eq!(a.text, "Which colour for the text? Do you have a preference?");
    assert_eq!(a.options, ["Red", "Blue", "None of the above"]);
    assert_eq!(a.notes[0], "More detail on why red might work.");
    assert_eq!(a.notes[2], "Optionally, add details in notes");
    assert_eq!(a.tabs.len(), 2);
    let editor = format!("{}\n──────\n› 1. Not a choice\n──────\ntab or esc to clear notes\nenter to submit answer",
        screen.split_once("tab to add notes").unwrap().0);
    let c = card(&editor).unwrap();
    assert!(c.editing && same(&a, &c.question));
    assert_eq!(c.note.as_deref(), Some("1. Not a choice"));
    assert!(on_screen(&format!("{screen}\n› New chat")).is_none());
    assert!(on_screen(&screen.replace("1/2", "3/2")).is_none());
}
