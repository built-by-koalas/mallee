//! The choices a reply ends on: a short list after a question, each one a thing to say back.

/// The choices a reply ends by offering: the list it closes with, after a line that asks (ends in "?" or ":").
/// Each said as it would be answered: without its list mark and the "or" that joins it to the next.
pub fn offered(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let item = |l: &str| {
        let t = l.trim_start();
        t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|(_, r)| r)).map(str::to_string)
    };
    let mut items = vec![];
    let mut at = lines.len();
    while at > 0 && let Some(i) = item(lines[at - 1]) {
        items.insert(0, i);
        at -= 1;
    }
    let lead = lines[..at].iter().rev().find(|l| !l.trim().is_empty()).map_or("", |l| l.trim());
    // a ":" asks when it ends a sentence ("tell me what it should mean:") or names the choices; a heading
    // ("Verification:", "Changed:") only lists what was done
    let words = lead.split_whitespace().count();
    let names_choices = ["option", "choice", "pick", "either"].iter().any(|w| lead.to_lowercase().contains(w));
    let asks = lead.ends_with('?') || (lead.ends_with(':') && (words >= 4 || names_choices));
    if !(2..=6).contains(&items.len()) || !asks {
        return vec![];
    }
    items
        .iter()
        .map(|i| {
            let i = i.trim().trim_end_matches(['.', ',', ';']);
            let i = i.strip_suffix(", or").or_else(|| i.strip_suffix(" or")).unwrap_or(i);
            i.trim_end_matches([',', ';']).replace("**", "").replace('`', "").trim().to_string()
        })
        .filter(|i| !i.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_offers_the_choices_it_ends_with() {
        let said = "I can't archive them.\n\nIf you want that anyway, tell me what \"archived\" should mean:\n\n- moved to a folder you name, or\n- deleted for good.\n";
        assert_eq!(offered(said), ["moved to a folder you name", "deleted for good"]);
        assert_eq!(offered("Which one?\n1. **Fast** path\n2. Safe path"), ["Fast path", "Safe path"]);
        assert!(offered("Changed:\n- one file").is_empty(), "one item is not a choice");
        assert!(offered("Done.\n\n- a\n- b").is_empty(), "a list after no question");
        assert!(offered("Which?\n- a\n- b\n\nThen I will go on.").is_empty(), "not at the end");
        assert!(offered("Done.\n\nVerification:\n- npx tsc -b passed\n- npm run lint passed").is_empty(), "a heading, not a question");
        assert_eq!(offered("Options:\n- a\n- b"), ["a", "b"]);
    }
}
