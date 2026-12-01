use paint::{Canvas, Style};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// An entry used (written or read back) within the last hour is warm and stays. Past 10 GiB in all,
/// the other entries go, least recently used first, until the cache is back under it; warm entries
/// alone may hold it above.
const WARM: Duration = Duration::from_secs(60 * 60);
const SOFT_CAP: u64 = 10 << 30;

pub fn prepare(style: &Style, width: usize, aspect: f32, seed: u64) -> Canvas {
    if !style.ground.iter().any(|g| g.um > 0.0 && matches!(g.apply, paint::Apply::Brush)) {
        return style.prepare(width, aspect, seed);
    }
    static BUILD: OnceLock<Option<String>> = OnceLock::new();
    let directory = match std::env::var_os("EASEL_GROUND_CACHE") {
        Some(v) if v == "off" => return style.prepare(width, aspect, seed),
        Some(v) => Some(PathBuf::from(v)),
        None => std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .map(|p| p.join("claude-paint/grounds")),
    };
    let build = BUILD.get_or_init(|| {
        let bytes = std::env::current_exe().and_then(std::fs::read).ok()?;
        Some(format!("{:016x}", crate::save::fnv1a(&bytes)))
    });
    match (directory, build) {
        (Some(dir), Some(build)) => {
            let canvas = style.prepare_cached(width, aspect, seed, &dir, build);
            evict(&dir, SOFT_CAP, WARM, SystemTime::now());
            canvas
        }
        _ => style.prepare(width, aspect, seed),
    }
}

/// Applies the policy above to every build's entries under `root`. Only the cache's own layout is
/// touched (`<16 hex build>/<64 hex key>.<…>`), since `EASEL_GROUND_CACHE` may name any directory.
/// A temporary file older than `warm` is a write that died and always goes.
fn evict(root: &Path, cap: u64, warm: Duration, now: SystemTime) {
    let hex = |s: &str, n: usize| s.len() >= n && s.as_bytes()[..n].iter().all(u8::is_ascii_hexdigit);
    let Ok(builds) = std::fs::read_dir(root) else { return };
    let (mut total, mut cold, mut dirs) = (0u64, Vec::new(), Vec::new());
    for build in builds.flatten() {
        let name = build.file_name();
        if !name.to_str().is_some_and(|n| n.len() == 16 && hex(n, 16)) || !build.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(build.path()) else { continue };
        dirs.push(build.path());
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| hex(n, 64) && n.as_bytes().get(64) == Some(&b'.')) else { continue };
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let used = meta.modified().unwrap_or(now);
            let is_warm = now.duration_since(used).map_or(true, |age| age <= warm);
            if name.ends_with(".tmp") && !is_warm {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            total += meta.len();
            if !is_warm {
                cold.push((used, meta.len(), entry.path()));
            }
        }
    }
    if total > cap {
        cold.sort_by_key(|&(used, ..)| used);
        for (_, len, path) in cold {
            if total <= cap {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }
    for dir in dirs {
        // (fails, and keeps it, unless it is empty)
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = "0123456789abcdef";

    fn entry(root: &Path, build: &str, key: char, suffix: &str, len: usize, age_min: u64, now: SystemTime) -> PathBuf {
        let path = root.join(build).join(format!("{}.{suffix}", key.to_string().repeat(64)));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0u8; len]).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(now - Duration::from_secs(age_min * 60)).unwrap();
        path
    }

    #[test]
    fn under_the_cap_nothing_goes() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let old = entry(root.path(), BUILD, 'a', "ckpt.zst", 100, 600, now);
        evict(root.path(), 100, WARM, now);
        assert!(old.exists());
    }

    #[test]
    fn over_the_cap_the_least_recently_used_cold_entries_go_first() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let oldest = entry(root.path(), BUILD, 'a', "ckpt.zst", 100, 300, now);
        let older = entry(root.path(), "fedcba9876543210", 'b', "ckpt.zst", 100, 200, now);
        let cold = entry(root.path(), BUILD, 'c', "ckpt.zst", 100, 61, now);
        let warm = entry(root.path(), BUILD, 'd', "ckpt.zst", 100, 59, now);
        evict(root.path(), 250, WARM, now);
        assert!(!oldest.exists() && !older.exists());
        assert!(cold.exists() && warm.exists());
        assert!(!root.path().join("fedcba9876543210").exists(), "an emptied build directory goes");
    }

    #[test]
    fn warm_entries_stay_even_above_the_cap() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let cold = entry(root.path(), BUILD, 'a', "ckpt.zst", 100, 120, now);
        let warm = [entry(root.path(), BUILD, 'b', "ckpt.zst", 100, 0, now), entry(root.path(), BUILD, 'c', "ckpt.zst", 100, 30, now)];
        evict(root.path(), 50, WARM, now);
        assert!(!cold.exists());
        assert!(warm.iter().all(|p| p.exists()));
    }

    #[test]
    fn a_dead_write_goes_and_a_live_one_stays() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let dead = entry(root.path(), BUILD, 'a', "ckpt.123-0.tmp", 10, 90, now);
        let live = entry(root.path(), BUILD, 'b', "ckpt.124-0.tmp", 10, 1, now);
        evict(root.path(), 1 << 30, WARM, now);
        assert!(!dead.exists() && live.exists());
    }

    #[test]
    fn files_outside_the_cache_layout_are_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let stray = root.path().join(BUILD).join("notes.txt");
        entry(root.path(), BUILD, 'a', "ckpt.zst", 10, 600, now);
        std::fs::write(&stray, vec![0u8; 1000]).unwrap();
        let other = root.path().join("not-a-build").join("a".repeat(64) + ".ckpt");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, vec![0u8; 1000]).unwrap();
        for path in [&stray, &other] {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(now - Duration::from_secs(36000)).unwrap();
        }
        evict(root.path(), 0, WARM, now);
        assert!(stray.exists() && other.exists());
        assert!(!root.path().join(BUILD).join("a".repeat(64) + ".ckpt.zst").exists());
    }
}
