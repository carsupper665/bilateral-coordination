mod camera;
mod settings;
mod serial_input;
mod tcp_input;

use main::{Command, Config, Handle};
use std::time::Instant;
use tauri::{Emitter, Manager, State};
use tokio::sync::mpsc;

#[tauri::command]
async fn send_command(
    cmd: Command,
    commands: State<'_, mpsc::Sender<Command>>,
    serial: State<'_, serial_input::SerialHandle>,
) -> Result<(), String> {
    if matches!(cmd, Command::Ping) {
        serial.emit_status();
    }
    commands
        .send(cmd)
        .await
        .map_err(|_| "Core command channel closed".to_owned())
}

#[tauri::command]
fn serial_list() -> Result<Vec<String>, String> {
    serial_input::list_ports()
}

#[tauri::command]
fn serial_set(mode: serial_input::ModeSpec, serial: State<'_, serial_input::SerialHandle>) -> Result<(), String> {
    serial.set_mode(mode)
}

fn main() {
    let started_at = Instant::now();
    tauri::Builder::default()
        .setup(move |app| {
            let settings = settings::load(app.path().app_config_dir()?)?;
            settings.apply()?;
            app.manage(settings);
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
            let serial = serial_input::start(inputs.clone(), app.handle().clone(), started_at);
            app.manage(serial);
            camera::start(debug, inputs.clone(), app.handle().clone(), started_at);

            let tcp_address = std::env::var("TCP_ADDRESS").unwrap_or_else(|_| tcp_input::ADDRESS.into());
            tauri::async_runtime::spawn(async move {
                if let Err(error) = tcp_input::start(&tcp_address, inputs, started_at).await {
                    eprintln!(
                        "Failed to bind TCP input at {}: {error}",
                        tcp_address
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
        .invoke_handler(tauri::generate_handler![send_command, serial_list, serial_set, settings::settings_get, settings::settings_save])
        .run(tauri::generate_context!())
        .expect("failed to run Tauri app");
}
