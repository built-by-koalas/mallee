//! Edit the dependency edges in the manifest, retaining the original TOML nodes.
use super::*;
use crate::factory::app::{Route, Task};
use toml_edit::{DocumentMut, InlineTable, Item, TableLike, Value};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    Before(String),
    After(String),
    Beside(String),
    End,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Agent,
    Command,
    Decision,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Owner,
    Text,
    Back,
}

fn put(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
        return;
    }
    table.insert(key, Item::Value(value));
}

fn position(steps: &[Task], id: &str) -> Result<usize> {
    steps
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| format!("No step named {id}."))
}

fn routes(steps: &mut [Task]) {
    let mut previous = None;
    let mut input = None;
    for s in steps {
        s.route = Some(Route {
            after: previous.into_iter().collect(),
            input: input.clone(),
            contains: None,
        });
        previous = Some(s.id.clone());
        if s.action.assignable() || s.action == Step::Compose {
            input = previous.clone();
        }
    }
}

fn write_routes(doc: &mut Item, steps: &[Task]) -> Result<()> {
    for (i, s) in steps.iter().enumerate() {
        let table = doc[i].as_table_like_mut().ok_or("Expected a step")?;
        if s.back.is_none() {
            table.remove("back");
        }
        let Some(r) = &s.route else { continue };
        if !table.contains_key("route") {
            table.insert("route", toml_edit::value(InlineTable::new()));
        }
        let route = table
            .get_mut("route")
            .and_then(Item::as_table_like_mut)
            .ok_or("Expected route")?;
        let same = route
            .get("after")
            .and_then(Item::as_array)
            .is_some_and(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .eq(r.after.iter().map(String::as_str))
            });
        if !same {
            let parents: toml_edit::Array = r.after.iter().map(String::as_str).collect();
            put(route, "after", parents.into());
        }
        if route.get("input").and_then(Item::as_str) != r.input.as_deref() {
            match &r.input {
                Some(id) => put(route, "input", id.as_str().into()),
                None => {
                    route.remove("input");
                }
            }
        }
    }
    Ok(())
}

fn detach(steps: &mut [Task], removed: &Task, notes: &mut Vec<String>) {
    let mut ancestors =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for s in steps {
        if s.back.as_ref() == Some(&removed.id) {
            s.back = None;
            notes.push(format!(
                "{} no longer goes back to {}.",
                s.title, removed.title
            ));
        }
        let (Some(r), Some(old)) = (&mut s.route, &removed.route) else {
            continue;
        };
        let indirect = r
            .after
            .iter()
            .filter_map(|id| ancestors.get(id))
            .flatten()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        if r.after.contains(&removed.id) {
            r.after.retain(|p| p != &removed.id);
            for p in &old.after {
                if !r.after.contains(p) && !indirect.contains(p) {
                    r.after.push(p.clone());
                }
            }
            notes.push(format!(
                "{} no longer waits for {}.",
                s.title, removed.title
            ));
        }
        ancestors.insert(
            s.id.clone(),
            indirect
                .into_iter()
                .chain(r.after.iter().cloned())
                .collect(),
        );
        if r.input.as_ref() == Some(&removed.id) {
            r.input = old.input.clone();
            notes.push(format!("{} no longer reads {}.", s.title, removed.title));
        }
    }
}

