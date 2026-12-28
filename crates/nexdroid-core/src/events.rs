use serde::Serialize;
use tokio::sync::broadcast;

/// Everything the UI reacts to. Events describe things that happened; they are
/// never emitted optimistically.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    DeviceState { id: String, state: crate::engine::DeviceState },
    DeviceNote { id: String, level: &'static str, message: String },
    DevicesChanged,
    Install { component: String, stage: &'static str, done: u64, total: u64 },
    InstallDone { component: String, error: Option<String> },
    Log { id: String, stream: String, lines: Vec<String> },
    LogClosed { id: String, stream: String },
    RunStep { run: String, device: String, step: crate::automation::StepResult },
    RunFinished { run: String, device: String, passed: bool },
}

#[derive(Clone)]
pub struct Bus(broadcast::Sender<Event>);

impl Default for Bus {
    fn default() -> Self {
        Bus(broadcast::channel(2048).0)
    }
}
impl Bus {
    pub fn emit(&self, e: Event) {
        let _ = self.0.send(e); // no listeners is fine
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }
}
