//! Generic extension point allowing a downstream binary to embed `seamora-app` as a library
//! while adding a custom control-panel tab, tray submenu, and lifecycle hooks.

use std::any::Any;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use futures_channel::mpsc::UnboundedSender;
use iced::{Element, Subscription, Task};
use seamora_core::settings::{Options, SettingsStore};
use seamora_platform::voice::VoicePortSlot;

use crate::app::PlatformBridgeEvent;

pub const EXTENSION_MENU_ID_PREFIX: &str = "ext:";

/// Opaque message owned by the extension.
///
/// `Debug` prints only the type name `"ExtensionMessage"` so payloads are never leaked to logs.
#[derive(Clone)]
pub struct ExtensionMessage(Arc<dyn Any + Send + Sync>);

impl ExtensionMessage {
    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
        Self(Arc::new(value))
    }

    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
}

impl fmt::Debug for ExtensionMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExtensionMessage")
    }
}

/// Cloneable, thread-safe sender delivering messages to [`AppExtension::update`] on the UI thread
/// through the existing bridge channel.
#[derive(Clone)]
pub struct ExtensionSender {
    tx: Option<UnboundedSender<PlatformBridgeEvent>>,
}

impl ExtensionSender {
    pub(crate) fn new(tx: Option<UnboundedSender<PlatformBridgeEvent>>) -> Self {
        Self { tx }
    }

    pub fn send(&self, message: ExtensionMessage) {
        if let Some(tx) = &self.tx {
            let _ = tx.unbounded_send(PlatformBridgeEvent::Extension(message));
        }
    }
}

impl fmt::Debug for ExtensionSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExtensionSender")
    }
}

pub struct ExtensionContext {
    pub store: Arc<SettingsStore>,
    pub hook_slot: Arc<VoicePortSlot>,
    pub sender: ExtensionSender,
    pub config_dir: PathBuf,
    pub hook_ok: bool,
    pub accessibility_granted: bool,
}

impl fmt::Debug for ExtensionContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtensionContext")
            .field("hook_ok", &self.hook_ok)
            .field("accessibility_granted", &self.accessibility_granted)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostEvent {
    /// Tray icon and main UI loop exist.
    Ready,
    HookHealth {
        ok: bool,
        accessibility_granted: bool,
    },
    OptionsChanged,
    PanelOpened,
    MainThreadTick,
    Exiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostRequest {
    OpenPanel,
    OpenAccessibilitySettings,
    OpenUrl(&'static str),
}

pub struct ExtensionUpdate {
    pub task: Task<ExtensionMessage>,
    pub requests: Vec<HostRequest>,
}

impl Default for ExtensionUpdate {
    fn default() -> Self {
        Self {
            task: Task::none(),
            requests: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Label(String),
    Action { id: &'static str, label: String },
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionMenu {
    pub title: String,
    pub entries: Vec<MenuEntry>,
}

/// Namespace an extension menu action id so it cannot collide with host tray menu ids.
pub fn extension_menu_id(id: &str) -> String {
    format!("{EXTENSION_MENU_ID_PREFIX}{id}")
}

/// Extract the original extension menu action id from a native menu event id.
pub fn parse_extension_menu_id(raw: &str) -> Option<&str> {
    raw.strip_prefix(EXTENSION_MENU_ID_PREFIX)
        .filter(|id| !id.is_empty())
}

/// Returns `true` when the native extension submenu needs to be created, rebuilt, or removed.
pub fn extension_menu_changed(
    previous: Option<&ExtensionMenu>,
    next: Option<&ExtensionMenu>,
) -> bool {
    previous != next
}

pub trait AppExtension {
    fn edition(&self) -> &'static str;
    fn tab_label(&self, english: bool) -> String;
    fn tab_view(&self, options: &Options) -> Element<'_, ExtensionMessage>;
    fn menu(&self, options: &Options) -> Option<ExtensionMenu>;
    fn on_menu(&mut self, id: &str) -> ExtensionUpdate;
    fn update(&mut self, message: ExtensionMessage) -> ExtensionUpdate;
    fn on_host_event(&mut self, event: HostEvent) -> ExtensionUpdate;
    fn subscription(&self) -> Subscription<ExtensionMessage> {
        Subscription::none()
    }
    fn privacy_note(&self, english: bool) -> Option<String> {
        let _ = english;
        None
    }
}

pub type ExtensionFactory = Box<dyn FnOnce(ExtensionContext) -> Box<dyn AppExtension> + Send>;
