use crate::config::System;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Game {
    pub title: String,
    pub path: PathBuf,
}

/// "Crash_Bandicoot (USA) [!].chd" -> "Crash Bandicoot (USA)"
pub fn pretty_title(p: &Path) -> String {
    let stem = if p.is_dir() {
        p.file_name()
    } else {
        p.file_stem()
    }
    .map(|s| s.to_string_lossy().into_owned())
    .unwrap_or_default();
    let mut t = String::with_capacity(stem.len());
    let mut depth = 0;
    for c in stem.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth = (depth - 1).max(0),
            '_' if depth == 0 => t.push(' '),
            _ if depth == 0 => t.push(c),
            _ => {}
        }
    }
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { stem } else { t }
}

fn is_ps3_folder(p: &Path) -> bool {
    p.join("PS3_GAME").is_dir() || p.join("USRDIR").join("EBOOT.BIN").is_file()
}

fn walk(dir: &Path, sys: &System, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    // Files referenced by playlists/cue sheets are hidden (no "Disc 1.bin" spam)
    let lower_set: HashSet<String> = entries
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .collect();
    let has_m3u = entries.iter().any(|p| ext(p).as_deref() == Some("m3u"));
    for p in entries {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if sys.folders && is_ps3_folder(&p) {
                out.push(p);
            } else if depth < 3 {
                walk(&p, sys, depth + 1, out);
            }
            continue;
        }
        let Some(e) = ext(&p) else { continue };
        if !sys.extensions.iter().any(|x| x.eq_ignore_ascii_case(&e)) {
            continue;
        }
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if e == "bin" && lower_set.contains(&format!("{stem}.cue")) {
            continue;
        }
        if has_m3u && e != "m3u" && ["cue", "chd", "ccd"].contains(&e.as_str()) {
            continue;
        }
        out.push(p);
    }
}

fn ext(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_lowercase())
}

pub fn scan(systems: &[System], roots: &[PathBuf]) -> Vec<Vec<Game>> {
    systems
        .iter()
        .map(|sys| {
            let mut paths = Vec::new();
            for r in roots {
                walk(&r.join(&sys.id), sys, 0, &mut paths);
            }
            let mut games: Vec<Game> = paths
                .into_iter()
                .map(|p| Game { title: pretty_title(&p), path: p })
                .collect();
            games.sort_by_key(|g| g.title.to_lowercase());
            games.dedup_by(|a, b| a.path == b.path);
            games
        })
        .collect()
}

/// Create the empty rom folders so users see where to drop games.
pub fn ensure_dirs(systems: &[System], roots: &[PathBuf]) {
    if let Some(root) = roots.iter().find(|r| r.is_dir()).or(roots.last()) {
        for s in systems {
            let _ = std::fs::create_dir_all(root.join(&s.id));
        }
        let _ = std::fs::create_dir_all(root.parent().unwrap_or(root).join("bios"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles() {
        assert_eq!(pretty_title(Path::new("/x/Crash_Bandicoot (USA) [!].chd")), "Crash Bandicoot (USA)");
        assert_eq!(pretty_title(Path::new("/x/[b].gba")), "[b]");
    }

    #[test]
    fn scan_hides_bins_and_finds_ps3() {
        let tmp = std::env::temp_dir().join(format!("xbtest{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ps1 = tmp.join("ps1");
        std::fs::create_dir_all(ps1.join("sub")).unwrap();
        for f in ["Game.cue", "Game.bin", "Other.chd", "sub/Deep.pbp", "notes.txt"] {
            std::fs::write(ps1.join(f), b"").unwrap();
        }
        let ps3 = tmp.join("ps3").join("BLUS12345");
        std::fs::create_dir_all(ps3.join("PS3_GAME")).unwrap();
        let cfg = crate::config::load();
        let systems: Vec<_> = cfg.systems.into_iter().filter(|s| s.id == "ps1" || s.id == "ps3").collect();
        let lib = scan(&systems, &[tmp.clone()]);
        let names: Vec<Vec<String>> = lib.iter().map(|g| g.iter().map(|x| x.title.clone()).collect()).collect();
        assert_eq!(names[0], vec!["Deep", "Game", "Other"]);
        assert_eq!(names[1], vec!["BLUS12345"]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
