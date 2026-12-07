use paint::{Canvas, Style};
use std::path::PathBuf;

pub fn prepare(style: &Style, width: usize, aspect: f32, seed: u64) -> Canvas {
    if !style.ground.iter().any(|g| g.um > 0.0 && matches!(g.apply, paint::Apply::Brush)) {
        return style.prepare(width, aspect, seed);
    }
    let dir = match std::env::var_os("EASEL_GROUND_CACHE") {
        Some(v) if v == "off" => return style.prepare(width, aspect, seed),
        Some(v) => Some(PathBuf::from(v)),
        None => std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .map(|p| p.join("claude-paint/grounds")),
    };
    match (dir, crate::save::executable_fnv1a().ok()) {
        (Some(d), Some(h)) => style.prepare_cached(width, aspect, seed, &d, &format!("{h:016x}")),
        _ => style.prepare(width, aspect, seed),
    }
}
