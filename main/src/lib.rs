pub mod agent;
mod calibration;
mod config;
mod game;
mod link;
pub mod llm;
mod pose;
mod recording;
mod rhythm_record;
pub mod sensor;
mod store;
pub mod summary;
mod trigger;

pub use calibration::{Calibration, Channel};
use calibration::{Sampling, TIMEOUT};
pub use config::Config;
use game::{no_active_game_error, GameConfig, GameInput, GameOutput, GameSession, StartParams};
pub use game::{
    Difficulty, Format, GamePhase, PauseReason, SessionResult, SessionStatus, TrialResult,
};
use link::Link;
pub use link::LinkState;
use pose::PoseEngine;
pub use pose::PoseQuality;
pub use rhythm_record::RhythmSummary;
use sensor::{DecodeStats, Decoder, SensorFrame};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use summary::AiDraft;
pub use store::{ComparableGroup, LeaderboardEntry, StaffMember};
use std::{
    path::PathBuf,
    sync::{mpsc::{sync_channel, SyncSender, TrySendError}, Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
use tokio::time::{self, Instant};
pub use trigger::Side;
use trigger::Trigger;


pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// 受力資料的來源：模擬（假板子）或實機。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Simulated,
    Device,
}

/// Timestamps are microseconds elapsed from the process's monotonic clock origin.
pub enum Input {
    Serial { recv_us: u64, bytes: Vec<u8> },
    CameraFrame { capture_us: u64, jpeg: Vec<u8> },
    Link { connected: bool, source: Source },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Command {
    Ping,
    Tare,
    Calibrate { channel: Channel, weight_kg: f64 },
    StartGame {
        user_id: String, difficulty: Difficulty, format: Format,
        trials: Option<u32>, duration_ms: Option<u32>, answer_ms: Option<u32>,
    },
    PauseGame,
    SetRhythmInput { enabled: bool },
    StartRhythmSession { user_id: String },
    FinishRhythmSession { session_id: String, summary: RhythmSummary },
    ResumeGame,
    EndGame,
    RequestShutdown,
    Shutdown,
    StopCore,
    ListUsers,
    AddUser { user_id: String },
    QuerySessions {
        user_id: String, from_ms: Option<i64>, to_ms: Option<i64>,
        difficulty: Option<Difficulty>, format: Option<Format>,
    },
    GetSession { session_id: String },
    GetSessionRecording { session_id: String },
    CompareSessions { user_id: String, difficulty: Option<Difficulty>, format: Option<Format> },
    GetPersonalBest { session_id: String },
    GetLeaderboard {
        difficulty: Difficulty, format: Format,
        trials: Option<u32>, duration_ms: Option<u32>, answer_ms: u32,
    },
    GetGoalBadge { user_id: String },
    SetGoalBadge { user_id: String, badge: Option<String> },
    ListStaff,
    ListGrantedUsers { staff_id: String },
    GenerateDraft {
        request_id: String, staff_id: String, user_id: String,
        session_ids: Option<Vec<String>>, from_ms: Option<i64>, to_ms: Option<i64>, question: String,
    },
    ReviewDraft { draft_id: String, staff_id: String, edited_text: Option<String>, approve: bool },
    AskAgent { request_id: String, staff_id: String, user_id: String, history: Vec<agent::ChatTurn>, question: String },
    RejectDraft { draft_id: String, staff_id: String, reason: String },
    ListDrafts { user_id: String, staff_id: String },
    GetDraft { draft_id: String, staff_id: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    ShutdownRequested { active: bool },
    ShutdownReady,
    DeviceStatus {
        serial_inputs: u64,
        camera_inputs: u64,
        pose_frames: u64,
        camera_dropped: u64,
        pose_error: Option<String>,
        pose_provider: Option<String>,
        pose_provider_error: Option<String>,
    },
    Pose {
        frame_id: u64,
        capture_us: u64,
        width: u32,
        height: u32,
        keypoints: Option<[[f32; 3]; 17]>,
        quality: PoseQuality,
        infer_ms: u64,
    },
    CalibrationStatus {
        current: Option<Calibration>,
        error: Option<String>,
    },
    Link {
        state: LinkState,
        source: Option<Source>,
    },
    Trigger {
        side: Side,
        pressed: bool,
        t_ms: u32,
    },
    RhythmInput { enabled: bool },
    RhythmTrigger { side: Side, pressed: bool, t_ms: u32 },
    RhythmSessionStarted { session_id: String },
    RhythmSessionFinished { result: SessionResult },
    RhythmSessionError { error: String },
    #[serde(skip_deserializing)]
    Sensor {
        frame: SensorFrame,
        stats: DecodeStats,
        kg: [Option<f64>; 4],
        left_share: Option<f64>,
    },
    GameState {
        session_id: String, phase: GamePhase, trial_index: u32, trials: Option<u32>,
        score: u32, streak: u32, remaining_ms: Option<u32>,
        pause_reason: Option<PauseReason>, resumable: bool,
    },
    Prompt {
        session_id: String, trial_index: u32, target: Side,
        left_dist: u8, right_dist: u8, highlight: bool, answer_ms: u32,
    },
    Shot { session_id: String, trial_index: u32, side: Side, hit: bool },
    TrialResult(TrialResult),
    SessionResult(SessionResult),
    GameError { error: String },
    Users { user_ids: Vec<String> },
    Sessions { items: Vec<SessionResult> },
    SessionDetail { result: SessionResult, trials: Vec<TrialResult> },
    SessionRecording { session_id: String, csv: Option<String> },
    Comparable { groups: Vec<ComparableGroup> },
    PersonalBest { session_id: String, best: Option<SessionResult> },
    Leaderboard { items: Vec<LeaderboardEntry> },
    GoalBadge { user_id: String, badge: Option<String> },
    Staff { items: Vec<StaffMember> },
    Draft { request_id: Option<String>, draft: AiDraft },
    Drafts { items: Vec<AiDraft> },
    DraftError { request_id: String, error: String },
    AgentAnswer { request_id: String, text: String, used_sessions: Vec<String>, tools: Vec<String> },
    AgentError { request_id: String, message: String },
    QueryError { request: String, error: String },
}

pub struct Handle {
    pub inputs: mpsc::Sender<Input>,
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

pub async fn spawn(config: Config) -> Result<Handle, Error> {
    let db = store::connect(&config.database_url, config.debug).await?;
    let current = store::latest(&db).await?;
    let mut calibration = CalibrationState {
        db,
        current,
        active: None,
    };
    let (inputs, mut input_rx) = mpsc::channel(32);
    let (commands, mut command_rx) = mpsc::channel(32);
    let (event_tx, events) = mpsc::channel(32);
    let (pose_tx, mut pose_rx) = mpsc::channel(8);
    let (pose_worker, pose_error) = match config.pose_model {
        Some(path) => (Some(spawn_pose_worker(path, config.pose_cpu_only, pose_tx)), None),
        None => (None, Some("未設定姿態模型".into())),
    };

    let llm_client = llm::LlmClient::new(&config.llm_base_url, &config.llm_model, &config.llm_api_key, llm::TIMEOUT)
        .map(Arc::new)
        .map_err(|e| e.to_string());
    event_tx.send(calibration.status(None)).await?;
    tokio::spawn(async move {
        let mut state = StreamState::new(pose_worker, pose_error, calibration.db.clone());
        state.llm = llm_client;
        let mut shutting_down = false;
        loop {
            let deadline = calibration.active.as_ref().map(|(_, deadline)| *deadline);
            let stale_deadline = state.link.deadline();
            let game_dl_ms = state.game.as_ref().and_then(|g| g.next_deadline_ms());
            let game_deadline = game_dl_ms.map(|ms| state.origin + Duration::from_millis(ms));
            tokio::select! {
                _ = async { time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                    calibration.active = None;
                    if event_tx.send(calibration.status(Some("資料不足".into()))).await.is_err() {
                        break;
                    }
                }
                _ = async { time::sleep_until(stale_deadline.unwrap()).await }, if stale_deadline.is_some() => {
                    let now = Instant::now();
                    if let Some(next) = state.link.check_stale(now) {
                        let released = state.trigger.release_all();
                        if event_tx.send(Event::Link { state: next, source: state.source }).await.is_err()
                            || step_game(&mut state, &event_tx, now, GameInput::Link(next)).await.is_err()
                            || apply_triggers(&mut state, &event_tx, now, released).await.is_err()
                            || clear_rhythm_press(&mut state, &event_tx).await.is_err()
                        {
                            break;
                        }
                    }
                }
                _ = async { time::sleep_until(game_deadline.unwrap()).await }, if game_deadline.is_some() => {
                    let now_ms = state.mono_ms(Instant::now()).max(game_dl_ms.unwrap_or(0));
                    if step_game_at(&mut state, &event_tx, now_ms, GameInput::Timeout).await.is_err() {
                        break;
                    }
                }
                Some(output) = pose_rx.recv() => {
                    if process_pose(output, &mut state, &event_tx).await.is_err() {
                        break;
                    }
                }
                Some(input) = input_rx.recv() => {
                    if process_input(input, &mut state, &event_tx, &mut calibration).await.is_err() {
                        break;
                    }
                }
                command = command_rx.recv() => {
                    let Some(command) = command else { break };
                    if matches!(command, Command::StopCore) { break; }
                    if shutting_down { continue; }
                    shutting_down = matches!(command, Command::Shutdown);
                    if handle_command(
                        command,
                        &mut state,
                        &mut calibration,
                        &mut input_rx,
                        &mut pose_rx,
                        &event_tx,
                    )
                    .await
                    .is_err()
                    {
                        break;
                    }
                }
                _ = event_tx.closed() => break,
            }
        }
        input_rx.close();
        pose_rx.close();
        if let Some((_, wake, worker)) = state.pose_worker.take() {
            drop(wake);
            let _ = tokio::task::spawn_blocking(move || worker.join()).await;
        }
        calibration.db.close().await;
    });

    Ok(Handle {
        inputs,
        commands,
        events,
    })
}

struct CalibrationState {
    db: sqlx::SqlitePool,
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
            Ok(Some(mut next)) => match store::append(&self.db, &mut next).await {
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

struct StreamState {
    db: SqlitePool,
    origin: Instant,
    decoder: Decoder,
    serial_inputs: u64,
    camera_inputs: u64,
    pose_frames: u64,
    camera_dropped: u64,
    pose_error: Option<String>,
    pose_provider: Option<String>,
    pose_provider_error: Option<String>,
    pose_worker: Option<PoseChannel>,
    latest_pose: Option<recording::PoseReading>,
    link: Link,
    source: Option<Source>,
    trigger: Trigger,
    rhythm_trigger: Option<Trigger>,
    rhythm_recording: Option<rhythm_record::RhythmRecording>,
    left_pressed: bool,
    right_pressed: bool,
    game: Option<GameSession>,
    game_meta: Option<GameMeta>,
    /// 摘要草稿用的 LLM client；沒設定時存錯誤訊息。
    llm: Result<Arc<llm::LlmClient>, String>,
}

/// 開局時記下、結算時填進 `SessionResult` 的資料。
struct GameMeta {
    started_at_ms: i64,
    source: Source,
    calibration_version: Option<i64>,
    trials: Vec<TrialResult>,
    recording: recording::SessionRecording,
}

impl GameMeta {
    /// 記下已結束的題目，並把開局資料填進 `SessionResult`。
    fn fill(&mut self, outs: &mut [GameOutput]) {
        for out in outs {
            match out {
                GameOutput::TrialResult(trial) => self.trials.push(trial.clone()),
                GameOutput::SessionResult(result) => {
                    result.started_at_ms = self.started_at_ms;
                    result.source = self.source;
                    result.calibration_version = self.calibration_version;
                }
                _ => {}
            }
        }
    }
}

/// 先存再送：這位使用者第一場完成的場次加上「花園新手」，寫入失敗時回傳要送出的 `QueryError`。
async fn save_finished(db: &SqlitePool, trials: &[TrialResult], csv: Option<&str>, outs: &mut [GameOutput]) -> Option<Event> {
    let GameOutput::SessionResult(result) = outs.iter_mut().find(|out| matches!(out, GameOutput::SessionResult(_)))? else {
        return None;
    };
    let saved = async {
        let mut with_badge = result.clone();
        if result.status == SessionStatus::Completed {
            let past = store::query_sessions(db, &result.user_id, None, None, None, None).await?;
            if !past.iter().any(|item| {
                item.format != Format::Endless && item.status == SessionStatus::Completed
            }) {
                with_badge.badges.insert(0, store::GARDEN_ROOKIE.into());
            }
        }
        store::save_session(db, &with_badge, trials, csv).await?;
        Ok::<_, Error>(with_badge)
    };
    match saved.await {
        Ok(with_badge) => {
            *result = with_badge;
            None
        }
        Err(error) => Some(Event::QueryError { request: "SaveSession".into(), error: error.to_string() }),
    }
}

fn unix_now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

async fn run_query(db: &SqlitePool, command: Command) -> Event {
    let (request, result) = match command {
        Command::ListUsers => ("ListUsers", store::list_users(db).await.map(|user_ids| Event::Users { user_ids })),
        Command::AddUser { user_id } => (
            "AddUser",
            match store::add_user(db, &user_id).await {
                Ok(()) => store::list_users(db).await.map(|user_ids| Event::Users { user_ids }),
                Err(error) => Err(error),
            },
        ),
        Command::QuerySessions { user_id, from_ms, to_ms, difficulty, format } => (
            "QuerySessions",
            store::query_sessions(db, &user_id, from_ms, to_ms, difficulty, format)
                .await
                .map(|items| Event::Sessions { items }),
        ),
        Command::GetSession { session_id } => (
            "GetSession",
            store::get_session(db, &session_id)
                .await
                .map(|(result, trials)| Event::SessionDetail { result, trials }),
        ),
        Command::GetSessionRecording { session_id } => (
            "GetSessionRecording",
            store::get_session_recording(db, &session_id)
                .await
                .map(|csv| Event::SessionRecording { session_id, csv }),
        ),
        Command::CompareSessions { user_id, difficulty, format } => (
            "CompareSessions",
            store::compare_sessions(db, &user_id, difficulty, format)
                .await
                .map(|groups| Event::Comparable { groups }),
        ),
        Command::GetPersonalBest { session_id } => (
            "GetPersonalBest",
            store::personal_best(db, &session_id)
                .await
                .map(|best| Event::PersonalBest { session_id, best }),
        ),
        Command::GetLeaderboard { difficulty, format, trials, duration_ms, answer_ms } => (
            "GetLeaderboard",
            store::leaderboard(db, (difficulty, format, trials, duration_ms, answer_ms))
                .await
                .map(|items| Event::Leaderboard { items }),
        ),
        Command::GetGoalBadge { user_id } => (
            "GetGoalBadge",
            store::get_goal_badge(db, &user_id)
                .await
                .map(|badge| Event::GoalBadge { user_id, badge }),
        ),
        Command::SetGoalBadge { user_id, badge } => (
            "SetGoalBadge",
            match store::set_goal_badge(db, &user_id, badge.as_deref()).await {
                Ok(()) => Ok(Event::GoalBadge { user_id, badge }),
                Err(error) => Err(error),
            },
        ),
        Command::ListStaff => (
            "ListStaff",
            store::list_staff(db).await.map(|items| Event::Staff { items }),
        ),
        Command::ListGrantedUsers { staff_id } => (
            "ListGrantedUsers",
            store::list_granted_users(db, &staff_id)
                .await
                .map(|user_ids| Event::Users { user_ids }),
        ),
        Command::ReviewDraft { draft_id, staff_id, edited_text, approve } => (
            "ReviewDraft",
            summary::review(db, &draft_id, &staff_id, edited_text, approve, unix_now_ms())
                .await
                .map(|draft| Event::Draft { request_id: None, draft }),
        ),
        Command::RejectDraft { draft_id, staff_id, reason } => (
            "RejectDraft",
            summary::reject(db, &draft_id, &staff_id, &reason, unix_now_ms()).await
                .map(|draft| Event::Draft { request_id: None, draft }),
        ),
        Command::ListDrafts { user_id, staff_id } => (
            "ListDrafts",
            summary::list(db, &user_id, &staff_id).await.map(|items| Event::Drafts { items }),
        ),
        Command::GetDraft { draft_id, staff_id } => (
            "GetDraft",
            summary::get(db, &draft_id, &staff_id).await.map(|draft| Event::Draft { request_id: None, draft }),
        ),
        other => return Event::GameError { error: format!("不是查詢指令：{other:?}") },
    };
    result.unwrap_or_else(|error| Event::QueryError { request: request.into(), error: error.to_string() })
}

impl StreamState {
    fn new(pose_worker: Option<PoseChannel>, pose_error: Option<String>, db: SqlitePool) -> Self {
        Self {
            db,
            origin: Instant::now(),
            decoder: Decoder::default(),
            serial_inputs: 0,
            camera_inputs: 0,
            pose_frames: 0,
            camera_dropped: 0,
            pose_error,
            pose_provider: None,
            pose_provider_error: None,
            pose_worker,
            latest_pose: None,
            link: Link::default(),
            source: None,
            trigger: Trigger::default(),
            rhythm_trigger: None,
            rhythm_recording: None,
            left_pressed: false,
            right_pressed: false,
            game: None,
            game_meta: None,
            llm: Err(llm::LlmError::NotConfigured.to_string()),
        }
    }

    fn mono_ms(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.origin).as_millis() as u64
    }
}

type FrameJob = (u64, u64, Vec<u8>);
enum PoseOutput { Frame(Box<Event>), Engine(String, Option<String>) }
type PoseMsg = Result<PoseOutput, (String, bool)>;
type PoseChannel = (Arc<Mutex<Option<FrameJob>>>, SyncSender<()>, std::thread::JoinHandle<()>);

fn spawn_pose_worker(path: PathBuf, cpu_only: bool, tx: mpsc::Sender<PoseMsg>) -> PoseChannel {
    let latest = Arc::new(Mutex::new(None::<FrameJob>));
    let shared = Arc::clone(&latest);
    let (wake_tx, wake_rx) = sync_channel(1);
    let worker = std::thread::spawn(move || {
        let mut engine = match PoseEngine::load(&path, cpu_only) {
            Ok(engine) => engine,
            Err(error) => {
                drop(wake_rx);
                if let Ok(mut slot) = shared.lock() {
                    *slot = None;
                }
                let _ = tx.blocking_send(Err((error, true)));
                return;
            }
        };
        if tx.blocking_send(Ok(PoseOutput::Engine(engine.provider.clone(), engine.fallback_reason.clone()))).is_err() { return; }
        while wake_rx.recv().is_ok() {
            let Some((frame_id, capture_us, jpeg)) = shared.lock().ok().and_then(|mut s| s.take())
            else {
                continue;
            };
            let previous_provider = engine.provider.clone();
            let previous_reason = engine.fallback_reason.clone();
            let result = engine.infer(&jpeg);
            if (engine.provider != previous_provider || engine.fallback_reason != previous_reason)
                && tx.blocking_send(Ok(PoseOutput::Engine(engine.provider.clone(), engine.fallback_reason.clone()))).is_err()
            { return; }
            let msg = match result {
                Ok(r) => Ok(PoseOutput::Frame(Box::new(Event::Pose {
                    frame_id,
                    capture_us,
                    width: r.width,
                    height: r.height,
                    keypoints: r.keypoints,
                    quality: r.quality,
                    infer_ms: r.infer_ms,
                }))),
                Err(error) => Err((error, false)),
            };
            drop(jpeg);
            if tx.blocking_send(msg).is_err() {
                return;
            }
        }
    });
    (latest, wake_tx, worker)
}

async fn handle_command(
    command: Command,
    state: &mut StreamState,
    calibration: &mut CalibrationState,
    input_rx: &mut mpsc::Receiver<Input>,
    pose_rx: &mut mpsc::Receiver<PoseMsg>,
    events: &mpsc::Sender<Event>,
) -> Result<(), ()> {
    match command {
        Command::SetRhythmInput { enabled } => {
            if enabled {
                state.rhythm_trigger.get_or_insert_with(Trigger::default);
            } else {
                state.rhythm_trigger = None;
            }
            events.send(Event::RhythmInput { enabled }).await.map_err(|_| ())?;
        }
        Command::StartRhythmSession { user_id } => {
            let result = begin_rhythm(state, calibration, user_id).await;
            let event = match result {
                Ok(session_id) => Event::RhythmSessionStarted { session_id },
                Err(error) => Event::RhythmSessionError { error: error.to_string() },
            };
            events.send(event).await.map_err(|_| ())?;
        }
        Command::FinishRhythmSession { session_id, summary } => {
            let result = finish_rhythm(state, &session_id, summary).await;
            let event = match result {
                Ok(result) => Event::RhythmSessionFinished { result },
                Err(error) => Event::RhythmSessionError { error: error.to_string() },
            };
            events.send(event).await.map_err(|_| ())?;
        }
        Command::Tare | Command::Calibrate { .. } => {
            let load = match command {
                Command::Calibrate { channel, weight_kg } => Some((channel, weight_kg)),
                _ => None,
            };
            let start = if calibration.active.is_some() {
                Err("校正進行中")
            } else {
                Sampling::new(load, calibration.current.as_ref())
            };
            match start {
                Ok(samples) => calibration.active = Some((samples, Instant::now() + TIMEOUT)),
                Err(error) => events
                    .send(calibration.status(Some(error.into())))
                    .await
                    .map_err(|_| ())?,
            }
        }
        Command::Ping => {
            for _ in 0..input_rx.len() {
                if let Ok(input) = input_rx.try_recv() {
                    process_input(input, state, events, calibration).await?;
                }
            }
            while let Ok(output) = pose_rx.try_recv() {
                process_pose(output, state, events).await?;
            }
            let status = Event::DeviceStatus {
                serial_inputs: state.serial_inputs,
                camera_inputs: state.camera_inputs,
                pose_frames: state.pose_frames,
                camera_dropped: state.camera_dropped,
                pose_error: state.pose_error.clone(),
                pose_provider: state.pose_provider.clone(),
                pose_provider_error: state.pose_provider_error.clone(),
            };
            let link = Event::Link {
                state: state.link.state(),
                source: state.source,
            };
            events.send(status).await.map_err(|_| ())?;
            events.send(calibration.status(None)).await.map_err(|_| ())?;
            events.send(link).await.map_err(|_| ())?;
        }
        Command::StartGame {
            user_id,
            difficulty,
            format,
            trials,
            duration_ms,
            answer_ms,
        } => {
            for _ in 0..input_rx.len() {
                if let Ok(input) = input_rx.try_recv() {
                    process_input(input, state, events, calibration).await?;
                }
            }
            while let Ok(output) = pose_rx.try_recv() {
                process_pose(output, state, events).await?;
            }
            let params = StartParams {
                user_id,
                difficulty,
                format,
                trials,
                duration_ms,
                answer_ms,
            };
            let config = match GameConfig::from_params(params) {
                Ok(cfg) => cfg,
                Err(error) => {
                    events.send(Event::GameError { error }).await.map_err(|_| ())?;
                    return Ok(());
                }
            };
            match store::user_exists(&calibration.db, &config.user_id).await {
                Ok(true) => {}
                Ok(false) => {
                    let error = "找不到這個使用者代號".to_string();
                    events.send(Event::GameError { error }).await.map_err(|_| ())?;
                    return Ok(());
                }
                Err(error) => {
                    let error = format!("無法讀取使用者代號：{error}");
                    events.send(Event::GameError { error }).await.map_err(|_| ())?;
                    return Ok(());
                }
            }
            let now = Instant::now();
            let ready_cal = calibration.current.as_ref().is_some_and(|c| {
                c.offset.iter().all(Option::is_some) && c.scale.iter().all(Option::is_some)
            });
            let precheck_err = if state.game.is_some() {
                Some("遊戲進行中")
            } else if state.rhythm_recording.is_some() {
                Some("請先結束本局無限模式")
            } else if state.link.state() != LinkState::Connected {
                Some("按壓板未連線")
            } else if !ready_cal {
                Some("尚未校正")
            } else {
                None
            };
            if let Some(err) = precheck_err {
                events
                    .send(Event::GameError { error: err.into() })
                    .await
                    .map_err(|_| ())?;
                return Ok(());
            }
            let Some(source) = state.source else {
                events
                    .send(Event::GameError { error: "按壓板未連線".into() })
                    .await
                    .map_err(|_| ())?;
                return Ok(());
            };
            let unix_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let now_ms = state.mono_ms(now);
            let mut meta = GameMeta {
                started_at_ms: unix_ms as i64,
                source,
                calibration_version: calibration.current.as_ref().map(|c| c.version),
                trials: Vec::new(),
                recording: recording::SessionRecording::new(now),
            };
            let (session, mut outs) = GameSession::start(
                format!("S{unix_ms}"),
                config,
                (unix_ms as u64) ^ now_ms,
                now_ms,
                (state.left_pressed, state.right_pressed),
            );
            meta.fill(&mut outs);
            if !session.is_finished() {
                state.game = Some(session);
                state.game_meta = Some(meta);
            }
            send_game_outputs(events, outs).await?;
        }
        Command::PauseGame => {
            step_or_no_game(state, events, GameInput::Pause).await?;
        }
        Command::ResumeGame => {
            step_or_no_game(state, events, GameInput::Resume).await?;
        }
        Command::RequestShutdown => {
            events.send(Event::ShutdownRequested { active: state.game.is_some() }).await.map_err(|_| ())?;
        }
        Command::Shutdown => {
            step_game(state, events, Instant::now(), GameInput::AppClosed).await?;
            events.send(Event::ShutdownReady).await.map_err(|_| ())?;
        }
        Command::StopCore => {}
        Command::EndGame => {
            step_or_no_game(state, events, GameInput::End).await?;
        }
        Command::AskAgent { request_id, staff_id, user_id, history, question } => {
            let (db, llm, events) = (state.db.clone(), state.llm.clone(), events.clone());
            tokio::spawn(async move {
                let event = match llm {
                    Err(message) => Event::AgentError { request_id, message },
                    Ok(llm) => {
                        let scope = agent::Scope::DateRange { from_ms: None, to_ms: None };
                        let reply = agent::ask_with_history(&db, &llm, &staff_id, &user_id, scope, &question, &history).await;
                        match reply.error {
                            Some(message) => Event::AgentError { request_id, message },
                            None => Event::AgentAnswer { request_id, text: reply.text.unwrap_or_default(), used_sessions: reply.used_sessions, tools: reply.tools },
                        }
                    }
                };
                let _ = events.send(event).await;
            });
        }
        Command::GenerateDraft { request_id, staff_id, user_id, session_ids, from_ms, to_ms, question } => {
            // 摘要要等 LLM，在獨立 task 跑，不擋主迴圈。
            let (db, llm, events) = (state.db.clone(), state.llm.clone(), events.clone());
            tokio::spawn(async move {
                let result = match (llm, summary::scope(session_ids, from_ms, to_ms)) {
                    (Err(error), _) | (_, Err(error)) => Err(error),
                    (Ok(llm), Ok(scope)) => {
                        summary::generate(&db, &llm, &staff_id, &user_id, scope, &question, unix_now_ms()).await
                    }
                };
                let event = match result {
                    Ok(draft) => Event::Draft { request_id: Some(request_id), draft },
                    Err(error) => Event::DraftError { request_id, error },
                };
                let _ = events.send(event).await;
            });
        }
        query => {
            let event = run_query(&calibration.db, query).await;
            events.send(event).await.map_err(|_| ())?;
        }
    }
    Ok(())
}

async fn begin_rhythm(
    state: &mut StreamState,
    calibration: &CalibrationState,
    user_id: String,
) -> Result<String, Error> {
    if state.game.is_some() || state.rhythm_recording.is_some() {
        return Err("請先結束進行中的遊戲".into());
    }
    if !store::user_exists(&state.db, &user_id).await? {
        return Err("找不到這個使用者代號".into());
    }
    if state.link.state() != LinkState::Connected || state.rhythm_trigger.is_none() {
        return Err("請先連線並開啟無限模式的按壓板判定".into());
    }
    let source = state.source.ok_or("按壓板未連線")?;
    let calibration = calibration.current.as_ref().filter(|c| {
        c.offset.iter().all(Option::is_some) && c.scale.iter().all(Option::is_some)
    }).ok_or("請先完成四路荷重元校正")?;
    let started_at_ms = unix_now_ms();
    let id = format!("R{started_at_ms}");
    state.rhythm_recording = Some(rhythm_record::RhythmRecording {
        id: id.clone(),
        user_id,
        started_at_ms,
        source,
        calibration_version: calibration.version,
        samples: recording::SessionRecording::new(Instant::now()),
        finished: None,
    });
    Ok(id)
}

async fn finish_rhythm(
    state: &mut StreamState,
    session_id: &str,
    summary: RhythmSummary,
) -> Result<SessionResult, Error> {
    let recording = state.rhythm_recording.as_mut()
        .filter(|recording| recording.id == session_id)
        .ok_or("找不到本局無限模式的紀錄")?;
    if recording.finished.is_none() {
        recording.finished = Some(recording.summarize(summary)?);
    }
    let result = recording.finished.as_ref().unwrap();
    let csv = recording.csv(result.score.unwrap_or_default(), result.best_streak);
    store::save_session(&state.db, result, &[], Some(&csv)).await?;
    let result = result.clone();
    state.rhythm_recording = None;
    Ok(result)
}

async fn process_pose(
    output: PoseMsg,
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
) -> Result<(), ()> {
    match output {
        Ok(PoseOutput::Engine(provider, reason)) => {
            state.pose_provider = Some(provider);
            state.pose_provider_error = reason;
        }
        Ok(PoseOutput::Frame(event)) => {
            state.pose_frames += 1;
            if let Event::Pose { frame_id, width, height, quality, keypoints, .. } = &*event {
                state.latest_pose = Some(recording::PoseReading {
                    at: Instant::now(),
                    frame_id: *frame_id,
                    size: (*width, *height),
                    quality: *quality,
                    keypoints: *keypoints,
                });
                state.pose_error = None;
            }
            events.send(*event).await.map_err(|_| ())?;
        }
        Err((error, fatal)) => {
            state.pose_error = Some(error);
            state.latest_pose = None;
            if fatal {
                state.pose_worker = None;
            }
        }
    }
    Ok(())
}

async fn process_input(
    input: Input,
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
    calibration: &mut CalibrationState,
) -> Result<(), ()> {
    match input {
        Input::Link { connected, source } => {
            state.source = Some(source);
            if connected {
                state.decoder.restart_stream();
            }
            let now = Instant::now();
            if let Some(next) = state.link.on_link(connected, now) {
                events
                    .send(Event::Link { state: next, source: state.source })
                    .await
                    .map_err(|_| ())?;
                step_game(state, events, now, GameInput::Link(next)).await?;
                if !connected {
                    let released = state.trigger.release_all();
                    apply_triggers(state, events, now, released).await?;
                    clear_rhythm_press(state, events).await?;
                }
            }
        }
        Input::Serial { bytes, .. } => {
            state.serial_inputs += 1;
            for frame in state.decoder.push(&bytes) {
                let now = Instant::now();
                // 四路都有效才算收到資料；一直收到壞包會照樣變成資料逾時。
                let activity = frame
                    .all_valid()
                    .then(|| state.link.on_frame(now))
                    .flatten();
                if let Some(next) = activity {
                    events
                        .send(Event::Link { state: next, source: state.source })
                        .await
                        .map_err(|_| ())?;
                    step_game(state, events, now, GameInput::Link(next)).await?;
                }
                if let Some(status) = calibration.sample(&frame).await {
                    events.send(status).await.map_err(|_| ())?;
                }
                let kg = calibration
                    .current
                    .as_ref()
                    .map_or([None; 4], |v| v.kg(&frame));
                let (left_share, triggers, rhythm_triggers) = match kg {
                    [Some(fl), Some(fr), Some(rl), Some(rr)]
                        if [fl, fr, rl, rr].iter().all(|v| v.is_finite()) =>
                    {
                        let valid = [fl, fr, rl, rr];
                        (
                            trigger::shares(valid).map(|(left, _)| left),
                            state.trigger.push(&frame, valid),
                            state.rhythm_trigger.as_mut().map_or_else(Vec::new, |trigger| trigger.push(&frame, valid)),
                        )
                    }
                    _ => (None, Vec::new(), Vec::new()),
                };
                if let Some(meta) = &mut state.game_meta {
                    meta.recording.sample(now, &frame, kg, left_share, state.latest_pose.as_ref());
                }
                if let Some(recording) = &mut state.rhythm_recording {
                    if recording.finished.is_none() {
                        recording.samples.sample(now, &frame, kg, left_share, state.latest_pose.as_ref());
                    }
                }
                let event = Event::Sensor {
                    frame,
                    stats: state.decoder.stats().clone(),
                    kg,
                    left_share,
                };
                events.send(event).await.map_err(|_| ())?;
                apply_triggers(state, events, now, triggers).await?;
                send_rhythm_triggers(events, rhythm_triggers).await?;
            }
        }
        Input::CameraFrame { capture_us, jpeg } => {
            state.camera_inputs += 1;
            if let Some((latest, wake_tx, _)) = &state.pose_worker {
                if let Ok(mut slot) = latest.lock() {
                    let replaced = slot.replace((state.camera_inputs, capture_us, jpeg)).is_some();
                    if matches!(wake_tx.try_send(()), Err(TrySendError::Disconnected(()))) {
                        *slot = None;
                    } else {
                        state.camera_dropped += u64::from(replaced);
                    }
                }
            }
        }
    }
    Ok(())
}

async fn clear_rhythm_press(state: &mut StreamState, events: &mpsc::Sender<Event>) -> Result<(), ()> {
    if let Some(trigger) = &mut state.rhythm_trigger {
        send_rhythm_triggers(events, trigger.release_all()).await?;
    }
    Ok(())
}

async fn send_rhythm_triggers(
    events: &mpsc::Sender<Event>,
    triggers: Vec<(Side, bool, u32)>,
) -> Result<(), ()> {
    for (side, pressed, t_ms) in triggers {
        events.send(Event::RhythmTrigger { side, pressed, t_ms }).await.map_err(|_| ())?;
    }
    Ok(())
}

async fn apply_triggers(
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
    now: Instant,
    triggers: Vec<(Side, bool, u32)>,
) -> Result<(), ()> {
    for (side, pressed, t_ms) in triggers {
        match side {
            Side::Left => state.left_pressed = pressed,
            Side::Right => state.right_pressed = pressed,
        }
        events
            .send(Event::Trigger {
                side,
                pressed,
                t_ms,
            })
            .await
            .map_err(|_| ())?;
        step_game(state, events, now, GameInput::Trigger { side, pressed }).await?;
    }
    Ok(())
}

async fn step_or_no_game(
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
    input: GameInput,
) -> Result<(), ()> {
    if state.game.is_some() {
        step_game(state, events, Instant::now(), input).await
    } else {
        send_game_outputs(events, vec![no_active_game_error()]).await
    }
}

async fn step_game(
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
    now: Instant,
    input: GameInput,
) -> Result<(), ()> {
    let now_ms = state.mono_ms(now);
    step_game_at(state, events, now_ms, input).await
}

async fn step_game_at(
    state: &mut StreamState,
    events: &mpsc::Sender<Event>,
    now_ms: u64,
    input: GameInput,
) -> Result<(), ()> {
    let Some(game) = &mut state.game else {
        return Ok(());
    };
    let mut outs = game.step(now_ms, input);
    if let Some(meta) = &mut state.game_meta {
        meta.fill(&mut outs);
    }
    let mut save_error = None;
    if game.is_finished() {
        state.game = None;
        if let Some(meta) = state.game_meta.take() {
            save_error = save_finished(&state.db, &meta.trials, meta.recording.csv(), &mut outs).await;
        }
    }
    send_game_outputs(events, outs).await?;
    if let Some(error) = save_error {
        events.send(error).await.map_err(|_| ())?;
    }
    Ok(())
}

async fn send_game_outputs(events: &mpsc::Sender<Event>, outs: Vec<GameOutput>) -> Result<(), ()> {
    for out in outs {
        let event = match out {
            GameOutput::GameState { session_id, phase, trial_index, trials, score, streak, remaining_ms, pause_reason, resumable } => {
                Event::GameState { session_id, phase, trial_index, trials, score, streak, remaining_ms, pause_reason, resumable }
            }
            GameOutput::Prompt { session_id, trial_index, target, left_dist, right_dist, highlight, answer_ms } => {
                Event::Prompt { session_id, trial_index, target, left_dist, right_dist, highlight, answer_ms }
            }
            GameOutput::Shot { session_id, trial_index, side, hit } => Event::Shot { session_id, trial_index, side, hit },
            GameOutput::TrialResult(r) => Event::TrialResult(r),
            GameOutput::SessionResult(r) => Event::SessionResult(r),
            GameOutput::GameError { error } => Event::GameError { error },
        };
        events.send(event).await.map_err(|_| ())?;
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
            } => {
                add_test_user(&mut handle).await;
                (handle, current)
            }
            _ => panic!("unexpected startup event: {event:?}"),
        }
    }

    /// 開局需要已存在的使用者代號；重開同一個資料庫時已存在，回 `QueryError` 也算數。
    async fn add_test_user(handle: &mut Handle) {
        handle.commands.send(Command::AddUser { user_id: "K01".into() }).await.unwrap();
        assert!(matches!(
            handle.events.recv().await,
            Some(Event::Users { .. } | Event::QueryError { .. })
        ));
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
                pose_frames: 0,
                camera_dropped: 0,
                pose_error: Some("未設定姿態模型".into()),
                pose_provider: None,
                pose_provider_error: None,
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
                pose_frames: 0,
                camera_dropped: 0,
                pose_error: Some("未設定姿態模型".into()),
                pose_provider: None,
                pose_provider_error: None,
            })
        );
        handle.events.recv().await.unwrap(); // Ping also emits CalibrationStatus.
        handle.events.recv().await.unwrap(); // Ping also emits Link.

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
                left_share: None,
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
            left_share: None,
        };
        let expected = concat!(
            r#"{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[-8,7,-1,0],"valid_mask":5},"#,
            r#""stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0}}"#,
        );
        let prefix = expected.strip_suffix('}').unwrap();
        let expected = format!(r#"{prefix},"kg":[null,null,null,null],"left_share":null}}"#);
        assert_eq!(serde_json::to_string(&event).unwrap(), expected);
        assert!(include_str!("../../docs/ui-api.md").contains(&expected));
    }

    #[tokio::test]
    async fn sensor_left_share_covers_normal_zero_side_low_total_and_null_channel() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        collect(&mut handle, Command::Tare, [0; 4]).await;
        for (idx, ch) in [Channel::FL, Channel::FR, Channel::RL, Channel::RR]
            .into_iter()
            .enumerate()
        {
            let mut raw = [0; 4];
            raw[idx] = 10000;
            let (_, partial_sensor) = collect(
                &mut handle,
                Command::Calibrate {
                    channel: ch,
                    weight_kg: 10.0,
                },
                raw,
            )
            .await;
            if idx < 3 {
                assert!(matches!(
                    partial_sensor,
                    Event::Sensor { left_share: None, .. }
                ));
            }
        }

        let cases = [
            ([18000, 8000, 24000, 10000], 15u8, Some(0.7)),
            ([0, 4000, 0, 6000], 15, Some(0.0)),
            ([4000, 0, 6000, 0], 15, Some(1.0)),
            ([150, 150, 150, 150], 15, Some(0.5)),
            ([150, 150, 150, 140], 15, None),
            ([18000, 8000, 24000, 10000], 7, None),
        ];
        for (i, (raw, valid_mask, expected_share)) in cases.into_iter().enumerate() {
            let ms = 5000 + i as u32 * 20;
            let frame = SensorFrame {
                seq: 300 + i as u16,
                t_ms: [ms, ms + 1, ms + 2, ms + 3],
                raw,
                valid_mask,
                ..FRAME
            };
            handle
                .inputs
                .send(Input::Serial {
                    recv_us: 0,
                    bytes: encode(&frame).to_vec(),
                })
                .await
                .unwrap();
            loop {
                match handle.events.recv().await.unwrap() {
                    Event::Sensor { left_share, .. } => {
                        assert_eq!(left_share, expected_share);
                        break;
                    }
                    Event::Link { .. } | Event::Trigger { .. } => {}
                    other => panic!("unexpected event: {other:?}"),
                }
            }
        }

        let calibrated_event = Event::Sensor {
            frame: SensorFrame {
                raw: [18000, 8000, 24000, 10000],
                valid_mask: 15,
                ..FRAME
            },
            stats: DecodeStats {
                frames: 1,
                ..DecodeStats::default()
            },
            kg: [Some(18.0), Some(8.0), Some(24.0), Some(10.0)],
            left_share: Some(0.7),
        };
        let calibrated_json = r#"{"type":"Sensor","frame":{"version":1,"seq":10,"t_ms":[1000,1001,1002,1003],"raw":[18000,8000,24000,10000],"valid_mask":15},"stats":{"frames":1,"comm_errors":0,"missing_frames":0,"seq_resets":0,"discarded_bytes":0},"kg":[18.0,8.0,24.0,10.0],"left_share":0.7}"#;
        assert_eq!(
            serde_json::to_string(&calibrated_event).unwrap(),
            calibrated_json
        );
        assert!(include_str!("../../docs/ui-api.md").contains(calibrated_json));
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
                pose_frames: 0,
                camera_dropped: 0,
                pose_error: Some("未設定姿態模型".into()),
                pose_provider: None,
                pose_provider_error: None,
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
                pose_frames: 0,
                camera_dropped: 0,
                pose_error: Some("未設定姿態模型".into()),
                pose_provider: None,
                pose_provider_error: None,
            })
        );
    }

    #[test]
    fn command_and_event_json_match_the_contract() {
        let command_json = r#"{"type":"Ping"}"#;
        let event_json = r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":null,"pose_provider_error":null}"#;
        let status = Event::DeviceStatus {
            serial_inputs: 0,
            camera_inputs: 0,
            pose_frames: 0,
            camera_dropped: 0,
            pose_error: None,
            pose_provider: None,
            pose_provider_error: None,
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
        for _ in 0..3 {
            handle.events.recv().await.unwrap();
        }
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

    #[tokio::test]
    async fn calibrated_trigger_stale_release_and_ping_link() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        handle.commands.send(Command::Ping).await.unwrap();
        let _ = handle.events.recv().await.unwrap();
        let _ = handle.events.recv().await.unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Link { state: LinkState::NeverConnected, source: None })
        );

        collect(&mut handle, Command::Tare, [0; 4]).await;
        for (idx, ch) in [Channel::FL, Channel::FR, Channel::RL, Channel::RR]
            .into_iter()
            .enumerate()
        {
            let mut raw = [0; 4];
            raw[idx] = 10000;
            collect(
                &mut handle,
                Command::Calibrate {
                    channel: ch,
                    weight_kg: 10.0,
                },
                raw,
            )
            .await;
        }

        time::pause();
        handle
            .inputs
            .send(Input::Link { connected: true, source: Source::Simulated })
            .await
            .unwrap();
        let conn = handle.events.recv().await.unwrap();
        assert_eq!(
            serde_json::to_string(&conn).unwrap(),
            r#"{"type":"Link","state":"Connected","source":"Simulated"}"#
        );

        // 左側 42 kg（FL 18 + RL 24）、右側 18 kg（FR 8 + RR 10），左佔比 0.7
        let step_raw = [18000, 8000, 24000, 10000];
        let bytes: Vec<_> = (2000u32..=2300).step_by(100)
            .enumerate()
            .flat_map(|(i, ms)| {
                encode(&SensorFrame {
                    seq: 100 + i as u16,
                    t_ms: [ms, ms + 1, ms + 2, ms + 3],
                    raw: step_raw,
                    valid_mask: 15,
                    ..FRAME
                })
            })
            .collect();
        handle
            .inputs
            .send(Input::Serial { recv_us: 0, bytes })
            .await
            .unwrap();
        for _ in 0..4 {
            assert!(matches!(
                handle.events.recv().await,
                Some(Event::Sensor { .. })
            ));
        }
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Trigger {
                side: Side::Left,
                pressed: true,
                t_ms: 2300
            })
        );

        time::advance(std::time::Duration::from_millis(600)).await;
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Link { state: LinkState::Stale, source: Some(Source::Simulated) })
        );
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Trigger {
                side: Side::Left,
                pressed: false,
                t_ms: 2300
            })
        );

        handle.commands.send(Command::Ping).await.unwrap();
        assert!(matches!(
            handle.events.recv().await,
            Some(Event::DeviceStatus { .. })
        ));
        assert!(matches!(
            handle.events.recv().await,
            Some(Event::CalibrationStatus { .. })
        ));
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Link { state: LinkState::Stale, source: Some(Source::Simulated) })
        );

        // 有一路無效的包：只送 Sensor，不算收到資料（維持 Stale），也不判定踩踏
        let frame_at = |seq: u16, ms: u32, valid_mask: u8| {
            encode(&SensorFrame {
                seq,
                t_ms: [ms, ms + 1, ms + 2, ms + 3],
                raw: step_raw,
                valid_mask,
                ..FRAME
            })
        };
        let bytes: Vec<_> = (0..6u16)
            .flat_map(|i| frame_at(200 + i, 3000 + u32::from(i) * 20, 0x07))
            .collect();
        handle
            .inputs
            .send(Input::Serial { recv_us: 0, bytes })
            .await
            .unwrap();
        for _ in 0..6 {
            assert!(matches!(
                handle.events.recv().await,
                Some(Event::Sensor { .. })
            ));
        }
        handle
            .inputs
            .send(Input::Serial {
                recv_us: 0,
                bytes: frame_at(206, 3120, 15).to_vec(),
            })
            .await
            .unwrap();
        assert_eq!(
            handle.events.recv().await,
            Some(Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) })
        );
        assert!(matches!(
            handle.events.recv().await,
            Some(Event::Sensor { .. })
        ));

        handle
            .inputs
            .send(Input::Link { connected: false, source: Source::Simulated })
            .await
            .unwrap();
        let disc = handle.events.recv().await.unwrap();
        assert_eq!(
            serde_json::to_string(&disc).unwrap(),
            r#"{"type":"Link","state":"Disconnected","source":"Simulated"}"#
        );
    }

    #[tokio::test]
    async fn link_event_carries_the_source_of_the_latest_link_input() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        for (connected, source, state) in [
            (true, Source::Device, LinkState::Connected),
            (false, Source::Device, LinkState::Disconnected),
            (true, Source::Simulated, LinkState::Connected),
        ] {
            handle.inputs.send(Input::Link { connected, source }).await.unwrap();
            assert_eq!(
                handle.events.recv().await,
                Some(Event::Link { state, source: Some(source) })
            );
        }
    }

    #[test]
    fn link_and_trigger_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"Link","state":"NeverConnected","source":null}"#,
            r#"{"type":"Link","state":"Connected","source":"Simulated"}"#,
            r#"{"type":"Link","state":"Connected","source":"Device"}"#,
            r#"{"type":"Link","state":"Stale","source":"Simulated"}"#,
            r#"{"type":"Link","state":"Disconnected","source":"Device"}"#,
            r#"{"type":"Trigger","side":"Left","pressed":true,"t_ms":1100}"#,
            r#"{"type":"Trigger","side":"Right","pressed":false,"t_ms":1500}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json));
        }
    }

    fn repo_file(rel: &str) -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name(rel)
    }

    async fn pose_core(model: &str) -> Handle {
        let mut handle = spawn(Config {
            database_url: "sqlite::memory:".into(),
            pose_model: Some(repo_file("models").join(model)),
            pose_cpu_only: true,
            ..Config::default()
        })
        .await
        .unwrap();
        assert!(matches!(handle.events.recv().await, Some(Event::CalibrationStatus { .. })));
        add_test_user(&mut handle).await;
        handle
    }

    async fn ping_status(handle: &mut Handle) -> Event {
        handle.commands.send(Command::Ping).await.unwrap();
        let status = handle.events.recv().await.unwrap();
        let _ = handle.events.recv().await.unwrap();
        let _ = handle.events.recv().await.unwrap();
        status
    }

    #[tokio::test]
    async fn pose_thread_streams_sequential_frames_and_drops_stale_ones_without_blocking_serial() {
        let mut handle = pose_core("yolo11n-pose.onnx").await;
        let dir = repo_file("tools").join("testdata/pose");
        let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
        for (idx, (name, expected_q, has_kps)) in [
            ("full_body.jpg", PoseQuality::Valid, true),
            ("occluded.jpg", PoseQuality::UpperBody, true),
            ("empty.jpg", PoseQuality::NoPerson, false),
        ]
        .into_iter()
        .enumerate()
        {
            let id = idx as u64 + 1;
            let frame = Input::CameraFrame { capture_us: id * 1000, jpeg: read(name) };
            handle.inputs.send(frame).await.unwrap();
            match handle.events.recv().await {
                Some(Event::Pose { frame_id, capture_us, keypoints, quality, .. }) => {
                    assert_eq!((frame_id, capture_us, quality), (id, id * 1000, expected_q));
                    assert_eq!(keypoints.is_some(), has_kps);
                }
                other => panic!("expected Event::Pose, got {other:?}"),
            }
        }

        let full_jpeg = read("full_body.jpg");
        let last_id = 18u64;
        for id in 4..=last_id {
            let frame = Input::CameraFrame { capture_us: 10_000 + id, jpeg: full_jpeg.clone() };
            handle.inputs.send(frame).await.unwrap();
        }
        let serial = Input::Serial { recv_us: 20_000, bytes: encode(&FRAME).to_vec() };
        handle.inputs.send(serial).await.unwrap();

        let (mut saw_sensor, mut saw_last_pose) = (false, false);
        while !saw_last_pose {
            match handle.events.recv().await.unwrap() {
                Event::Sensor { frame, .. } if frame == FRAME => saw_sensor = true,
                Event::Pose { frame_id, .. } if frame_id == last_id => saw_last_pose = true,
                Event::Pose { .. } => {}
                other => panic!("unexpected event: {other:?}"),
            }
        }
        assert!(saw_sensor);

        match ping_status(&mut handle).await {
            Event::DeviceStatus {
                serial_inputs: 1,
                camera_inputs,
                pose_frames,
                camera_dropped,
                pose_error: None,
                pose_provider: Some(_),
                pose_provider_error: None,
            } => {
                assert_eq!(camera_inputs, last_id);
                assert!(camera_dropped > 0 && pose_frames + camera_dropped == camera_inputs);
            }
            other => panic!("unexpected DeviceStatus: {other:?}"),
        }
    }

    #[tokio::test]
    async fn missing_pose_model_reports_error_without_blocking_sensor_stream() {
        let mut handle = pose_core("missing-model.onnx").await;
        let mut has_error = false;
        for _ in 0..1_000 {
            if matches!(
                ping_status(&mut handle).await,
                Event::DeviceStatus { pose_error: Some(ref e), .. } if !e.is_empty()
            ) {
                has_error = true;
                break;
            }
            time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(has_error);

        handle.inputs.send(Input::CameraFrame { capture_us: 100, jpeg: vec![1, 2] }).await.unwrap();
        let serial = Input::Serial { recv_us: 200, bytes: encode(&FRAME).to_vec() };
        handle.inputs.send(serial).await.unwrap();
        assert!(matches!(handle.events.recv().await, Some(Event::Sensor { frame, .. }) if frame == FRAME));
    }

    #[test]
    fn pose_and_device_status_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":null,"pose_provider_error":null}"#,
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":"未設定姿態模型","pose_provider":null,"pose_provider_error":null}"#,
            r#"{"type":"Pose","frame_id":1,"capture_us":33000,"width":640,"height":480,"keypoints":[[320.0,100.0,0.9375],[328.0,92.0,0.875],[312.0,92.0,0.875],[340.0,96.0,0.75],[300.0,96.0,0.75],[360.0,150.0,0.9375],[280.0,150.0,0.9375],[380.0,220.0,0.875],[260.0,220.0,0.875],[390.0,280.0,0.875],[250.0,280.0,0.875],[345.0,290.0,0.9375],[295.0,290.0,0.9375],[350.0,380.0,0.875],[290.0,380.0,0.875],[355.0,460.0,0.875],[285.0,460.0,0.875]],"quality":"Valid","infer_ms":28}"#,
            r#"{"type":"Pose","frame_id":2,"capture_us":66000,"width":640,"height":480,"keypoints":null,"quality":"NoPerson","infer_ms":25}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json));
        }
    }

    #[test]
    fn game_commands_and_events_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"StartGame","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":null}"#,
            r#"{"type":"StartGame","user_id":"K01","difficulty":"Advanced","format":"Timed","trials":null,"duration_ms":30000,"answer_ms":4000}"#,
            r#"{"type":"PauseGame"}"#,
            r#"{"type":"ResumeGame"}"#,
            r#"{"type":"EndGame"}"#,
        ] {
            let cmd: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&cmd).unwrap(), json);
            assert!(docs.contains(json), "missing command in ui-api.md: {json}");
        }

        for json in [
            r#"{"type":"GameError","error":"按壓板未連線"}"#,
            r#"{"type":"GameState","session_id":"S1700000000000","phase":"Prompt","trial_index":1,"trials":10,"score":0,"streak":0,"remaining_ms":null,"pause_reason":null,"resumable":false}"#,
            r#"{"type":"GameState","session_id":"S1700000000000","phase":"AnomalyPaused","trial_index":2,"trials":null,"score":1,"streak":1,"remaining_ms":24500,"pause_reason":"Disconnected","resumable":false}"#,
            r#"{"type":"Prompt","session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"highlight":true,"answer_ms":6000}"#,
            r#"{"type":"Shot","session_id":"S1700000000000","trial_index":1,"side":"Left","hit":true}"#,
            r#"{"type":"TrialResult","session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"hit":true,"first_try":true,"wrong_shots":0,"first_side":"Left","prompt_at_ms":0,"first_at_ms":420,"reaction_ms":420}"#,
            r#"{"type":"SessionResult","session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}"#,
        ] {
            let ev: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&ev).unwrap(), json);
            assert!(docs.contains(json), "missing event in ui-api.md: {json}");
        }
    }

    macro_rules! session_json {
        () => {
            r#"{"session_id":"S1700000000000","user_id":"K01","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"status":"Completed","abort_reason":null,"questions":10,"hits":8,"first_try":6,"misses":2,"left_hits":4,"right_hits":4,"best_streak":4,"rt_left_ms":430.5,"rt_left_n":3,"rt_right_ms":410.0,"rt_right_n":3,"badges":["SharpGuard","SideCaptain"],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":3}"#
        };
    }

    macro_rules! trial_json {
        () => {
            r#"{"session_id":"S1700000000000","trial_index":1,"target":"Left","left_dist":2,"right_dist":6,"hit":true,"first_try":true,"wrong_shots":0,"first_side":"Left","prompt_at_ms":0,"first_at_ms":420,"reaction_ms":420}"#
        };
    }

    #[test]
    fn query_commands_and_events_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"ListUsers"}"#,
            r#"{"type":"AddUser","user_id":"K01"}"#,
            r#"{"type":"QuerySessions","user_id":"K01","from_ms":1700000000000,"to_ms":null,"difficulty":"Basic","format":null}"#,
            r#"{"type":"GetSession","session_id":"S1700000000000"}"#,
            r#"{"type":"CompareSessions","user_id":"K01","difficulty":null,"format":"Trials"}"#,
            r#"{"type":"GetPersonalBest","session_id":"S1700000000000"}"#,
            r#"{"type":"GetLeaderboard","difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000}"#,
            r#"{"type":"GetGoalBadge","user_id":"K01"}"#,
            r#"{"type":"SetGoalBadge","user_id":"K01","badge":"SharpGuard"}"#,
            r#"{"type":"SetGoalBadge","user_id":"K01","badge":null}"#,
        ] {
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&command).unwrap(), json);
            assert!(docs.contains(json), "missing command in ui-api.md: {json}");
        }
        for json in [
            r#"{"type":"Users","user_ids":["K01","K02"]}"#,
            concat!(r#"{"type":"Sessions","items":["#, session_json!(), r#"]}"#),
            r#"{"type":"Sessions","items":[]}"#,
            concat!(r#"{"type":"SessionDetail","result":"#, session_json!(), r#","trials":["#, trial_json!(), r#"]}"#),
            concat!(r#"{"type":"Comparable","groups":[{"difficulty":"Basic","format":"Trials","trials":10,"duration_ms":null,"answer_ms":6000,"items":["#, session_json!(), r#"]}]}"#),
            concat!(r#"{"type":"PersonalBest","session_id":"S1700000000000","best":"#, session_json!(), r#"}"#),
            r#"{"type":"PersonalBest","session_id":"S1700000000000","best":null}"#,
            concat!(r#"{"type":"Leaderboard","items":[{"rank":1,"user_id":"K01","result":"#, session_json!(), r#"}]}"#),
            r#"{"type":"GoalBadge","user_id":"K01","badge":"SharpGuard"}"#,
            r#"{"type":"GoalBadge","user_id":"K01","badge":null}"#,
            r#"{"type":"QueryError","request":"SaveSession","error":"無法儲存場次"}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json), "missing event in ui-api.md: {json}");
        }
    }

    async fn ask(handle: &mut Handle, command: Command) -> Event {
        handle.commands.send(command).await.unwrap();
        handle.events.recv().await.unwrap()
    }

    fn query_error(request: &str, error: &str) -> Event {
        Event::QueryError { request: request.into(), error: error.into() }
    }

    #[tokio::test]
    async fn query_commands_work_through_the_core() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        let add = |user_id: &str| Command::AddUser { user_id: user_id.into() };
        assert_eq!(
            ask(&mut handle, add("K02")).await,
            Event::Users { user_ids: vec!["K01".into(), "K02".into()] }
        );
        assert_eq!(ask(&mut handle, add("K02")).await, query_error("AddUser", "這個代號已經存在"));
        assert!(matches!(ask(&mut handle, add("bad id")).await, Event::QueryError { request, .. } if request == "AddUser"));
        assert_eq!(
            ask(&mut handle, Command::ListUsers).await,
            Event::Users { user_ids: vec!["K01".into(), "K02".into()] }
        );
        let badge = |badge: Option<&str>| Command::SetGoalBadge { user_id: "K01".into(), badge: badge.map(Into::into) };
        let get = Command::GetGoalBadge { user_id: "K01".into() };
        assert_eq!(ask(&mut handle, get).await, Event::GoalBadge { user_id: "K01".into(), badge: None });
        assert_eq!(
            ask(&mut handle, badge(Some("SideCaptain"))).await,
            Event::GoalBadge { user_id: "K01".into(), badge: Some("SideCaptain".into()) }
        );
        assert_eq!(ask(&mut handle, badge(Some("Nope"))).await, query_error("SetGoalBadge", "不認得這個徽章"));
        assert_eq!(
            ask(&mut handle, Command::GetGoalBadge { user_id: "K99".into() }).await,
            query_error("GetGoalBadge", "找不到這個代號")
        );
        assert_eq!(
            ask(&mut handle, Command::QuerySessions { user_id: "K01".into(), from_ms: None, to_ms: None, difficulty: None, format: None }).await,
            Event::Sessions { items: Vec::new() }
        );
        assert_eq!(
            ask(&mut handle, Command::CompareSessions { user_id: "K01".into(), difficulty: None, format: None }).await,
            Event::Comparable { groups: Vec::new() }
        );
        assert_eq!(
            ask(&mut handle, Command::GetLeaderboard { difficulty: Difficulty::Basic, format: Format::Trials, trials: Some(10), duration_ms: None, answer_ms: 6000 }).await,
            Event::Leaderboard { items: Vec::new() }
        );
        for (request, command) in [
            ("GetSession", Command::GetSession { session_id: "S0".into() }),
            ("GetPersonalBest", Command::GetPersonalBest { session_id: "S0".into() }),
        ] {
            assert_eq!(ask(&mut handle, command).await, query_error(request, "找不到這個場次"));
        }
    }

    #[tokio::test]
    async fn start_game_rejects_an_unknown_user_id() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        let Command::StartGame { difficulty, format, trials, duration_ms, answer_ms, .. } = start_cmd(Some(2), Some(2000)) else {
            unreachable!()
        };
        let command = Command::StartGame { user_id: "K99".into(), difficulty, format, trials, duration_ms, answer_ms };
        assert_eq!(ask(&mut handle, command).await, Event::GameError { error: "找不到這個使用者代號".into() });
    }

    fn finished(db_user: &str, status: SessionStatus) -> (Vec<TrialResult>, Vec<GameOutput>) {
        let config = GameConfig::from_params(game::StartParams {
            user_id: db_user.into(),
            difficulty: Difficulty::Basic,
            format: Format::Trials,
            trials: Some(2),
            duration_ms: None,
            answer_ms: None,
        })
        .unwrap();
        let session_id = format!("S{}", status as u8);
        let trials = vec![TrialResult {
            session_id: session_id.clone(),
            trial_index: 1,
            target: Side::Left,
            left_dist: 2,
            right_dist: 6,
            hit: true,
            first_try: true,
            wrong_shots: 0,
            first_side: Some(Side::Left),
            prompt_at_ms: 0,
            first_at_ms: Some(400),
            reaction_ms: Some(400),
        }];
        let result = game::summarize(session_id, &config, status, None, &trials);
        (trials, vec![GameOutput::SessionResult(result)])
    }

    #[tokio::test]
    async fn garden_rookie_goes_to_the_first_completed_session_only() {
        let db = store::connect("sqlite::memory:", false).await.unwrap();
        store::add_user(&db, "K01").await.unwrap();
        let badges = |outs: &[GameOutput]| match &outs[0] {
            GameOutput::SessionResult(result) => result.badges.clone(),
            _ => unreachable!(),
        };
        // 之前只有提前結束的場次：這場完成的仍算第一場，提前結束的自己不拿徽章。
        let (trials, mut aborted) = finished("K01", SessionStatus::Aborted);
        assert_eq!(save_finished(&db, &trials, None, &mut aborted).await, None);
        assert!(badges(&aborted).is_empty());
        let (mut trials, mut first) = finished("K01", SessionStatus::Completed);
        trials[0].session_id = "S0".into();
        if let GameOutput::SessionResult(result) = &mut first[0] {
            result.session_id = "S0".into();
        }
        assert_eq!(save_finished(&db, &trials, None, &mut first).await, None);
        assert_eq!(badges(&first), ["GardenRookie"]);
        // 第二場完成的不再給。
        let (mut trials, mut second) = finished("K01", SessionStatus::Completed);
        trials[0].session_id = "S9".into();
        if let GameOutput::SessionResult(result) = &mut second[0] {
            result.session_id = "S9".into();
        }
        assert_eq!(save_finished(&db, &trials, None, &mut second).await, None);
        assert!(badges(&second).is_empty());
        // 存進去的跟送出去的一致。
        let (stored, _) = store::get_session(&db, "S0").await.unwrap();
        assert_eq!(stored.badges, ["GardenRookie"]);
    }

    #[tokio::test]
    async fn save_failure_reports_query_error_and_keeps_the_result() {
        let db = store::connect("sqlite::memory:", false).await.unwrap();
        let (trials, mut outs) = finished("K77", SessionStatus::Completed);
        let error = save_finished(&db, &trials, None, &mut outs).await;
        assert!(matches!(error, Some(Event::QueryError { request, .. }) if request == "SaveSession"));
        // 沒存下來就不加徽章也不影響送出的結果；結果仍在，由呼叫端照常送出。
        assert!(matches!(&outs[0], GameOutput::SessionResult(result) if result.user_id == "K77" && result.badges.is_empty()));
        assert!(store::query_sessions(&db, "K77", None, None, None, None).await.unwrap().is_empty());
    }

    async fn calibrate_all_four(handle: &mut Handle) {
        collect(handle, Command::Tare, [0; 4]).await;
        for (idx, ch) in [Channel::FL, Channel::FR, Channel::RL, Channel::RR]
            .into_iter()
            .enumerate()
        {
            let mut raw = [0; 4];
            raw[idx] = 10000;
            collect(
                handle,
                Command::Calibrate {
                    channel: ch,
                    weight_kg: 10.0,
                },
                raw,
            )
            .await;
        }
    }

    fn start_cmd(trials: Option<u32>, answer_ms: Option<u32>) -> Command {
        Command::StartGame {
            user_id: "K01".into(),
            difficulty: Difficulty::Basic,
            format: Format::Trials,
            trials,
            duration_ms: None,
            answer_ms,
        }
    }

    async fn recv_non_sensor(handle: &mut Handle) -> Event {
        loop {
            match handle.events.recv().await.unwrap() {
                Event::Sensor { .. } | Event::Pose { .. } => {}
                other => return other,
            }
        }
    }

    #[tokio::test]
    async fn rhythm_saves_score_combo_and_treadle_csv_for_selected_user() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        calibrate_all_four(&mut handle).await;
        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, .. }));
        assert_eq!(ask(&mut handle, Command::SetRhythmInput { enabled: true }).await, Event::RhythmInput { enabled: true });
        let session_id = match ask(&mut handle, Command::StartRhythmSession { user_id: "K01".into() }).await {
            Event::RhythmSessionStarted { session_id } => session_id,
            event => panic!("expected rhythm session, got {event:?}"),
        };

        let frame = SensorFrame { raw: [1000, 2000, 3000, 4000], valid_mask: 15, ..FRAME };
        handle.inputs.send(Input::Serial { recv_us: 0, bytes: encode(&frame).to_vec() }).await.unwrap();
        assert!(matches!(handle.events.recv().await, Some(Event::Sensor { .. })));
        let saved = match ask(&mut handle, Command::FinishRhythmSession {
            session_id: session_id.clone(),
            summary: RhythmSummary {
                elapsed_ms: 4200,
                left_hits: 2,
                right_hits: 1,
                misses: 5,
                best_streak: 2,
                closed: false,
            },
        }).await {
            Event::RhythmSessionFinished { result } => result,
            event => panic!("expected saved rhythm session, got {event:?}"),
        };
        assert_eq!(saved.session_id, session_id);
        assert_eq!(saved.score, Some(300));
        assert_eq!(saved.best_streak, 2);
        assert_eq!(saved.status, SessionStatus::Completed);
        assert_eq!(saved.duration_ms, Some(4200));
        assert_eq!(ask(&mut handle, Command::QuerySessions {
            user_id: "K01".into(),
            from_ms: None,
            to_ms: None,
            difficulty: Some(Difficulty::Infinite),
            format: Some(Format::Endless),
        }).await, Event::Sessions { items: vec![saved.clone()] });
        assert_eq!(ask(&mut handle, Command::GetSession { session_id: session_id.clone() }).await,
            Event::SessionDetail { result: saved, trials: vec![] });
        assert!(matches!(ask(&mut handle, Command::GetSessionRecording { session_id }).await,
            Event::SessionRecording { csv: Some(csv), .. }
            if csv.contains(",1000,2000,3000,4000,1.00000,2.00000,3.00000,4.00000,")
                && csv.contains(",unavailable,,")
                && csv.lines().next().unwrap().ends_with(",session_score,best_combo")
                && csv.lines().last().unwrap().ends_with(",300,2")));
    }

    #[tokio::test]
    async fn start_game_checks_treadle_and_calibration_with_or_without_camera() {
        // 按壓板連線與校正檢查使用無姿態模型的核心。
        let (mut no_pose, _) = test_core("sqlite::memory:".into()).await;
        // 沒有遊戲時送暫停 → 沒有進行中的遊戲
        no_pose.commands.send(Command::PauseGame).await.unwrap();
        assert_eq!(
            no_pose.events.recv().await,
            Some(Event::GameError { error: "沒有進行中的遊戲".into() })
        );
        // 參數錯誤優先於開局條件
        no_pose.commands.send(start_cmd(Some(3), None)).await.unwrap();
        assert!(matches!(no_pose.events.recv().await, Some(Event::GameError { .. })));

        // 條件 2：按壓板未連線
        no_pose.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert_eq!(
            no_pose.events.recv().await,
            Some(Event::GameError { error: "按壓板未連線".into() })
        );

        // 條件 3：已連線但尚未校正
        no_pose.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        assert_eq!(no_pose.events.recv().await, Some(Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) }));
        no_pose.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert_eq!(
            no_pose.events.recv().await,
            Some(Event::GameError { error: "尚未校正".into() })
        );

        calibrate_all_four(&mut no_pose).await;
        let keepalive = encode(&SensorFrame { seq: 50, t_ms: [2000; 4], raw: [15000; 4], valid_mask: 15, ..FRAME });
        no_pose.inputs.send(Input::Serial { recv_us: 0, bytes: keepalive.to_vec() }).await.unwrap();
        no_pose.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        let session_id = match recv_non_sensor(&mut no_pose).await {
            Event::GameState { session_id, phase: GamePhase::Prompt, .. } => session_id,
            event => panic!("expected a game without a camera, got {event:?}"),
        };
        assert!(matches!(recv_non_sensor(&mut no_pose).await, Event::Prompt { .. }));
        no_pose.inputs.send(Input::Serial { recv_us: 0, bytes: keepalive.to_vec() }).await.unwrap();
        assert!(matches!(no_pose.events.recv().await, Some(Event::Sensor { .. })));
        no_pose.commands.send(Command::EndGame).await.unwrap();
        loop {
            if matches!(recv_non_sensor(&mut no_pose).await, Event::SessionResult(_)) { break; }
        }
        no_pose.commands.send(Command::GetSessionRecording { session_id: session_id.clone() }).await.unwrap();
        let event = recv_non_sensor(&mut no_pose).await;
        assert!(matches!(event, Event::SessionRecording { session_id: saved, csv: Some(ref csv) }
            if saved == session_id && csv.contains(",15000,15000,15000,15000,") && csv.contains(",unavailable,,")));

        // 遊戲也可以在有鏡頭但未偵測到人的情況下開始。
        let mut handle = pose_core("yolo11n-pose.onnx").await;
        calibrate_all_four(&mut handle).await;
        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        assert_eq!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) });
        let dir = repo_file("tools").join("testdata/pose");
        let empty_jpg = std::fs::read(dir.join("empty.jpg")).unwrap();
        handle.inputs.send(Input::CameraFrame { capture_us: 1000, jpeg: empty_jpg }).await.unwrap();
        loop {
            if matches!(handle.events.recv().await.unwrap(), Event::Pose { quality: PoseQuality::NoPerson, .. }) {
                break;
            }
        }
        let press_left: Vec<_> = (0..7u16)
            .flat_map(|i| {
                let ms = 3000 + u32::from(i) * 100;
                encode(&SensorFrame {
                    seq: 80 + i,
                    t_ms: [ms, ms + 1, ms + 2, ms + 3],
                    raw: [18000, 8000, 24000, 10000],
                    valid_mask: 15,
                    ..FRAME
                })
            })
            .collect();
        handle.inputs.send(Input::Serial { recv_us: 0, bytes: press_left }).await.unwrap();
        loop {
            if matches!(recv_non_sensor(&mut handle).await, Event::Trigger { side: Side::Left, pressed: true, .. }) {
                break;
            }
        }

        handle.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::WaitCenter, trial_index: 0, .. }
        ));

        // 條件 1：遊戲進行中重複送 StartGame
        handle.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert_eq!(
            recv_non_sensor(&mut handle).await,
            Event::GameError { error: "遊戲進行中".into() }
        );
    }

    #[tokio::test]
    async fn full_two_trial_game_with_real_pose_and_link_disconnect_anomaly() {
        let mut handle = pose_core("yolo11n-pose.onnx").await;
        calibrate_all_four(&mut handle).await;

        let full_jpg = std::fs::read(repo_file("tools").join("testdata/pose/full_body.jpg")).unwrap();
        let cam_inputs = handle.inputs.clone();
        let cam_jpg = full_jpg.clone();
        let cam_task = tokio::spawn(async move {
            let mut id = 1u64;
            loop {
                if cam_inputs
                    .send(Input::CameraFrame {
                        capture_us: id * 150_000,
                        jpeg: cam_jpg.clone(),
                    })
                    .await
                    .is_err()
                {
                    break;
                }
                id += 1;
                time::sleep(Duration::from_millis(150)).await;
            }
        });

        // 等第一幀 Valid Pose 完成後再接上按壓板並開局，避免等推論時按壓板逾時變 Stale
        loop {
            if matches!(handle.events.recv().await.unwrap(), Event::Pose { quality: PoseQuality::Valid, .. }) {
                break;
            }
        }
        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        loop {
            if matches!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) }) {
                break;
            }
        }

        let mut seq = 200u16;
        let mut board_ms = 5000u32;
        let send_burst = |inputs: mpsc::Sender<Input>, seq: &mut u16, board_ms: &mut u32, raw: [i32; 4], n: usize| {
            let bytes: Vec<_> = (0..n)
                .flat_map(|_| {
                    *seq = seq.wrapping_add(1);
                    *board_ms = board_ms.wrapping_add(100);
                    let ms = *board_ms;
                    encode(&SensorFrame {
                        seq: *seq,
                        t_ms: [ms, ms + 1, ms + 2, ms + 3],
                        raw,
                        valid_mask: 15,
                        ..FRAME
                    })
                })
                .collect();
            async move {
                inputs.send(Input::Serial { recv_us: 0, bytes }).await.unwrap();
            }
        };
        let raw_for = |side: Option<Side>| match side {
            Some(Side::Left) => [18000, 8000, 24000, 10000],
            Some(Side::Right) => [8000, 18000, 10000, 24000],
            None => [15000, 15000, 15000, 15000],
        };

        send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(None), 2).await;
        handle.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();

        // 第 1 題出題：GameState(Prompt, 1) -> Prompt(1)
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::Prompt, trial_index: 1, trials: Some(2), .. }
        ));
        let target1 = match recv_non_sensor(&mut handle).await {
            Event::Prompt { trial_index: 1, target, answer_ms: 2000, .. } => target,
            other => panic!("expected Prompt 1, got {other:?}"),
        };

        // 踩下目標側並放開：Trigger(true) -> Shot(hit: true) -> TrialResult(1) -> GameState(Feedback) -> Trigger(false)
        send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(Some(target1)), 7).await;
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::Trigger { side, pressed: true, .. } if side == target1
        ));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::Shot { trial_index: 1, side, hit: true, .. } if side == target1
        ));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::TrialResult(TrialResult { trial_index: 1, hit: true, first_try: true, .. })
        ));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::Feedback, trial_index: 1, score: 1, .. }
        ));
        send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(None), 6).await;
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::Trigger { side, pressed: false, .. } if side == target1
        ));

        // Feedback 1 秒期間定期送中立封包避免按壓板逾時，直到第 2 題出題
        let target2 = loop {
            tokio::select! {
                ev = recv_non_sensor(&mut handle) => match ev {
                    Event::GameState { phase: GamePhase::Prompt, trial_index: 2, .. } => {}
                    Event::Prompt { trial_index: 2, target, .. } => break target,
                    other => panic!("unexpected event waiting for Prompt 2: {other:?}"),
                },
                _ = time::sleep(Duration::from_millis(120)) => {
                    send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(None), 2).await;
                }
            }
        };

        // 第 2 題中途斷線 → AnomalyPaused (Disconnected)，恢復並 ResumeGame 後重出第 2 題並完成整局
        handle.inputs.send(Input::Link { connected: false, source: Source::Simulated }).await.unwrap();
        assert_eq!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Disconnected, source: Some(Source::Simulated) });
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState {
                phase: GamePhase::AnomalyPaused,
                pause_reason: Some(PauseReason::Disconnected),
                resumable: false,
                ..
            }
        ));

        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        assert_eq!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) });
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::AnomalyPaused, resumable: true, .. }
        ));
        send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(None), 2).await;
        handle.commands.send(Command::ResumeGame).await.unwrap();
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::Prompt, trial_index: 2, .. }
        ));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::Prompt { trial_index: 2, target, .. } if target == target2
        ));

        send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(Some(target2)), 7).await;
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::Trigger { pressed: true, .. }));
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::Shot { trial_index: 2, hit: true, .. }));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::TrialResult(TrialResult { trial_index: 2, hit: true, .. })
        ));
        assert!(matches!(
            recv_non_sensor(&mut handle).await,
            Event::GameState { phase: GamePhase::Feedback, score: 2, .. }
        ));

        // 最後一題 Feedback 1 秒後結束並送 SessionResult
        let mut saw_finished = false;
        let finished = loop {
            tokio::select! {
                ev = recv_non_sensor(&mut handle) => match ev {
                    Event::GameState { phase: GamePhase::Finished, score: 2, .. } => saw_finished = true,
                    Event::SessionResult(res) => {
                        assert!(saw_finished);
                        assert_eq!(res.status, SessionStatus::Completed);
                        assert_eq!((res.questions, res.hits, res.first_try, res.misses), (2, 2, 2, 0));
                        assert!(res.started_at_ms > 1_600_000_000_000);
                        assert_eq!(res.source, Source::Simulated);
                        assert_eq!(res.calibration_version, Some(5));
                        assert_eq!(res.badges, ["GardenRookie"]);
                        break res;
                    }
                    Event::Trigger { .. } => {}
                    other => panic!("unexpected event finishing game: {other:?}"),
                },
                _ = time::sleep(Duration::from_millis(120)) => {
                    send_burst(handle.inputs.clone(), &mut seq, &mut board_ms, raw_for(None), 2).await;
                }
            }
        };
        // 結果已先存進資料庫：查回來跟送出的一致。
        handle.commands.send(Command::GetSession { session_id: finished.session_id.clone() }).await.unwrap();
        loop {
            match recv_non_sensor(&mut handle).await {
                Event::SessionDetail { result, trials } => {
                    assert_eq!(result, finished);
                    assert_eq!(trials.len(), 2);
                    break;
                }
                Event::Trigger { .. } | Event::Link { .. } => {}
                other => panic!("unexpected event after game: {other:?}"),
            }
        }
        cam_task.abort();
    }

    fn spawn_valid_pose_stream(inputs: mpsc::Sender<Input>) -> tokio::task::JoinHandle<()> {
        let full_jpg = std::fs::read(repo_file("tools").join("testdata/pose/full_body.jpg")).unwrap();
        tokio::spawn(async move {
            for id in 2u64.. {
                let frame = Input::CameraFrame { capture_us: id * 150_000, jpeg: full_jpg.clone() };
                if inputs.send(frame).await.is_err() {
                    break;
                }
                time::sleep(Duration::from_millis(150)).await;
            }
        })
    }

    #[tokio::test]
    async fn start_game_succeeds_after_non_fatal_pose_error_when_pose_worker_alive() {
        let mut handle = pose_core("yolo11n-pose.onnx").await;
        calibrate_all_four(&mut handle).await;
        let bad = Input::CameraFrame { capture_us: 100, jpeg: vec![0xff, 0xd8, 0x00] };
        handle.inputs.send(bad).await.unwrap();
        let mut saw_pose_err = false;
        for _ in 0..200 {
            if matches!(ping_status(&mut handle).await, Event::DeviceStatus { pose_error: Some(_), .. }) {
                saw_pose_err = true;
                break;
            }
            time::sleep(Duration::from_millis(15)).await;
        }
        assert!(saw_pose_err);

        let cam_task = spawn_valid_pose_stream(handle.inputs.clone());
        while !matches!(handle.events.recv().await.unwrap(), Event::Pose { quality: PoseQuality::Valid, .. }) {}
        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        while !matches!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) }) {}
        handle.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::GameState { phase: GamePhase::Prompt, trial_index: 1, .. }));
        cam_task.abort();
    }

    #[tokio::test]
    async fn disconnect_releases_mirrored_trigger_so_start_game_issues_prompt() {
        let mut handle = pose_core("yolo11n-pose.onnx").await;
        calibrate_all_four(&mut handle).await;
        let cam_task = spawn_valid_pose_stream(handle.inputs.clone());
        while !matches!(handle.events.recv().await.unwrap(), Event::Pose { quality: PoseQuality::Valid, .. }) {}
        handle.inputs.send(Input::Link { connected: true, source: Source::Simulated }).await.unwrap();
        while !matches!(recv_non_sensor(&mut handle).await, Event::Link { state: LinkState::Connected, source: Some(Source::Simulated) }) {}

        let press_left: Vec<_> = (0..7u16)
            .flat_map(|i| encode(&SensorFrame { seq: 90 + i, t_ms: [3000 + u32::from(i) * 100; 4], raw: [18000, 8000, 24000, 10000], valid_mask: 15, ..FRAME }))
            .collect();
        handle.inputs.send(Input::Serial { recv_us: 0, bytes: press_left }).await.unwrap();
        while !matches!(recv_non_sensor(&mut handle).await, Event::Trigger { side: Side::Left, pressed: true, .. }) {}

        for (connected, expected) in [(false, LinkState::Disconnected), (true, LinkState::Connected)] {
            handle.inputs.send(Input::Link { connected, source: Source::Simulated }).await.unwrap();
            while !matches!(recv_non_sensor(&mut handle).await, Event::Link { state, .. } if state == expected) {}
        }
        handle.commands.send(start_cmd(Some(2), Some(2000))).await.unwrap();
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::GameState { phase: GamePhase::Prompt, trial_index: 1, .. }));
        assert!(matches!(recv_non_sensor(&mut handle).await, Event::Prompt { trial_index: 1, .. }));
        cam_task.abort();
    }

    #[tokio::test]
    async fn request_shutdown_without_game_reports_inactive() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        handle.commands.send(Command::RequestShutdown).await.unwrap();
        let event = handle.events.recv().await.unwrap();
        let expected = r#"{"type":"ShutdownRequested","active":false}"#;
        assert_eq!(serde_json::to_string(&event).unwrap(), expected);
        assert!(include_str!("../../docs/ui-api.md").contains(expected));
        handle.commands.send(Command::StopCore).await.unwrap();
    }

    #[tokio::test]
    async fn commands_after_shutdown_emit_no_events_and_do_not_change_users() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("t25-{}-{nonce}.sqlite", std::process::id()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        let (mut handle, _) = test_core(url.clone()).await;
        handle.commands.send(Command::Shutdown).await.unwrap();
        assert_eq!(handle.events.recv().await, Some(Event::ShutdownReady));
        for command in [
            Command::Ping,
            Command::RequestShutdown,
            Command::AddUser { user_id: "K02".into() },
            Command::ListUsers,
        ] {
            handle.commands.send(command).await.unwrap();
        }
        // StopCore 位於同一個 FIFO，通道關閉表示前面的指令均已處理。
        handle.commands.send(Command::StopCore).await.unwrap();
        assert_eq!(time::timeout(Duration::from_secs(2), handle.events.recv()).await.unwrap(), None);
        let db = store::connect(&url, true).await.unwrap();
        assert_eq!(store::list_users(&db).await.unwrap(), vec!["K01".to_string()]);
        db.close().await;
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn shutdown_saves_active_and_paused_games_as_app_closed() {
        for pause in [None, Some(GameInput::Pause), Some(GameInput::Link(LinkState::Disconnected))] {
            let db = store::connect("sqlite::memory:", true).await.unwrap();
            store::add_user(&db, "K01").await.unwrap();
            let config = GameConfig::from_params(StartParams {
                user_id: "K01".into(), difficulty: Difficulty::Basic, format: Format::Trials,
                trials: Some(2), duration_ms: None, answer_ms: None,
            }).unwrap();
            let (mut game, _) = GameSession::start("S23".into(), config, 23, 0, (true, false));
            if let Some(input) = pause { game.step(0, input); }
            let mut state = StreamState::new(None, None, db.clone());
            state.game = Some(game);
            state.game_meta = Some(GameMeta {
                started_at_ms: 1700000000000, source: Source::Simulated,
                calibration_version: None, trials: vec![],
                recording: recording::SessionRecording::new(Instant::now()),
            });
            let mut calibration = CalibrationState { db: db.clone(), current: None, active: None };
            let (_, mut inputs) = mpsc::channel(1);
            let (_, mut poses) = mpsc::channel(1);
            let (events, mut rx) = mpsc::channel(16);
            handle_command(Command::RequestShutdown, &mut state, &mut calibration, &mut inputs, &mut poses, &events).await.unwrap();
            assert_eq!(rx.recv().await, Some(Event::ShutdownRequested { active: true }));
            handle_command(Command::Shutdown, &mut state, &mut calibration, &mut inputs, &mut poses, &events).await.unwrap();
            let mut result = None;
            while let Some(event) = rx.recv().await {
                match event {
                    Event::SessionResult(value) => result = Some(value),
                    Event::ShutdownReady => break,
                    Event::QueryError { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
            let result = result.unwrap();
            let expected = r#"{"type":"SessionResult","session_id":"S23","user_id":"K01","difficulty":"Basic","format":"Trials","trials":2,"duration_ms":null,"answer_ms":6000,"status":"Aborted","abort_reason":"AppClosed","questions":0,"hits":0,"first_try":0,"misses":0,"left_hits":0,"right_hits":0,"best_streak":0,"rt_left_ms":null,"rt_left_n":0,"rt_right_ms":null,"rt_right_n":0,"badges":[],"started_at_ms":1700000000000,"source":"Simulated","calibration_version":null}"#;
            assert_eq!(serde_json::to_string(&Event::SessionResult(result.clone())).unwrap(), expected);
            assert!(include_str!("../../docs/ui-api.md").contains(expected));
            let saved = store::query_sessions(&db, "K01", None, None, None, None).await.unwrap();
            assert_eq!(saved, vec![result]);
        }
    }

    #[tokio::test]
    async fn shutdown_cancel_resumes_same_question_without_counting_wait_as_misses() {
        let db = store::connect("sqlite::memory:", true).await.unwrap();
        let config = GameConfig::from_params(StartParams {
            user_id: "K01".into(), difficulty: Difficulty::Basic, format: Format::Timed,
            trials: None, duration_ms: Some(30000), answer_ms: None,
        }).unwrap();
        let (game, initial) = GameSession::start("S24".into(), config, 24, 0, (false, false));
        let target = initial.iter().find_map(|out| match out {
            GameOutput::Prompt { target, .. } => Some(*target),
            _ => None,
        }).unwrap();
        let mut state = StreamState::new(None, None, db.clone());
        state.game = Some(game);
        state.game_meta = Some(GameMeta {
            started_at_ms: 1700000000000, source: Source::Simulated,
            calibration_version: None, trials: vec![],
            recording: recording::SessionRecording::new(Instant::now()),
        });
        let mut calibration = CalibrationState { db, current: None, active: None };
        let (_, mut inputs) = mpsc::channel(1);
        let (_, mut poses) = mpsc::channel(1);
        let (events, mut rx) = mpsc::channel(32);
        handle_command(Command::RequestShutdown, &mut state, &mut calibration, &mut inputs, &mut poses, &events).await.unwrap();
        assert_eq!(rx.recv().await, Some(Event::ShutdownRequested { active: true }));
        handle_command(Command::PauseGame, &mut state, &mut calibration, &mut inputs, &mut poses, &events).await.unwrap();
        let remaining = match rx.recv().await.unwrap() {
            Event::GameState { phase: GamePhase::Paused, trial_index: 1, remaining_ms, resumable: true, .. } => remaining_ms,
            event => panic!("{event:?}"),
        };
        // 模擬確認框等待 20 秒，不能記漏擊或消耗局長。
        for ms in (500..=20000).step_by(500) {
            step_game_at(&mut state, &events, ms, GameInput::Timeout).await.unwrap();
        }
        assert!(rx.try_recv().is_err());
        assert!(state.game_meta.as_ref().unwrap().trials.is_empty());
        // 取消不送 Shutdown；讓接線時鐘前進到等待結束，再沿用 ResumeGame。
        state.origin = Instant::now() - Duration::from_millis(20000);
        handle_command(Command::ResumeGame, &mut state, &mut calibration, &mut inputs, &mut poses, &events).await.unwrap();
        assert!(matches!(rx.recv().await.unwrap(), Event::GameState {
            phase: GamePhase::Prompt, trial_index: 1, remaining_ms, ..
        } if remaining_ms == remaining));
        assert!(matches!(rx.recv().await.unwrap(), Event::Prompt {
            trial_index: 1, target: resumed_target, answer_ms: 6000, ..
        } if resumed_target == target));
        step_game_at(&mut state, &events, 25999, GameInput::Timeout).await.unwrap();
        assert!(rx.try_recv().is_err());
        assert!(state.game_meta.as_ref().unwrap().trials.is_empty());
        assert!(state.game.is_some());
    }

    #[test]
    fn shutdown_json_matches_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [r#"{"type":"RequestShutdown"}"#, r#"{"type":"Shutdown"}"#, r#"{"type":"StopCore"}"#] {
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&command).unwrap(), json);
            assert!(docs.contains(json));
        }
        for json in [r#"{"type":"ShutdownRequested","active":true}"#, r#"{"type":"ShutdownRequested","active":false}"#, r#"{"type":"ShutdownReady"}"#] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json));
        }
    }

    #[test]
    fn staff_commands_and_events_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"ListStaff"}"#,
            r#"{"type":"ListGrantedUsers","staff_id":"T01"}"#,
        ] {
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&command).unwrap(), json);
            assert!(docs.contains(json), "missing command in ui-api.md: {json}");
        }
        for json in [
            r#"{"type":"Staff","items":[{"staff_id":"T01","name":"林治療師"},{"staff_id":"T02","name":"陳老師"}]}"#,
            r#"{"type":"Users","user_ids":["K01","K02"]}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json), "missing event in ui-api.md: {json}");
        }
    }

    #[tokio::test]
    async fn staff_and_granted_users_commands_work_through_the_core() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        assert_eq!(
            ask(&mut handle, Command::ListStaff).await,
            Event::Staff {
                items: vec![
                    StaffMember { staff_id: "T01".into(), name: "林治療師".into() },
                    StaffMember { staff_id: "T02".into(), name: "陳老師".into() },
                ],
            }
        );
        assert_eq!(
            ask(&mut handle, Command::ListGrantedUsers { staff_id: "T01".into() }).await,
            Event::Users { user_ids: vec!["K01".into(), "K02".into()] }
        );
        assert_eq!(
            ask(&mut handle, Command::ListGrantedUsers { staff_id: "T02".into() }).await,
            Event::Users { user_ids: vec!["K02".into(), "K03".into()] }
        );
        assert_eq!(
            ask(&mut handle, Command::ListGrantedUsers { staff_id: "T99".into() }).await,
            query_error("ListGrantedUsers", "找不到這位人員")
        );
    }

    const DRAFT_JSON: &str = r#"{"type":"Draft","request_id":"r1","draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Pending","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[],"forbidden_terms":[]}}"#;

    #[test]
    fn draft_commands_and_events_json_match_the_contract() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"GenerateDraft","request_id":"r1","staff_id":"T01","user_id":"K01","session_ids":["S_DEMO_1","S_DEMO_2"],"from_ms":null,"to_ms":null,"question":"請整理這兩次的命中題數"}"#,
            r#"{"type":"GenerateDraft","request_id":"r2","staff_id":"T01","user_id":"K01","session_ids":null,"from_ms":1765000000000,"to_ms":null,"question":"整理這週的紀錄"}"#,
            r#"{"type":"ReviewDraft","draft_id":"D1765400000000-000000001","staff_id":"T01","edited_text":null,"approve":true}"#,
            r#"{"type":"ReviewDraft","draft_id":"D1765400000000-000000001","staff_id":"T01","edited_text":"修改後的文字","approve":false}"#,
            r#"{"type":"ListDrafts","user_id":"K01","staff_id":"T01"}"#,
            r#"{"type":"GetDraft","draft_id":"D1765400000000-000000001","staff_id":"T01"}"#,
        ] {
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&command).unwrap(), json);
            assert!(docs.contains(json), "missing command in ui-api.md: {json}");
        }
        for json in [
            DRAFT_JSON,
            r#"{"type":"Draft","request_id":null,"draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Approved","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[{"staff_id":"T01","edited_text":null,"approved":true,"at_ms":1765400100000}],"forbidden_terms":[]}}"#,
            r#"{"type":"Drafts","items":[]}"#,
            r#"{"type":"DraftError","request_id":"r1","error":"無存取權"}"#,
            r#"{"type":"DraftError","request_id":"r1","error":"LLM 服務尚未設定"}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json), "missing event in ui-api.md: {json}");
        }
    }

    #[test]
    fn rejected_draft_json_matches_the_contract() {
        let expected = r#"{"type":"Draft","request_id":null,"draft":{"draft_id":"D1765400000000-000000001","user_id":"K01","staff_id":"T01","status":"Rejected","question":"請整理這兩次的命中題數","used_sessions":["S1"],"text":"S1 命中 4 題","facts":[{"name":"命中題數","value":4.0,"unit":"題","session_id":"S1","questions":6}],"limits":[],"unverified_numbers":[],"model":"claude-code-main","notice":"草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷","created_at_ms":1765400000000,"reviews":[{"staff_id":"T01","edited_text":"請重新核對引用場次","approved":false,"at_ms":1765400100000}],"forbidden_terms":[]}}"#;
        let event: Event = serde_json::from_str(expected).unwrap();
        assert!(matches!(&event, Event::Draft { request_id: None, draft } if draft.status == summary::DraftStatus::Rejected));
        assert_eq!(serde_json::to_string(&event).unwrap(), expected);
        assert!(include_str!("../../docs/ui-api.md").contains(expected));
    }

    fn generate_cmd(request_id: &str, staff_id: &str, session_ids: Option<Vec<String>>, from_ms: Option<i64>) -> Command {
        Command::GenerateDraft {
            request_id: request_id.into(), staff_id: staff_id.into(), user_id: "K01".into(),
            session_ids, from_ms, to_ms: None, question: agent::DEMO_QUESTION.into(),
        }
    }

    async fn recv_draft_result(handle: &mut Handle) -> Event {
        loop {
            match handle.events.recv().await.unwrap() {
                e @ (Event::Draft { .. } | Event::DraftError { .. }) => return e,
                _ => {}
            }
        }
    }

    #[tokio::test]
    async fn draft_commands_without_llm_config_return_errors() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        handle.commands.send(generate_cmd("r1", "T01", None, None)).await.unwrap();
        assert_eq!(
            recv_draft_result(&mut handle).await,
            Event::DraftError { request_id: "r1".into(), error: "LLM 服務尚未設定".into() }
        );
        assert_eq!(ask(&mut handle, Command::ListDrafts { user_id: "K01".into(), staff_id: "T01".into() }).await, Event::Drafts { items: vec![] });
        assert_eq!(
            ask(&mut handle, Command::GetDraft { draft_id: "D_NONE".into(), staff_id: "T01".into() }).await,
            query_error("GetDraft", "找不到這份草稿")
        );
        let review = Command::ReviewDraft { draft_id: "D_NONE".into(), staff_id: "T01".into(), edited_text: None, approve: true };
        assert_eq!(ask(&mut handle, review).await, query_error("ReviewDraft", "找不到這份草稿"));
    }

    #[tokio::test]
    async fn replayed_draft_flow_through_the_core() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("t15-{}-{nonce}.sqlite", std::process::id()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        let seed_db = store::connect(&url, false).await.unwrap();
        let _ = store::add_user(&seed_db, "K01").await;
        let ids = agent::tests::seed_demo(&seed_db).await;
        seed_db.close().await;
        let (llm_url, _) = agent::tests::replay_url(&["demo_1_response.json", "demo_2_response.json"]);
        let mut handle = spawn(Config {
            database_url: url,
            llm_base_url: llm_url,
            llm_model: "claude-code-main".into(),
            ..Config::default()
        })
        .await
        .unwrap();

        handle.commands.send(generate_cmd("r1", "T02", Some(ids.clone()), None)).await.unwrap();
        assert_eq!(recv_draft_result(&mut handle).await, Event::DraftError { request_id: "r1".into(), error: "無存取權".into() });
        handle.commands.send(generate_cmd("r2", "T01", Some(ids.clone()), Some(1))).await.unwrap();
        assert_eq!(
            recv_draft_result(&mut handle).await,
            Event::DraftError { request_id: "r2".into(), error: summary::ERR_SCOPE_BOTH.into() }
        );

        handle.commands.send(generate_cmd("r3", "T01", Some(ids), None)).await.unwrap();
        let Event::Draft { request_id, draft } = recv_draft_result(&mut handle).await else { panic!("expected Draft") };
        assert_eq!(request_id.as_deref(), Some("r3"));
        assert_eq!((draft.status, draft.used_sessions.len(), draft.facts.len()), (summary::DraftStatus::Pending, 2, 14));
        assert!(draft.unverified_numbers.is_empty());

        let review = |staff: &str| Command::ReviewDraft { draft_id: draft.draft_id.clone(), staff_id: staff.into(), edited_text: None, approve: true };
        assert_eq!(ask(&mut handle, review("T02")).await, query_error("ReviewDraft", "無存取權"));
        let Event::Draft { request_id: None, draft: approved } = ask(&mut handle, review("T01")).await else { panic!("expected Draft") };
        assert_eq!((approved.status, approved.reviews.len(), approved.text == draft.text), (summary::DraftStatus::Approved, 1, true));
        assert_eq!(
            ask(&mut handle, Command::GetDraft { draft_id: draft.draft_id.clone(), staff_id: "T01".into() }).await,
            Event::Draft { request_id: None, draft: approved.clone() }
        );
        assert_eq!(ask(&mut handle, Command::ListDrafts { user_id: "K01".into(), staff_id: "T01".into() }).await, Event::Drafts { items: vec![approved] });
        drop(handle);
        let _ = std::fs::remove_file(path);
    }
    #[tokio::test]
    async fn chat_events_follow_core_background_task_and_recorded_answer() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("t26-{}-{nonce}.sqlite", std::process::id()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        let db = store::connect(&url, false).await.unwrap();
        store::add_user(&db, "K01").await.unwrap();
        agent::tests::seed_demo(&db).await;
        db.close().await;
        let (llm_url, _) = agent::tests::replay_url(&["demo_1_response.json", "demo_2_response.json"]);
        let mut handle = spawn(Config { database_url: url, llm_base_url: llm_url, llm_model: "claude-code-main".into(), ..Config::default() }).await.unwrap();
        for (id, staff) in [("denied", "T02"), ("ok", "T01")] {
            handle.commands.send(Command::AskAgent { request_id: id.into(), staff_id: staff.into(), user_id: "K01".into(), history: vec![], question: agent::DEMO_QUESTION.into() }).await.unwrap();
            loop {
                match handle.events.recv().await.unwrap() {
                    Event::AgentError { request_id, message } => {
                        assert_eq!(id, "denied");
                        assert_eq!((request_id.as_str(), message.as_str()), (id, "無存取權"));
                        break;
                    }
                    Event::AgentAnswer { request_id, text, used_sessions, tools } => {
                        assert_eq!((id, request_id.as_str()), ("ok", id));
                        let recorded: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/agent/demo_2_response.json")).unwrap();
                        assert_eq!(text, recorded["body"]["choices"][0]["message"]["content"].as_str().unwrap());
                        assert_eq!(used_sessions, ["S_DEMO_1", "S_DEMO_2"]);
                        assert_eq!(tools, ["get_metrics", "check_quality"]);
                        break;
                    }
                    _ => {}
                }
            }
        }
        drop(handle);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn chat_without_llm_configuration_returns_correlated_error() {
        let (mut handle, _) = test_core("sqlite::memory:".into()).await;
        handle.commands.send(Command::AskAgent { request_id: "c1".into(), staff_id: "T01".into(), user_id: "K01".into(), history: vec![], question: agent::DEMO_QUESTION.into() }).await.unwrap();
        loop {
            if let Event::AgentError { request_id, message } = handle.events.recv().await.unwrap() {
                assert_eq!((request_id.as_str(), message.as_str()), ("c1", "LLM 服務尚未設定"));
                break;
            }
        }
    }

}

