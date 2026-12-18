//! The names mallee hands its worktrees: places in Australia, then New York, first free in this order, after a
//! repository's own (`names = […]` in mallee's config); past the end, the same with -2, -3….
//! Every repository's are in one registry, `<mallee config>/names.json` (`{"owners": {name: path}}`,
//! under `names.json.lock`), so a name is one worktree's on the whole machine (mallee's names package).

use crate::records::{locked, write};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const POOL: &[&str] = &[
    "bondi", "manly", "coogee", "cronulla", "newtown", "glebe", "balmain", "paddington", "fitzroy",
    "carlton", "brunswick", "collingwood", "prahran", "toorak", "fremantle", "cottesloe", "subiaco",
    "noosa", "byron", "katoomba", "leura", "ballarat", "bendigo", "mildura", "broome", "hobart",
    "launceston", "cairns", "townsville", "toowoomba", "dubbo", "mudgee", "bathurst", "kakadu",
    "kalgoorlie", "esperance", "lorne", "torquay", "sorrento", "daylesford", "echuca", "kiama",
    "ulladulla", "yamba", "bellingen", "dorrigo", "tamworth", "armidale", "gundagai", "bourke",
    "kununurra", "exmouth", "busselton", "dunsborough", "mandurah", "glenelg", "hahndorf",
    "barossa", "kapunda", "robe", "penola", "coonawarra", "kingscote", "strahan", "bicheno",
    "cygnet", "huonville", "wollongong", "gosford", "maitland", "cessnock", "harlem", "chelsea",
    "tribeca", "soho", "noho", "nolita", "dumbo", "bushwick", "williamsburg", "greenpoint",
    "astoria", "flushing", "inwood", "riverdale", "fordham", "gowanus", "gramercy", "midtown",
    "bowery", "yorkville", "lenox", "morningside", "sunnyside", "woodside", "ridgewood", "maspeth",
    "bayside", "whitestone", "flatbush", "canarsie", "midwood", "bensonhurst", "gravesend",
    "prospect", "tompkins", "stuyvesant", "hudson", "montauk", "woodstock", "saratoga", "ithaca",
    "catskill", "beacon", "rockaway", "kingsbridge",
];

#[derive(Serialize, Deserialize, Default)]
struct Registry {
    #[serde(default)]
    owners: BTreeMap<String, PathBuf>,
}

/// The registry at a path, with a repository's own names first.
pub struct Names<'a> {
    pub path: &'a Path,
    pub own: &'a [String],
}

