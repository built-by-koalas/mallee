//! Choices stay local until the person presses Send.
use mallee::{
    asks::{self, Reply},
    types::Asks,
};

#[derive(Default)]
pub(super) struct Stage {
    pub pick: Option<usize>,
    pub writing: bool,
    pub ticks: Vec<bool>,
    pub own: Option<usize>,
}

impl Stage {
    pub fn new(a: &Asks, agent: &str, custom: bool) -> Self {
        let own = custom.then(|| {
            asks::own_key(a, agent)
                .and_then(|key| key.parse().ok())
                .filter(|n| (1..=a.options.len()).contains(n))
                .unwrap_or(a.options.len() + 1)
        });
        Self { own, ticks: a.ticked.clone(), ..Self::default() }
    }

    pub fn choose(&mut self, a: &Asks, n: usize) {
        if n == 0 || (n > a.options.len() && Some(n) != self.own) {
            return;
        }
        self.writing = self.own == Some(n);
        if self.writing {
            if !asks::takes_note(a) {
                self.pick = None;
            }
        } else if let Some(tick) = self.ticks.get_mut(n - 1) {
            *tick = !*tick;
        } else {
            self.pick = Some(n);
        }
    }

    pub fn selected(&self, n: usize) -> bool {
        if self.own == Some(n) { self.writing } else { self.ticks.get(n - 1).copied().unwrap_or(self.pick == Some(n)) }
    }

    pub fn reply(&self, a: &Asks, text: &str) -> Option<Reply> {
        if self.writing {
            if text.trim().is_empty() {
                return None;
            }
            // Only attach a note to a deliberate choice. The terminal cursor isn't consent.
            if let Some(n) = self.pick.filter(|_| asks::takes_note(a)) {
                return Some(Reply::Note(n as u64, text.into()));
            }
            return Some(Reply::Words(text.into()));
        }
        if self.ticks.is_empty() {
            return Some(Reply::Choices(vec![self.pick? as u64]));
        }
        let choices: Vec<_> =
            self.ticks.iter().enumerate().filter(|(_, tick)| **tick).map(|(i, _)| i as u64 + 1).collect();
        (!choices.is_empty()).then_some(Reply::Choices(choices))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_deliberate_pick_can_be_sent() {
        let a = Asks {
            options: vec!["First".into(), "Second".into(), "Type something.".into()],
            selected: 1,
            ..Default::default()
        };
        let mut stage = Stage::new(&a, "claude", true);
        assert_eq!(stage.reply(&a, "unsent draft"), None);
        stage.choose(&a, 0);
        stage.choose(&a, 4);
        assert_eq!(stage.reply(&a, ""), None);
        stage.choose(&a, 2);
        assert!(stage.selected(2) && !stage.selected(1));
        assert_eq!(stage.reply(&a, ""), Some(Reply::Choices(vec![2])));
        stage.choose(&a, 3);
        assert!(!stage.selected(2));
        assert_eq!(stage.reply(&a, " "), None);
        assert_eq!(stage.reply(&a, "2"), Some(Reply::Words("2".into())));
        stage.choose(&a, 1);
        assert_eq!(stage.reply(&a, "2"), Some(Reply::Choices(vec![1])));
    }

    #[test]
    fn preserve_default_checks_and_attach_notes_to_the_intended_option() {
        let mut a =
            Asks { options: vec!["First".into(), "Second".into()], ticked: vec![true, false], ..Default::default() };
        let mut stage = Stage::new(&a, "claude", false);
        stage.choose(&a, 1);
        assert_eq!(stage.reply(&a, ""), None);
        stage.choose(&a, 2);
        assert_eq!(stage.reply(&a, ""), Some(Reply::Choices(vec![2])));
        a.ticked.clear();
        a.own = "Tab".into();
        a.selected = 1;
        let mut stage = Stage::new(&a, "codex", true);
        stage.choose(&a, 3);
        assert_eq!(stage.reply(&a, "why"), Some(Reply::Words("why".into())));
        stage.choose(&a, 2);
        stage.choose(&a, 3);
        assert_eq!(stage.reply(&a, "why"), Some(Reply::Note(2, "why".into())));
    }
}
