mod camera;
mod settings;
mod serial_input;
mod tcp_input;

use main::{Command, Config, Handle};
use std::{sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant}};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);
#[derive(Default)]
struct Shutdown { closing: AtomicBool, finished: AtomicBool, camera: Mutex<Option<std::thread::JoinHandle<()>>>, tcp: Mutex<Option<tokio::task::JoinHandle<()>>> }
use tauri::{Emitter, Manager, State};
use tokio::sync::mpsc;

#[tauri::command]
async fn send_command(
    cmd: Command,
    commands: State<'_, mpsc::Sender<Command>>,
    serial: State<'_, serial_input::SerialHandle>,
    shutdown: State<'_, Arc<Shutdown>>,
) -> Result<(), String> {
    if matches!(cmd, Command::Shutdown) {
        if shutdown.closing.swap(true, Ordering::AcqRel) { return Ok(()); }
        std::thread::spawn(|| {
            std::thread::sleep(SHUTDOWN_TIMEOUT);
            eprintln!("關閉逾時，強制結束程序");
            std::process::exit(1);
        });
    }
    if matches!(cmd, Command::Ping) {
        serial.emit_status();
    }
    commands
        .send(cmd)
        .await
        .map_err(|_| "核心指令通道已關閉".to_owned())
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
    let shutdown = Arc::new(Shutdown::default());
    let run_shutdown = shutdown.clone();
    tauri::Builder::default()
        .setup(move |app| {
            let settings = settings::load(app.path().app_config_dir()?)?;
            settings.apply()?;
            app.manage(settings);
            app.manage(shutdown.clone());
            let mut config = Config::from_env();
            if config.database_url.is_empty() {
                let directory = app.path().app_data_dir()?;
                std::fs::create_dir_all(&directory).map_err(|e| format!("無法建立資料目錄：{e}"))?;
                config.database_url = format!("sqlite://{}?mode=rwc", directory.join("app.sqlite").to_string_lossy().replace('%', "%25").replace('\\', "/"));
            }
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
            *shutdown.camera.lock().unwrap() = Some(camera::start(debug, inputs.clone(), app.handle().clone(), started_at));

            let tcp_address = std::env::var("TCP_ADDRESS").unwrap_or_else(|_| tcp_input::ADDRESS.into());
            *shutdown.tcp.lock().unwrap() = match tauri::async_runtime::block_on(tcp_input::start_managed(&tcp_address, inputs, started_at)) {
                Ok(worker) => Some(worker),
                Err(error) => { eprintln!("TCP 監聽啟動失敗：{error}"); None }
            };

            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    if matches!(event, main::Event::ShutdownReady) {
                        let app = app.clone();
                        let shutdown = shutdown.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            camera::stop();
                            if let Some(worker) = shutdown.camera.lock().unwrap().take() { let _ = worker.join(); }
                            app.state::<serial_input::SerialHandle>().stop();
                            if let Some(worker) = shutdown.tcp.lock().unwrap().take() {
                                worker.abort();
                                let _ = tauri::async_runtime::block_on(worker);
                            }
                            let _ = app.state::<mpsc::Sender<Command>>().blocking_send(Command::StopCore);
                        });
                    }
                    if let Err(error) = app.emit("core-event", event) {
                        eprintln!("Failed to emit core-event: {error}");
                    }
                }
                if shutdown.closing.load(Ordering::Acquire) {
                    shutdown.finished.store(true, Ordering::Release);
                    app.exit(0);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![send_command, serial_list, serial_set, settings::settings_get, settings::settings_save])
        .build(tauri::generate_context!())
        .expect("failed to build Tauri app")
        .run(move |app, event| {
            match event {
                tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::CloseRequested { api, .. }, .. } => {
                    api.prevent_close();
                }
                tauri::RunEvent::ExitRequested { api, .. } => {
                    if run_shutdown.finished.load(Ordering::Acquire) { return; }
                    api.prevent_exit();
                }
                _ => return,
            }
            if !run_shutdown.closing.load(Ordering::Acquire) {
                let commands = app.state::<mpsc::Sender<Command>>().inner().clone();
                tauri::async_runtime::spawn(async move { let _ = commands.send(Command::RequestShutdown).await; });
            }
        });
}