fn place(steps: &mut [Task], step: &mut Task, at: &Spot, graph: bool) -> Result<usize> {
    let index = match at {
        Spot::Before(id) => position(steps, id)?,
        Spot::Beside(id) | Spot::After(id) => position(steps, id)? + 1,
        Spot::End => steps.len(),
    };
    if !graph {
        return Ok(index);
    }
    let produces = |s: &Task| s.action.assignable() || s.action == Step::Compose;
    let (after, input) = match at {
        Spot::Before(_) => {
            let target = steps[index].route.as_mut().ok_or("Missing route")?;
            let parents = std::mem::replace(&mut target.after, vec![step.id.clone()]);
            let input = target.input.clone();
            if produces(step) {
                target.input = Some(step.id.clone());
            }
            (parents, input)
        }
        Spot::After(id) | Spot::Beside(id) => {
            let target = &steps[index - 1];
            let route = target.route.as_ref().ok_or("Missing route")?;
            let beside = matches!(at, Spot::Beside(_));
            let edge = if beside {
                if route.after.is_empty() {
                    return Err("The first step must run alone.".into());
                }
                (route.after.clone(), route.input.clone())
            } else {
                (
                    vec![id.clone()],
                    if produces(target) {
                        Some(id.clone())
                    } else {
                        route.input.clone()
                    },
                )
            };
            for s in &mut steps[index..] {
                let r = s.route.as_mut().ok_or("Missing route")?;
                if let Some(n) = r.after.iter().position(|v| v == id) {
                    if beside {
                        r.after.push(step.id.clone());
                    } else {
                        r.after[n] = step.id.clone();
                        if produces(step) && r.input.as_ref() == Some(id) {
                            r.input = Some(step.id.clone());
                        }
                    }
                }
            }
            edge
        }
        Spot::End => {
            let tips = steps.iter().filter(|s| {
                !steps
                    .iter()
                    .any(|v| v.route.as_ref().is_some_and(|r| r.after.contains(&s.id)))
            });
            (
                tips.map(|v| v.id.clone()).collect(),
                steps
                    .iter()
                    .rev()
                    .find(|s| produces(s))
                    .map(|s| s.id.clone()),
            )
        }
    };
    step.route = Some(Route {
        after,
        input,
        contains: step.route.take().and_then(|r| r.contains),
    });
    Ok(index)
}

fn add(kind: StepKind, steps: &[Task]) -> Result<(Task, Item)> {
    let (name, owner, action, text) = match kind {
        StepKind::Agent => ("Agent", "Agent", "worker", "Describe the work."),
        StepKind::Command => ("Command", "Command", "command", ""),
        StepKind::Decision => ("Decision", "You", "review", "Approve this work?"),
    };
    let id = (1..=32)
        .map(|i| format!("{action}-{i}"))
        .find(|id| !steps.iter().any(|s| &s.id == id))
        .ok_or("At most 32 steps.")?;
    let mut node = InlineTable::new();
    for (key, value) in [
        ("id", id.as_str()),
        ("title", name),
        ("owner", owner),
        ("action", action),
        ("text", text),
    ] {
        node.insert(key, value.into());
    }
    let task = Task {
        id,
        title: name.into(),
        owner: owner.into(),
        action: match kind {
            StepKind::Agent => Step::Worker,
            StepKind::Command => Step::Command,
            StepKind::Decision => Step::Review,
        },
        text: text.into(),
        back: None,
        route: None,
        model: None,
    };
    Ok((task, toml_edit::value(node)))
}

