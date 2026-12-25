//! Text-only view of the same element paths that checked edits use.
use super::{FER, Frame, REF, attr, decoded, frames, tags, words};

#[derive(Debug)]
pub struct Part {
    pub path: Vec<usize>,
    pub tags: Vec<Option<String>>,
    pub text: String,
    pub title: String,
    pub editable: bool,
    pub centered: bool,
}

#[derive(Debug)]
pub struct Sketch {
    pub frame: Frame,
    pub parts: Vec<Part>,
}

pub fn read(html: &str) -> Result<Vec<Sketch>, String> {
    let mut result: Vec<_> = frames(html)?
        .into_iter()
        .map(|frame| Sketch {
            frame,
            parts: vec![],
        })
        .collect();
    let mut current = None;
    let mut ancestors: Vec<(String, usize, bool)> = vec![];
    let mut path = vec![];
    for t in tags(html) {
        let start = &html[t.start..t.end];
        let name = html[t.start + 1..t.name_end].to_ascii_lowercase();
        if let Some(id) = attr(start, "data-frame") {
            current = result
                .iter()
                .position(|s| s.frame.name == id)
                .map(|i| (i, t.depth));
            ancestors.clear();
            path.clear();
        }
        let Some((i, depth)) = current else { continue };
        if t.depth < depth || (t.depth == depth && !ancestors.is_empty()) {
            current = None;
            continue;
        }
        let level = t.depth - depth;
        if level > 64 || level > ancestors.len() {
            continue;
        }
        ancestors.truncate(level);
        path.truncate(level.saturating_sub(1));
        let mut centered = false;
        if let Some((_, next, parent)) = ancestors.last_mut() {
            path.push(*next);
            *next += 1;
            centered = *parent;
        }
        // A sketch reads alignment hints only. It never evaluates CSS or scripts.
        let inline = attr(start, "style").unwrap_or("").replace(' ', "");
        centered |= inline.contains("text-align:center")
            || name == "center"
            || (name == "main" && html.contains("text-align:center"));
        ancestors.push((name.clone(), 0, centered));
        if matches!(
            name.as_str(),
            "script" | "style" | "template" | "title" | "textarea"
        ) {
            continue;
        }
        let label = attr(start, "alt")
            .or_else(|| attr(start, "aria-label"))
            .unwrap_or("");
        let (text, editable) = match name.as_str() {
            "img" | "canvas" | "svg" => {
                let kind = if name == "img" { "picture" } else { "chart" };
                (
                    if label.is_empty() {
                        format!("[{kind}]")
                    } else {
                        format!("[{kind}: {label}]")
                    },
                    false,
                )
            }
            _ => {
                let rest = &html[t.end..];
                let (raw, after) = rest.split_once('<').unwrap_or((rest, ""));
                let text = words(&decoded(raw)).replace([REF, FER], "");
                if text.is_empty() {
                    continue;
                }
                (
                    text,
                    after
                        .strip_prefix('/')
                        .and_then(|s| s.get(..name.len()))
                        .is_some_and(|s| s.eq_ignore_ascii_case(&name)),
                )
            }
        };
        let title = if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            "Title".into()
        } else {
            text.clone()
        };
        result[i].parts.push(Part {
            path: path.clone(),
            tags: ancestors
                .iter()
                .skip(1)
                .map(|(n, ..)| Some(n.clone()))
                .collect(),
            text,
            title,
            editable,
            centered,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sketch_preserves_checked_paths_without_rendering_active_content() {
        let html = r#"<!-- Phone 390x600 at 0,0 -->
<section data-frame="Phone"><script>ignored</script><main style="text-align: center"><h1>Tea &amp; cake</h1><img alt="kettle"></main></section><p>outside</p>"#;
        let sketch = read(html).unwrap();
        let parts = &sketch[0].parts;
        assert_eq!(parts.len(), 2);
        let p = &parts[0];
        assert_eq!(p.text, "Tea & cake");
        assert!(p.centered && p.editable);
        assert_eq!(p.path, [1, 0]);
        crate::design::same_way(html, "Phone", &p.path, &p.tags).unwrap();
        assert_eq!(parts[1].text, "[picture: kettle]");
        assert!(!parts[1].editable);
    }
    #[test]
    fn sketch_handles_missing_broken_and_many_frames() {
        assert!(read("<h1>no frames").unwrap().is_empty());
        assert!(read("<!-- bad -->").is_err());
        let header = (0..12)
            .map(|n| format!("frame{n} 600x400 at 0,0\n"))
            .collect::<String>();
        let sketch = read(&format!(
            "<!--{header}--><div data-frame=frame11><b>unfinished<"
        ))
        .unwrap();
        assert_eq!(sketch.len(), 12);
        assert_eq!(sketch[11].parts[0].text, "unfinished");
        assert!(!sketch[11].parts[0].editable);
    }
}
