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
