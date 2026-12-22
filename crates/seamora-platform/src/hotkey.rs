use std::collections::HashMap;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{Error, GlobalHotKeyManager};
use seamora_core::hotkey::{ActionHotkeySpec, HotkeyKey, HotkeySpec};

use crate::traits::HotkeyRegisterError;

/// Named global hotkey slots managed by `PlatformHotkeyManager`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeySlot {
    ToggleMode,
    OpenConverter,
    QuickConvert,
}

/// Convert a valid `HotkeySpec` into a `global-hotkey` `HotKey`.
pub fn spec_to_hotkey(spec: HotkeySpec) -> Option<HotKey> {
    action_spec_to_hotkey(ActionHotkeySpec::from_letter_spec(spec))
}

/// Convert a valid `ActionHotkeySpec` (letters `A..=Z`, `F1..=F12`, or `Space`) into a `global-hotkey` `HotKey`.
pub fn action_spec_to_hotkey(spec: ActionHotkeySpec) -> Option<HotKey> {
    if !spec.is_valid() {
        return None;
    }
    let mut mods = Modifiers::empty();
    if spec.alt {
        mods |= Modifiers::ALT;
    }
    if spec.ctrl {
        mods |= Modifiers::CONTROL;
    }
    if spec.shift {
        mods |= Modifiers::SHIFT;
    }
    let code = key_to_code(spec.key)?;
    Some(HotKey::new(Some(mods), code))
}

fn key_to_code(key: HotkeyKey) -> Option<Code> {
    match key {
        HotkeyKey::Letter(c) => letter_to_code(c),
        HotkeyKey::Function(n) => function_to_code(n),
        HotkeyKey::Space => Some(Code::Space),
    }
}

fn function_to_code(n: u8) -> Option<Code> {
    Some(match n {
        1 => Code::F1,
        2 => Code::F2,
        3 => Code::F3,
        4 => Code::F4,
        5 => Code::F5,
        6 => Code::F6,
        7 => Code::F7,
        8 => Code::F8,
        9 => Code::F9,
        10 => Code::F10,
        11 => Code::F11,
        12 => Code::F12,
        _ => return None,
    })
}

fn letter_to_code(c: char) -> Option<Code> {
    Some(match c.to_ascii_uppercase() {
        'A' => Code::KeyA,
        'B' => Code::KeyB,
        'C' => Code::KeyC,
        'D' => Code::KeyD,
        'E' => Code::KeyE,
        'F' => Code::KeyF,
        'G' => Code::KeyG,
        'H' => Code::KeyH,
        'I' => Code::KeyI,
        'J' => Code::KeyJ,
        'K' => Code::KeyK,
        'L' => Code::KeyL,
        'M' => Code::KeyM,
        'N' => Code::KeyN,
        'O' => Code::KeyO,
        'P' => Code::KeyP,
        'Q' => Code::KeyQ,
        'R' => Code::KeyR,
        'S' => Code::KeyS,
        'T' => Code::KeyT,
        'U' => Code::KeyU,
        'V' => Code::KeyV,
        'W' => Code::KeyW,
        'X' => Code::KeyX,
        'Y' => Code::KeyY,
        'Z' => Code::KeyZ,
        _ => return None,
    })
}

/// Manages OS-registered global hotkeys (toggle mode + converter shortcuts) with atomic rollback
/// on registration failure. Must be constructed and used on the main UI thread.
pub struct PlatformHotkeyManager {
    manager: GlobalHotKeyManager,
    slots: HashMap<HotkeySlot, (ActionHotkeySpec, HotKey)>,
}