#[cfg(test)]
mod settings_contract_tests {
    use super::Event;

    #[test]
    fn device_status_tch_matches_contract() {
        for json in [
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"tch","pose_provider_error":null}"#,
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"CPU","pose_provider_error":"GPU（tch）載入失敗：CUDA 無法使用"}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
        }
    }

    #[test]
    fn device_status_reports_actual_provider_and_fallback_reason() {
        for json in [
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"TensorRT","pose_provider_error":null}"#,
            r#"{"type":"DeviceStatus","serial_inputs":0,"camera_inputs":0,"pose_frames":0,"camera_dropped":0,"pose_error":null,"pose_provider":"CPU","pose_provider_error":"TensorRT 載入失敗：找不到 DLL"}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
        }
    }
    #[test]
    fn chat_and_reject_json_match_documented_complete_strings() {
        let docs = include_str!("../../docs/ui-api.md");
        for json in [
            r#"{"type":"AskAgent","request_id":"c1","staff_id":"T01","user_id":"K01","history":[{"role":"user","text":"前一題"},{"role":"assistant","text":"前一答"}],"question":"最近表現如何"}"#,
            r#"{"type":"RejectDraft","draft_id":"D1","staff_id":"T01","reason":"請核對引用"}"#,
        ] {
            let cmd: crate::Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&cmd).unwrap(), json);
            assert!(docs.contains(json));
        }
        for json in [
            r#"{"type":"AgentAnswer","request_id":"c1","text":"任務紀錄","used_sessions":["S1"],"tools":["get_metrics","check_quality"]}"#,
            r#"{"type":"AgentError","request_id":"c1","message":"無存取權"}"#,
        ] {
            let event: Event = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert!(docs.contains(json));
        }
    }


}
