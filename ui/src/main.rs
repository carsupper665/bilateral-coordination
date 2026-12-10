mod camera;
mod tcp_input;

use main::{Command, Config, Handle};
use std::time::Instant;
use tauri::{Emitter, Manager, State};
use tokio::sync::mpsc;

#[tauri::command]
async fn send_command(
    cmd: Command,
    commands: State<'_, mpsc::Sender<Command>>,
) -> Result<(), String> {
    commands
        .send(cmd)
        .await
        .map_err(|_| "Core command channel closed".to_owned())
}

fn main() {
    let started_at = Instant::now();
    tauri::Builder::default()
        .setup(move |app| {
            let config = Config::from_env();
            let debug = config.debug;
            let Handle {
                inputs,
                commands,
                mut events,
            } = tauri::async_runtime::block_on(main::spawn(config)).map_err(|error| {
                eprintln!("Failed to start core: {error}");
                error as Box<dyn std::error::Error>
            })?;
            app.manage(inputs.clone());
            app.manage(commands);
            camera::start(debug, inputs.clone(), app.handle().clone(), started_at);

            tauri::async_runtime::spawn(async move {
                if !debug {
                    return;
                }
                if let Err(error) = tcp_input::start(tcp_input::ADDRESS, inputs, started_at).await {
                    eprintln!(
                        "Failed to bind TCP input at {}: {error}",
                        tcp_input::ADDRESS
                    );
                }
            });

            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    if let Err(error) = app.emit("core-event", event) {
                        eprintln!("Failed to emit core-event: {error}");
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![send_command])
        .run(tauri::generate_context!())
        .expect("failed to run Tauri app");
}
