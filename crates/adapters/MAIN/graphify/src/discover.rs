//! `projects action=discover`: the git repositories under some root folders that have no graph yet, and
//! `projects action=index`: index one of them, but only when it is under a files and bytes cap.
//! Discovery reads directory entries and metadata (a `.git` entry, a modification time) and never opens a file.

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::{index, store};

const DEFAULT_DEPTH: usize = 6;
const DEFAULT_CAP_FILES: usize = 20_000;
const DEFAULT_CAP_MB: u64 = 300;
/// a walk stops at this many folders or seconds and says so
const MAX_DIRS: usize = 300_000;
const MAX_WALK: Duration = Duration::from_secs(30);
/// a cached walk is reused for this many seconds unless `force` is set
const TTL: i64 = 600;
/// folders that hold copies, build output or dependencies, on top of `index::skip_dir`
const DEFAULT_IGNORE: &[&str] = &["build", "out", "site-packages"];

/// Where to look and how far, from the config file, the environment or the indexed projects.
#[derive(Debug, Clone, PartialEq)]
pub struct Opts {
    pub roots: Vec<PathBuf>,
    pub depth: usize,
    pub ignore: Vec<String>,
    pub cap_files: usize,
    pub cap_bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    pub path: PathBuf,
    /// modification time of the repository's `.git/index` (or `.git`), epoch seconds
    pub touched: i64,
}

#[derive(Debug, Default)]
pub struct Found {
    pub repos: Vec<Repo>,
    pub dirs: usize,
    /// why the walk stopped early, if it did
    pub cut: Option<String>,
}

/// `~/.config/graphify/projects.toml` (or under `$XDG_CONFIG_HOME`): roots, depth, ignore, cap_files, cap_mb.
pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("graphify/projects.toml")
}

/// Roots: the config, else `$MXP_GRAPH_ROOTS` (a colon list), else the common parent of the indexed projects when it is two
/// folders deep, else `~/dev`, else the home folder. A config that does not parse is ignored.
pub fn options(cfg: Option<&str>, env_roots: Option<&str>, home: &Path, indexed: &[PathBuf]) -> Opts {
    let t: toml::Table = cfg.and_then(|c| c.parse().ok()).unwrap_or_default();
    let strings = |k: &str| -> Vec<String> { t.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let num = |k: &str| t.get(k).and_then(|v| v.as_integer()).filter(|n| *n > 0).map(|n| n as u64);
    let mut roots: Vec<PathBuf> = strings("roots").into_iter().map(PathBuf::from).collect();
    if roots.is_empty() {
        roots = env_roots.unwrap_or("").split(':').filter(|r| !r.is_empty()).map(PathBuf::from).collect();
    }
    if roots.is_empty() {
        roots = vec![common_parent(indexed).unwrap_or_else(|| if home.join("dev").is_dir() { home.join("dev") } else { home.to_path_buf() })];
    }
    let mut ignore: Vec<String> = DEFAULT_IGNORE.iter().map(|s| s.to_string()).collect();
    ignore.extend(strings("ignore"));
    Opts {
        roots,
        depth: num("depth").map(|n| n as usize).unwrap_or(DEFAULT_DEPTH),
        ignore,
        cap_files: num("cap_files").map(|n| n as usize).unwrap_or(DEFAULT_CAP_FILES),
        cap_bytes: num("cap_mb").unwrap_or(DEFAULT_CAP_MB) << 20,
    }
}

/// The deepest folder that holds every indexed project, if it has at least two folders in its name (`/a/b`, not `/a`).
fn common_parent(indexed: &[PathBuf]) -> Option<PathBuf> {
    let mut it = indexed.iter().filter_map(|p| p.parent());
    let mut common: Vec<Component> = it.next()?.components().collect();
    for p in it {
        let n = common.iter().zip(p.components()).take_while(|(a, b)| *a == b).count();
        common.truncate(n);
    }
    (common.iter().filter(|c| matches!(c, Component::Normal(_))).count() >= 2).then(|| common.iter().collect())
}

fn ignored(name: &str, ignore: &[String]) -> bool {
    name.starts_with('.') || index::skip_dir(name) || ignore.iter().any(|g| g == name || g.strip_suffix('*').is_some_and(|p| name.starts_with(p)))
}

fn secs(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Every folder with a `.git` entry (a folder, or the file of a worktree or submodule) under the roots, down to `depth`.
/// A repository is not entered, so nested repositories are not listed; links are not followed; hidden folders, build
/// folders and the ignore list are skipped; an unreadable folder is skipped. Only directory entries and metadata are read.
pub fn walk(o: &Opts) -> Found {
    let t0 = Instant::now();
    let mut repos: BTreeMap<PathBuf, i64> = BTreeMap::new();
    let (mut dirs, mut cut) = (0usize, None);
    'roots: for r in &o.roots {
        let Ok(root) = r.canonicalize() else { continue };
        let mut stack = vec![(root, 0usize)];
        while let Some((dir, d)) = stack.pop() {
            dirs += 1;
            if dirs > MAX_DIRS || t0.elapsed() > MAX_WALK {
                cut = Some(format!("stopped after {dirs} folders and {} s", t0.elapsed().as_secs()));
                break 'roots;
            }
            if let Ok(g) = std::fs::symlink_metadata(dir.join(".git")) {
                let t = std::fs::symlink_metadata(dir.join(".git/index")).map(|m| secs(&m)).unwrap_or_else(|_| secs(&g));
                repos.insert(dir, t);
                continue;
            }
            if d >= o.depth {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                // `DirEntry::file_type` does not follow a link, so a link to a folder is not a folder here
                if e.file_type().is_ok_and(|t| t.is_dir()) && !ignored(&e.file_name().to_string_lossy(), &o.ignore) {
                    stack.push((e.path(), d + 1));
                }
            }
        }
    }
    Found { repos: repos.into_iter().map(|(path, touched)| Repo { path, touched }).collect(), dirs, cut }
}

fn read_config() -> Option<String> {
    std::fs::read_to_string(config_path()).ok()
}

fn base_options(indexed: &[PathBuf]) -> Opts {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    options(read_config().as_deref(), std::env::var("MXP_GRAPH_ROOTS").ok().as_deref(), &home, indexed)
}

fn read_cache(f: &Path) -> Option<(Found, i64)> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()?;
    let at = v["at"].as_i64()?;
    let repos = v["repos"].as_array()?.iter().filter_map(|r| Some(Repo { path: PathBuf::from(r[0].as_str()?), touched: r[1].as_i64()? })).collect();
    Some((Found { repos, dirs: v["dirs"].as_u64()? as usize, cut: v["cut"].as_str().map(String::from) }, at))
}

