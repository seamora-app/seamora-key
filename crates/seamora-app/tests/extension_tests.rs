use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use iced::Element;
use seamora_app::app::{
    MainTab, TrayMenuLayout, extension_call_ref, extension_edition, extension_exiting_once,
    extension_host_event, extension_menu, extension_on_menu, extension_reap_faulted,
    extension_update, resolved_privacy_note, tray_menu_layout, visible_tabs,
};
use seamora_app::extension::{
    AppExtension, ExtensionContext, ExtensionMenu, ExtensionMessage, ExtensionSender,
    ExtensionUpdate, HostEvent, MenuEntry, extension_menu_changed, extension_menu_id,
    parse_extension_menu_id,
};
use seamora_core::settings::{Options, SettingsStore};
use seamora_host_policy::hotkey::{HookCallbackDecision, RawKeyEvent};
use seamora_platform::voice::{VoiceHookPort, VoicePortSlot};

struct DummyHookPort;

impl VoiceHookPort for DummyHookPort {
    fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
        HookCallbackDecision::PassThrough
    }

    fn on_pointer(&self) {}

    fn on_hook_health(&self, _healthy: bool) {}
}

struct MockExtension {
    edition: &'static str,
    privacy_note: Option<String>,
    panic_on_update: bool,
    panic_on_view: bool,
    panic_on_exiting: bool,
    view_calls: Arc<AtomicUsize>,
    exiting_calls: Arc<AtomicUsize>,
    events: Arc<Mutex<Vec<HostEvent>>>,
    dropped: Arc<AtomicBool>,
}

impl MockExtension {
    fn new() -> (Self, Arc<AtomicBool>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let dropped = Arc::new(AtomicBool::new(false));
        let view_calls = Arc::new(AtomicUsize::new(0));
        let exiting_calls = Arc::new(AtomicUsize::new(0));
        let ext = Self {
            edition: "Pro",
            privacy_note: None,
            panic_on_update: false,
            panic_on_view: false,
            panic_on_exiting: false,
            view_calls: Arc::clone(&view_calls),
            exiting_calls: Arc::clone(&exiting_calls),
            events: Arc::new(Mutex::new(Vec::new())),
            dropped: Arc::clone(&dropped),
        };
        (ext, dropped, view_calls, exiting_calls)
    }
}

impl Drop for MockExtension {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

impl AppExtension for MockExtension {
    fn edition(&self) -> &'static str {
        self.edition
    }

    fn tab_label(&self, english: bool) -> String {
        if english {
            "Extra".to_string()
        } else {
            "Mở rộng".to_string()
        }
    }

    fn tab_view(&self, _options: &Options) -> Element<'_, ExtensionMessage> {
        self.view_calls.fetch_add(1, Ordering::SeqCst);
        if self.panic_on_view {
            panic!("sensitive-view-payload");
        }
        iced::widget::text("ok").into()
    }

    fn menu(&self, _options: &Options) -> Option<ExtensionMenu> {
        Some(ExtensionMenu {
            title: "Extra".to_string(),
            entries: vec![
                MenuEntry::Label("Ready".to_string()),
                MenuEntry::Separator,
                MenuEntry::Action {
                    id: "open",
                    label: "Open".to_string(),
                },
            ],
        })
    }

    fn on_menu(&mut self, _id: &str) -> ExtensionUpdate {
        ExtensionUpdate::default()
    }

    fn update(&mut self, _message: ExtensionMessage) -> ExtensionUpdate {
        if self.panic_on_update {
            panic!("sensitive-update-payload");
        }
        ExtensionUpdate::default()
    }

    fn on_host_event(&mut self, event: HostEvent) -> ExtensionUpdate {
        self.events.lock().unwrap().push(event);
        if event == HostEvent::Exiting {
            self.exiting_calls.fetch_add(1, Ordering::SeqCst);
            if self.panic_on_exiting {
                panic!("sensitive-exit-payload");
            }
        }
        ExtensionUpdate::default()
    }

    fn privacy_note(&self, _english: bool) -> Option<String> {
        self.privacy_note.clone()
    }
}

