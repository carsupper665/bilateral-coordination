use main::{Command, Config, Handle};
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
    tauri::Builder::default()
        .setup(|app| {
            let Handle {
                inputs,
                commands,
                mut events,
            } = tauri::async_runtime::block_on(async { main::spawn(Config::from_env()) });
            app.manage(inputs);
            app.manage(commands);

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
