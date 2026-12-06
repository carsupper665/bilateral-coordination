mod config;
pub mod sensor;

pub use config::Config;
use sensor::{DecodeStats, Decoder, SensorFrame};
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
    #[serde(skip_deserializing)]
    Sensor {
        frame: SensorFrame,
        stats: DecodeStats,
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
        let mut decoder = Decoder::new();
        let mut serial_inputs = 0;
        let mut camera_inputs = 0;
        loop {
            tokio::select! {
                Some(input) = input_rx.recv() => {
                    if process_input(
                        input, &mut decoder, &mut serial_inputs, &mut camera_inputs, &event_tx,
                    ).await.is_err() {
                        break;
                    }
                }
                command = command_rx.recv() => {
                    let Some(Command::Ping) = command else {
                        break;
                    };
                    // The two channels are independent. Count queued inputs before replying.
                    for _ in 0..input_rx.len() {
                        if let Ok(input) = input_rx.try_recv() {
                            if process_input(
                                input, &mut decoder, &mut serial_inputs, &mut camera_inputs, &event_tx,
                            ).await.is_err() {
                                return;
                            }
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

async fn process_input(
    input: Input,
    decoder: &mut Decoder,
    serial_inputs: &mut u64,
    camera_inputs: &mut u64,
    events: &mpsc::Sender<Event>,
) -> Result<(), mpsc::error::SendError<Event>> {
    match input {
        Input::Serial { bytes, .. } => {
            *serial_inputs += 1;
            for frame in decoder.push(&bytes) {
                events
                    .send(Event::Sensor {
                        frame,
                        stats: decoder.stats().clone(),
                    })
                    .await?;
            }
        }
        Input::CameraFrame { .. } => *camera_inputs += 1,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sensor::{encode, FRAME_LEN, VERSION};

    const FRAME: SensorFrame = SensorFrame {
        version: VERSION,
        seq: 10,
        t_ms: [1000, 1001, 1002, 1003],
        raw: [-8, 7, -1, 0],
        valid_mask: 5,
    };

    #[tokio::test]
    async fn serial_decodes_two_frames_across_input_boundaries() {
        let mut handle = spawn(Config::default());
        let frames = [FRAME, SensorFrame { seq: 11, ..FRAME }];
        let bytes: Vec<_> = frames.iter().flat_map(encode).collect();
        let (first, second) = bytes.split_at(FRAME_LEN / 2);
        for chunk in [first, second] {
            let input = Input::Serial {
                recv_us: 0,
                bytes: chunk.to_vec(),
            };
            handle.inputs.send(input).await.unwrap();
        }

        handle.commands.send(Command::Ping).await.unwrap();
        for expected in frames {
            assert!(matches!(
                handle.events.recv().await,
                Some(Event::Sensor { frame, .. }) if frame == expected
            ));
        }
        assert_eq!(
            handle.events.recv().await,
            Some(Event::DeviceStatus {
                serial_inputs: 2,
                camera_inputs: 0,
            })
        );
    }

    #[tokio::test]
    async fn serial_ignores_noise_and_decodes_the_next_frame() {
        let mut handle = spawn(Config::default());
        let noise = Input::Serial {
            recv_us: 0,
            bytes: vec![0x10, 0xAA, 0x20, 0x55],
        };
        handle.inputs.send(noise).await.unwrap();
        handle.commands.send(Command::Ping).await.unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::DeviceStatus {
                serial_inputs: 1,
                camera_inputs: 0,
            })
        );

        let input = Input::Serial {
            recv_us: 1,
            bytes: encode(&FRAME).to_vec(),
        };
        handle.inputs.send(input).await.unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Sensor {
                frame: FRAME,
                stats: DecodeStats {
                    frames: 1,
                    discarded_bytes: 4,
                    ..DecodeStats::default()
                },
            })
        );
    }

    #[test]
    fn sensor_event_json_matches_the_contract() {
        let event = Event::Sensor {
            frame: FRAME,
            stats: DecodeStats {
                frames: 1,
                ..DecodeStats::default()
            },
        };
        let expected = concat!(
            r#"{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[-8,7,-1,0],"valid_mask":5},"#,
            r#""stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0}}"#,
        );
        assert_eq!(serde_json::to_string(&event).unwrap(), expected);
    }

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
