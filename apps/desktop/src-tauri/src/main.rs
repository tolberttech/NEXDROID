#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use nexdroid_core::{Nexdroid, assistant::Assistant, paths::Paths};
use std::{collections::HashMap, sync::Arc};
use tauri::{Emitter, Manager};

pub struct App {
    pub nx: Arc<Nexdroid>,
    pub assistant: Assistant,
    pub logs: tokio::sync::Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let nx = Nexdroid::open(Paths::resolve()?)?;
            let mut rx = nx.bus.subscribe();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match rx.recv().await {
                        Ok(e) => drop(handle.emit("nexdroid", e)),
                        Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => break,
                    }
                }
            });
            app.manage(App { nx, assistant: Assistant::default(), logs: Default::default() });
            Ok(())
        })
        .invoke_handler(commands::handler())
        .build(tauri::generate_context!());
    match app {
        // Devices keep running when the window closes; the app finds them again.
        Ok(a) => a.run(|_, _| {}),
        Err(e) => {
            eprintln!("NEXDROID could not start: {e}");
            std::process::exit(1);
        }
    }
}