impl Names<'_> {
    fn pool(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.own.iter().map(|n| n.to_lowercase()).chain(POOL.iter().map(|n| n.to_string())).filter(|n| seen.insert(n.clone())).collect()
    }

    fn read(&self) -> Result<Registry, String> {
        match crate::at::read(self.path) {
            Ok(d) => serde_json::from_slice(&d).map_err(|e| format!("read {}: {e}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
            Err(e) => Err(format!("read {}: {e}", self.path.display())),
        }
    }

    /// The registry changed under its lock, and written.
    fn change<T>(&self, f: impl FnOnce(&mut Registry) -> Result<T, String>) -> Result<T, String> {
        let lock = locked(&PathBuf::from(format!("{}.lock", self.path.display())))?;
        let mut reg = self.read()?;
        let out = f(&mut reg)?;
        write(self.path, &reg)?;
        drop(lock);
        Ok(out)
    }

    /// The first free name `usable` takes, given to the path it says (AllocateFor): a name whose
    /// folder is there already is passed over.
    pub fn allocate_for(&self, usable: impl Fn(&str) -> Option<PathBuf>) -> Result<String, String> {
        let pool = self.pool();
        self.change(|reg| {
            let mut taken: HashSet<String> = reg.owners.keys().map(|n| n.to_lowercase()).collect();
            for _ in 0..pool.len() * 4 {
                let name = first_free(&taken, &pool);
                match usable(&name) {
                    Some(owner) => {
                        reg.owners.insert(name.clone(), owner);
                        return Ok(name);
                    }
                    None => {
                        taken.insert(name);
                    }
                }
            }
            Err("no usable name available".into())
        })
    }

    /// The path's name: the one it has, else the first free (Allocate).
    pub fn allocate(&self, owner: &Path) -> Result<String, String> {
        let pool = self.pool();
        self.change(|reg| {
            if let Some((n, _)) = reg.owners.iter().find(|(_, p)| *p == owner) {
                return Ok(n.clone());
            }
            let name = first_free(&reg.owners.keys().map(|n| n.to_lowercase()).collect(), &pool);
            reg.owners.insert(name.clone(), owner.to_path_buf());
            Ok(name)
        })
    }

    /// A chosen name taken for a path (Claim): refused while another path that is there holds it.
    pub fn claim(&self, name: &str, owner: &Path) -> Result<(), String> {
        self.change(|reg| {
            let held: Vec<(String, PathBuf)> = reg.owners.iter().filter(|(n, p)| n.eq_ignore_ascii_case(name) && *p != owner).map(|(n, p)| (n.clone(), p.clone())).collect();
            for (n, p) in held {
                if p.exists() {
                    return Err(format!("{n} is already the name of {}", p.display()));
                }
                reg.owners.remove(&n);
            }
            if let Some((n, _)) = reg.owners.iter().find(|(n, p)| *p == owner && *n != name) {
                return Err(format!("{} is already called {n}", owner.display()));
            }
            reg.owners.insert(name.to_string(), owner.to_path_buf());
            Ok(())
        })
    }

    /// The path's name given back (Release); the registry is written only when it held one.
    pub fn release(&self, owner: &Path) -> Result<(), String> {
        if !self.read()?.owners.values().any(|p| p == owner) {
            return Ok(());
        }
        self.change(|reg| {
            reg.owners.retain(|_, p| p != owner);
            Ok(())
        })
    }

    /// Who holds a name.
    pub fn owner(&self, name: &str) -> Option<PathBuf> {
        self.read().ok()?.owners.remove(name)
    }
}

fn first_free(taken: &HashSet<String>, pool: &[String]) -> String {
    if let Some(n) = pool.iter().find(|n| !taken.contains(*n)) {
        return n.clone();
    }
    (2..).flat_map(|round| pool.iter().map(move |n| format!("{n}-{round}"))).find(|n| !taken.contains(n)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_free_in_order_kept_and_given_back() {
        let dir = std::env::temp_dir().join(format!("mallee-branches-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("names.json");
        let own = vec!["Shop".to_string()];
        let names = Names { path: &path, own: &own };
        assert_eq!(names.allocate(Path::new("/w/app.one")).unwrap(), "shop");
        assert_eq!(names.allocate(Path::new("/w/app.two")).unwrap(), "bondi");
        assert_eq!(names.allocate(Path::new("/w/app.one")).unwrap(), "shop");
        // a name whose folder is there is passed over
        assert_eq!(names.allocate_for(|n| (n != "manly").then(|| PathBuf::from(format!("/w/app.{n}")))).unwrap(), "coogee");
        assert!(names.claim("bondi", Path::new("/w/x")).is_ok(), "held by a path that is not there: taken over");
        assert!(names.claim("other", Path::new("/w/x")).unwrap_err().contains("already called bondi"));
        names.release(Path::new("/w/app.one")).unwrap();
        assert_eq!(names.owner("shop"), None);
        // a path that holds no name: the registry is not written
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        names.release(Path::new("/w/never")).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\n  \"owners\": {\n    \"bondi\": \"/w/x\",\n    \"coogee\": \"/w/app.coogee\"\n  }\n}\n");
        let all: HashSet<String> = POOL.iter().map(|n| n.to_string()).collect();
        assert_eq!(first_free(&all, &names.pool()), "shop");
        assert_eq!(first_free(&all.iter().cloned().chain(["shop".into()]).collect(), &names.pool()), "shop-2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
