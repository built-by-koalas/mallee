//! A TOML file edited in place: only what changed is rewritten, so its comments and layout stay.
use toml_edit::{Item, TableLike};

fn tables(v: &toml::Value) -> Option<Vec<&toml::Table>> {
    v.as_array().filter(|a| !a.is_empty())?.iter().map(toml::Value::as_table).collect()
}

/// Change `table`, which says `old`, to say `new`. Absent settings stay absent unless they changed.
pub fn patch(table: &mut dyn TableLike, old: &toml::Table, new: &toml::Table) -> Result<(), String> {
    for (name, value) in new {
        let was = old.get(name);
        if was == Some(value) { continue; }
        if was.is_none() && !table.contains_key(name) {
            let one = toml::Table::from_iter([(name.clone(), value.clone())]);
            let mut doc = toml::to_string(&one).map_err(|e| e.to_string())?.parse::<toml_edit::DocumentMut>().map_err(|e| e.to_string())?;
            table.insert(name, doc.remove(name).unwrap_or_default());
        } else if let Some(fields) = value.as_table() {
            if !table.contains_key(name) { table.insert(name, toml_edit::table()); }
            let nested = table.get_mut(name).and_then(|i| i.as_table_like_mut()).ok_or_else(|| format!("Expected a table for {name}"))?;
            patch(nested, was.and_then(toml::Value::as_table).ok_or_else(|| format!("{name} was not a table"))?, fields)?;
        } else if let (Some(rows), Some(before)) = (tables(value), was.and_then(tables))
            && let Some(kept) = table.get_mut(name).and_then(Item::as_array_of_tables_mut)
            && kept.len() == rows.len() && before.len() == rows.len()
        {
            for ((row, before), kept) in rows.into_iter().zip(before).zip(kept.iter_mut()) { patch(kept, before, row)?; }
        } else {
            let mut next = value.to_string().parse::<toml_edit::Value>().map_err(|e| e.to_string())?;
            if let Some(prev) = table.get_mut(name).and_then(|i| i.as_value_mut()) {
                *next.decor_mut() = prev.decor().clone();
                if prev.is_array() && prev.clone().decorated("", "").to_string().contains('#') {
                    return Err(format!("Edit {name} in its file to preserve its comments"));
                }
                *prev = next;
            } else {
                table.insert(name, Item::Value(next));
            }
        }
    }
    for name in old.keys().filter(|n| !new.contains_key(*n)) { table.remove(name); }
    Ok(())
}