#[test]
fn extension_message_downcast_and_opaque_debug() {
    fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
    assert_send_sync_clone::<ExtensionMessage>();
    assert_send_sync_clone::<ExtensionSender>();

    let num = ExtensionMessage::new(42u32);
    assert_eq!(num.downcast_ref::<u32>(), Some(&42));
    assert_eq!(num.downcast_ref::<String>(), None);

    let secret = ExtensionMessage::new("top-secret-payload".to_string());
    let cloned = secret.clone();
    assert_eq!(
        cloned.downcast_ref::<String>().map(String::as_str),
        Some("top-secret-payload")
    );
    assert_eq!(format!("{secret:?}"), "ExtensionMessage");
    assert_eq!(format!("{num:?}"), "ExtensionMessage");
}

#[test]
fn no_extension_has_general_and_advanced_tabs_only_and_no_menu() {
    assert_eq!(
        visible_tabs(false),
        vec![MainTab::General, MainTab::Advanced, MainTab::About]
    );
    assert_eq!(
        visible_tabs(true),
        vec![
            MainTab::General,
            MainTab::Extension,
            MainTab::Advanced,
            MainTab::About,
        ]
    );

    let ext: Option<Box<dyn AppExtension>> = None;
    let faulted = AtomicBool::new(false);
    let slot = VoicePortSlot::new();
    let opts = Options::defaults();
    assert_eq!(extension_menu(&ext, &faulted, &slot, &opts), None);

    // macOS menu-position arithmetic (with Secure Input item at index 4)
    assert_eq!(
        tray_menu_layout(true, false),
        TrayMenuLayout {
            toggle_pos: 0,
            show_pos: 1,
            convert_pos: 2,
            quick_convert_pos: 3,
            secure_input_help_pos: Some(4),
            first_separator_pos: 5,
            extension_submenu_pos: None,
            extension_separator_pos: None,
            exit_pos: 6,
            total_items: 7,
        }
    );
    assert_eq!(
        tray_menu_layout(true, true),
        TrayMenuLayout {
            toggle_pos: 0,
            show_pos: 1,
            convert_pos: 2,
            quick_convert_pos: 3,
            secure_input_help_pos: Some(4),
            first_separator_pos: 5,
            extension_submenu_pos: Some(6),
            extension_separator_pos: Some(7),
            exit_pos: 8,
            total_items: 9,
        }
    );

    // Windows menu-position arithmetic (no Secure Input item)
    assert_eq!(
        tray_menu_layout(false, false),
        TrayMenuLayout {
            toggle_pos: 0,
            show_pos: 1,
            convert_pos: 2,
            quick_convert_pos: 3,
            secure_input_help_pos: None,
            first_separator_pos: 4,
            extension_submenu_pos: None,
            extension_separator_pos: None,
            exit_pos: 5,
            total_items: 6,
        }
    );
    assert_eq!(
        tray_menu_layout(false, true),
        TrayMenuLayout {
            toggle_pos: 0,
            show_pos: 1,
            convert_pos: 2,
            quick_convert_pos: 3,
            secure_input_help_pos: None,
            first_separator_pos: 4,
            extension_submenu_pos: Some(5),
            extension_separator_pos: Some(6),
            exit_pos: 7,
            total_items: 8,
        }
    );
}

#[test]
fn menu_id_namespace_round_trip_and_diffing() {
    let namespaced = extension_menu_id("open_settings");
    assert_eq!(namespaced, "ext:open_settings");
    assert_eq!(parse_extension_menu_id(&namespaced), Some("open_settings"));
    assert_eq!(parse_extension_menu_id("ext:nested:id"), Some("nested:id"));
    assert_eq!(parse_extension_menu_id("ext:"), None);
    assert_eq!(parse_extension_menu_id("toggle"), None);
    assert_eq!(parse_extension_menu_id(""), None);

    let m1 = ExtensionMenu {
        title: "Tools".to_string(),
        entries: vec![
            MenuEntry::Label("Idle".to_string()),
            MenuEntry::Separator,
            MenuEntry::Action {
                id: "run",
                label: "Run".to_string(),
            },
        ],
    };
    let m1_same = m1.clone();
    let m2_title = ExtensionMenu {
        title: "Tools (Active)".to_string(),
        ..m1.clone()
    };
    let m2_entry = ExtensionMenu {
        title: m1.title.clone(),
        entries: vec![MenuEntry::Label("Busy".to_string())],
    };

    assert!(!extension_menu_changed(None, None));
    assert!(extension_menu_changed(None, Some(&m1)));
    assert!(!extension_menu_changed(Some(&m1), Some(&m1_same)));
    assert!(extension_menu_changed(Some(&m1), Some(&m2_title)));
    assert!(extension_menu_changed(Some(&m1), Some(&m2_entry)));
    assert!(extension_menu_changed(Some(&m1), None));
}

