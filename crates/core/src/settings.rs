use crate::ALL;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub team_hotkey: String,
    pub all_hotkey: String,
    pub cooldown: f64,
    pub start_hidden: bool,
    pub autostart: bool,
    #[serde(default)]
    pub auto_enable_hotkeys: bool,
    #[serde(default = "default_size")]
    pub font_size: u8,
    #[serde(default, rename = "category_mode", skip_serializing)]
    _category_mode: Option<serde::de::IgnoredAny>,
}

fn default_size() -> u8 {
    13
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            team_hotkey: "F8".into(),
            all_hotkey: "F9".into(),
            cooldown: 0.5,
            start_hidden: true,
            autostart: false,
            auto_enable_hotkeys: false,
            font_size: 13,
            _category_mode: None,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), &'static str> {
        let valid = |key: &str| (1..=11).any(|n| key == format!("F{n}"));
        if self.team_hotkey == self.all_hotkey
            || !valid(&self.team_hotkey)
            || !valid(&self.all_hotkey)
            || !(0.2..=2.0).contains(&self.cooldown)
            || !(9..=16).contains(&self.font_size)
        {
            return Err("快捷键、冷却或字体设置无效");
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WheelSettings {
    pub enabled: bool,
    pub categories: Vec<String>,
}
impl WheelSettings {
    pub fn validate(&self) -> Result<(), &'static str> {
        let mut ids = HashSet::new();
        if (self.enabled && self.categories.is_empty())
            || self.categories.len() > 6
            || self
                .categories
                .iter()
                .any(|id| id.is_empty() || id == ALL || !ids.insert(id))
        {
            return Err("轮盘预设无效");
        }
        Ok(())
    }
}
