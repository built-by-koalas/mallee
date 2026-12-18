//! The image a worktree's environment runs: the config's, else its devcontainer.json's, else its
//! stack's, else a plain base; or one built from it with `image_setup`.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Where an image came from.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum Source {
    #[serde(rename = "devcontainer.json")]
    Devcontainer,
    #[serde(rename = "[env] image")]
    Config,
    #[serde(rename = "detected stack")]
    Stack,
    #[serde(rename = "default base")]
    Default,
    #[serde(rename = "built by `mallee env image`")]
    Built,
    #[serde(rename = "compose file")]
    Compose,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Image {
    #[serde(rename = "ref")]
    pub reference: String,
    pub source: Source,
}

pub const DEFAULT_IMAGE: &str = "mcr.microsoft.com/devcontainers/base:ubuntu";

const STACKS: [(&str, &str); 8] = [
    ("go.mod", "docker.io/library/golang:1-bookworm"),
    ("Cargo.toml", "docker.io/library/rust:1-bookworm"),
    ("pnpm-lock.yaml", "mcr.microsoft.com/devcontainers/typescript-node:22"),
    ("package-lock.json", "mcr.microsoft.com/devcontainers/typescript-node:22"),
    ("yarn.lock", "mcr.microsoft.com/devcontainers/typescript-node:22"),
    ("pyproject.toml", "mcr.microsoft.com/devcontainers/python:3"),
    ("requirements.txt", "mcr.microsoft.com/devcontainers/python:3"),
    ("Gemfile", "docker.io/library/ruby:3"),
];

/// The image for a worktree (on this computer): the configured one, else its devcontainer's,
/// else its stack's, else the default base.
pub fn discover(worktree: &Path, configured: Option<&str>) -> Image {
    let image = |reference: &str, source| Image { reference: reference.into(), source };
    if let Some(c) = configured.filter(|c| !c.is_empty()) {
        return image(c, Source::Config);
    }
    if let Some(r) = from_devcontainer(worktree) {
        return image(&r, Source::Devcontainer);
    }
    if let Some((_, r)) = STACKS.iter().find(|(marker, _)| worktree.join(marker).exists()) {
        return image(r, Source::Stack);
    }
    image(DEFAULT_IMAGE, Source::Default)
}

/// The image a devcontainer.json names, its `//` comments and trailing commas aside.
fn from_devcontainer(worktree: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Parsed {
        #[serde(default)]
        image: String,
    }
    [worktree.join(".devcontainer/devcontainer.json"), worktree.join(".devcontainer.json")].iter().find_map(|f| {
        let text = std::fs::read_to_string(f).ok()?;
        let parsed: Parsed = serde_json::from_str(&jsonc(&text)).ok()?;
        Some(parsed.image).filter(|i| !i.is_empty())
    })
}

/// JSON with comments made JSON: lines that are only a `//` comment dropped, a comma before a
/// closing bracket taken out.
fn jsonc(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').map(|l| if l.trim_start().starts_with("//") { "" } else { l }).collect();
    let joined = lines.join("\n");
    let mut out = String::with_capacity(joined.len());
    let chars: Vec<char> = joined.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == ',' && chars[i + 1..].iter().find(|n| !n.is_whitespace()).is_some_and(|n| *n == '}' || *n == ']') {
            continue;
        }
        out.push(*c);
    }
    out
}

/// The tag of the image built for a repository from `base` with `setup`: the same base and
/// setup, the same tag.
pub fn built_tag(repo: &Path, base: &str, setup: &[String]) -> String {
    let sum = Sha256::digest(format!("{base}\0{}", setup.join("\0")));
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    format!("mallee-{}:{}", crate::sanitise(&crate::base(repo)), &hex[..12])
}

/// The Containerfile that builds it.
pub fn containerfile(base: &str, setup: &[String]) -> String {
    let mut file = format!("FROM {base}\n");
    if !setup.is_empty() {
        file += &format!("RUN {}\n", crate::shell_join(setup));
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_beats_devcontainer_beats_stack_beats_default() {
        let dir = std::env::temp_dir().join(format!("mallee-env-image-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".devcontainer")).unwrap();
        assert_eq!(discover(&dir, None).source, Source::Default);
        std::fs::write(dir.join("go.mod"), "module x\n").unwrap();
        assert_eq!(discover(&dir, None), Image { reference: "docker.io/library/golang:1-bookworm".into(), source: Source::Stack });
        std::fs::write(dir.join(".devcontainer/devcontainer.json"), "{\n  // the base\n  \"image\": \"ghcr.io/acme/dev:3\",\n  \"features\": {},\n}").unwrap();
        assert_eq!(discover(&dir, None).reference, "ghcr.io/acme/dev:3");
        assert_eq!(discover(&dir, Some("ghcr.io/acme/chosen:2")).source, Source::Config);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_built_image_is_tagged_by_what_it_is_built_from() {
        // printf 'base:1\0apt-get install -y jq\0true' | shasum -a 256
        let tag = built_tag(Path::new("/src/my shop"), "base:1", &["apt-get install -y jq".into(), "true".into()]);
        assert_eq!(tag, "mallee-my-shop:585139846aea");
        assert_eq!(containerfile("base:1", &["echo".into(), "it's".into()]), "FROM base:1\nRUN 'echo' 'it'\\''s'\n");
        assert_eq!(containerfile("base:1", &[]), "FROM base:1\n");
    }
}
