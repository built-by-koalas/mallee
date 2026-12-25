//! Use the same scoped review and author policy as the native review engine.
use mallee_review::{Add, NewStop, Open, Reviews};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    List,
    Prs,
    Base,
    Open {
        target: Open,
        name: Option<String>,
    },
    State,
    File {
        path: String,
    },
    ProposePath,
    SetPath {
        stops: Vec<NewStop>,
    },
    Add {
        finding: Add,
    },
    Reply {
        id: String,
        words: String,
    },
    Wontfix {
        id: String,
        why: String,
    },
    Resolve {
        id: String,
    },
    Reopen {
        id: String,
    },
    SendBack {
        id: String,
        why: String,
    },
    Apply {
        id: String,
    },
    Address {
        id: String,
        what: String,
    },
    Retype {
        id: String,
        kind: String,
    },
    Read {
        path: String,
    },
    Verdict {
        verdict: String,
    },
    Submit,
    Fix {
        ids: Vec<String>,
    },
    Pass,
    Evidence {
        id: String,
    },
    Check {
        id: String,
    },
    SetSummary {
        words: String,
    },
    Gate {
        name: String,
        state: String,
        why: String,
    },
    Rules,
    Learn {
        text: String,
        path: Option<String>,
    },
    Description,
    Pull,
}
impl Action {
    pub(super) fn execute(
        self,
        root: &std::path::Path,
        slug: Option<String>,
    ) -> mallee_review::Result<Value> {
        let reviews = Reviews::at(root)
            .as_agent(std::env::var_os("MALLEE_REVIEW_AGENT").is_some_and(|v| !v.is_empty()));
        let r = reviews.on(slug.as_deref().unwrap_or_default());
        Ok(match self {
            Self::List => json!(r.list()?),
            Self::Prs => json!(r.prs()?),
            Self::Base => json!(r.base()?),
            Self::Open { target, name } => json!(match name {
                Some(n) => r.open_fresh(&target, &n)?,
                None => r.open(&target)?,
            }),
            Self::State => json!(r.state()?),
            Self::File { path } => json!(r.file(&path)?),
            Self::ProposePath => json!(r.propose_path()?),
            Self::SetPath { stops } => json!(r.set_path(&stops)?),
            Self::Add { finding } => json!(r.add(&finding)?),
            Self::Reply { id, words } => json!(r.reply(&id, &words)?),
            Self::Wontfix { id, why } => json!(r.wontfix(&id, &why)?),
            Self::Resolve { id } => json!(r.resolve(&id)?),
            Self::Reopen { id } => json!(r.reopen(&id)?),
            Self::SendBack { id, why } => json!(r.send_back(&id, &why)?),
            Self::Apply { id } => json!(r.apply(&id)?),
            Self::Address { id, what } => json!(r.address(&id, &what)?),
            Self::Retype { id, kind } => json!(r.retype(&id, &kind)?),
            Self::Read { path } => json!(r.read(&path)?),
            Self::Verdict { verdict } => json!(r.verdict(&verdict)?),
            Self::Submit => json!(r.submit()?),
            Self::Fix { ids } => json!(r.fix(&ids.iter().map(String::as_str).collect::<Vec<_>>())?),
            Self::Pass => json!(r.pass()?),
            Self::Evidence { id } => json!(r.evidence(&id)?),
            Self::Check { id } => json!(r.check(&id)?),
            Self::SetSummary { words } => json!(r.set_summary(&words)?),
            Self::Gate { name, state, why } => json!(r.gate(&name, &state, &why)?),
            Self::Rules => json!(r.rules()?),
            Self::Learn { text, path } => json!(r.learn(&text, path.as_deref())?),
            Self::Description => json!(r.description()?),
            Self::Pull => json!(r.pull()?),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub file: String,
    pub line: u64,
    /// open, addressed, resolved or wontfix: how it stands, its line there or not
    pub state: String,
    /// its line has changed since, and reads so no more: what it was
    pub outdated: Option<String>,
    pub kind: String,
    pub first: String,
    /// who said it first
    pub by: String,
    /// what was said after it: (who, words)
    pub replies: Vec<(String, String)>,
    /// the lines it suggests in place of its own
    pub suggest: String,
    pub severity: String,
    /// who it is for, as the review keeps it ("" everyone, "me", an agent): what a new one is filed with
    pub for_who: String,
    /// on GitHub too (the review keeps where): posted, or pulled from it
    pub remote: bool,
    /// who it is from and for as you say it, and where it sits for you: the review's sender, to and tray
    pub sender: String,
    pub to: String,
    pub tray: String,
    /// a claimed fix whose diff the review kept
    pub has_evidence: bool,
}

impl From<&mallee_review::Thread> for Finding {
    fn from(t: &mallee_review::Thread) -> Finding {
        Finding {
            id: t.id.clone(),
            file: t.file.clone(),
            line: t.line,
            state: t.standing.clone(),
            outdated: (t.state == "detached").then(|| t.anchor_text.clone()),
            kind: t.kind.clone(),
            first: t.first.clone(),
            by: t.posts.first().map(|p| p.author.clone()).unwrap_or_default(),
            replies: t.posts.iter().skip(1).map(|p| (p.author.clone(), p.body.clone())).collect(),
            suggest: t.suggest.clone(),
            severity: t.severity.clone(),
            for_who: t.for_.clone(),
            remote: t.on_github(),
            sender: t.sender.clone(),
            to: t.to.clone(),
            tray: t.tray.clone(),
            has_evidence: t.has_evidence,
        }
    }
}

impl Finding {
    /// Its tray's place in the issues panel: waiting for you, going out, just you, done.
    pub fn tray_at(&self) -> usize {
        ["for_you", "going_out", "just_you", "done"].iter().position(|t| *t == self.tray).unwrap_or(if self.state == "open" { 1 } else { 3 })
    }
}
