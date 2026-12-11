use crate::tcp_input;
use main::{sensor::Decoder, Input, Source};
use serde::{Deserialize, Serialize};
use serialport::SerialPort;
use std::{io, sync::mpsc::{self, Receiver, RecvTimeoutError, Sender}, time::{Duration, Instant}};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc::Sender as AsyncSender;

const BAUD_RATE: u32 = 115_200;
const READ_TIMEOUT: Duration = Duration::from_millis(100);
const PROBE_WINDOW: Duration = Duration::from_millis(1500);
const PROBE_MIN_FRAMES: usize = 3;
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// 偵測成功的埠，加上偵測期間已讀到的位元組。
type Probed = Option<(Box<dyn SerialPort>, Vec<u8>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode { Off, Auto, Port(String) }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeKind { Off, Auto, Port }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialState { Off, Searching, Connected, Retrying }

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ModeSpec { pub kind: ModeKind, #[serde(default)] pub name: Option<String> }

impl ModeSpec {
    pub fn into_mode(self) -> Result<Mode, String> {
        match self.kind {
            ModeKind::Off => Ok(Mode::Off),
            ModeKind::Auto => Ok(Mode::Auto),
            ModeKind::Port => self.name.as_deref().map(str::trim).filter(|s| !s.is_empty())
                .map(|s| Mode::Port(s.to_owned()))
                .ok_or_else(|| "請指定序列埠名稱".to_owned()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct SerialStatus {
    pub mode: ModeKind, pub port: Option<String>, pub state: SerialState, pub error: Option<String>,
}

pub fn default_mode(serial_port: Option<&str>, debug: Option<&str>) -> Mode {
    if let Some(port) = serial_port.map(str::trim).filter(|s| !s.is_empty()) {
        return Mode::Port(port.to_owned());
    }
    if debug.map(str::trim).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
        return Mode::Off;
    }
    Mode::Auto
}

pub fn list_ports() -> Result<Vec<String>, String> {
    let mut ports: Vec<String> = serialport::available_ports()
        .map_err(|e| format!("無法列出序列埠：{e}"))?
        .into_iter().map(|p| p.port_name).collect();
    ports.sort();
    ports.dedup();
    Ok(ports)
}

#[derive(Default)]
struct BoardProbe { decoder: Decoder, frames: usize, collected: Vec<u8> }

impl BoardProbe {
    fn feed(&mut self, bytes: &[u8]) -> bool {
        self.collected.extend_from_slice(bytes);
        self.frames += self.decoder.push(bytes).len();
        self.frames >= PROBE_MIN_FRAMES
    }
}

fn open_port(name: &str) -> Result<Box<dyn SerialPort>, String> {
    serialport::new(name, BAUD_RATE).timeout(READ_TIMEOUT).open().map_err(|e| {
        let reason = match e.kind() {
            serialport::ErrorKind::NoDevice | serialport::ErrorKind::Io(io::ErrorKind::NotFound) => "找不到此序列埠",
            serialport::ErrorKind::Io(io::ErrorKind::PermissionDenied) => "存取被拒，可能正被其他程式使用",
            _ => &e.description,
        };
        format!("{name} 開不了（{reason}）")
    })
}

#[derive(Clone)]
pub struct SerialHandle { tx: Sender<Option<Mode>>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>, worker: std::sync::Arc<std::sync::Mutex<Option<std::thread::JoinHandle<()>>>> }

impl SerialHandle {
    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = self.tx.send(None);
        if let Some(worker) = self.worker.lock().ok().and_then(|mut w| w.take()) { let _ = worker.join(); }
    }
    pub fn set_mode(&self, spec: ModeSpec) -> Result<(), String> {
        self.tx.send(Some(spec.into_mode()?)).map_err(|_| "序列埠背景執行緒已停止".to_owned())
    }
    pub fn emit_status(&self) { let _ = self.tx.send(None); }
}

pub fn start(inputs: AsyncSender<Input>, app: AppHandle, started_at: Instant) -> SerialHandle {
    let mode = match std::env::var("SERIAL_MODE").as_deref() {
        Ok("off") => Mode::Off,
        Ok("auto") => Mode::Auto,
        _ => default_mode(std::env::var("SERIAL_PORT").ok().as_deref(), std::env::var("DEBUG").ok().as_deref()),
    };
    tcp_input::set_serial_active(mode != Mode::Off);
    let status = SerialStatus { mode: ModeKind::Off, port: None, state: SerialState::Off, error: None };
    let (tx, rx) = mpsc::channel();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = std::thread::spawn(move || { let _ = Worker { mode, status, force_emit: true, rx, inputs, app, started_at, stop: worker_stop }.run(); });
    SerialHandle { tx, stop, worker: std::sync::Arc::new(std::sync::Mutex::new(Some(worker))) }
}

struct Worker {
    mode: Mode, status: SerialStatus, force_emit: bool, rx: Receiver<Option<Mode>>,
    inputs: AsyncSender<Input>, app: AppHandle, started_at: Instant,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Worker {
    fn run(&mut self) -> Result<(), ()> {
        'outer: while !self.inputs.is_closed() {
            match self.mode.clone() {
                Mode::Off => {
                    tcp_input::set_serial_active(false);
                    self.set_status(ModeKind::Off, None, SerialState::Off, None);
                    loop {
                        self.wait_control(RETRY_INTERVAL)?;
                        if self.mode != Mode::Off { break; }
                    }
                }
                Mode::Auto => {
                    self.set_status(ModeKind::Auto, None, SerialState::Searching, None);
                    let ports = match list_ports() {
                        Ok(ports) => ports,
                        Err(err) => {
                            self.set_status(ModeKind::Auto, None, SerialState::Searching, Some(err));
                            self.wait_control(RETRY_INTERVAL)?;
                            continue;
                        }
                    };
                    for name in ports {
                        if self.wait_control(Duration::ZERO)? || self.mode != Mode::Auto { continue 'outer; }
                        if let Some((port, initial)) = self.probe_one(&name)? {
                            self.serve_port(port, &name, ModeKind::Auto, initial)?;
                            continue 'outer;
                        }
                    }
                    if self.mode == Mode::Auto { self.wait_control(RETRY_INTERVAL)?; }
                }
                Mode::Port(name) => match open_port(&name) {
                    Ok(port) => self.serve_port(port, &name, ModeKind::Port, Vec::new())?,
                    Err(err) => {
                        eprintln!("{err}");
                        self.set_status(ModeKind::Port, Some(name), SerialState::Retrying, Some(err));
                        self.wait_control(RETRY_INTERVAL)?;
                    }
                },
            }
        }
        Ok(())
    }

    fn emit(&self) {
        if let Err(e) = self.app.emit("serial-status", &self.status) { eprintln!("Failed to emit serial-status: {e}"); }
    }

    fn set_status(&mut self, mode: ModeKind, port: Option<String>, state: SerialState, error: Option<String>) {
        let next = SerialStatus { mode, port, state, error };
        if self.force_emit || self.status != next {
            (self.status, self.force_emit) = (next, false);
            self.emit();
        }
    }

    fn apply_control(&mut self, ctrl: Option<Mode>) -> bool {
        let Some(next) = ctrl.filter(|m| m != &self.mode) else { self.emit(); return false; };
        (self.mode, self.force_emit) = (next, true);
        if self.mode != Mode::Off { tcp_input::set_serial_active(true); }
        true
    }

    fn wait_control(&mut self, duration: Duration) -> Result<bool, ()> {
        let (deadline, mut changed) = (Instant::now() + duration, false);
        loop {
            if self.stop.load(std::sync::atomic::Ordering::Acquire) { return Err(()); }
            match self.rx.try_recv() {
                Ok(ctrl) => changed |= self.apply_control(ctrl),
                Err(mpsc::TryRecvError::Disconnected) => return Err(()),
                Err(mpsc::TryRecvError::Empty) => {
                    let remain = deadline.saturating_duration_since(Instant::now());
                    if changed || remain.is_zero() { return Ok(changed); }
                    match self.rx.recv_timeout(remain) {
                        Ok(ctrl) => changed |= self.apply_control(ctrl),
                        Err(RecvTimeoutError::Timeout) => return Ok(changed),
                        Err(RecvTimeoutError::Disconnected) => return Err(()),
                    }
                }
            }
        }
    }

    fn send_input(&self, input: Input) -> Result<(), ()> { self.inputs.blocking_send(input).map_err(|_| ()) }

    fn serve_port(&mut self, mut port: Box<dyn SerialPort>, name: &str, kind: ModeKind, initial: Vec<u8>) -> Result<(), ()> {
        self.send_input(Input::Link { connected: true, source: Source::Device })?;
        if !initial.is_empty() {
            self.send_input(Input::Serial { recv_us: self.started_at.elapsed().as_micros() as u64, bytes: initial })?;
        }
        self.set_status(kind, Some(name.to_owned()), SerialState::Connected, None);
        let mut buf = [0u8; 4096];
        let err = loop {
            if self.wait_control(Duration::ZERO)? {
                let _ = self.send_input(Input::Link { connected: false, source: Source::Device });
                return Ok(());
            }
            match port.read(&mut buf) {
                Ok(0) => std::thread::sleep(Duration::from_millis(5)),
                Ok(len) => self.send_input(Input::Serial { recv_us: self.started_at.elapsed().as_micros() as u64, bytes: buf[..len].to_vec() })?,
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                Err(e) => break e.to_string(),
            }
        };
        eprintln!("序列埠 {name} 連線中斷：{err}");
        self.send_input(Input::Link { connected: false, source: Source::Device })?;
        let (p, st) = if kind == ModeKind::Auto { (None, SerialState::Searching) } else { (Some(name.to_owned()), SerialState::Retrying) };
        self.set_status(kind, p, st, Some(format!("{name} 連線中斷（{err}）")));
        self.wait_control(RETRY_INTERVAL).map(|_| ())
    }

    fn probe_one(&mut self, name: &str) -> Result<Probed, ()> {
        let Ok(mut port) = open_port(name) else { return Ok(None) };
        let (deadline, mut probe, mut buf) = (Instant::now() + PROBE_WINDOW, BoardProbe::default(), [0u8; 1024]);
        while Instant::now() < deadline {
            if self.wait_control(Duration::ZERO)? { return Ok(None); }
            match port.read(&mut buf) {
                Ok(0) => std::thread::sleep(Duration::from_millis(5)),
                Ok(len) if probe.feed(&buf[..len]) => return Ok(Some((port, probe.collected))),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                Err(_) => return Ok(None),
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use main::sensor::{encode, SensorFrame, VERSION};

    fn sample_frame(seq: u16) -> SensorFrame {
        SensorFrame {
            version: VERSION,
            seq,
            t_ms: [10, 20, 30, 40],
            raw: [100, -200, 300, -400],
            valid_mask: 0x0F,
        }
    }

    #[test]
    fn board_probe_requires_at_least_three_valid_packets() {
        let p0 = encode(&sample_frame(0));
        let p1 = encode(&sample_frame(1));
        let p2 = encode(&sample_frame(2));

        let mut garbage = BoardProbe::default();
        assert!(!garbage.feed(&[0xAA, 0x55, 0x01, 0x99, 0x88, 0x77, 0x00, 0xFF]));
        assert!(!garbage.feed(&[0x42; 200]));

        let mut only_two = BoardProbe::default();
        assert!(!only_two.feed(&p0));
        assert!(!only_two.feed(&p1));
        let mut corrupt = p2;
        corrupt[38] ^= 0xFF;
        assert!(!only_two.feed(&corrupt));

        let mut valid_three = BoardProbe::default();
        let noise = [0x13, 0x37, 0xAA];
        assert!(!valid_three.feed(&noise));
        assert!(!valid_three.feed(&p0));
        assert!(!valid_three.feed(&p1[..20]));
        assert!(!valid_three.feed(&p1[20..]));
        assert!(valid_three.feed(&p2));

        let mut expected = Vec::new();
        expected.extend_from_slice(&noise);
        expected.extend_from_slice(&p0);
        expected.extend_from_slice(&p1);
        expected.extend_from_slice(&p2);
        assert_eq!(valid_three.collected, expected);
    }

    #[test]
    fn mode_spec_json_round_trip_and_validation() {
        let cases = [
            (
                r#"{"kind":"off","name":null}"#,
                ModeSpec { kind: ModeKind::Off, name: None },
                Mode::Off,
            ),
            (
                r#"{"kind":"auto","name":null}"#,
                ModeSpec { kind: ModeKind::Auto, name: None },
                Mode::Auto,
            ),
            (
                r#"{"kind":"port","name":"COM5"}"#,
                ModeSpec { kind: ModeKind::Port, name: Some("COM5".to_owned()) },
                Mode::Port("COM5".to_owned()),
            ),
        ];

        for (json, expected_spec, expected_mode) in cases {
            let parsed: ModeSpec = serde_json::from_str(json).unwrap();
            assert_eq!(parsed, expected_spec);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), json);
            assert_eq!(parsed.into_mode().unwrap(), expected_mode);
        }

        let missing_port: ModeSpec = serde_json::from_str(r#"{"kind":"port","name":null}"#).unwrap();
        assert_eq!(missing_port.into_mode(), Err("請指定序列埠名稱".to_owned()));

        let blank_port: ModeSpec = serde_json::from_str(r#"{"kind":"port","name":"  "}"#).unwrap();
        assert_eq!(blank_port.into_mode(), Err("請指定序列埠名稱".to_owned()));

        assert!(serde_json::from_str::<ModeSpec>(r#"{"kind":"unknown","name":null}"#).is_err());
    }

    #[test]
    fn serial_status_json_matches_documented_examples() {
        let cases = [
            (
                SerialStatus { mode: ModeKind::Off, port: None, state: SerialState::Off, error: None },
                r#"{"mode":"off","port":null,"state":"off","error":null}"#,
            ),
            (
                SerialStatus { mode: ModeKind::Auto, port: None, state: SerialState::Searching, error: None },
                r#"{"mode":"auto","port":null,"state":"searching","error":null}"#,
            ),
            (
                SerialStatus { mode: ModeKind::Auto, port: Some("COM5".to_owned()), state: SerialState::Connected, error: None },
                r#"{"mode":"auto","port":"COM5","state":"connected","error":null}"#,
            ),
            (
                SerialStatus {
                    mode: ModeKind::Port,
                    port: Some("COM5".to_owned()),
                    state: SerialState::Retrying,
                    error: Some("COM5 開不了（找不到此序列埠）".to_owned()),
                },
                r#"{"mode":"port","port":"COM5","state":"retrying","error":"COM5 開不了（找不到此序列埠）"}"#,
            ),
        ];

        for (status, expected_json) in cases {
            assert_eq!(serde_json::to_string(&status).unwrap(), expected_json);
            let parsed: SerialStatus = serde_json::from_str(expected_json).unwrap();
            assert_eq!(parsed, status);
        }
    }

    #[test]
    fn default_mode_from_serial_port_and_debug_env() {
        assert_eq!(default_mode(Some("COM5"), None), Mode::Port("COM5".to_owned()));
        assert_eq!(default_mode(Some(" COM5 "), Some("1")), Mode::Port("COM5".to_owned()));
        assert_eq!(default_mode(Some(""), Some("1")), Mode::Off);
        assert_eq!(default_mode(Some("   "), None), Mode::Auto);
        assert_eq!(default_mode(None, Some("1")), Mode::Off);
        assert_eq!(default_mode(None, Some("true")), Mode::Off);
        assert_eq!(default_mode(None, Some("TRUE")), Mode::Off);
        assert_eq!(default_mode(None, Some("0")), Mode::Auto);
        assert_eq!(default_mode(None, Some("false")), Mode::Auto);
        assert_eq!(default_mode(None, None), Mode::Auto);
    }

    #[test]
    fn opening_nonexistent_port_returns_error_without_panic() {
        let err = open_port("__nonexistent_serial_port_t17__")
            .err()
            .expect("opening nonexistent port must fail");
        assert!(err.contains("__nonexistent_serial_port_t17__"));
    }
}
