//! Where the AIs of this PC keep their things.

use std::path::{Path, PathBuf};

/// A folder Claude Code keeps its things in: one for each account.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub dir: PathBuf,
    /// `.claude.json`: in it, or beside it if it is the usual one.
    pub own: PathBuf,
}

/// One of Headroom's accounts.toml.
struct Account {
    /// "claude", "codex".
    vendor: &'static str,
    dir: PathBuf,
}

/// All there is to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Homes {
    pub claude: Vec<Home>,
    pub codex: Vec<PathBuf>,
    /// Google's, with AGY's in it.
    pub gemini: PathBuf,
    /// Its database.
    pub opencode: PathBuf,
}

/// What the environment names.
#[derive(Default)]
pub struct Named {
    pub claude: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    pub headroom: Option<PathBuf>,
    pub local: Option<PathBuf>,
    /// `XDG_DATA_HOME`.
    pub share: Option<PathBuf>,
}

/// A folder in one way of writing it.
pub fn one(p: &Path) -> String {
    let whole = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    whole.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// The usual folders, those the environment names, and those of Headroom's accounts, each once.
pub fn homes(user: &Path, named: Named) -> Homes {
    // Headroom's own folder, the likeliest first: it knows of the accounts.
    let mut headroom = named.headroom.into_iter().chain([user.join(".headroom")]).chain(named.local.map(|l| l.join("headroom")));
    let toml = headroom.find_map(|d| std::fs::read_to_string(d.join("accounts.toml")).ok()).unwrap_or_default();
    let accounts = accounts(&toml, user);
    let of = |vendor: &str, usual: PathBuf, named: Option<PathBuf>| {
        let mut all: Vec<PathBuf> = vec![usual];
        for d in named.into_iter().chain(accounts.iter().filter(|a| a.vendor == vendor).map(|a| a.dir.clone())) {
            if d.is_absolute() && all.iter().all(|h| one(h) != one(&d)) {
                all.push(d);
            }
        }
        all
    };
    let own = user.join(".claude.json");
    let claude = of("claude", user.join(".claude"), named.claude).into_iter().enumerate().map(|(i, dir)| Home { own: if i == 0 { own.clone() } else { dir.join(".claude.json") }, dir }).collect();
    let share = named.share.unwrap_or_else(|| user.join(".local\\share"));
    Homes { claude, codex: of("codex", user.join(".codex"), named.codex), gemini: user.join(".gemini"), opencode: share.join("opencode\\opencode.db") }
}

/// `dir = "…"` under each `[[claude]]` or `[[codex]]`.
fn accounts(toml: &str, user: &Path) -> Vec<Account> {
    let mut all: Vec<Account> = Vec::new();
    let mut inside = false;
    for l in toml.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if l.starts_with('[') {
            let head = l.split('#').next().unwrap_or_default().replace(' ', "");
            let vendor = ["claude", "codex"].into_iter().find(|v| head == format!("[[{v}]]"));
            inside = vendor.is_some();
            all.extend(vendor.map(|v| Account { vendor: v, dir: PathBuf::new() }));
            continue;
        }
        let Some((k, v)) = l.split_once('=').filter(|_| inside) else { continue };
        let v = v.trim();
        let Some(q) = v.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
        let Some(end) = v[1..].find(q) else { continue };
        let s = if q == '"' { v[1..=end].replace("\\\\", "\\") } else { v[1..=end].to_owned() };
        if k.trim() == "dir" {
            all.last_mut().unwrap().dir = match s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
                Some(rest) => user.join(rest),
                None => PathBuf::from(s),
            };
        }
    }
    all.retain(|a| !a.dir.as_os_str().is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_accounts_folder_is_looked_in_once() {
        let u = std::env::temp_dir().join(format!("mine-context-homes-{}", std::process::id()));
        std::fs::create_dir_all(u.join(".headroom")).unwrap();
        let toml = "[[codex]]\nname = 'b'\ndir = 'D:/codex'\n[[ claude ]] # 회사\nname = \"work\"\ndir = \"D:\\\\claude\"\n[[claude]]\ndir = \"~/.claude\"\n[[claude]]\ndir=~\n[other]\ndir = 'D:/no'\n";
        std::fs::write(u.join(".headroom\\accounts.toml"), toml).unwrap();
        let h = homes(&u, Named { claude: Some("D:\\claude".into()), local: Some("E:\\l".into()), ..Default::default() });
        let dirs: Vec<PathBuf> = h.claude.iter().map(|h| h.dir.clone()).collect();
        assert_eq!(dirs, [u.join(".claude"), "D:\\claude".into()]);
        assert_eq!((&h.claude[0].own, &h.claude[1].own), (&u.join(".claude.json"), &"D:\\claude\\.claude.json".into()));
        assert_eq!(h.codex, [u.join(".codex"), "D:/codex".into()]);
        assert_eq!((h.gemini, h.opencode), (u.join(".gemini"), u.join(".local\\share\\opencode\\opencode.db")));
        assert_eq!(homes(&u, Named { share: Some("D:\\s".into()), ..Default::default() }).opencode, PathBuf::from("D:\\s\\opencode\\opencode.db"));
        std::fs::remove_dir_all(&u).unwrap();
    }
}