fn write_cache(f: &Path, found: &Found, at: i64) {
    let v = serde_json::json!({"at": at, "dirs": found.dirs, "cut": found.cut, "repos": found.repos.iter().map(|r| serde_json::json!([r.path.to_string_lossy(), r.touched])).collect::<Vec<_>>()});
    let tmp = f.with_extension("tmp");
    if std::fs::create_dir_all(f.parent().unwrap_or(Path::new("."))).is_ok() && std::fs::write(&tmp, v.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, f);
    }
}

/// The repositories under the roots that have no graph, as tab separated rows, then one `#` line with what was scanned.
/// `root` replaces the configured roots. The walk is cached for ten minutes; `refresh` walks again.
pub fn t_discover(root: Option<&str>, refresh: bool) -> Result<String> {
    let indexed: Vec<PathBuf> = store::projects().into_iter().map(|p| p.root).collect();
    let mut o = base_options(&indexed);
    if let Some(r) = root.map(str::trim).filter(|r| !r.is_empty()) {
        if !Path::new(r).is_dir() {
            bail!("{r} is not a folder");
        }
        o.roots = vec![PathBuf::from(r)];
    }
    let key = format!("{:?}|{}|{:?}", o.roots, o.depth, o.ignore);
    let cache = store::data_dir().join(format!("discover-{}.json", &blake3::hash(key.as_bytes()).to_hex()[..8]));
    let now = index::now();
    let hit = if refresh { None } else { read_cache(&cache).filter(|(_, at)| (0..TTL).contains(&(now - at))) };
    let (found, how) = match hit {
        Some((f, at)) => (f, format!("cached {} s old", now - at)),
        None => {
            let f = walk(&o);
            write_cache(&cache, &f, now);
            (f, "fresh".to_string())
        }
    };
    let have: HashSet<&Path> = indexed.iter().map(PathBuf::as_path).collect();
    let mut s = String::from("path\tname\tstate\ttouched\n");
    let mut new = 0;
    for r in found.repos.iter().filter(|r| !have.contains(r.path.as_path())) {
        new += 1;
        s += &format!("{}\t{}\tnew\t{}\n", r.path.display(), r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), r.touched);
    }
    s += &format!(
        "# roots {}; depth {}; {new} repos without a graph, {} with; {} folders walked; {how}{}\n",
        o.roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", "),
        o.depth,
        found.repos.len() - new,
        found.dirs,
        found.cut.map(|c| format!("; {c}")).unwrap_or_default()
    );
    Ok(s)
}