impl PlatformHotkeyManager {
    pub fn new() -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            slots: HashMap::new(),
        })
    }

    pub fn active(&self) -> Option<HotkeySpec> {
        self.slots
            .get(&HotkeySlot::ToggleMode)
            .and_then(|(spec, _)| spec.as_letter_spec())
    }

    pub fn active_id(&self) -> Option<u32> {
        self.slots
            .get(&HotkeySlot::ToggleMode)
            .map(|(_, hk)| hk.id())
    }

    pub fn slot_for_id(&self, id: u32) -> Option<HotkeySlot> {
        self.slots
            .iter()
            .find(|(_, (_, hk))| hk.id() == id)
            .map(|(&slot, _)| slot)
    }

    /// Register the custom mode-toggle shortcut (`HotkeySlot::ToggleMode`).
    pub fn register(&mut self, spec: HotkeySpec) -> Result<(), HotkeyRegisterError> {
        self.register_slot(
            HotkeySlot::ToggleMode,
            ActionHotkeySpec::from_letter_spec(spec),
        )
    }

    /// Unregister the custom mode-toggle shortcut (`HotkeySlot::ToggleMode`).
    pub fn unregister(&mut self) {
        self.unregister_slot(HotkeySlot::ToggleMode);
    }

    /// Register `spec` in `slot`, releasing any previous hotkey in that slot with rollback on failure.
    pub fn register_slot(
        &mut self,
        slot: HotkeySlot,
        spec: ActionHotkeySpec,
    ) -> Result<(), HotkeyRegisterError> {
        if self.slots.get(&slot).is_some_and(|(cur, _)| *cur == spec) {
            return Ok(());
        }
        if self
            .slots
            .iter()
            .any(|(&other, (other_spec, _))| other != slot && *other_spec == spec)
        {
            return Err(HotkeyRegisterError::AlreadyRegistered);
        }
        let Some(new_hk) = action_spec_to_hotkey(spec) else {
            return Err(HotkeyRegisterError::OsError(-1));
        };
        let previous = self.slots.remove(&slot);
        if let Some((_, prev_hk)) = previous {
            let _ = self.manager.unregister(prev_hk);
        }
        match self.manager.register(new_hk) {
            Ok(()) => {
                self.slots.insert(slot, (spec, new_hk));
                Ok(())
            }
            Err(err) => {
                if let Some((prev_spec, prev_hk)) = previous
                    && self.manager.register(prev_hk).is_ok()
                {
                    self.slots.insert(slot, (prev_spec, prev_hk));
                }
                match err {
                    Error::AlreadyRegistered(_) => Err(HotkeyRegisterError::AlreadyRegistered),
                    Error::OsError(io_err) => Err(HotkeyRegisterError::OsError(
                        io_err.raw_os_error().unwrap_or(-1),
                    )),
                    _ => Err(HotkeyRegisterError::OsError(-1)),
                }
            }
        }
    }

    pub fn unregister_slot(&mut self, slot: HotkeySlot) {
        if let Some((_, hk)) = self.slots.remove(&slot) {
            let _ = self.manager.unregister(hk);
        }
    }

    pub fn unregister_all(&mut self) {
        for (_, (_, hk)) in self.slots.drain() {
            let _ = self.manager.unregister(hk);
        }
    }
}

impl Drop for PlatformHotkeyManager {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_hotkey_maps_to_code_space_and_rejects_missing_ctrl_or_alt() {
        assert_eq!(key_to_code(HotkeyKey::Space), Some(Code::Space));

        let ctrl_space = HotkeySpec::new(false, true, false, ' ');
        assert_eq!(
            spec_to_hotkey(ctrl_space),
            Some(HotKey::new(Some(Modifiers::CONTROL), Code::Space))
        );

        let ctrl_alt_space = HotkeySpec::new(true, true, false, ' ');
        assert_eq!(
            spec_to_hotkey(ctrl_alt_space),
            Some(HotKey::new(
                Some(Modifiers::CONTROL | Modifiers::ALT),
                Code::Space
            ))
        );

        let action_ctrl_space = ActionHotkeySpec::new(false, true, false, HotkeyKey::Space);
        assert_eq!(
            action_spec_to_hotkey(action_ctrl_space),
            Some(HotKey::new(Some(Modifiers::CONTROL), Code::Space))
        );

        assert_eq!(
            spec_to_hotkey(HotkeySpec::new(false, false, false, ' ')),
            None
        );
        assert_eq!(
            spec_to_hotkey(HotkeySpec::new(false, false, true, ' ')),
            None
        );
        assert_eq!(
            action_spec_to_hotkey(ActionHotkeySpec::new(false, false, true, HotkeyKey::Space)),
            None
        );
    }
}
