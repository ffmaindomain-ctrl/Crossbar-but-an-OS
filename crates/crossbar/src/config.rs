use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const BUILTIN: &str = include_str!("../../../iso/includedir/etc/crossbar/crossbar.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub accent: String,
    pub background: String,
    pub show_empty_systems: bool,
}
impl Default for Theme {
    fn default() -> Self {
        Self { accent: "#ff3333".into(), background: "#000000".into(), show_empty_systems: false }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Paths {
    pub roms: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub exit_game: Vec<String>,
    pub terminal: Vec<String>,
}
impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            exit_game: vec!["select".into(), "start".into()],
            terminal: vec!["select".into(), "r1".into()],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct System {
    pub id: String,
    pub name: String,
    pub short: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub folders: bool,
    pub command: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct RawConfig {
    theme: Option<Theme>,
    paths: Option<Paths>,
    hotkeys: Option<Hotkeys>,
    system: Vec<System>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub theme: Theme,
    pub rom_dirs: Vec<PathBuf>,
    pub hotkeys: Hotkeys,
    pub systems: Vec<System>,
}

pub fn expand(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = std::env::var_os("HOME") {
            return Path::new(&h).join(rest);
        }
    }
    PathBuf::from(p)
}

fn merge(base: &mut RawConfig, over: RawConfig) {
    if over.theme.is_some() {
        base.theme = over.theme;
    }
    if over.paths.is_some() {
        base.paths = over.paths;
    }
    if over.hotkeys.is_some() {
        base.hotkeys = over.hotkeys;
    }
    for s in over.system {
        match base.system.iter_mut().find(|b| b.id == s.id) {
            Some(slot) => *slot = s,
            None => base.system.push(s),
        }
    }
}

fn parse(text: &str, origin: &str) -> RawConfig {
    toml::from_str(text).unwrap_or_else(|e| {
        eprintln!("crossbar: ignoring bad config {origin}: {e}");
        RawConfig::default()
    })
}

pub fn load() -> Config {
    // Order: built-in < /etc < ~/.config
    let mut raw = parse(BUILTIN, "built-in");
    let mut layers = vec![PathBuf::from("/etc/crossbar/crossbar.toml")];
    layers.push(expand("~/.config/crossbar/crossbar.toml"));
    for (i, p) in layers.iter().enumerate() {
        if let Ok(t) = std::fs::read_to_string(p) {
            let layer = parse(&t, &p.display().to_string());
            if i == 0 {
                // /etc is a full copy of the built-in: replace, don't append
                if !layer.system.is_empty() {
                    raw.system.clear();
                }
            }
            merge(&mut raw, layer);
        }
    }
    let paths = raw.paths.unwrap_or_default();
    Config {
        theme: raw.theme.unwrap_or_default(),
        rom_dirs: paths.roms.iter().map(|p| expand(p)).collect(),
        hotkeys: raw.hotkeys.unwrap_or_default(),
        systems: raw.system,
    }
}

pub fn hex_color(s: &str) -> [u8; 3] {
    let h = s.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0xff3333);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin_parses() {
        let r = parse(BUILTIN, "builtin");
        assert!(r.system.len() >= 20, "systems: {}", r.system.len());
        assert!(r.system.iter().all(|s| s.command.contains("{rom}")));
    }
    #[test]
    fn override_replaces_by_id() {
        let mut r = parse(BUILTIN, "b");
        let n = r.system.len();
        merge(
            &mut r,
            parse("[[system]]\nid='ps2'\nname='X'\nshort='X'\ncommand='y {rom}'", "o"),
        );
        assert_eq!(r.system.len(), n);
        assert_eq!(r.system.iter().find(|s| s.id == "ps2").unwrap().command, "y {rom}");
    }
    #[test]
    fn colors() {
        assert_eq!(hex_color("#ff3333"), [255, 51, 51]);
    }
}