#[test]
fn panic_in_update_drops_extension_and_clears_slot() {
    let (mut mock, dropped, _, _) = MockExtension::new();
    mock.panic_on_update = true;
    let mut ext: Option<Box<dyn AppExtension>> = Some(Box::new(mock));
    let faulted = AtomicBool::new(false);
    let slot = VoicePortSlot::new();
    slot.set(Arc::new(DummyHookPort));
    assert!(slot.is_set());

    let res = extension_update(&mut ext, &faulted, &slot, ExtensionMessage::new(1u8));
    assert!(res.is_none());
    assert!(ext.is_none());
    assert!(dropped.load(Ordering::SeqCst));
    assert!(!slot.is_set());

    // Subsequent calls remain safe no-ops.
    assert!(extension_on_menu(&mut ext, &faulted, &slot, "open").is_none());
    assert!(extension_host_event(&mut ext, &faulted, &slot, HostEvent::PanelOpened).is_none());
}

#[test]
fn panic_in_view_clears_slot_immediately_and_drops_on_next_update() {
    let (mut mock, dropped, view_calls, _) = MockExtension::new();
    mock.panic_on_view = true;
    let mut ext: Option<Box<dyn AppExtension>> = Some(Box::new(mock));
    let faulted = AtomicBool::new(false);
    let slot = VoicePortSlot::new();
    slot.set(Arc::new(DummyHookPort));
    let opts = Options::defaults();

    assert!(extension_call_ref(&ext, &faulted, &slot, |e| e.tab_view(&opts)).is_none());
    assert!(!slot.is_set());
    assert!(faulted.load(Ordering::Acquire));
    assert_eq!(view_calls.load(Ordering::SeqCst), 1);

    // Further &self calls skip the faulted extension completely.
    assert!(extension_call_ref(&ext, &faulted, &slot, |e| e.tab_view(&opts)).is_none());
    assert_eq!(view_calls.load(Ordering::SeqCst), 1);

    // Next update drops the faulted extension.
    assert!(extension_reap_faulted(&mut ext, &faulted, &slot));
    assert!(ext.is_none());
    assert!(dropped.load(Ordering::SeqCst));
    assert!(!faulted.load(Ordering::Acquire));
    assert!(!slot.is_set());
}

#[test]
fn edition_label_and_privacy_note_reflect_extension() {
    let faulted = AtomicBool::new(false);
    let slot = VoicePortSlot::new();

    let none_ext: Option<Box<dyn AppExtension>> = None;
    assert_eq!(extension_edition(&none_ext, &faulted, &slot), "Lite");
    let default_vi = resolved_privacy_note(&none_ext, &faulted, &slot, false);
    let default_en = resolved_privacy_note(&none_ext, &faulted, &slot, true);
    assert!(default_vi.contains("offline"));
    assert!(default_en.contains("offline"));

    let (mut mock, _, _, _) = MockExtension::new();
    mock.edition = "Pro";
    mock.privacy_note = Some("Custom extension privacy note.".to_string());
    let some_ext: Option<Box<dyn AppExtension>> = Some(Box::new(mock));
    assert_eq!(extension_edition(&some_ext, &faulted, &slot), "Pro");
    assert_eq!(
        resolved_privacy_note(&some_ext, &faulted, &slot, true),
        "Custom extension privacy note."
    );

    // Context type signature check (ensures public fields match contract).
    let _check_ctx = |ctx: ExtensionContext| {
        let _: Arc<SettingsStore> = ctx.store;
        let _: Arc<VoicePortSlot> = ctx.hook_slot;
        let _: ExtensionSender = ctx.sender;
        let _: PathBuf = ctx.config_dir;
        let _: bool = ctx.hook_ok;
        let _: bool = ctx.accessibility_granted;
    };
}