impl Draft {
    pub(crate) fn change(&mut self, edit: &Edit) -> Result<()> {
        let factory = match edit {
            Edit::Assign {
                factory,
                step,
                agent,
            } => return self.assign(factory, step, *agent),
            Edit::AddStep { factory, .. }
            | Edit::MoveStep { factory, .. }
            | Edit::RemoveStep { factory, .. }
            | Edit::SetStep { factory, .. } => factory,
            _ => return Err("Expected a step edit.".into()),
        };
        let mut doc = self.source.parse::<DocumentMut>().map_err(err)?;
        let mut app: Manifest = toml::from_str(&self.source).map_err(err)?;
        if app.factories.is_empty() && matches!(edit, Edit::AddStep { .. }) {
            if !identifier(factory) {
                return Err("Invalid factory name".into());
            }
            let mut f = InlineTable::new();
            f.insert("id", factory.as_str().into());
            f.insert("title", app.name.as_str().into());
            f.insert("steps", toml_edit::Array::new().into());
            doc["factories"]
                .as_array_mut()
                .ok_or("Expected factories")?
                .push(f);
            let index = app
                .pages
                .iter()
                .position(|p| p.id == app.entry)
                .ok_or("Missing entry page")?;
            let actions: toml_edit::Array = [factory.as_str()].into_iter().collect();
            put(
                doc["pages"][index]
                    .as_table_like_mut()
                    .ok_or("Missing page")?,
                "actions",
                actions.into(),
            );
            let permissions = doc["permissions"]
                .as_array_mut()
                .ok_or("Missing permissions")?;
            for p in ["records", "factories"] {
                if !permissions.iter().any(|v| v.as_str() == Some(p)) {
                    permissions.push(p);
                }
            }
            put(doc.as_table_mut(), "version", 2i64.into());
            app = toml::from_str(&doc.to_string()).map_err(err)?;
        }
        let i = app
            .factories
            .iter()
            .position(|f| &f.id == factory)
            .ok_or("Unknown factory")?;
        let command = matches!(
            edit,
            Edit::AddStep {
                kind: StepKind::Command,
                ..
            }
        );
        if command {
            let permissions = doc["permissions"]
                .as_array_mut()
                .ok_or("Missing permissions")?;
            if !permissions.iter().any(|v| v.as_str() == Some("commands")) {
                permissions.push("commands");
            }
        }
        if app.version == 1
            && (command
                || matches!(
                    edit,
                    Edit::AddStep {
                        at: Spot::Beside(_),
                        ..
                    } | Edit::MoveStep {
                        at: Spot::Beside(_),
                        ..
                    }
                ))
        {
            for (n, f) in app.factories.iter_mut().enumerate() {
                routes(&mut f.steps);
                write_routes(&mut doc["factories"][n]["steps"], &f.steps)?;
            }
            app.version = 2;
            put(doc.as_table_mut(), "version", 2i64.into());
        }
        let removed_command = matches!(edit, Edit::RemoveStep{step,..} if app.factories[i].steps.iter().any(|s|s.id==*step && s.action==Step::Command));
        let steps = &mut app.factories[i].steps;
        let nodes = &mut doc["factories"][i]["steps"];
        let (mut step, node, at) = match edit {
            Edit::SetStep {
                step, field, value, ..
            } => {
                let j = position(steps, step)?;
                let table = nodes[j].as_table_like_mut().ok_or("Expected step")?;
                let key = match field {
                    Field::Name => "title",
                    Field::Text => "text",
                    Field::Owner => "owner",
                    Field::Back => "back",
                };
                if key == "back" && value.is_empty() {
                    table.remove(key);
                } else {
                    put(table, key, value.as_str().into());
                }
                self.source = doc.to_string();
                return Ok(());
            }
            Edit::AddStep { kind, at, .. } => {
                let (task, node) = add(*kind, steps)?;
                (task, node, Some(at))
            }
            Edit::MoveStep { step, .. } | Edit::RemoveStep { step, .. } => {
                let j = position(steps, step)?;
                let task = steps.remove(j);
                let node = if let Some(a) = nodes.as_array_mut() {
                    Item::Value(a.remove(j))
                } else {
                    Item::Table(
                        nodes
                            .as_array_of_tables_mut()
                            .ok_or("Expected steps")?
                            .remove(j),
                    )
                };
                detach(steps, &task, &mut self.notes);
                (
                    task,
                    node,
                    if let Edit::MoveStep { at, .. } = edit {
                        Some(at)
                    } else {
                        None
                    },
                )
            }
            _ => unreachable!(),
        };
        if let Some(at) = at {
            let j = place(steps, &mut step, at, app.version == 2)?;
            steps.insert(j, step);
            if let Some(a) = nodes.as_array_mut() {
                let mut value = node.into_value().map_err(|_| "Expected step")?;
                if matches!(edit, Edit::AddStep { .. }) {
                    value.decor_mut().set_prefix("\n  ");
                }
                a.insert_formatted(j, value);
            } else {
                let a = nodes.as_array_of_tables_mut().ok_or("Expected steps")?;
                a.insert(j, node.into_table().map_err(|_| "Expected step table")?);
                let first = a.iter().filter_map(|t| t.position()).min().unwrap_or(0);
                for t in a.iter_mut() {
                    t.set_position(Some(first));
                }
            }
        }
        write_routes(nodes, steps)?;
        if removed_command
            && !app
                .factories
                .iter()
                .flat_map(|f| &f.steps)
                .any(|s| s.action == Step::Command)
        {
            doc["permissions"]
                .as_array_mut()
                .ok_or("Missing permissions")?
                .retain(|v| v.as_str() != Some("commands"));
        }
        self.source = doc.to_string();
        Ok(())
    }
}
