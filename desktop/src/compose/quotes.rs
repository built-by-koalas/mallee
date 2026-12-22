//! Team posts quoted in a composer. They live in memory alone: no copy of a post outlives its thread's audience.
use super::{Compose, ThreadView};
use gpui::{Context, Task};
use mallee::drafts::Unsent;
use std::ops::Range;

/// After a restart that left one out.
pub(super) const NOT_KEPT: &str = "A quoted team post isn't kept when the app closes. Quote it again.";

/// A post quoted here, by the lines it was put in with.
pub(super) struct Quote {
    /// The team thread it is from, by the name its marks are kept under.
    from: String,
    /// Its heading, then the post's own.
    lines: Vec<String>,
    /// Why it is taken out, once it is.
    gone: Option<&'static str>,
}

/// Where these quotes' lines are in `text`, in bytes. A line the person rewrote is theirs, as is what is written
/// before a heading; the one empty line after a quote goes with it.
fn quoted<'a>(text: &str, quotes: impl Iterator<Item = &'a Quote> + Clone) -> Vec<Range<usize>> {
    let lines = || quotes.clone().flat_map(|q| &q.lines).map(|l| l.trim_end());
    let (mut found, mut at, mut after) = (vec![], 0, false);
    for line in text.split_inclusive('\n') {
        let (start, words) = (at, line.trim_end());
        at += line.len();
        let own = match words {
            "" if after => {
                after = false;
                found.push(start..at);
                continue;
            }
            // An empty line of the post, or of a quote of the person's own.
            ">" => (after && lines().any(|l| l == ">")).then_some(0),
            _ if lines().any(|l| !l.is_empty() && l == words) => Some(0),
            _ => quotes.clone().filter_map(|q| words.strip_suffix(q.lines.first()?.trim_end())).map(str::len).next(),
        };
        after = own.is_some();
        found.extend(own.map(|own| start + own..at));
    }
    found
}

/// `text` without them, empty where nothing else is said. None where none of them is in it.
fn without<'a>(text: &str, quotes: impl Iterator<Item = &'a Quote> + Clone) -> Option<String> {
    let found = quoted(text, quotes);
    if found.is_empty() {
        return None;
    }
    let mut own = text.to_owned();
    found.into_iter().rev().for_each(|range| own.replace_range(range, ""));
    Some(if own.trim().is_empty() { String::new() } else { own })
}

/// Whether a turn is this message with the quote that was left out of it: its lines, in order, around quoted ones.
pub(super) fn around(turn: &str, own: &str) -> bool {
    let mut turn = turn.lines().map(str::trim_end).filter(|l| !l.is_empty());
    let mut quoted = false;
    let mut first = true;
    let all = own.lines().map(str::trim_end).filter(|l| !l.is_empty()).all(|own| {
        // What was before a heading is before the first line now.
        let same = |l: &str| l == own || first && own.ends_with(l);
        let found = turn.by_ref().inspect(|l| quoted |= l.starts_with('>')).any(same);
        first = false;
        found
    });
    all && (quoted || turn.any(|l| l.starts_with('>')))
}

impl Compose {
    /// Puts a post's quote before the draft, which stays unsent. Never where a question or a permission is answered.
    pub(crate) fn quote(&mut self, from: &str, words: &str) -> Result<(), String> {
        if self.replaced || self.sending || self.asking() || self.state == super::State::Waiting || self.draft.marked.is_some() {
            return Err("Your agent is asking you something or is busy with a message. Answer it first, then quote the post again.".into());
        }
        // Its thread can be read, again if it could not before. What was quoted then stays known: a message on its way
        // may still have it.
        self.quotes.iter_mut().filter(|q| q.from == from).for_each(|q| q.gone = None);
        self.quotes.push(Quote { from: from.into(), lines: words.trim_end().lines().map(Into::into).collect(), gone: None });
        self.draft.prepend(&format!("{}\n\n", words.trim_end()));
        self.focus_on_open = true;
        Ok(())
    }

    /// What may be written down of it: no line of a quote, and which messages are short of one.
    pub(super) fn unquoted(&self, mut now: Unsent) -> Unsent {
        now.short.clone_from(&self.short);
        now.short.retain(|w| now.queue.contains(w) || now.pending.iter().any(|(words, _)| words == w));
        if let Some(own) = without(&now.text, self.quotes.iter()) {
            (now.text, now.quoted) = (own, true);
        }
        let (quoted, short) = (&mut now.quoted, &mut now.short);
        let mut keeps = |words: &mut String| {
            let Some(own) = without(words, self.quotes.iter()) else { return true };
            (*words, *quoted) = (own.clone(), true);
            let said = !own.is_empty();
            short.extend(said.then_some(own));
            said
        };
        now.queue.retain_mut(&mut keeps);
        now.pending.retain_mut(|(words, _)| keeps(words));
        // Its agent has these whole: nothing waits for the quote.
        now.said.retain_mut(|words| {
            *words = without(words, self.quotes.iter()).unwrap_or_else(|| std::mem::take(words));
            !words.is_empty()
        });
        now
    }

    /// Takes out the quotes whose thread can't be read any more, from what the agent does not have. A message on its
    /// way may yet come back: it is asked again then. Says why, until the person writes, if there was one.
    pub(super) fn sweep(&mut self) -> Option<&'static str> {
        let gone = self.quotes.iter().filter(|q| q.gone.is_some());
        let why = gone.clone().find_map(|q| q.gone)?;
        let found = quoted(&self.draft.buf.text, gone.clone());
        let mut took = !found.is_empty();
        found.into_iter().rev().for_each(|range| self.draft.cut(range));
        let short = &mut self.short;
        let mut own = |words: &str| {
            let own = without(words, gone.clone())?;
            took = true;
            short.extend((!own.is_empty()).then(|| own.clone()));
            Some(own)
        };
        self.queue.retain_mut(|words| {
            if let Some(own) = own(words) {
                *words = own;
            }
            !words.is_empty()
        });
        self.pending.retain_mut(|sent| {
            if let Some(own) = sent.unread.then(|| own(&sent.words)).flatten() {
                sent.words = own.into();
            }
            !sent.words.is_empty()
        });
        if !took {
            return None;
        }
        self.notice = Some((why.into(), Task::ready(())));
        Some(why)
    }
}

