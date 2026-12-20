use mallee::design::{frames, Designs};
fn main() {
    let dir = std::path::Path::new(&std::env::args().nth(1).unwrap()).to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    let html = r#"<!--
home      420x300 at 0,0
settings  420x300 at 460,0
-->
<style>
:root { --bg: #0b0b0b; --ink: #f2f2f2; --muted: #8a8a8a; --accent: #d7a65f; --gap: 16px; --radius: 10px }
body { background: #222; display: flex; gap: 40px; padding: 40px; font: 15px system-ui; margin: 0 }
[data-frame] { width: 420px; height: 300px; background: var(--bg); color: var(--ink); border-radius: var(--radius); padding: calc(var(--gap) * 2); box-sizing: border-box }
.title { margin: 0 0 var(--gap); font-size: 26px }
.lede { color: var(--muted); margin: 0 0 var(--gap) }
.button { background: var(--accent); color: #000; border: 0; border-radius: 6px; padding: 10px 18px; font-weight: 600 }
.row { display: flex; justify-content: space-between; padding: 10px 0; border-bottom: 1px solid #222 }
</style>
<section data-frame="home">
  <h1 class="title">Welcome back</h1>
  <p class="lede">Three agents are working in two worktrees.</p>
  <button class="button">Open the board</button>
</section>
<section data-frame="settings">
  <h1 class="title">Settings</h1>
  <div class="row"><span>Background</span><span>Black</span></div>
  <div class="row"><span>Notes</span><span>On</span></div>
</section>
"#;
    let mut s = Designs::open(&dir).unwrap();
    let d = s.write("app", html.into(), "claude", None).unwrap();
    println!("$ write app            -> version {} by {}", d.version, d.by);
    println!("  frames: {}", serde_json::to_string(&frames(&d.html).unwrap()).unwrap());
    println!("$ write app --base 0   -> {}", s.write("app", html.into(), "codex", Some(0)).unwrap_err());
    let c = s.comment("app", "home", &[2], "make the button say what it opens", "you", 1).unwrap();
    let c2 = s.comment("app", "home", &[0], "warmer greeting?", "you", 2).unwrap();
    let now = s.read("app").unwrap().unwrap();
    println!("$ comment home[2], home[0] -> comments {c}, {c2}; design now version {}", now.version);
    for l in now.html.lines().filter(|l| l.contains("data-c=")) { println!("  {}", l.trim()); }
    println!("  file: {}", s.file("app").display());
    std::fs::copy(s.file("app"), dir.join("../app-v3.mled.html")).unwrap();
    // an agent edits the file directly: the button goes
    let edited = std::fs::read_to_string(s.file("app")).unwrap().lines().filter(|l| !l.contains("<button")).collect::<Vec<_>>().join("\n");
    std::fs::write(s.file("app"), edited).unwrap();
    let s = Designs::open(&dir).unwrap();
    let now = s.read("app").unwrap().unwrap();
    println!("$ (file edited outside mallee: the button removed), opened again");
    println!("  version {} by {}", now.version, now.by);
    println!("  history: {:?}", s.history("app").unwrap().iter().map(|(v, by, _)| format!("v{v} {by}")).collect::<Vec<_>>());
    for c in s.comments(Some("app")).unwrap() { println!("  comment {} on {} mark {} detached={}  {:?}", c.id, c.frame, c.mark, c.detached, c.text); }
    println!("  search \"Welcome\": {:?}", s.search(&["Welcome".into()]).unwrap().iter().map(|d| d.slug.clone()).collect::<Vec<_>>());
}
