#![forbid(unsafe_code)]

//! Cross-platform, pure safe Rust decision logic for Windows CJK IME composition detection
//! (`IMC_GETOPENSTATUS` + `IUIAutomationTextEditPattern` three-valued COM adapter).
//!
//! Kept free of Win32/COM FFI so every row of the fail-closed decision table and the 3-state
//! `S_OK + NULL` (`Empty`) vs `Active` vs `Failed(hr)` classifier are unit-tested identically on
//! macOS, Linux, and Windows.

use seamora_host_policy::target::{ContinuityConfidence, ImeCompositionState};

/// Result of probing `IMC_GETOPENSTATUS` via `SendMessageTimeoutW` on the target focus window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowsImeOpenStatus {
    /// Active keyboard layout is a plain non-IME layout (`!ImmIsIME` and non-CJK/VI primary lang).
    NotImeCapable,
    /// Probe succeeded and reported `open_status == 0` (IME conversion mode closed / alphanumeric).
    Closed,
    /// Probe succeeded and reported `open_status != 0` (IME conversion mode open).
    Open,
    /// `GetKeyboardLayout` returned null, `ImmGetDefaultIMEWnd` returned null, or
    /// `SendMessageTimeoutW` timed out / failed.
    ProbeFailed,
}

/// Platform-neutral status corresponding to [`crate::windows::target::CompositionRangeQuery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompositionRangeStatus {
    /// Non-null `IUIAutomationTextRange` returned (`S_OK` + non-null pointer).
    Active,
    /// `S_OK` (or non-negative success `HRESULT`) with a `NULL` COM range pointer: the control
    /// explicitly confirmed there is no active composition / conversion range.
    Empty,
    /// Negative `HRESULT` failure (`E_FAIL`, `E_ACCESSDENIED`, RPC/UIA timeout, etc.).
    Failed(i32),
}

impl CompositionRangeStatus {
    /// Pure 3-state classifier matching `windows 0.101` `from_abi` semantics:
    /// - `Ok(non_null)` (`hr >= 0 && has_range`) -> [`Self::Active`]
    /// - `Err(e)` where `e.code().is_ok()` (`hr >= 0 && !has_range`, i.e. `S_OK + NULL`) -> [`Self::Empty`]
    /// - `Err(e)` where `e.code().is_err()` (`hr < 0`) -> [`Self::Failed(hr)`]
    pub const fn from_raw_com_outcome(has_range: bool, hr: i32) -> Self {
        if hr < 0 {
            Self::Failed(hr)
        } else if has_range {
            Self::Active
        } else {
            Self::Empty
        }
    }
}

/// Outcome of querying `IUIAutomationTextEditPattern` on the focused UIA element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextEditCompositionProbe {
    /// `TextEditPattern` was not queried (e.g. plain non-IME keyboard layout).
    NotQueried,
    /// Focused control does not implement `IUIAutomationTextEditPattern` (`S_OK + NULL` or
    /// `E_NOINTERFACE`), or focus fell back to a custom/classic Win32 control without UIA.
    Unsupported,
    /// Querying `GetFocusedElement` or `GetCurrentPatternAs(UIA_TextEditPatternId)` failed with a
    /// real COM/UIA error (`hr < 0` other than `E_NOINTERFACE`).
    PatternQueryFailed(i32),
    /// Control implements `IUIAutomationTextEditPattern` and both range queries ran.
    Ranges {
        active_composition: CompositionRangeStatus,
        conversion_target: CompositionRangeStatus,
    },
}

/// Classify a negative-`HRESULT` failure from UIA focus lookup (`GetFocusedElement` /
/// `CurrentProcessId`), EVEN when a classic Win32 `Edit` fallback succeeded (`MF-01`).
///
/// On any IME-capable or indeterminate layout (`Closed`, `Open`, `ProbeFailed`), a real COM/UIA
/// error MUST preserve `TextEditCompositionProbe::PatternQueryFailed(hr)` so
/// [`resolve_windows_ime_state`] fails closed to [`ImeCompositionState::Unknown`] (`Hold`) instead
/// of leaking `Closed + COM failure + classic Edit` to `Inactive`.
pub const fn classify_uia_focus_failure_probe(
    open_status: WindowsImeOpenStatus,
    hr: i32,
) -> TextEditCompositionProbe {
    match open_status {
        WindowsImeOpenStatus::Closed
        | WindowsImeOpenStatus::Open
        | WindowsImeOpenStatus::ProbeFailed => TextEditCompositionProbe::PatternQueryFailed(hr),
        WindowsImeOpenStatus::NotImeCapable => TextEditCompositionProbe::NotQueried,
    }
}

/// Fail-closed Windows CJK IME state resolver (Plan Section 3.B.1):
///
/// 1. Any `CompositionRangeStatus::Active` (including an in-progress Hangul syllable, Kana
///    preedit, or Pinyin conversion range) -> [`ImeCompositionState::Composing`] (`Hold`),
///    even if `IMC_GETOPENSTATUS` reported `0`.
/// 2. Any COM/UIA failure (`CompositionRangeStatus::Failed`, `PatternQueryFailed`) or
///    `WindowsImeOpenStatus::ProbeFailed` -> [`ImeCompositionState::Unknown`] (`Hold`).
/// 3. `open_status == 0` (`Closed`) or `NotImeCapable` with no `Active`/`Failed` signal ->
///    [`ImeCompositionState::Inactive`] (allow insertion).
/// 4. `open_status != 0` (`Open`) + BOTH `GetActiveComposition` and `GetConversionTarget`
///    returned `Empty` (`S_OK + NULL`) on a [`ContinuityConfidence::VerifiedEditor`] ->
///    [`ImeCompositionState::Inactive`] (allow insertion while CJK IME is open and idle).
/// 5. `open_status != 0` (`Open`) without `TextEditPattern` (`Unsupported`/`NotQueried`) or on a
///    `CoarseContainer` / `Unverifiable` / custom Win32 control ->
///    [`ImeCompositionState::Unknown`] (`Hold`).
pub const fn resolve_windows_ime_state(
    open_status: WindowsImeOpenStatus,
    text_edit: TextEditCompositionProbe,
    continuity: ContinuityConfidence,
) -> ImeCompositionState {
    match text_edit {
        TextEditCompositionProbe::Ranges {
            active_composition,
            conversion_target,
        } => {
            if matches!(active_composition, CompositionRangeStatus::Active)
                || matches!(conversion_target, CompositionRangeStatus::Active)
            {
                return ImeCompositionState::Composing;
            }
            if matches!(active_composition, CompositionRangeStatus::Failed(_))
                || matches!(conversion_target, CompositionRangeStatus::Failed(_))
            {
                return ImeCompositionState::Unknown;
            }
        }
        TextEditCompositionProbe::PatternQueryFailed(_) => {
            return ImeCompositionState::Unknown;
        }
        TextEditCompositionProbe::NotQueried | TextEditCompositionProbe::Unsupported => {}
    }

    match open_status {
        WindowsImeOpenStatus::ProbeFailed => ImeCompositionState::Unknown,
        WindowsImeOpenStatus::NotImeCapable | WindowsImeOpenStatus::Closed => {
            ImeCompositionState::Inactive
        }
        WindowsImeOpenStatus::Open => match (continuity, text_edit) {
            (
                ContinuityConfidence::VerifiedEditor,
                TextEditCompositionProbe::Ranges {
                    active_composition: CompositionRangeStatus::Empty,
                    conversion_target: CompositionRangeStatus::Empty,
                },
            ) => ImeCompositionState::Inactive,
            _ => ImeCompositionState::Unknown,
        },
    }
}
