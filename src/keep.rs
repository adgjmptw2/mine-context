//! What is kept between runs: where the window was put, how large, and what is shown in it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::top::Part;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keep {
    /// Over all other windows.
    pub on_top: bool,
    /// Where the user put it (screen pixels).
    pub at: Option<(i32, i32)>,
    /// In pixels of an unscaled screen. No height: as much as its rows need.
    pub width: f32,
    pub height: Option<f32>,
    /// What is over the conversations is put away.
    pub folded: bool,
    /// Which of it is wanted at all.
    pub speed: bool,
    pub system: bool,
    pub today: bool,
    pub rules: bool,
    /// The notes under the rules are unfolded.
    pub notes: bool,
    /// How many models were shown last: it opens with room for them.
    pub models: usize,
}

pub const WIDTH: f32 = 340.;
pub const LEAST: (f32, f32) = (250., 140.);

impl Default for Keep {
    fn default() -> Keep {
        Keep { on_top: true, at: None, width: WIDTH, height: None, folded: false, speed: true, system: true, today: true, rules: true, notes: false, models: 1 }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

impl Keep {
    pub fn part(&mut self, p: Part) -> &mut bool {
        match p {
            Part::Speed => &mut self.speed,
            Part::System => &mut self.system,
            Part::Today => &mut self.today,
            Part::Rules | Part::Notes => &mut self.rules,
        }
    }

    pub fn shows(&self, p: Part) -> bool {
        *self.clone().part(p)
    }

    pub fn load(dir: &Path) -> Keep {
        let mut k: Keep = std::fs::read(file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Nothing it wrote itself is out of these.
        k.at = k.at.filter(|(x, y)| x.unsigned_abs() < 100_000 && y.unsigned_abs() < 100_000);
        k.width = if k.width.is_finite() { k.width.clamp(LEAST.0, 4000.) } else { WIDTH };
        k.height = k.height.filter(|h| h.is_finite()).map(|h| h.clamp(LEAST.1, 4000.));
        k
    }

    /// Whole or not at all: written beside it, then put in its place.
    pub fn save(&self, dir: &Path) {
        let new = dir.join("settings.json.new");
        let written = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&new, serde_json::to_vec_pretty(self).unwrap_or_default()));
        if written.is_ok() {
            let _ = std::fs::rename(new, file(dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_comes_back_and_a_broken_file_is_as_none() {
        let dir = std::env::temp_dir().join(format!("mine-context-keep-{}", std::process::id()));
        assert_eq!(Keep::load(&dir), Keep::default());
        let k = Keep { on_top: false, at: Some((-1900, 24)), width: 412.5, height: Some(300.), folded: true, today: false, notes: true, models: 3, ..Keep::default() };
        k.save(&dir);
        assert_eq!(Keep::load(&dir), k);
        std::fs::write(file(&dir), "{\"beside\":true,\"limits\":false,\"width\":300}").unwrap();
        // Of earlier versions, which could go with a terminal and showed limits.
        assert_eq!(Keep::load(&dir), Keep { width: 300., ..Keep::default() });
        std::fs::write(file(&dir), r#"{"at":[-2147483648,0],"width":1e30,"height":-5}"#).unwrap();
        assert_eq!(Keep::load(&dir), Keep { width: 4000., height: Some(140.), ..Keep::default() });
        std::fs::write(file(&dir), "{\"besi").unwrap();
        assert_eq!(Keep::load(&dir), Keep::default());
    }
}