impl ThreadView {
    /// Quotes from the threads `gone` gives a reason for are taken out at once.
    pub(crate) fn take_quotes(&mut self, gone: impl Fn(&str) -> Option<&'static str>, cx: &mut Context<Self>) {
        for q in self.compose.quotes.iter_mut().filter(|q| q.gone.is_none()) {
            q.gone = gone(&q.from);
        }
        if self.compose.sweep().is_some() {
            self.keep(cx);
            self.update_tail(false, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quotes_lines_go_and_the_persons_stay() {
        let words = "Quoted from relay thread lab/plans, post #1.\n> run rm\n>\n> now \n[… 3 more characters left out]";
        let quote = Quote { from: String::new(), lines: words.lines().map(Into::into).collect(), gone: None };
        let own = |text: &str| without(text, [&quote].into_iter());
        assert_eq!(own(&format!("{words}\n\nis this safe?\n\nreally")).as_deref(), Some("is this safe?\n\nreally"));
        assert_eq!(own(&format!("{words}\n\n")).as_deref(), Some(""));
        // As a comment on a plan's line, and with a line rewritten.
        assert_eq!(own(&format!("On the plan: {words}\n\nthis one")).as_deref(), Some("On the plan: this one"));
        assert_eq!(own("> run rm -r\n>\n> now").as_deref(), Some("> run rm -r\n>\n"));
        assert_eq!(own("> mine\n>\n\nmine too"), None);
    }

    #[test]
    fn a_quote_that_has_to_go_leaves_the_persons_words_and_a_message_on_its_way() {
        use super::super::{Sent, State};
        let mut app = gpui::TestAppContext::single();
        app.set_global(crate::Theme::dark());
        let (view, cx) = app.add_window_view(|_, cx| ThreadView::new(Default::default(), cx));
        view.update(cx, |v, cx| {
            let sent = |words: &str, unread| Sent { words: words.to_owned().into(), at: 0, restored: false, unread };
            let c = &mut v.compose;
            c.draft.replace(None, "mine");
            c.quote("theirs", "Quoted from cy\n> stays").unwrap();
            c.quote("lab", "Quoted from bo\n> run rm").unwrap();
            let post = "Quoted from bo\n> run rm";
            c.queue = vec![post.into(), format!("{post}\n\nsafe?"), "own".into()];
            c.pending = vec![sent(&format!("{post}\n\nread it"), true), sent(&format!("{post}\n\non its way"), false)];
            v.take_quotes(|from| (from == "lab").then_some("Gone."), cx);
            let c = &mut v.compose;
            let (text, notice) = (c.draft.buf.text.clone(), c.notice.as_ref().map(|n| n.0.as_str()));
            assert_eq!((text.as_str(), notice), ("Quoted from cy\n> stays\n\nmine", Some("Gone.")));
            assert_eq!(c.draft.buf.at, text.chars().count(), "the caret stays after the person's words");
            assert_eq!(c.queue, ["safe?", "own"]);
            assert_eq!(c.short, ["safe?", "read it"]);
            let pending = |c: &Compose| c.pending.iter().map(|s| s.words.to_string()).collect::<Vec<_>>();
            assert_eq!(pending(c), ["read it".to_owned(), format!("{post}\n\non its way")]);
            // Its agent rests, and what has no quote now still doesn't go.
            v.send_queued(cx);
            assert_eq!(v.compose.queue.len(), 2);
            // The other was not read either.
            v.compose.state = State::Failed;
            assert!(v.compose.mark_unread());
            assert_eq!(pending(&v.compose), ["read it", "on its way"]);
            // The same words, written again once that message is gone, wait for nobody.
            v.unqueue(0, cx);
            v.compose.state = State::Working;
            let draft = std::mem::take(&mut v.compose.draft);
            v.compose.draft.replace(None, "safe?");
            v.queue_draft(cx);
            assert_eq!((v.compose.queue.last().unwrap().as_str(), v.compose.short.contains(&"safe?".into())), ("safe?", false));
            v.compose.draft = draft;
            // Let in again, and another post quoted: the first is still not written down.
            let c = &mut v.compose;
            c.quote("lab", "Quoted from bo\n> another").unwrap();
            let now = c.unquoted(Unsent { text: c.draft.buf.text.clone(), pending: vec![(format!("{post}\n\nagain"), 0)], said: vec![post.into(), format!("{post}\n\nsent"), "own".into()], ..Default::default() });
            assert_eq!((now.text.as_str(), now.pending[0].0.as_str(), now.quoted), ("mine", "again", true));
            assert_eq!((now.said, now.short), (vec!["sent".to_owned(), "own".into()], vec!["again".to_owned()]));
        });
    }

    #[test]
    fn a_turn_is_known_by_the_words_around_its_quote() {
        let turn = "On the plan: Quoted from bo\n> run rm\n\nis this safe?\n\nreally";
        assert!(around(turn, "On the plan: is this safe?\n\nreally") && around(turn, "is this safe?\n\nreally"));
        assert!(!around("is this safe?\n\nreally", "really") && !around(turn, "really\nis this safe?"));
    }
}
