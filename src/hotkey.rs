//! Global hotkey model, formatting and Win32 registration.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

pub const HOTKEY_ID: i32 = 0x4A4D; // "JM"

/// A global shortcut. Modifier keys are stored as booleans so that the JSON
/// configuration stays readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows virtual-key code.
    pub vk: u32,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            vk: 0x4D, // M
        }
    }
}

impl Hotkey {
    pub fn mods_mask(&self) -> u32 {
        let mut mods = 0u32;
        if self.alt {
            mods |= MOD_ALT.0;
        }
        if self.ctrl {
            mods |= MOD_CONTROL.0;
        }
        if self.shift {
            mods |= MOD_SHIFT.0;
        }
        if self.win {
            mods |= MOD_WIN.0;
        }
        mods
    }

    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    pub fn is_function_key(&self) -> bool {
        (0x70..=0x87).contains(&self.vk)
    }

    pub fn is_valid(&self) -> bool {
        if self.vk == 0 || is_modifier_vk(self.vk) || self.vk == VK_ESCAPE.0 as u32 {
            return false;
        }
        // A plain letter would swallow ordinary typing system-wide, so require
        // either a modifier chord or a dedicated function key.
        self.has_modifier() || self.is_function_key()
    }

    pub fn label(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        let mut out = parts.join("+");
        if !out.is_empty() {
            out.push('+');
        }
        out.push_str(&key_name(self.vk));
        out
    }

    pub fn pretty_label(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        parts.push(Box::leak(key_name(self.vk).into_boxed_str()));
        parts.join(" + ")
    }

    pub fn register(&self, hwnd: HWND) -> Result<(), String> {
        if !self.is_valid() {
            return Err(
                "快捷键至少需要一个修饰键（Ctrl / Alt / Shift），或使用 F1–F12 功能键。".into(),
            );
        }
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
            RegisterHotKey(
                Some(hwnd),
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(self.mods_mask() | MOD_NOREPEAT.0),
                self.vk,
            )
            .map_err(|e| {
                format!(
                    "无法注册快捷键 {}（可能已被其他程序占用）：{}",
                    self.label(),
                    e
                )
            })
        }
    }

    pub fn unregister(&self, hwnd: HWND) {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        }
    }
}

pub fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    ) || vk == VK_CONTROL.0 as u32
        || vk == VK_MENU.0 as u32
        || vk == VK_SHIFT.0 as u32
        || vk == VK_LWIN.0 as u32
        || vk == VK_RWIN.0 as u32
}

pub fn key_name(vk: u32) -> String {
    if (0x41..=0x5A).contains(&vk) {
        return char::from_u32(vk).unwrap().to_string();
    }
    if (0x30..=0x39).contains(&vk) {
        return char::from_u32(vk).unwrap().to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x6F);
    }
    if (0x60..=0x69).contains(&vk) {
        return format!("Num{}", vk - 0x60);
    }
    let name = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0x6A => "Num*",
        0x6B => "Num+",
        0x6D => "Num-",
        0x6E => "Num.",
        0x6F => "Num/",
        _ => return format!("Key 0x{vk:02X}"),
    };
    name.to_string()
}

/// Convert the current keyboard state into a candidate hotkey. Returns `None`
/// while only modifiers are held or when the chord is not allowed.
pub unsafe fn hotkey_from_current_state(vk: u32) -> Option<Hotkey> {
    if vk == VK_ESCAPE.0 as u32 || is_modifier_vk(vk) {
        return None;
    }
    let pressed = |key: i32| -> bool {
        let state = GetAsyncKeyState(key);
        (state as u16 & 0x8000) != 0
    };
    let candidate = Hotkey {
        ctrl: pressed(VK_CONTROL.0 as i32),
        alt: pressed(VK_MENU.0 as i32),
        shift: pressed(VK_SHIFT.0 as i32),
        win: pressed(VK_LWIN.0 as i32) || pressed(VK_RWIN.0 as i32),
        vk,
    };
    if candidate.is_valid() {
        Some(candidate)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_chord_formats_and_validates() {
        let h = Hotkey::default();
        assert!(h.is_valid());
        assert_eq!(h.label(), "Ctrl+Alt+M");
        assert_eq!(h.pretty_label(), "Ctrl + Alt + M");
        assert_eq!(h.vk, 0x4D);
    }

    #[test]
    fn plain_letters_are_rejected_but_function_keys_are_allowed() {
        let plain = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk: 0x41,
        };
        assert!(!plain.is_valid());
        let f8 = Hotkey { vk: 0x77, ..plain };
        assert!(f8.is_valid());
        assert_eq!(f8.label(), "F8");
    }

    #[test]
    fn modifiers_alone_and_escape_are_not_valid_keys() {
        for vk in [0x10, 0x11, 0x12, 0x1B, 0x5B, 0x5C] {
            let h = Hotkey {
                ctrl: true,
                alt: false,
                shift: false,
                win: false,
                vk,
            };
            assert!(!is_valid_key(vk));
            assert!(!h.is_valid());
        }
    }

    fn is_valid_key(vk: u32) -> bool {
        Hotkey {
            ctrl: true,
            alt: false,
            shift: false,
            win: false,
            vk,
        }
        .is_valid()
    }

    #[test]
    fn readable_key_names() {
        assert_eq!(key_name(0x4D), "M");
        assert_eq!(key_name(0x30), "0");
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x87), "F24");
        assert_eq!(key_name(0x20), "Space");
        assert_eq!(key_name(0x7B), "F12");
    }

    #[test]
    fn modifier_mask_matches_register_hotkey_constants() {
        let h = Hotkey {
            ctrl: true,
            alt: true,
            shift: true,
            win: true,
            vk: 0x41,
        };
        assert_eq!(
            h.mods_mask(),
            MOD_ALT.0 | MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_WIN.0
        );
        assert_eq!(h.label(), "Ctrl+Alt+Shift+Win+A");
    }
}
