//! Files that can hold secrets: named to a browser and a phone, their lines never told. The one list of them.

/// By its name, in any case, or by a folder on the way to it.
pub(crate) fn shut(path: &str) -> bool {
    let path = path.to_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let env = |n: &str| n == ".env" || n.starts_with(".env.") && ![".example", ".sample", ".template"].iter().any(|open| n.ends_with(open));
    if folders.split('/').any(|f| matches!(f, ".aws" | ".ssh" | ".git") || env(f)) || matches!(name, ".git" | ".aws" | ".ssh") || env(name) { return true; }
    if matches!(name, ".envrc" | ".netrc" | "_netrc" | ".npmrc" | ".pypirc") { return true; }
    let ending = name.trim_start_matches('.').rsplit_once('.').map_or("", |(_, e)| e);
    if matches!(ending, "pem" | "key" | "p12" | "pfx" | "env") { return true; }
    // a program's own file can be called id_map.rs, a key hasn't an ending
    if name.starts_with("id_") && ending.is_empty() || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| name.starts_with(k)) { return true; }
    // (credentials.rs is a program's; client_secret.json and .git-credentials are what they say)
    matches!(ending, "" | "json" | "yml" | "yaml" | "toml" | "ini" | "cfg" | "conf" | "config" | "txt" | "csv" | "xml" | "properties" | "db")
        && name.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "credential" | "credentials" | "secret" | "secrets"))
}

/// Whether a new file is one that was kept shut under its old name: git tells a renamed file as one gone and one new.
/// Half of the old lines in it are enough, as for git.
pub(crate) fn moved<'a>(gone: impl Iterator<Item = &'a str>, new: &std::collections::HashSet<&str>) -> bool {
    let (mut all, mut here) = (0, 0);
    for line in gone.map(str::trim).filter(|l| !l.is_empty()) {
        all += 1;
        here += usize::from(new.contains(line));
    }
    all > 0 && here * 2 >= all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_hold_secrets_is_shut_and_a_programs_own_file_is_open() {
        for path in [".env", "app/.ENV.local", ".env.production", ".env/shop", "prod.env", ".envrc", "deploy/Shop.PEM", "shop.key", "a.p12", "id_shop", "keys/id_ed25519", "id_rsa.pub", "id_ed25519.old",
            ".npmrc", ".netrc", "credentials", ".git-credentials", "config/credentials.json", "client_secret_12.json", "k8s/secrets.yaml", ".aws/config", "home/.ssh/known_hosts", "sub/.git/config"] {
            assert!(shut(path), "{path}");
        }
        for path in [".env.example", ".env.sample", "app/.env.template", ".env.local.example", "id_map.rs", "id_cards/list.txt", "src/env.rs", "src/environment", "credentials.rs", "src/secrets.ts", "keyboard.rs",
            ".gitignore", ".github/x.yml", "secretary.txt", "monkey", "a.pem.md"] {
            assert!(!shut(path), "{path}");
        }
    }
}
