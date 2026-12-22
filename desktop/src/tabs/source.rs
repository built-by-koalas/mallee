use crate::{Theme, theme, thread};
use gpui::{
    Context, Div, FontWeight, ListHorizontalSizingBehavior, ScrollStrategy, Task, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};
use mallee::alone::{self, Row};
use std::{
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const LONGEST_COLOURED: usize = 2000;

/// The canonical checkout and the path inside it. A deleted file, which a diff can still show,
/// is checked through its nearest existing folder.
fn inside(root: &Path, path: &Path, diff: bool) -> Result<(PathBuf, PathBuf), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let full = super::normalize(&root.join(path));
    let target = match full.canonicalize() {
        Ok(file) if file.is_file() => file,
        Ok(_) => return Err("Not a regular file.".into()),
        Err(e) if diff && e.kind() == ErrorKind::NotFound => full
            .ancestors()
            .skip(1)
            .find_map(|dir| Some(dir.canonicalize().ok()?.join(full.strip_prefix(dir).ok()?)))
            .ok_or_else(|| format!("{}: {e}", path.display()))?,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let path = target
        .strip_prefix(&root)
        .ok()
        .filter(|p| !p.starts_with(".git") && p.components().all(|c| matches!(c, Component::Normal(_))))
        .ok_or("File is outside this checkout.")?
        .to_owned();
    Ok((root, path))
}

/// A factory run's own output, in the repository's git folder: `path` when, links followed, it is a file under the
/// run's `logs` or `evidence`. Its folder, and the path in it.
fn run_file(root: &Path, path: &Path, run: &str) -> Option<(PathBuf, PathBuf)> {
    let out = std::process::Command::new("git").arg("-C").arg(root).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()?;
    let git = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim_end_matches('\n')).canonicalize().ok()?;
    let folder = git.join("mallee/factory").join(run);
    let file = path.canonicalize().ok().filter(|f| f.is_file())?;
    let own = file.strip_prefix(&folder).ok()?.to_owned();
    (own.starts_with("logs") || own.starts_with("evidence")).then_some((folder, own))
}

/// What a source tab shows of its file.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Shown {
    File,
    /// The same on a run's page, by the run's id: its own output can be read too.
    Run(String),
    /// The branch's changes and the uncommitted edits on top, against its base.
    Diff,
    /// Only the uncommitted edits, against HEAD.
    Uncommitted,
    /// Only what the branch committed, against its base.
    Committed,
}

/// A binary or very large file is one unnumbered row saying so.
fn notice(rows: &[Row]) -> Option<&Row> {
    match rows {
        [row] if row.new.is_none() && row.old.is_none() => Some(row),
        _ => None,
    }
}

struct Sheet {
    path: PathBuf,
    rows: Vec<Row>,
    widest: Option<usize>,
    changes: Option<(usize, usize)>,
    first_change: Option<usize>,
}

impl Sheet {
    fn read(root: &Path, path: &Path, shown: &Shown) -> Result<Self, String> {
        let diff = matches!(shown, Shown::Diff | Shown::Uncommitted);
        let own = if let Shown::Run(run) = shown { run_file(root, path, run) } else { None };
        let (root, path) = own.map_or_else(|| inside(root, path, diff), Ok)?;
        let name = path.to_str().ok_or("The path is not UTF-8.")?;
        let rows = match shown {
            Shown::File | Shown::Run(_) => alone::checkout_file(&root, name)?,
            Shown::Diff => alone::checkout_diff(&root, name)?,
            Shown::Uncommitted => alone::uncommitted_diff(&root, name)?,
            Shown::Committed => alone::committed_diff(&root, name)?,
        };
        let widest = (0..rows.len()).max_by_key(|&i| {
            rows[i]
                .text
                .chars()
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum::<usize>()
        });
        let mut first_change = None;
        let changes = (diff && notice(&rows).is_none()).then(|| {
            let (mut added, mut removed) = (0, 0);
            for (i, row) in rows.iter().enumerate() {
                match row.kind.as_str() {
                    "add" => added += 1,
                    "del" => removed += 1,
                    _ => continue,
                }
                first_change.get_or_insert(i);
            }
            (added, removed)
        });
        Ok(Self {
            path,
            rows,
            widest,
            changes,
            first_change,
        })
    }

