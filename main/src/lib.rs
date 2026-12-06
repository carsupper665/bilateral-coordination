mod calibration;
mod config;
pub mod sensor;
mod store;

pub use calibration::{Calibration, Channel};
use calibration::{Sampling, TIMEOUT};
pub use config::Config;
use sensor::{DecodeStats, Decoder, SensorFrame};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::{self, Instant};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Timestamps are microseconds elapsed from the process's monotonic clock origin.
pub enum Input {
    Serial { recv_us: u64, bytes: Vec<u8> },
    CameraFrame { capture_us: u64, jpeg: Vec<u8> },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Command {
    Ping,
    Tare,
    Calibrate { channel: Channel, weight_kg: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    DeviceStatus {
        serial_inputs: u64,
        camera_inputs: u64,
    },
    CalibrationStatus {
        current: Option<Calibration>,
        error: Option<String>,
    },
    #[serde(skip_deserializing)]
    Sensor {
        frame: SensorFrame,
        stats: DecodeStats,
        kg: [Option<f64>; 4],
    },
}

pub struct Handle {
    pub inputs: mpsc::Sender<Input>,
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

pub async fn spawn(config: Config) -> Result<Handle, Error> {
    let mut db = store::connect(&config.database_url, config.debug).await?;
    let current = store::latest(&mut db).await?;
    let mut calibration = CalibrationState {
        db,
        current,
        active: None,
    };
    let (inputs, mut input_rx) = mpsc::channel(32);
    let (commands, mut command_rx) = mpsc::channel(32);
    let (event_tx, events) = mpsc::channel(32);

    event_tx.send(calibration.status(None)).await?;
    tokio::spawn(async move {
        let mut decoder = Decoder::new();
        let mut serial_inputs = 0;
        let mut camera_inputs = 0;
        loop {
            let deadline = calibration.active.as_ref().map(|(_, deadline)| *deadline);
            tokio::select! {
                _ = async { time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                    calibration.active = None;
                    if event_tx.send(calibration.status(Some("資料不足".into()))).await.is_err() {
                        break;
                    }
                }
                Some(input) = input_rx.recv() => {
                    if process_input(
                        input, &mut decoder, &mut serial_inputs, &mut camera_inputs, &event_tx, &mut calibration,
                    ).await.is_err() {
                        break;
                    }
                }
                command = command_rx.recv() => {
                    let load = match command {
                        Some(Command::Ping) => None,
                        Some(Command::Tare) => Some(None),
                        Some(Command::Calibrate { channel, weight_kg }) => Some(Some((channel, weight_kg))),
                        None => break,
                    };
                    if let Some(load) = load {
                        let start = if calibration.active.is_some() {
                            Err("校正進行中")
                        } else {
                            Sampling::new(load, calibration.current.as_ref())
                        };
                        match start {
                            Ok(samples) => calibration.active = Some((samples, Instant::now() + TIMEOUT)),
                            Err(error) => {
                                if event_tx.send(calibration.status(Some(error.into()))).await.is_err() {
                                    break;
                                }
                            }
                        }
                        continue;
                    }
                    // The two channels are independent. Count queued inputs before replying.
                    for _ in 0..input_rx.len() {
                        if let Ok(input) = input_rx.try_recv() {
                            if process_input(
                                input, &mut decoder, &mut serial_inputs, &mut camera_inputs, &event_tx, &mut calibration,
                            ).await.is_err() {
                                return;
                            }
                        }
                    }
                    let status = Event::DeviceStatus {
                        serial_inputs,
                        camera_inputs,
                    };
                    if event_tx.send(status).await.is_err()
                        || event_tx.send(calibration.status(None)).await.is_err() {
                        break;
                    }
                }
                _ = event_tx.closed() => break,
            }
        }
        let _ = sqlx::Connection::close(calibration.db).await;
    });

    Ok(Handle {
        inputs,
        commands,
        events,
    })
}

struct CalibrationState {
    db: sqlx::SqliteConnection,
    current: Option<Calibration>,
    active: Option<(Sampling, Instant)>,
}

impl CalibrationState {
    fn status(&self, error: Option<String>) -> Event {
        Event::CalibrationStatus {
            current: self.current.clone(),
            error,
        }
    }

    async fn sample(&mut self, frame: &SensorFrame) -> Option<Event> {
        let (sampling, deadline) = self.active.as_mut()?;
        let result = if Instant::now() >= *deadline {
            Err("資料不足".into())
        } else {
            sampling.push(frame, self.current.as_ref())
        };
        let error = match result {
            Ok(None) => return None,
            Ok(Some(mut next)) => match store::append(&mut self.db, &mut next).await {
                Ok(()) => {
                    self.current = Some(next);
                    None
                }
                Err(error) => Some(format!("無法儲存校正：{error}")),
            },
            Err(error) => Some(error),
        };
        self.active = None;
        Some(self.status(error))
    }
}

async fn process_input(
    input: Input,
    decoder: &mut Decoder,
    serial_inputs: &mut u64,
    camera_inputs: &mut u64,
    events: &mpsc::Sender<Event>,
    calibration: &mut CalibrationState,
) -> Result<(), ()> {
    match input {
        Input::Serial { bytes, .. } => {
            *serial_inputs += 1;
            for frame in decoder.push(&bytes) {
                if let Some(status) = calibration.sample(&frame).await {
                    events.send(status).await.map_err(|_| ())?;
                }
                let kg = calibration
                    .current
                    .as_ref()
                    .map_or([None; 4], |value| value.kg(&frame));
                events
                    .send(Event::Sensor {
                        frame,
                        stats: decoder.stats().clone(),
                        kg,
                    })
                    .await
                    .map_err(|_| ())?;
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

    async fn test_core(database_url: String) -> (Handle, Option<Calibration>) {
        let mut handle = spawn(Config {
            database_url,
            ..Config::default()
        })
        .await
        .unwrap();
        let event = handle.events.recv().await.unwrap();
        match event {
            Event::CalibrationStatus {
                current,
                error: None,
            } => (handle, current),
            _ => panic!("unexpected startup event: {event:?}"),
        }
    }

    #[tokio::test]
    async fn serial_decodes_two_frames_across_input_boundaries() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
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
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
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
        handle.events.recv().await.unwrap(); // Ping also emits CalibrationStatus.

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
                kg: [None; 4],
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
            kg: [None; 4],
        };
        let expected = concat!(
            r#"{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[-8,7,-1,0],"valid_mask":5},"#,
            r#""stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0}}"#,
        );
        let prefix = expected.strip_suffix('}').unwrap();
        let expected = format!(r#"{prefix},"kg":[null,null,null,null]}}"#);
        assert_eq!(serde_json::to_string(&event).unwrap(), expected);
        assert!(include_str!("../../docs/ui-api.md").contains(&expected));
    }

    #[tokio::test]
    async fn ping_counts_serial_and_camera_inputs() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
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
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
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

    async fn collect(handle: &mut Handle, command: Command, raw: [i32; 4]) -> (Calibration, Event) {
        handle.commands.send(command).await.unwrap();
        handle.commands.send(Command::Ping).await.unwrap();
        handle.events.recv().await.unwrap();
        handle.events.recv().await.unwrap();
        let bytes = (0..=10)
            .flat_map(|seq| {
                let t_ms = [u32::from(seq) * 100; 4];
                encode(&SensorFrame {
                    seq,
                    raw,
                    t_ms,
                    valid_mask: 15,
                    ..FRAME
                })
            })
            .collect();
        let input = Input::Serial { recv_us: 0, bytes };
        handle.inputs.send(input).await.unwrap();
        for _ in 0..10 {
            let event = handle.events.recv().await.unwrap();
            assert!(matches!(event, Event::Sensor { .. }));
        }
        match handle.events.recv().await.unwrap() {
            Event::CalibrationStatus {
                current: Some(value),
                error: None,
            } => (value, handle.events.recv().await.unwrap()),
            event => panic!("expected successful calibration, got {event:?}"),
        }
    }

    #[tokio::test]
    async fn calibrates_and_reloads_latest_version() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("t05-{}-{nonce}.sqlite", std::process::id()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        let (mut handle, initial) = test_core(url.clone()).await;
        assert_eq!(initial, None);
        let (tare, _) = collect(&mut handle, Command::Tare, [10, 20, 30, 40]).await;
        assert_eq!(tare.version, 1);
        let offsets = [Some(10.0), Some(20.0), Some(30.0), Some(40.0)];
        assert_eq!(tare.offset, offsets);
        let command = Command::Calibrate {
            channel: Channel::FL,
            weight_kg: 5.0,
        };
        let (cal, sensor) = collect(&mut handle, command, [120010, 20, 30, 40]).await;
        assert_eq!(cal.version, 2);
        assert_eq!(cal.offset, tare.offset);
        assert_eq!(cal.scale, [Some(5.0 / 120000.0), None, None, None]);
        assert_eq!(cal.weight_kg, [Some(5.0), None, None, None]);
        assert!(matches!(sensor, Event::Sensor { kg, .. } if kg == [Some(5.0), None, None, None]));

        time::pause();
        for _ in 0..2 {
            handle.commands.send(Command::Tare).await.unwrap();
        }
        for expected in ["校正進行中", "資料不足"] {
            let status = Event::CalibrationStatus {
                current: Some(cal.clone()),
                error: Some(expected.into()),
            };
            assert_eq!(handle.events.recv().await, Some(status));
        }
        time::resume();
        drop(handle.commands);
        while handle.events.recv().await.is_some() {}
        let (mut restarted, latest) = test_core(url).await;
        assert_eq!(latest, Some(cal));
        drop(restarted.commands);
        while restarted.events.recv().await.is_some() {}
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn calibration_json_matches_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        let command = r#"{"type":"Calibrate","channel":"FL","weight_kg":5.0}"#;
        assert!(docs.contains(command));
        let tare = r#"{"type":"Tare"}"#;
        assert_eq!(serde_json::to_string(&Command::Tare).unwrap(), tare);
        assert!(docs.contains(tare));
        let load = Command::Calibrate {
            channel: Channel::FL,
            weight_kg: 5.0,
        };
        assert_eq!(serde_json::to_string(&load).unwrap(), command);
        assert_eq!(serde_json::from_str::<Command>(command).unwrap(), load);
        for status in [
            r#"{"type":"CalibrationStatus","current":null,"error":null}"#,
            r#"{"type":"CalibrationStatus","current":null,"error":"請先歸零"}"#,
            r#"{"type":"CalibrationStatus","current":{"version":1,"created_at_ms":1700000000000,"offset":[10.0,20.0,30.0,40.0],"scale":[null,null,null,null],"weight_kg":[null,null,null,null],"step":"tare"},"error":null}"#,
        ] {
            let event: Event = serde_json::from_str(status).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), status);
            assert!(docs.contains(status));
        }
    }
}