/// Index a folder unless it holds more than `max_files` source files or `max_bytes` bytes of them: the numbers are measured
/// from the directory listing before anything is parsed, so a refused folder costs a walk and leaves no shard.
pub fn index_guarded(root: &Path, max_files: usize, max_bytes: u64) -> Result<String> {
    let root = root.canonicalize().map_err(|e| anyhow::anyhow!("{}: {e}", root.display()))?;
    let (files, bytes) = index::measure(&root);
    if files > max_files {
        bail!("{}: {files} files, over the cap of {max_files} files; `projects path=...` without an action indexes it anyway", root.display());
    }
    if bytes > max_bytes {
        bail!("{}: {bytes} bytes of source, over the cap of {max_bytes} bytes; `projects path=...` without an action indexes it anyway", root.display());
    }
    crate::tools::t_index(&root.to_string_lossy(), false)
}

/// `projects action=index path=...`: the per-row and `index all` button of the widget.
pub fn t_index(path: &str) -> Result<String> {
    let o = base_options(&[]);
    index_guarded(Path::new(path), o.cap_files, o.cap_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::scratch;
    use std::fs;

    /// a fresh folder under the test scratch dir
    fn tree(name: &str) -> PathBuf {
        let d = scratch().join(format!("disc-{name}"));
        fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }
    /// a repository that is only an empty `.git` folder: discovery must not need anything inside
    fn repo(root: &Path, rel: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.join(".git")).unwrap();
        p
    }
    fn opts(root: &Path) -> Opts {
        Opts { roots: vec![root.to_path_buf()], depth: 4, ignore: vec![], cap_files: 20_000, cap_bytes: 300 << 20 }
    }
    fn names(f: &Found, root: &Path) -> Vec<String> {
        f.repos.iter().map(|r| r.path.strip_prefix(root).unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn walk_finds_repos_and_stops_at_them() {
        let t = tree("walk");
        repo(&t, "a");
        repo(&t, "group/b");
        repo(&t, "a/vendored"); // inside a repository: not listed
        fs::create_dir_all(t.join("plain/src")).unwrap(); // no .git: not listed
        // a worktree or submodule has a `.git` file instead of a folder
        fs::create_dir_all(t.join("wt")).unwrap();
        fs::write(t.join("wt/.git"), "gitdir: ../elsewhere\n").unwrap();
        let f = walk(&opts(&t));
        assert_eq!(names(&f, &t), vec!["a", "group/b", "wt"]);
        assert!(f.cut.is_none());
        assert!(f.repos.iter().all(|r| r.touched > 0), "{:?}", f.repos);
    }

    #[test]
    fn walk_skips_ignored_hidden_and_too_deep_folders_and_never_follows_links() {
        let t = tree("skip");
        repo(&t, "node_modules/dep");
        repo(&t, "target-dev/x");
        repo(&t, ".cache/y");
        repo(&t, "mine/keep");
        repo(&t, "skipme/z");
        repo(&t, "l1/l2/l3/l4/deep"); // 5 levels below the root, depth is 4
        repo(&t, "l1/l2/l3/ok"); // 4 levels
        let outside = tree("skip-outside");
        repo(&outside, "linked");
        std::os::unix::fs::symlink(outside.join("linked"), t.join("link")).unwrap();
        let mut o = opts(&t);
        o.ignore = vec!["skipme".into()];
        assert_eq!(names(&walk(&o), &t), vec!["l1/l2/l3/ok", "mine/keep"]);
        o.depth = 6;
        assert!(names(&walk(&o), &t).contains(&"l1/l2/l3/l4/deep".to_string()));
    }

    #[test]
    fn the_root_itself_may_be_a_repo_and_an_unreadable_folder_is_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let t = tree("rootrepo");
        fs::create_dir_all(t.join(".git")).unwrap();
        let locked = t.join("locked");
        fs::create_dir_all(locked.join("r/.git")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let f = walk(&opts(&t));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(names(&f, &t), vec![""], "the root is a repo, so nothing below it is looked at");
        let t2 = tree("rootplain");
        repo(&t2, "ok");
        let l2 = t2.join("locked");
        fs::create_dir_all(l2.join("r/.git")).unwrap();
        fs::set_permissions(&l2, fs::Permissions::from_mode(0o000)).unwrap();
        let f = walk(&opts(&t2));
        fs::set_permissions(&l2, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(names(&f, &t2), vec!["ok"], "an unreadable folder is skipped, not an error");
    }

    #[test]
    fn options_come_from_the_config_then_the_environment_then_the_indexed_projects() {
        let home = tree("home");
        let cfg = "roots = [\"/srv/a\", \"/srv/b\"]\ndepth = 3\nignore = [\"junk\"]\ncap_files = 500\ncap_mb = 7\n";
        let o = options(Some(cfg), Some("/env/x"), &home, &[]);
        assert_eq!(o.roots, vec![PathBuf::from("/srv/a"), PathBuf::from("/srv/b")]);
        assert_eq!((o.depth, o.cap_files, o.cap_bytes), (3, 500, 7 << 20));
        assert!(o.ignore.contains(&"junk".to_string()) && o.ignore.contains(&"build".to_string()), "{:?}", o.ignore);
        let o = options(None, Some("/env/x:/env/y"), &home, &[]);
        assert_eq!(o.roots, vec![PathBuf::from("/env/x"), PathBuf::from("/env/y")]);
        assert_eq!((o.depth, o.cap_files, o.cap_bytes), (6, 20_000, 300 << 20), "defaults");
        // no config, no environment: the common parent of the indexed projects when it is two folders deep
        let o = options(None, None, &home, &[PathBuf::from("/w/code/a/x"), PathBuf::from("/w/code/b")]);
        assert_eq!(o.roots, vec![PathBuf::from("/w/code")]);
        // too shallow a parent (`/w`) is no root: the home folder's `dev` when it exists, else the home folder
        fs::create_dir_all(home.join("dev")).unwrap();
        let o = options(None, None, &home, &[PathBuf::from("/w/a"), PathBuf::from("/z/b")]);
        assert_eq!(o.roots, vec![home.join("dev")]);
        let bare = tree("home-bare");
        assert_eq!(options(None, None, &bare, &[]).roots, vec![bare.clone()]);
        // a broken config falls back to the defaults instead of failing the call
        assert_eq!(options(Some("roots = ["), None, &bare, &[]).roots, vec![bare]);
    }

    #[test]
    fn discover_lists_repos_without_a_graph_and_caches_the_walk() {
        let t = tree("cache");
        repo(&t, "new1");
        repo(&t, "new2");
        // a repository that has a graph is not listed
        let has = t.join("has");
        fs::create_dir_all(has.join(".git")).unwrap();
        fs::write(has.join("a.py"), "def f():\n    return 1\n").unwrap();
        crate::index::index(&has, true).unwrap();
        let out = t_discover(t.to_str(), true).unwrap();
        let rows: Vec<&str> = out.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(rows[0], "path\tname\tstate\ttouched");
        assert_eq!(rows.len(), 3, "{out}");
        assert!(rows[1].starts_with(&format!("{}\tnew1\tnew\t", t.join("new1").display())), "{out}");
        let foot = out.lines().find(|l| l.starts_with('#')).unwrap();
        assert!(foot.contains("2 repos") && foot.contains("fresh"), "{out}");
        // a repository added later stays unseen until the cache is refreshed
        repo(&t, "new3");
        let out = t_discover(t.to_str(), false).unwrap();
        assert!(!out.contains("new3") && out.contains("cached"), "{out}");
        let out = t_discover(t.to_str(), true).unwrap();
        assert!(out.contains("new3") && out.contains("3 repos"), "{out}");
        assert!(!out.contains("has\t"), "an indexed repository is listed: {out}");
        assert!(t_discover(Some("/nonexistent/for/sure"), true).is_err());
    }

    #[test]
    fn index_guarded_refuses_a_project_over_the_cap_and_indexes_one_under_it() {
        let t = tree("cap");
        for i in 0..5 {
            fs::write(t.join(format!("f{i}.py")), format!("def f{i}():\n    return {i}\n")).unwrap();
        }
        let e = index_guarded(&t, 4, u64::MAX).unwrap_err().to_string();
        assert!(e.contains("5 files") && e.contains("cap of 4 files"), "{e}");
        let e = index_guarded(&t, 100, 10).unwrap_err().to_string();
        assert!(e.contains("bytes") && e.contains("cap"), "{e}");
        assert!(!crate::store::projects().iter().any(|p| p.root == t), "a refused project leaves no shard");
        let ok = index_guarded(&t, 5, u64::MAX).unwrap();
        assert!(ok.contains("5 files"), "{ok}");
        assert!(crate::store::projects().iter().any(|p| p.root == t));
    }
}
