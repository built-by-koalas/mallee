//! Settings rows are derived from the editor's fields. A patch reads the current file under the writer lock.
use super::*;

#[derive(Debug, Serialize, Deserialize)]
pub struct SettingsPage {
    pub name: String,
    pub rows: Vec<Setting>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Setting {
    pub id: String,
    pub name: String,
    pub value: String,
    pub choices: Vec<(String, String)>,
    pub kind: Kind,
    pub only: Option<Client>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    Terminal,
    Web,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Switch,
    Few,
    Many,
    Text,
}

fn label(value: &str) -> &str {
    match value {
        "" => "automatic",
        "true" => "on",
        "false" => "off",
        "#68b3ae" => "teal",
        "#f09871" => "orange",
        "#d4b168" => "gold",
        "#84c395" => "green",
        "#88aff8" => "blue",
        "#bc99ef" => "purple",
        _ => value,
    }
}
impl From<Row> for Setting {
    fn from(r: Row) -> Self {
        let only = (r.path == "background" || r.path == "tabs" || r.path.starts_with("tabs-"))
            .then_some(Client::Terminal);
        let kind = match r.choices {
            [] => Kind::Text,
            c if c == TOGGLE => Kind::Switch,
            c if c.len() <= 3 => Kind::Few,
            _ => Kind::Many,
        };
        let choices = r
            .choices
            .iter()
            .map(|&s| (s.into(), label(s).into()))
            .collect();
        Self {
            id: r.path,
            name: r.label,
            value: r.value,
            choices,
            kind,
            only,
        }
    }
}

fn pages(layout: &Layout, words: &str) -> Result<Vec<SettingsPage>, String> {
    let tools = layout
        .canvas
        .tool
        .keys()
        .chain(layout.chat.tool.keys())
        .cloned()
        .collect();
    let events = layout
        .canvas
        .event
        .keys()
        .chain(layout.chat.event.keys())
        .cloned()
        .collect();
    let mut pages = vec![];
    for &(page, name) in PAGES {
        if page == Page::Questions {
            let n = layout.notices;
            let rows = [
                ("asks", "Questions", n.asks),
                ("failed", "Failed", n.failed),
                ("done", "Done", n.done),
                ("out", "Outside Mallee", n.out),
            ]
            .into_iter()
            .map(|(key, title, value)| {
                Setting::from(Row {
                    label: title.into(),
                    value: value.to_string(),
                    path: format!("notices.{key}"),
                    choices: TOGGLE,
                })
            })
            .collect();
            pages.push(SettingsPage {
                name: "Notices".into(),
                rows,
            });
        }
        pages.push(SettingsPage {
            name: name.into(),
            rows: Editor::fields(layout, page, &tools, &events)?
                .into_iter()
                .map(Setting::from)
                .collect(),
        });
    }
    let query = words.trim().to_lowercase();
    if !query.is_empty() {
        for page in &mut pages {
            page.rows.retain(|r| {
                format!("{} {} {}", page.name, r.name, r.id)
                    .to_lowercase()
                    .contains(&query)
            })
        }
        pages.retain(|p| !p.rows.is_empty());
    }
    Ok(pages)
}

pub(crate) fn set(id: String, value: String) -> Result<(), String> {
    let _lock = lock_file()?;
    let text = source()?;
    let layout = parse(&text)?;
    if !pages(&layout, "")?
        .iter()
        .flat_map(|p| &p.rows)
        .any(|r| r.id == id)
    {
        return Err("Choose a setting on the Settings page.".into());
    }
    apply(&text, &layout, &[id, value]).map(drop)
}
pub(crate) fn change(args: &[String]) -> Result<bool, String> {
    let _lock = lock_file()?;
    let text = source()?;
    let layout = parse(&text)?;
    apply(&text, &layout, args)
}
fn apply(text: &str, layout: &Layout, args: &[String]) -> Result<bool, String> {
    let after = setting(layout, args)?;
    if *layout == after {
        return Ok(false);
    }
    save_locked(text, edited(text, layout, &after)?)?;
    Ok(true)
}

pub(crate) fn restore() -> Result<(), String> {
    let _lock = lock_file()?;
    restore_locked(&source()?).map(drop)
}

pub(crate) fn legacy(args: Option<Vec<String>>, undo: bool) -> Result<String, String> {
    let path = config_file("tui.toml");
    let status = if undo {
        restore()?;
        "Previous layout restored"
    } else if let Some(args) = args {
        if change(&args)? { "Saved" } else { "Unchanged" }
    } else {
        return Ok(format!(
            "# {}\n{}\n",
            path.display(),
            toml::to_string_pretty(&load()?).map_err(|e| e.to_string())?
        ));
    };
    Ok(format!("{status} · {}\n", path.display()))
}

impl crate::api::Backend {
    pub(crate) fn settings(&mut self, words: Option<String>) -> Result<crate::api::Reply, String> {
        let text = source()?;
        let problem = match parse(&text) {
            Ok(layout) => {
                self.last_layout = Some(layout);
                None
            }
            Err(e) => {
                if self.last_layout.is_none() {
                    self.last_layout = display_source().and_then(|good| parse(&good)).ok();
                }
                let line = toml::from_str::<Layout>(&text)
                    .err()
                    .and_then(|err| err.span())
                    .map(|s| {
                        text[..s.start].lines().count()
                            + usize::from(text[..s.start].ends_with('\n'))
                    })
                    .unwrap_or(1)
                    .max(1);
                Some(format!(
                    "Line {line} of tui.toml can't be read: {}",
                    e.trim_start_matches("tui.toml · ")
                ))
            }
        };
        let layout = self.last_layout.get_or_insert_with(Layout::default);
        let pages = pages(layout, words.as_deref().unwrap_or_default())?;
        let can_undo = previous(&text).is_ok();
        Ok(crate::api::Reply::Settings {
            pages,
            problem,
            can_undo,
        })
    }
}