    fn header(&self, t: &Theme) -> Div {
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(36.))
            .pl(px(19.))
            .pr(px(15.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(12.5))
            .text_color(t.t2)
            .overflow_hidden();
        let mut parts = self.path.iter().peekable();
        while let Some(part) = parts.next() {
            let name = div().min_w_0().truncate().child(part.to_string_lossy().into_owned());
            bar = if parts.peek().is_none() {
                bar.child(name.font_weight(FontWeight::MEDIUM).text_color(t.t1))
            } else {
                bar.child(name).child(icon!("chev", t.t3).size(px(13.)))
            };
        }
        bar.child(div().flex_1()).when_some(self.changes, |d, (add, del)| {
            d.child(div().text_color(t.addt).child(format!("+{add}")))
                .child(div().text_color(t.delt).child(format!("−{del}")))
        })
    }
}

pub(super) struct Source {
    sheet: Option<Result<Arc<Sheet>, String>>,
    scroll: UniformListScrollHandle,
    mono: &'static str,
    _read: Task<()>,
}

/// How often an open file or diff tab checks whether its file changed on disk.
const RECHECK: Duration = Duration::from_secs(2);

impl Source {
    pub(super) fn new(root: PathBuf, path: PathBuf, shown: Shown, cx: &mut Context<Self>) -> Self {
        let task = cx.spawn(async move |this, cx| {
            let mut seen = None;
            loop {
                let (root, path, last, shown) = (root.clone(), path.clone(), seen.clone(), shown.clone());
                let read = cx
                    .background_spawn(async move {
                        let file = std::fs::metadata(root.join(&path))
                            .and_then(|m| Ok((m.modified()?, m.len())))
                            .ok();
                        // A diff also changes when a commit moves HEAD, even if the file did not.
                        // ponytail: one git call per open diff tab per recheck; watch the ref files if tabs pile up.
                        let head = matches!(shown, Shown::Diff | Shown::Uncommitted)
                            .then(|| {
                                let out = std::process::Command::new("git")
                                    .arg("-C")
                                    .arg(&root)
                                    .args(["rev-parse", "HEAD"])
                                    .output()
                                    .ok()?;
                                String::from_utf8(out.stdout).ok()
                            })
                            .flatten();
                        let stamp = (file, head);
                        (last.as_ref() != Some(&stamp)).then(|| (stamp, Sheet::read(&root, &path, &shown)))
                    })
                    .await;
                if let Some((stamp, sheet)) = read {
                    seen = Some(stamp);
                    if this.update(cx, |view, cx| view.show(sheet, cx)).is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(RECHECK).await;
            }
        });
        Self {
            sheet: None,
            scroll: UniformListScrollHandle::default(),
            mono: theme::mono(cx),
            _read: task,
        }
    }

    /// The first read scrolls to the first change. Later reads keep the reader's place.
    fn show(&mut self, sheet: Result<Sheet, String>, cx: &mut Context<Self>) {
        if self.sheet.is_none()
            && let Ok(sheet) = &sheet
            && let Some(i) = sheet.first_change
        {
            self.scroll
                .scroll_to_item_strict(i.saturating_sub(5), ScrollStrategy::Top);
        }
        self.sheet = Some(sheet.map(Arc::new));
        cx.notify();
    }
}

impl Render for Source {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let pane = div().size_full().flex().flex_col().overflow_hidden();
        let message = |text: String| div().pt(px(36.)).text_center().text_color(t.t3).child(text);
        let sheet = match &self.sheet {
            Some(Ok(sheet)) => sheet.clone(),
            Some(Err(error)) => return message(error.clone()),
            None => return message("Reading file…".into()),
        };
        if let Some(notice) = notice(&sheet.rows) {
            return pane.child(sheet.header(t)).child(message(notice.text.clone()));
        }
        let head = sheet.header(t);
        let widest = sheet.widest;
        let diff = sheet.changes.is_some();
        let mono = self.mono;
        let lines = uniform_list("source-lines", sheet.rows.len(), move |range, _, cx| {
            let t = cx.global::<Theme>();
            let lang = sheet.path.extension().and_then(|s| s.to_str()).unwrap_or_default();
            sheet.rows[range]
                .iter()
                .map(|r| {
                    let sign = diff.then_some(match r.kind.as_str() {
                        "add" => "+",
                        "del" => "-",
                        _ => "",
                    });
                    // Colouring a minified line costs more than it shows.
                    let text = div().flex_none().text_size(px(13.5));
                    let text = if r.text.len() > LONGEST_COLOURED {
                        text.child(r.text.replace('\t', "    "))
                    } else {
                        text.child(thread::code(&r.text, lang, t))
                    };
                    thread::code_row(r.new.or(r.old), sign, text, t)
                        .w_full()
                        .h(px(23.))
                        .line_height(px(23.))
                        .font_family(mono)
                        .text_size(px(12.))
                        .whitespace_nowrap()
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .with_width_from_item(widest)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .flex_1()
        .min_h_0()
        .w_full();
        pane.child(head.mb(px(12.))).child(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_reads_stay_inside_the_checkout_and_scroll_in_both_directions() {
        let root = std::env::temp_dir().join(format!("mallee-tab-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("long.rs");
        let body = format!("{}\t{}\n", "fn line() {}\n".repeat(500), "x".repeat(200));
        std::fs::write(&path, body).unwrap();
        let outside = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(Sheet::read(&root, &outside, &Shown::File).is_err());
        assert!(Sheet::read(&root, Path::new("../secret"), &Shown::Diff).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            assert!(Sheet::read(&root, Path::new("link"), &Shown::File).is_err());
            assert!(Sheet::read(&root, Path::new("link"), &Shown::Diff).is_err());
        }
        // A deleted file named through a symlinked root (macOS's /var is /private/var) or with ./ in it.
        let real = root.canonicalize().unwrap();
        let gone = (real.clone(), PathBuf::from("src/gone.rs"));
        std::fs::create_dir(root.join("src")).unwrap();
        assert_eq!(inside(&root, &root.join("src/./gone.rs"), true), Ok(gone.clone()));
        assert_eq!(inside(&real, &root.join("src/../src/gone.rs"), true), Ok(gone));
        assert!(inside(&root, Path::new("src/gone.rs"), false).is_err());
        assert!(inside(&root, Path::new(".git/HEAD"), true).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), root.join("out")).unwrap();
            assert!(inside(&root, Path::new("out/missing.rs"), true).is_err());
        }
        let mut app = gpui::TestAppContext::single();
        app.set_global(Theme::light());
        let (view, cx) = app.add_window_view(|_, cx| Source::new(root.clone(), path.clone(), Shown::File, cx));
        cx.simulate_resize(gpui::size(px(600.), px(400.)));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let sheet = view.sheet.as_ref().unwrap().as_ref().unwrap();
            assert_eq!(sheet.path, Path::new("long.rs"));
            assert_eq!(sheet.widest, Some(500));
            assert_eq!(sheet.rows[500].new, Some(501));
            let max = view.scroll.0.borrow().base_handle.max_offset();
            assert!(max.x > px(0.) && max.y > px(0.), "{max:?}");
        });
        // An edit on disk shows within a recheck, at the same place.
        let place = gpui::point(px(0.), px(-230.));
        view.read_with(cx, |view, _| view.scroll.0.borrow().base_handle.set_offset(place));
        std::fs::write(&path, "fn line() {}\n".repeat(600)).unwrap();
        cx.executor().advance_clock(RECHECK);
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.sheet.as_ref().unwrap().as_ref().unwrap().rows.len(), 600);
            assert_eq!(view.scroll.0.borrow().base_handle.offset(), place);
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_run_reads_its_own_logs_and_evidence_and_nothing_else_of_gits_folder() {
        let root = std::env::temp_dir().join(format!("mallee-run-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["init", "-q"]).status().unwrap().success());
        let own = root.join(".git/mallee/factory/0a1b2c3d");
        let other = root.join(".git/mallee/factory/ffffffff/logs");
        for dir in [own.join("logs"), own.join("evidence/plan-1"), other.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let (log, seen) = (own.join("logs/suite.log"), own.join("evidence/plan-1/proof.txt"));
        for file in [log.clone(), seen.clone(), own.join("run.json"), other.join("suite.log")] {
            std::fs::write(file, "one\ntwo\n").unwrap();
        }
        let run = Shown::Run("0a1b2c3d".into());
        let read = |path: &Path, shown: &Shown| Sheet::read(&root, path, shown).map(|s| (s.path, s.rows.len()));
        assert_eq!(read(&log, &run), Ok(("logs/suite.log".into(), 2)));
        assert_eq!(read(&seen, &run), Ok(("evidence/plan-1/proof.txt".into(), 2)));
        assert!(read(&log, &Shown::File).is_err(), "only on the run's own page");
        #[cfg(unix)]
        for (to, link) in [(root.join(".git/config"), "config"), (Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"), "out")] {
            std::os::unix::fs::symlink(to, own.join("evidence").join(link)).unwrap();
            assert!(read(&own.join("evidence").join(link), &run).is_err(), "a link out of it");
        }
        for path in [own.join("run.json"), own.join("logs/../run.json"), other.join("suite.log"), root.join(".git/config"), own.join("logs")] {
            assert!(read(&path, &run).is_err(), "{path:?}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
