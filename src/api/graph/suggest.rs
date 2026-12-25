//! One read-only agent turn. Only a reviewed, revision-bound draft can be applied.
use super::{Back, Backend, Graph, StepView, apps, side};
use apps::Edit;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Mutex};

#[derive(Debug, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub words: String,
    pub edits: Vec<Edit>,
    pub rows: Vec<Vec<StepView>>,
    pub back: Vec<Back>,
}

struct Pending {
    id: String,
    revision: u64,
    source: String,
}

// The web dispatcher opens a fresh Backend per call. Never persist suggested edits.
static PENDING: Mutex<VecDeque<Pending>> = Mutex::new(VecDeque::new());
const STALE: &str = "The app changed meanwhile. Ask again.";

impl Backend {
    pub(crate) fn suggest(&mut self, revision: u64, words: String) -> Result<Suggestion, String> {
        if !side::enabled() {
            return Err("Enable New layout first.".into());
        }
        if words.trim().is_empty() || words.len() > 8192 {
            return Err("Describe a change in up to 8 KiB.".into());
        }
        let mut draft = self.registry.draft(None)?;
        if draft.revision != revision {
            return Err(STALE.into());
        }
        let raw = apps::suggest(&draft.source, &words)?;
        let refuse = |why: String| format!("I can't do that in this app: {why}");
        let edits: Vec<Edit> = serde_json::from_str(&raw).map_err(|e| refuse(e.to_string()))?;
        if edits.is_empty() || edits.len() > 128 {
            return Err(refuse("expected 1 to 128 edits.".into()));
        }
        let mut selected = None;
        for edit in &edits {
            let factory = match edit {
                Edit::AddStep { factory, .. }
                | Edit::RemoveStep { factory, .. }
                | Edit::MoveStep { factory, .. }
                | Edit::SetStep { factory, .. }
                | Edit::Assign { factory, .. } => factory,
                _ => return Err(refuse("only step edits are allowed.".into())),
            };
            if selected.replace(factory).is_some_and(|old| old != factory) {
                return Err(refuse("choose one workflow at a time.".into()));
            }
            draft.change(edit).map_err(refuse)?;
            if draft.source.len() > 1_048_576 {
                return Err(refuse("draft exceeds 1 MiB.".into()));
            }
        }
        let manifest = apps::Manifest::parse(&draft.source).map_err(refuse)?;
        let flow = super::select(&manifest, selected.map(String::as_str)).map_err(refuse)?;
        let graph = Graph::draw(&flow.workflow(), Some(flow), None, None)?;
        if self.registry.draft(None)?.revision != revision {
            return Err(STALE.into());
        }
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let id = format!("{:032x}", u128::from_le_bytes(random));
        let mut pending = PENDING.lock().map_err(|_| STALE)?;
        if pending.len() == 16 {
            pending.pop_front();
        }
        pending.push_back(Pending {
            id: id.clone(),
            revision,
            source: draft.source,
        });
        let words = match edits.as_slice() {
            [Edit::AddStep { .. }] => "I'd add one step.".to_owned(),
            [Edit::MoveStep { step, .. }] => format!("I'd move {step}."),
            [Edit::RemoveStep { step, .. }] => format!("I'd remove {step}."),
            [_] => "I'd change one step.".to_owned(),
            _ => format!("I'd make {} changes to {}.", edits.len(), flow.title),
        };
        Ok(Suggestion {
            id,
            words,
            edits,
            rows: graph.rows,
            back: graph.back,
        })
    }

    pub(crate) fn apply_suggestion(&mut self, id: &str) -> Result<apps::Draft, String> {
        if !side::enabled() {
            return Err("Enable New layout first.".into());
        }
        let item = {
            let mut pending = PENDING.lock().map_err(|_| STALE)?;
            let n = pending.iter().position(|p| p.id == id).ok_or(STALE)?;
            pending.remove(n).ok_or(STALE)?
        };
        if self.registry.draft(None)?.revision != item.revision {
            return Err(STALE.into());
        }
        self.registry.draft(Some((
            item.revision,
            Edit::Save {
                source: item.source,
            },
        )))
    }
}
