//! A pull request review and GitHub, through `gh`:
//! the review sent as one GitHub review (verdict, summary, each open public finding inline), GitHub's threads
//! pulled in (new ones made, ours adopted by the body we sent, replies and resolutions merged), a verdict set.

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::model::{Post, Remote, Review, Thread};
use super::store::Repo;
use super::write::{anchor_at, lines, now};
use crate::{Error, Result};

fn refuse(message: impl Into<String>) -> Error {
    Error { code: "refused".into(), message: message.into(), fix: String::new() }
}

/// What talks to GitHub: `gh` with these words, and a body on its stdin when there is one.
pub trait Gh {
    fn run(&self, args: &[String], stdin: Option<&str>) -> Result<Vec<u8>>;
}

/// `gh` itself, in a folder, given a minute.
pub struct GhCli {
    pub dir: String,
}

impl Gh for GhCli {
    fn run(&self, args: &[String], stdin: Option<&str>) -> Result<Vec<u8>> {
        let mut child = Command::new("gh").current_dir(&self.dir).args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| refuse("`gh` is not on PATH; it is what talks to GitHub"))?;
        if let (Some(body), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(body.as_bytes()).map_err(|e| refuse(e.to_string()))?;
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        // ponytail: polled wait; a pipe filling past 64k before exit would stall it (gh's answers are small)
        while child.try_wait().map_err(|e| refuse(e.to_string()))?.is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err(refuse("GitHub did not answer in time; any pending write is unconfirmed"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let out = child.wait_with_output().map_err(|e| refuse(e.to_string()))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        Err(refuse(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: String,
    pub author: Option<Login>,
    pub body: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Login {
    pub login: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RemoteThread {
    pub id: String,
    pub is_resolved: bool,
    pub is_outdated: bool,
    pub path: String,
    pub line: Option<i64>,
    pub start_line: Option<i64>,
    pub diff_side: String,
    pub comments: Comments,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Comments {
    pub page_info: PageInfo,
    pub nodes: Vec<Comment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReviewComment {
    pub path: String,
    pub line: i64,
    pub side: String,
    #[serde(skip_serializing_if = "is_zero", default)]
    pub start_line: i64,
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub start_side: String,
    pub body: String,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Submission {
    pub event: String,
    pub body: String,
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub commit_id: String,
    pub comments: Vec<ReviewComment>,
}

const THREADS: &str = "
query($owner:String!,$repo:String!,$number:Int!,$after:String) {
  repository(owner:$owner,name:$repo) {
    pullRequest(number:$number) {
      reviewThreads(first:50, after:$after) {
        pageInfo { hasNextPage endCursor }
        nodes {
          id isResolved isOutdated path line startLine diffSide
          comments(first:100) {
            pageInfo { hasNextPage }
            nodes { id author { login } body createdAt }
          }
        }
      }
    }
  }
}";

/// A pull request on GitHub, as a review's target names it.
pub struct Client<'a> {
    pub gh: &'a dyn Gh,
    pub owner: String,
    pub repo: String,
    pub number: i64,
}

fn s(v: &str) -> String {
    v.to_string()
}

impl Client<'_> {
    /// Every review thread, 50 a page; a thread past 100 comments is read in part, and said so.
    pub fn threads(&self) -> Result<(Vec<RemoteThread>, Vec<String>)> {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Block {
            page_info: PageInfo,
            nodes: Vec<RemoteThread>,
        }
        let (mut out, mut warnings, mut after) = (vec![], vec![], None::<String>);
        loop {
            let mut args = vec![s("api"), s("graphql"), s("-f"), format!("query={THREADS}"), s("-f"), format!("owner={}", self.owner), s("-f"), format!("repo={}", self.repo), s("-F"), format!("number={}", self.number)];
            if let Some(a) = &after {
                args.extend([s("-f"), format!("after={a}")]);
            }
            let body: serde_json::Value = serde_json::from_slice(&self.gh.run(&args, None)?).map_err(|e| refuse(e.to_string()))?;
            let block: Block = serde_json::from_value(body["data"]["repository"]["pullRequest"]["reviewThreads"].clone()).unwrap_or_default();
            for node in block.nodes {
                if node.comments.page_info.has_next_page {
                    warnings.push(format!("thread {} has more than 100 comments; only the first 100 were read", node.id));
                }
                out.push(node);
            }
            match block.page_info.end_cursor.filter(|_| block.page_info.has_next_page) {
                Some(c) => after = Some(c),
                None => return Ok((out, warnings)),
            }
        }
    }

    pub fn submit(&self, payload: &Submission) -> Result<()> {
        let body = serde_json::to_string(payload).map_err(|e| refuse(e.to_string()))?;
        let path = format!("repos/{}/{}/pulls/{}/reviews", self.owner, self.repo, self.number);
        self.gh.run(&[s("api"), s("--method"), s("POST"), path, s("--input"), s("-")], Some(&body)).map(|_| ())
    }

    /// A reply in a thread there: the new comment's id, so the next pull knows the post is ours.
    pub fn reply(&self, thread_id: &str, body: &str) -> Result<String> {
        const M: &str = "\nmutation($id:ID!,$body:String!) {\n  addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$id,body:$body})\n  { comment { id } } }";
        let out = self.gh.run(&[s("api"), s("graphql"), s("-f"), format!("query={M}"), s("-f"), format!("id={thread_id}"), s("-f"), format!("body={body}")], None)?;
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap_or_default();
        Ok(v["data"]["addPullRequestReviewThreadReply"]["comment"]["id"].as_str().unwrap_or_default().to_string())
    }
}

/// `<!-- mallee:token -->`: what a body we sent carries, so it is known again when GitHub hands it back.
pub fn marker(token: &str) -> String {
    format!("<!-- mallee:{token} -->")
}

/// The marker at the end of a body taken off (`\n\n<!-- mallee:<32 hex>[:t<n>] -->`).
fn unmark(body: &str) -> &str {
    let Some(start) = body.rfind("\n\n<!-- mallee:") else { return body };
    let tag = &body[start + "\n\n<!-- mallee:".len()..];
    let Some(inner) = tag.strip_suffix(" -->") else { return body };
    let (hex, id) = inner.split_once(':').unwrap_or((inner, ""));
    let hex_ok = hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let id_ok = id.is_empty() || id.strip_prefix('t').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if hex_ok && id_ok { &body[..start] } else { body }
}

fn token() -> String {
    let mut raw = [0u8; 16];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut raw));
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

fn pushed(t: &Thread) -> &str {
    t.extra.get("pushed_body").and_then(|v| v.as_str()).unwrap_or_default()
}

/// A finding as GitHub shows it: severity and type in bold, what was said, its suggested edit.
fn comment_body(t: &Thread) -> String {
    let head = format!("{} · {}", t.severity, t.kind).trim().trim_matches(|c| c == ' ' || c == '·').to_string();
    let mut body = t.first().trim().to_string();
    if !head.is_empty() {
        body = format!("**{head}**\n\n{body}");
    }
    if !t.suggest.is_empty() {
        body += &format!("\n\n```suggestion\n{}\n```", t.suggest.trim_end_matches('\n'));
    }
    body
}

impl Review {
    pub fn client<'a>(&self, gh: &'a dyn Gh) -> Result<Client<'a>> {
        if self.target.kind != "pr" {
            return Err(refuse(format!("pull and push only apply to a pull request; this is a `{}` review", self.target.kind)));
        }
        Ok(Client { gh, owner: self.target.owner.clone(), repo: self.target.repo.clone(), number: self.target.number })
    }

    /// approve, changes or comment; approving is refused over open blockers or unconfirmed fixes.
    pub fn set_verdict(&mut self, verdict: &str, by: &str) -> Result<()> {
        if !["approve", "changes", "comment"].contains(&verdict) {
            return Err(refuse(format!("no verdict called `{verdict}` — approve, changes or comment")));
        }
        if verdict == "approve" {
            if self.blockers() > 0 {
                return Err(refuse(format!("{} blocker(s) are still open; approving over them is not a verdict, it is a mistake", self.blockers())));
            }
            if self.to_confirm() > 0 {
                return Err(refuse(format!("{} claimed fix(es) are unconfirmed; `mallee review resolve` them or send them back first", self.to_confirm())));
            }
        }
        (self.verdict, self.verdict_by, self.verdict_at) = (verdict.into(), by.into(), Some(now()));
        self.touch();
        Ok(())
    }

    /// The review sent as one GitHub review: its event, and how many findings went inline.
    pub fn submit(&mut self, client: &Client) -> Result<(String, usize)> {
        let event = match self.verdict.as_str() {
            "approve" => "APPROVE",
            "changes" => "REQUEST_CHANGES",
            _ => "COMMENT",
        };
        let tok = token();
        let (seen, stops) = self.stop_progress();
        let mut body = String::new();
        if !self.summary.is_empty() {
            body += &format!("{}\n\n", self.summary.trim());
        }
        body += &format!("_Read in Mallee: {seen} of {stops} stops, {} findings open._\n\n{}", self.open(), marker(&tok));
        let mut payload = Submission { event: event.into(), body, commit_id: self.head.clone(), comments: vec![] };
        let mut sent = vec![];
        for (i, t) in self.threads.iter().enumerate() {
            let public = t.for_.is_empty() || t.for_ == "author";
            if t.remote.is_some() || !pushed(t).is_empty() || t.line == 0 || t.file.is_empty() || !(t.state == "open" || t.state == "addressed") || !public {
                continue;
            }
            let side = if t.side == "old" { "LEFT" } else { "RIGHT" };
            let mut c = ReviewComment { path: t.file.clone(), line: t.line, side: side.into(), body: format!("{}\n\n{}", comment_body(t), marker(&format!("{tok}:{}", t.id))), ..ReviewComment::default() };
            if t.end_line > t.line {
                (c.start_line, c.start_side, c.line) = (t.line, side.into(), t.end_line);
            }
            payload.comments.push(c);
            sent.push(i);
        }
        client.submit(&payload)?;
        for (n, i) in sent.iter().enumerate() {
            self.threads[*i].extra.insert("pushed_body".into(), payload.comments[n].body.clone().into());
        }
        self.extra.insert("submitted_at".into(), now().into());
        self.touch();
        Ok((event.into(), sent.len()))
    }

    /// GitHub's threads read in: (made here, changed here, warnings).
    pub fn pull(&mut self, repo: &Repo, client: &Client) -> Result<(usize, usize, Vec<String>)> {
        let (remote, warnings) = client.threads()?;
        let (mut added, mut updated) = (0, 0);
        for node in remote {
            let mut at = self.threads.iter().position(|t| t.remote.as_ref().is_some_and(|r| r.thread_id == node.id));
            if at.is_none() {
                at = self.adopt(&node);
            }
            let i = match at {
                Some(i) => i,
                None => {
                    added += 1;
                    self.from_remote(repo, &node)
                }
            };
            if merge(&mut self.threads[i], &node) {
                updated += 1;
            }
        }
        self.touch();
        Ok((added, updated, warnings))
    }

    /// One we sent, known by its body: it becomes GitHub's thread, and its first comment our first post.
    fn adopt(&mut self, node: &RemoteThread) -> Option<usize> {
        let first = node.comments.nodes.first()?;
        let body = first.body.trim();
        if body.is_empty() {
            return None;
        }
        let i = self.threads.iter().position(|t| t.remote.is_none() && t.file == node.path && !pushed(t).is_empty() && pushed(t).trim() == body)?;
        let t = &mut self.threads[i];
        t.remote = Some(Remote { forge: "github".into(), thread_id: node.id.clone(), resolved: node.is_resolved });
        t.extra.remove("pushed_body");
        if let Some(p) = t.posts.first_mut().filter(|p| p.remote_id.is_empty()) {
            p.remote_id = first.id.clone();
        }
        Some(i)
    }

    fn from_remote(&mut self, repo: &Repo, node: &RemoteThread) -> usize {
        let (line, end_line) = match node.start_line {
            Some(start) => (start, node.line.unwrap_or(0)),
            None => (node.line.unwrap_or(0), 0),
        };
        let state = if node.is_resolved { "resolved" } else if line == 0 || node.is_outdated { "detached" } else { "open" };
        let next = self.extra.get("next_thread").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        self.extra.insert("next_thread".into(), next.into());
        let mut t = Thread {
            id: format!("t{next}"), file: node.path.clone(), line, end_line, side: if node.diff_side == "LEFT" { "old".into() } else { "new".into() },
            kind: "note".into(), state: state.into(), remote: Some(Remote { forge: "github".into(), thread_id: node.id.clone(), resolved: node.is_resolved }), pulled: true,
            ..Thread::default()
        };
        if line > 0 && let Ok(text) = self.content(repo, &t.file, &t.side) && !text.is_empty() {
            let body = lines(&text);
            if line as usize <= body.len() {
                t.anchor = anchor_at(&body, line);
            }
        }
        if let Ok(fresh) = self.content(repo, &t.file, "new") && !fresh.is_empty() {
            let key = self.remember(fresh);
            t.extra.insert("file_snapshot".into(), key.into());
        }
        self.threads.push(t);
        self.threads.len() - 1
    }
}

/// GitHub's comments not yet here added (their marker taken off); resolved there, resolved here.
fn merge(local: &mut Thread, node: &RemoteThread) -> bool {
    let mut changed = false;
    for c in &node.comments.nodes {
        if local.posts.iter().any(|p| p.remote_id == c.id) {
            continue;
        }
        let author = c.author.as_ref().map(|a| a.login.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "unknown".into());
        local.posts.push(Post { author, at: c.created_at.clone(), remote_id: c.id.clone(), body: unmark(&c.body).to_string(), agent: false });
        changed = true;
    }
    if node.is_resolved {
        if let Some(r) = &mut local.remote {
            r.resolved = true;
        }
        if local.state != "resolved" && local.state != "wontfix" {
            local.state = "resolved".into();
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// GitHub played back: what was sent kept, the threads it answers with given.
    struct Fake {
        sent: RefCell<Vec<(Vec<String>, Option<String>)>>,
        threads: RefCell<serde_json::Value>,
    }

    impl Gh for Fake {
        fn run(&self, args: &[String], stdin: Option<&str>) -> Result<Vec<u8>> {
            self.sent.borrow_mut().push((args.to_vec(), stdin.map(String::from)));
            if args.get(1).map(String::as_str) == Some("graphql") {
                let nodes = self.threads.borrow().clone();
                return Ok(serde_json::to_vec(&serde_json::json!({"data":{"repository":{"pullRequest":{"reviewThreads":{"pageInfo":{"hasNextPage":false},"nodes":nodes}}}}})).unwrap());
            }
            Ok(b"{}".to_vec())
        }
    }

    #[test]
    fn markers_come_off_only_when_they_are_ours() {
        let tok = "0123456789abcdef0123456789abcdef";
        assert_eq!(unmark(&format!("hi\n\n<!-- mallee:{tok}:t3 -->")), "hi");
        assert_eq!(unmark(&format!("hi\n\n<!-- mallee:{tok} -->")), "hi");
        assert_eq!(unmark("hi\n\n<!-- mallee:nothex -->"), "hi\n\n<!-- mallee:nothex -->");
    }

    #[test]
    fn submitted_findings_come_back_as_ours_and_theirs_as_new() {
        let gh = Fake { sent: RefCell::new(vec![]), threads: RefCell::new(serde_json::json!([])) };
        let mut r = Review { head: "abc".into(), verdict: "changes".into(), ..Review::default() };
        r.target = super::super::model::Target { kind: "pr".into(), owner: "o".into(), repo: "r".into(), number: 7, ..Default::default() };
        let finding = |id: &str, line: i64, state: &str, for_: &str| Thread { id: id.into(), file: "a.go".into(), line, side: "new".into(), kind: "issue".into(), severity: "major".into(), state: state.into(), for_: for_.into(), posts: vec![Post { author: "me".into(), body: "bad".into(), ..Post::default() }], ..Thread::default() };
        r.threads = vec![finding("t1", 3, "open", ""), finding("t2", 4, "resolved", ""), finding("t3", 5, "open", "me")];
        let client = r.client(&gh).unwrap();
        assert_eq!(r.submit(&client).unwrap(), ("REQUEST_CHANGES".into(), 1));
        let (args, body) = gh.sent.borrow()[0].clone();
        assert_eq!(args[3], "repos/o/r/pulls/7/reviews");
        let p: Submission = serde_json::from_str(&body.unwrap()).unwrap();
        assert_eq!((p.commit_id.as_str(), p.comments.len(), p.comments[0].line), ("abc", 1, 3));
        assert!(p.comments[0].body.starts_with("**major · issue**\n\nbad\n\n<!-- mallee:"));

        // GitHub hands back the thread it made of t1 (with a reply), and one a person started there
        let ours = pushed(&r.threads[0]).to_string();
        *gh.threads.borrow_mut() = serde_json::json!([
            {"id":"G1","isResolved":false,"path":"a.go","line":3,"diffSide":"RIGHT","comments":{"nodes":[{"id":"c1","author":{"login":"me"},"body":ours,"createdAt":"2026-12-12T10:00:00Z"},{"id":"c2","author":{"login":"ana"},"body":"agreed","createdAt":"2026-12-12T10:05:00Z"}]}},
            {"id":"G2","isResolved":true,"path":"b.go","line":null,"diffSide":"RIGHT","comments":{"nodes":[{"id":"c3","author":null,"body":"nit","createdAt":"2026-12-12T11:00:00Z"}]}}
        ]);
        r.extra.insert("next_thread".into(), 3.into());
        let repo = Repo { root: ".".into(), common: ".".into(), git_dir: ".".into() };
        let client = r.client(&gh).unwrap();
        let (added, updated, _) = r.pull(&repo, &client).unwrap();
        assert_eq!((added, updated), (1, 2));
        let t1 = &r.threads[0];
        assert_eq!((t1.remote.as_ref().unwrap().thread_id.as_str(), t1.posts.len(), t1.posts[1].author.as_str()), ("G1", 2, "ana"));
        assert!(pushed(t1).is_empty());
        let t4 = r.threads.last().unwrap();
        assert_eq!((t4.id.as_str(), t4.state.as_str(), t4.posts[0].author.as_str(), t4.pulled), ("t4", "resolved", "unknown", true));
        // pulled again: nothing new
        let client = r.client(&gh).unwrap();
        assert_eq!(r.pull(&repo, &client).unwrap().0, 0);
    }
}
