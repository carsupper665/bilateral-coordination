mod config;
pub mod sensor;

pub use config::Config;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// Timestamps are microseconds elapsed from the process's monotonic clock origin.
pub enum Input {
    Serial { recv_us: u64, bytes: Vec<u8> },
    CameraFrame { capture_us: u64, jpeg: Vec<u8> },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Command {
    Ping,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    DeviceStatus {
        serial_inputs: u64,
        camera_inputs: u64,
    },
}

pub struct Handle {
    pub inputs: mpsc::Sender<Input>,
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

pub fn spawn(_config: Config) -> Handle {
    let (inputs, mut input_rx) = mpsc::channel(32);
    let (commands, mut command_rx) = mpsc::channel(32);
    let (event_tx, events) = mpsc::channel(32);

    tokio::spawn(async move {
        let mut serial_inputs = 0;
        let mut camera_inputs = 0;
        loop {
            tokio::select! {
                Some(input) = input_rx.recv() => {
                    count_input(input, &mut serial_inputs, &mut camera_inputs);
                }
                command = command_rx.recv() => {
                    let Some(Command::Ping) = command else {
                        break;
                    };
                    // The two channels are independent. Count queued inputs before replying.
                    for _ in 0..input_rx.len() {
                        if let Ok(input) = input_rx.try_recv() {
                            count_input(input, &mut serial_inputs, &mut camera_inputs);
                        }
                    }
                    let status = Event::DeviceStatus {
                        serial_inputs,
                        camera_inputs,
                    };
                    if event_tx.send(status).await.is_err() {
                        break;
                    }
                }
                _ = event_tx.closed() => break,
            }
        }
    });

    Handle {
        inputs,
        commands,
        events,
    }
}

fn count_input(input: Input, serial_inputs: &mut u64, camera_inputs: &mut u64) {
    match input {
        Input::Serial { .. } => *serial_inputs += 1,
        Input::CameraFrame { .. } => *camera_inputs += 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ping_counts_serial_and_camera_inputs() {
        let mut handle = spawn(Config::default());
        for recv_us in [1, 2] {
            handle
                .inputs
                .send(Input::Serial {
                    recv_us,
                    bytes: vec![0],
                })
                .await
                .unwrap();
        }
        handle
            .inputs
            .send(Input::CameraFrame {
                capture_us: 3,
                jpeg: vec![],
            })
            .await
            .unwrap();
        handle.commands.send(Command::Ping).await.unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::DeviceStatus {
                serial_inputs: 2,
                camera_inputs: 1,
            })
        );
    }

    #[tokio::test]
    async fn ping_reports_zero_without_input() {
        let mut handle = spawn(Config::default());
        handle.commands.send(Command::Ping).await.unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::DeviceStatus {
                serial_inputs: 0,
                camera_inputs: 0,
            })
        );
    }

    #[test]
    fn command_and_event_json_match_the_contract() {
        let command_json = r#"{"type":"Ping"}"#;
        let event_json = r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0}"#;
        let status = Event::DeviceStatus {
            serial_inputs: 0,
            camera_inputs: 0,
        };
        assert_eq!(serde_json::to_string(&Command::Ping).unwrap(), command_json);
        assert_eq!(
            serde_json::from_str::<Command>(command_json).unwrap(),
            Command::Ping
        );
        assert_eq!(serde_json::to_string(&status).unwrap(), event_json);
        assert_eq!(serde_json::from_str::<Event>(event_json).unwrap(), status);
    }
}
