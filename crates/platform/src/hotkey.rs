use std::collections::BTreeMap;
use vtt_core::{Settings, sender::Channel};
use windows::Win32::{
    Foundation::HWND, System::SystemInformation::GetTickCount, UI::Input::KeyboardAndMouse::*,
};

struct Registration(HWND, i32);
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.0), self.1);
        }
    }
}

#[derive(Default)]
pub struct Hotkeys {
    registered: BTreeMap<u32, Registration>,
    team: u32,
}
fn keys(config: &Settings) -> Result<[u32; 2], String> {
    config.validate()?;
    let vk = |s: &str| VK_F1.0 as u32 - 1 + s[1..].parse::<u32>().expect("validated F-key");
    Ok([vk(&config.team_hotkey), vk(&config.all_hotkey)])
}

impl Hotkeys {
    pub fn enabled(&self) -> bool {
        self.registered.len() == 2
    }
    pub fn configure(
        &mut self,
        hwnd: HWND,
        config: &Settings,
        enabled: bool,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let wanted = keys(config)?;
        // Key IDs follow the physical F-key, so swaps never release a binding.
        // Keep old bindings until both registrations and the disk write succeed.
        let mut acquired = BTreeMap::new();
        if enabled {
            for vk in wanted {
                if self.registered.contains_key(&vk) {
                    continue;
                }
                let id = 0x5100 + vk as i32;
                unsafe { RegisterHotKey(Some(hwnd), id, MOD_NOREPEAT, vk) }.map_err(|err| {
                    format!(
                        "F{} 注册失败，请换一个快捷键。{err}",
                        vk + 1 - VK_F1.0 as u32
                    )
                })?;
                acquired.insert(vk, Registration(hwnd, id));
            }
        }
        save()?;
        self.registered
            .retain(|vk, _| enabled && wanted.contains(vk));
        self.registered.append(&mut acquired);
        self.team = wanted[0];
        Ok(())
    }

    pub fn channel(&self, id: usize, data: isize, time: u32) -> Option<Channel> {
        let vk = ((data as u32) >> 16) & 0xffff;
        if self.registered.get(&vk)?.1 as usize != id
            || unsafe { GetTickCount() }.wrapping_sub(time) > 150
        {
            return None;
        }
        Some(if vk == self.team {
            Channel::Team
        } else {
            Channel::All
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an interactive desktop with spare F-keys"]
    fn register_swap_and_rollback_without_sending() {
        let mut keys = Hotkeys::default();
        let mut cfg = Settings::default();
        let mut free = vec![];
        for i in (1..=11).rev() {
            let vk = VK_F1.0 as u32 + i - 1;
            unsafe {
                if RegisterHotKey(None, 0x3110, MOD_NOREPEAT, vk).is_ok() {
                    UnregisterHotKey(None, 0x3110).unwrap();
                    free.push(format!("F{i}"));
                    if free.len() == 3 {
                        break;
                    }
                }
            }
        }
        assert_eq!(free.len(), 3);
        let owner = HWND::default();
        cfg.team_hotkey = free[0].clone();
        cfg.all_hotkey = free[1].clone();
        keys.configure(owner, &cfg, true, || Ok(())).unwrap();
        let [team, all] = super::keys(&cfg).unwrap();
        let test = |keys: &Hotkeys, key: u32, age: u32| {
            keys.channel(
                (0x5100 + key) as usize,
                (key << 16) as isize,
                unsafe { GetTickCount() }.wrapping_sub(age),
            )
        };
        assert_eq!(test(&keys, team, 0), Some(Channel::Team));
        assert_eq!(test(&keys, team, 151), None);
        std::mem::swap(&mut cfg.team_hotkey, &mut cfg.all_hotkey);
        keys.configure(owner, &cfg, true, || Ok(())).unwrap();
        assert_eq!(test(&keys, team, 0), Some(Channel::All));
        cfg.team_hotkey = free[2].clone();
        assert!(
            keys.configure(owner, &cfg, true, || Err("disk full".into()))
                .is_err()
        );
        assert_eq!(test(&keys, all, 0), Some(Channel::Team));
        let other = super::keys(&cfg).unwrap()[0];
        unsafe {
            RegisterHotKey(None, 0x3111, MOD_NOREPEAT, other).unwrap();
        }
        let occupied = Registration(owner, 0x3111);
        assert!(
            keys.configure(owner, &cfg, true, || panic!("must not write"))
                .is_err()
        );
        assert_eq!(test(&keys, all, 0), Some(Channel::Team));
        drop(occupied);
        keys.configure(owner, &cfg, false, || Ok(())).unwrap();
        assert!(!keys.enabled());
        assert_eq!(test(&keys, team, 0), None);
    }
}
