use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{Error, GlobalHotKeyManager};
use seamora_core::hotkey::HotkeySpec;

use crate::traits::HotkeyRegisterError;

/// Convert a valid `HotkeySpec` into a `global-hotkey` `HotKey`.
pub fn spec_to_hotkey(spec: HotkeySpec) -> Option<HotKey> {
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
    let code = letter_to_code(spec.key)?;
    Some(HotKey::new(Some(mods), code))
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

/// Manages a single OS-registered custom toggle hotkey with atomic rollback on registration failure.
/// Must be constructed and used on the main UI thread (required by macOS Carbon and Windows message loop).
pub struct PlatformHotkeyManager {
    manager: GlobalHotKeyManager,
    active: Option<(HotkeySpec, HotKey)>,
}

impl PlatformHotkeyManager {
    pub fn new() -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            active: None,
        })
    }

    pub fn active(&self) -> Option<HotkeySpec> {
        self.active.map(|(spec, _)| spec)
    }

    pub fn active_id(&self) -> Option<u32> {
        self.active.map(|(_, hk)| hk.id())
    }

    /// Register `spec`, releasing any previous hotkey. On failure, restores the previous hotkey.
    pub fn register(&mut self, spec: HotkeySpec) -> Result<(), HotkeyRegisterError> {
        if self.active.is_some_and(|(cur, _)| cur == spec) {
            return Ok(());
        }
        let Some(new_hk) = spec_to_hotkey(spec) else {
            return Err(HotkeyRegisterError::OsError(-1));
        };
        let previous = self.active.take();
        if let Some((_, prev_hk)) = previous {
            let _ = self.manager.unregister(prev_hk);
        }
        match self.manager.register(new_hk) {
            Ok(()) => {
                self.active = Some((spec, new_hk));
                Ok(())
            }
            Err(err) => {
                if let Some((prev_spec, prev_hk)) = previous
                    && self.manager.register(prev_hk).is_ok()
                {
                    self.active = Some((prev_spec, prev_hk));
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

    pub fn unregister(&mut self) {
        if let Some((_, hk)) = self.active.take() {
            let _ = self.manager.unregister(hk);
        }
    }
}

impl Drop for PlatformHotkeyManager {
    fn drop(&mut self) {
        self.unregister();
    }
}
