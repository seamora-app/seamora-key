#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use seamora_voice_api::{
    VoiceController, VoiceEvent, VoiceEventSink, VoicePermissionStatus, VoiceStatus,
};

struct InnerState {
    status: VoiceStatus,
    permission: VoicePermissionStatus,
    sink: Option<VoiceEventSink>,
}

/// Architectural entry point for the Pro edition's voice typing subsystem.
///
/// All future audio capture, voice activity detection, and speech recognition dependencies
/// will live strictly inside `crates/seamora-voice`, isolated from `seamora-core` and Lite.
pub struct ProVoiceController {
    config_path: PathBuf,
    data_dir: PathBuf,
    inner: RwLock<InnerState>,
}

impl ProVoiceController {
    pub fn new(config_path: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            config_path,
            data_dir,
            inner: RwLock::new(InnerState {
                status: VoiceStatus::Idle,
                permission: VoicePermissionStatus::NotRequired,
                sink: None,
            }),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn emit(&self, event: VoiceEvent) {
        let sink = self.inner.read().unwrap().sink.clone();
        if let Some(cb) = sink {
            cb(event);
        }
    }
}

impl VoiceController for ProVoiceController {
    fn is_available(&self) -> bool {
        true
    }

    fn status(&self) -> VoiceStatus {
        self.inner.read().unwrap().status
    }

    fn permission_status(&self) -> VoicePermissionStatus {
        self.inner.read().unwrap().permission
    }

    fn start(&self, sink: VoiceEventSink) -> Result<(), String> {
        {
            let mut g = self.inner.write().unwrap();
            g.sink = Some(sink);
            g.status = VoiceStatus::Idle;
        }
        self.emit(VoiceEvent::StatusChanged(VoiceStatus::Idle));
        Ok(())
    }

    fn stop(&self) {
        {
            let mut g = self.inner.write().unwrap();
            if g.status != VoiceStatus::Idle {
                g.status = VoiceStatus::Idle;
            }
        }
        self.emit(VoiceEvent::StatusChanged(VoiceStatus::Idle));
    }

    fn toggle_listening(&self) -> Result<(), String> {
        Err("Voice typing engine is not yet configured in this architectural stub.".to_string())
    }

    fn cancel(&self) {
        self.stop();
    }

    fn reload_config(&self) -> Result<(), String> {
        Ok(())
    }

    fn shutdown(&self) {
        let mut g = self.inner.write().unwrap();
        g.status = VoiceStatus::Unavailable;
        g.sink = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn pro_voice_controller_lifecycle_and_events() {
        let ctrl = ProVoiceController::new(PathBuf::from("voice.ini"), PathBuf::from("voice"));
        assert!(ctrl.is_available());
        assert_eq!(ctrl.config_path(), Path::new("voice.ini"));
        assert_eq!(ctrl.data_dir(), Path::new("voice"));
        assert_eq!(ctrl.status(), VoiceStatus::Idle);

        let events = Arc::new(Mutex::new(Vec::new()));
        let ev_bg = Arc::clone(&events);
        ctrl.start(Arc::new(move |ev| {
            ev_bg.lock().unwrap().push(ev);
        }))
        .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            vec![VoiceEvent::StatusChanged(VoiceStatus::Idle)]
        );
        assert!(ctrl.reload_config().is_ok());
        assert!(ctrl.toggle_listening().is_err());

        ctrl.shutdown();
        assert_eq!(ctrl.status(), VoiceStatus::Unavailable);
    }
}