#[test]
fn exit_path_calls_exiting_synchronously_exactly_once() {
    let (mock, dropped, _, exiting_calls) = MockExtension::new();
    let events = Arc::clone(&mock.events);
    let mut ext: Option<Box<dyn AppExtension>> = Some(Box::new(mock));
    let faulted = AtomicBool::new(false);
    let mut exiting_sent = false;
    let slot = VoicePortSlot::new();
    slot.set(Arc::new(DummyHookPort));

    extension_exiting_once(&mut ext, &faulted, &mut exiting_sent, &slot);
    assert!(exiting_sent);
    assert_eq!(exiting_calls.load(Ordering::SeqCst), 1);
    assert_eq!(*events.lock().unwrap(), vec![HostEvent::Exiting]);
    assert!(ext.is_none());
    assert!(dropped.load(Ordering::SeqCst));
    assert!(!slot.is_set());

    // Repeated calls (e.g., ExitApp + Drop, or RestartAsAdmin + Drop) must not re-fire Exiting.
    extension_exiting_once(&mut ext, &faulted, &mut exiting_sent, &slot);
    extension_exiting_once(&mut ext, &faulted, &mut exiting_sent, &slot);
    assert_eq!(exiting_calls.load(Ordering::SeqCst), 1);

    // Even if Exiting panics, it does not unwind, runs once, drops extension, and clears slot.
    let (mut panic_mock, p_dropped, _, p_exiting_calls) = MockExtension::new();
    panic_mock.panic_on_exiting = true;
    let mut p_ext: Option<Box<dyn AppExtension>> = Some(Box::new(panic_mock));
    let p_faulted = AtomicBool::new(false);
    let mut p_sent = false;
    slot.set(Arc::new(DummyHookPort));
    extension_exiting_once(&mut p_ext, &p_faulted, &mut p_sent, &slot);
    assert_eq!(p_exiting_calls.load(Ordering::SeqCst), 1);
    assert!(p_ext.is_none());
    assert!(p_dropped.load(Ordering::SeqCst));
    assert!(!slot.is_set());
}

#[test]
fn no_forbidden_string_literals_in_seamora_app_src() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    assert!(
        files.len() >= 5,
        "expected to scan seamora-app source files"
    );

    let mut total_literals = 0usize;
    let mut violations = Vec::new();

    for path in &files {
        let source = fs::read_to_string(path).expect("readable source file");
        for lit in extract_rust_string_literals(&source) {
            total_literals += 1;
            let lower = lit.to_lowercase();
            // `com.microsoft.*` macOS bundle IDs in excluded_apps.rs are app identifiers, not
            // microphone references; still flag any other occurrence of "micro".
            let micro_check = lower.replace("microsoft", "");
            for forbidden in ["seamora key", "giọng nói", "voice typing"] {
                if lower.contains(forbidden) {
                    violations.push(format!(
                        "{}: forbidden literal {:?} matched {:?}",
                        path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                        lit,
                        forbidden
                    ));
                }
            }
            if micro_check.contains("micro") {
                violations.push(format!(
                    "{}: forbidden literal {:?} matched \"micro\"",
                    path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                    lit
                ));
            }
        }
    }

    assert!(
        total_literals >= 50,
        "expected to inspect string literals across seamora-app/src, found {total_literals}"
    );
    assert!(
        violations.is_empty(),
        "found forbidden string literals:\n{}",
        violations.join("\n")
    );
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Extract Rust string literal contents from source text (normal, byte, C, and raw strings),
/// skipping comments and character literals.
fn extract_rust_string_literals(src: &str) -> Vec<String> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();

    while i < len {
        // Line comment
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < len && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string: r"...", r#"..."#, br#"..."#, cr#"..."#
        let raw_r_pos = if bytes[i] == b'r' {
            Some(i)
        } else if (bytes[i] == b'b' || bytes[i] == b'c') && i + 1 < len && bytes[i + 1] == b'r' {
            Some(i + 1)
        } else {
            None
        };
        if let Some(r_pos) = raw_r_pos {
            let prev_is_ident =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if !prev_is_ident {
                let mut j = r_pos + 1;
                let mut hashes = 0usize;
                while j < len && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < len && bytes[j] == b'"' {
                    let start = j + 1;
                    j = start;
                    while j < len {
                        if bytes[j] == b'"'
                            && j + 1 + hashes <= len
                            && bytes[j + 1..j + 1 + hashes].iter().all(|&b| b == b'#')
                        {
                            out.push(src[start..j].to_string());
                            j = j + 1 + hashes;
                            break;
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
            }
        }
        // Character literal (avoid treating '"' as start of a string!)
        if bytes[i] == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                let mut j = i + 2;
                if j < len {
                    j += 1;
                }
                while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < len && bytes[j] == b'\'' {
                    i = j + 1;
                    continue;
                }
            } else if i + 2 < len && bytes[i + 1] != b'\'' && bytes[i + 2] == b'\'' {
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        // Normal string literal "..."
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < len {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == b'"' {
                    out.push(src[start..j].to_string());
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }

    out
}
