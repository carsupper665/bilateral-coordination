use crate::{link::LinkState, pose::PoseQuality, trigger::Side, Source};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MIN_DIST: u8 = 1;
const MAX_DIST: u8 = 8;
const BASIC_DIFF_MIN: u8 = 3;
const BASIC_DIFF_MAX: u8 = 5;
const ADV_DIFF_MIN: u8 = 1;
const ADV_DIFF_MAX: u8 = 2;

const DEFAULT_TRIALS: u32 = 10;
const MIN_TRIALS: u32 = 2;
const MAX_TRIALS: u32 = 50;

const DEFAULT_DURATION_MS: u32 = 30_000;
const MIN_DURATION_MS: u32 = 10_000;
const MAX_DURATION_MS: u32 = 300_000;

const DEFAULT_BASIC_ANSWER_MS: u32 = 6_000;
const DEFAULT_ADV_ANSWER_MS: u32 = 4_000;
const MIN_ANSWER_MS: u32 = 1_000;
const MAX_ANSWER_MS: u32 = 15_000;

const FEEDBACK_MS: u64 = 1_000;
const POSE_LOST_MS: u64 = 1_000;

const SHARP_GUARD_STREAK: u32 = 3;
const SIDE_CAPTAIN_HITS: u32 = 3;
const FALLBACK_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GamePhase {
    WaitCenter,
    Prompt,
    Feedback,
    Paused,
    AnomalyPaused,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseReason {
    Manual,
    Disconnected,
    Stale,
    PoseLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Difficulty {
    Basic,
    Advanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Trials,
    Timed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    Completed,
    Aborted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartParams {
    pub user_id: String,
    pub difficulty: Difficulty,
    pub format: Format,
    pub trials: Option<u32>,
    pub duration_ms: Option<u32>,
    pub answer_ms: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameConfig {
    pub user_id: String,
    pub difficulty: Difficulty,
    pub format: Format,
    pub trials: Option<u32>,
    pub duration_ms: Option<u32>,
    pub answer_ms: u32,
}

impl GameConfig {
    pub fn from_params(params: StartParams) -> Result<Self, String> {
        let (trials, duration_ms) = match params.format {
            Format::Trials => {
                if params.duration_ms.is_some() {
                    return Err("題數制不可指定整局時間".into());
                }
                let n = params.trials.unwrap_or(DEFAULT_TRIALS);
                if !(MIN_TRIALS..=MAX_TRIALS).contains(&n) || !n.is_multiple_of(2) {
                    return Err("題數必須為 2 到 50 之間的偶數".into());
                }
                (Some(n), None)
            }
            Format::Timed => {
                if params.trials.is_some() {
                    return Err("計時制不可指定題數".into());
                }
                let d = params.duration_ms.unwrap_or(DEFAULT_DURATION_MS);
                if !(MIN_DURATION_MS..=MAX_DURATION_MS).contains(&d) {
                    return Err("整局時間必須在 10000 到 300000 毫秒之間".into());
                }
                (None, Some(d))
            }
        };

        let default_answer = match params.difficulty {
            Difficulty::Basic => DEFAULT_BASIC_ANSWER_MS,
            Difficulty::Advanced => DEFAULT_ADV_ANSWER_MS,
        };
        let answer_ms = params.answer_ms.unwrap_or(default_answer);
        if !(MIN_ANSWER_MS..=MAX_ANSWER_MS).contains(&answer_ms) {
            return Err("作答時間必須在 1000 到 15000 毫秒之間".into());
        }

        Ok(Self {
            user_id: params.user_id,
            difficulty: params.difficulty,
            format: params.format,
            trials,
            duration_ms,
            answer_ms,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptSpec {
    pub target: Side,
    pub left_dist: u8,
    pub right_dist: u8,
    pub highlight: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialResult {
    pub session_id: String,
    pub trial_index: u32,
    pub target: Side,
    pub left_dist: u8,
    pub right_dist: u8,
    pub hit: bool,
    pub first_try: bool,
    pub wrong_shots: u32,
    pub first_side: Option<Side>,
    pub prompt_at_ms: u64,
    pub first_at_ms: Option<u64>,
    pub reaction_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionResult {
    pub session_id: String,
    pub user_id: String,
    pub difficulty: Difficulty,
    pub format: Format,
    pub trials: Option<u32>,
    pub duration_ms: Option<u32>,
    pub answer_ms: u32,
    pub status: SessionStatus,
    pub abort_reason: Option<String>,
    pub questions: u32,
    pub hits: u32,
    pub first_try: u32,
    pub misses: u32,
    pub left_hits: u32,
    pub right_hits: u32,
    pub best_streak: u32,
    pub rt_left_ms: Option<f64>,
    pub rt_left_n: u32,
    pub rt_right_ms: Option<f64>,
    pub rt_right_n: u32,
    pub badges: Vec<String>,
    pub started_at_ms: i64,
    pub source: Source,
    pub calibration_version: Option<i64>,
}

pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(if seed == 0 { FALLBACK_SEED } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range_inclusive(&mut self, low: u32, high: u32) -> u32 {
        low + (self.next_u64() % u64::from(high - low + 1)) as u32
    }
}

pub(crate) struct Deck {
    difficulty: Difficulty,
    timed: bool,
    rng: Rng,
    targets: VecDeque<Side>,
}

impl Deck {
    pub(crate) fn new(config: &GameConfig, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let (timed, targets) = match config.format {
            Format::Trials => {
                let n = config.trials.unwrap_or(DEFAULT_TRIALS) as usize;
                let mut list = Vec::with_capacity(n);
                list.extend(std::iter::repeat_n(Side::Left, n / 2));
                list.extend(std::iter::repeat_n(Side::Right, n / 2));
                for i in (1..list.len()).rev() {
                    let j = rng.range_inclusive(0, i as u32) as usize;
                    list.swap(i, j);
                }
                (false, VecDeque::from(list))
            }
            Format::Timed => (true, VecDeque::with_capacity(2)),
        };
        Self {
            difficulty: config.difficulty,
            timed,
            rng,
            targets,
        }
    }

    pub(crate) fn next_prompt(&mut self) -> Option<PromptSpec> {
        if self.timed && self.targets.is_empty() {
            if self.rng.range_inclusive(0, 1) == 0 {
                self.targets.extend([Side::Left, Side::Right]);
            } else {
                self.targets.extend([Side::Right, Side::Left]);
            }
        }
        let target = self.targets.pop_front()?;
        let (diff_min, diff_max, highlight) = match self.difficulty {
            Difficulty::Basic => (BASIC_DIFF_MIN, BASIC_DIFF_MAX, true),
            Difficulty::Advanced => (ADV_DIFF_MIN, ADV_DIFF_MAX, false),
        };
        let diff = self.rng.range_inclusive(u32::from(diff_min), u32::from(diff_max)) as u8;
        let near = self
            .rng
            .range_inclusive(u32::from(MIN_DIST), u32::from(MAX_DIST - diff)) as u8;
        let far = near + diff;
        let (left_dist, right_dist) = match target {
            Side::Left => (near, far),
            Side::Right => (far, near),
        };
        Some(PromptSpec {
            target,
            left_dist,
            right_dist,
            highlight,
        })
    }
}

pub(crate) fn summarize(
    session_id: String,
    config: &GameConfig,
    status: SessionStatus,
    abort_reason: Option<String>,
    trials: &[TrialResult],
) -> SessionResult {
    let mut hits = 0u32;
    let mut first_try = 0u32;
    let mut misses = 0u32;
    let mut left_hits = 0u32;
    let mut right_hits = 0u32;
    let mut streak = 0u32;
    let mut best_streak = 0u32;
    let mut rt_left_sum = 0u64;
    let mut rt_left_n = 0u32;
    let mut rt_right_sum = 0u64;
    let mut rt_right_n = 0u32;

    for t in trials {
        if t.hit {
            hits += 1;
            match t.target {
                Side::Left => left_hits += 1,
                Side::Right => right_hits += 1,
            }
        } else {
            misses += 1;
        }
        if t.first_try {
            first_try += 1;
            streak += 1;
            best_streak = best_streak.max(streak);
            if let Some(rt) = t.reaction_ms {
                match t.target {
                    Side::Left => {
                        rt_left_sum += rt;
                        rt_left_n += 1;
                    }
                    Side::Right => {
                        rt_right_sum += rt;
                        rt_right_n += 1;
                    }
                }
            }
        } else {
            streak = 0;
        }
    }

    let mut badges = Vec::new();
    if best_streak >= SHARP_GUARD_STREAK {
        badges.push("SharpGuard".into());
    }
    if left_hits >= SIDE_CAPTAIN_HITS && right_hits >= SIDE_CAPTAIN_HITS {
        badges.push("SideCaptain".into());
    }

    SessionResult {
        session_id,
        user_id: config.user_id.clone(),
        difficulty: config.difficulty,
        format: config.format,
        trials: config.trials,
        duration_ms: config.duration_ms,
        answer_ms: config.answer_ms,
        status,
        abort_reason,
        questions: trials.len() as u32,
        hits,
        first_try,
        misses,
        left_hits,
        right_hits,
        best_streak,
        rt_left_ms: (rt_left_n > 0).then(|| rt_left_sum as f64 / f64::from(rt_left_n)),
        rt_left_n,
        rt_right_ms: (rt_right_n > 0).then(|| rt_right_sum as f64 / f64::from(rt_right_n)),
        rt_right_n,
        badges,
        // 以下三項由 lib.rs 在遊戲結束時填入。
        started_at_ms: 0,
        source: Source::Simulated,
        calibration_version: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GameInput {
    Trigger { side: Side, pressed: bool },
    Link(LinkState),
    Pose(PoseQuality),
    Pause,
    Resume,
    End,
    AppClosed,
    Timeout,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GameOutput {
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
}

pub(crate) fn no_active_game_error() -> GameOutput {
    GameOutput::GameError { error: "沒有進行中的遊戲".into() }
}

pub(crate) struct GameSession {
    session_id: String,
    config: GameConfig,
    deck: Deck,
    session_started_ms: u64,
    phase: GamePhase,
    trial_index: u32,
    score: u32,
    streak: u32,
    left_pressed: bool,
    right_pressed: bool,
    link_state: LinkState,
    last_valid_pose_ms: u64,
    pose_lost: bool,
    last_anomaly: Option<PauseReason>,
    pending_prompt: Option<PromptSpec>,
    prompt_at_ms: u64,
    wrong_shots: u32,
    first_side: Option<Side>,
    first_at_ms: Option<u64>,
    awaiting_release: bool,
    answer_deadline_ms: Option<u64>,
    feedback_deadline_ms: Option<u64>,
    time_left_ms: Option<u32>,
    clock_running_since_ms: Option<u64>,
    results: Vec<TrialResult>,
}

impl GameSession {
    pub(crate) fn start(
        session_id: String, config: GameConfig, seed: u64, now_ms: u64, last_valid_pose_ms: u64, pressed: (bool, bool),
    ) -> (Self, Vec<GameOutput>) {
        let (deck, time_left_ms) = (Deck::new(&config, seed), config.duration_ms);
        let mut session = Self {
            session_id, config, deck, session_started_ms: now_ms,
            phase: GamePhase::WaitCenter, trial_index: 0, score: 0, streak: 0,
            left_pressed: pressed.0, right_pressed: pressed.1,
            link_state: LinkState::Connected, last_valid_pose_ms, pose_lost: false,
            last_anomaly: None, pending_prompt: None, prompt_at_ms: 0, wrong_shots: 0,
            first_side: None, first_at_ms: None, awaiting_release: false,
            answer_deadline_ms: None, feedback_deadline_ms: None,
            time_left_ms, clock_running_since_ms: None, results: Vec::new(),
        };
        let mut out = Vec::new();
        session.enter_wait_center(now_ms, &mut out);
        (session, out)
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.phase == GamePhase::Finished
    }

    pub(crate) fn next_deadline_ms(&self) -> Option<u64> {
        if self.phase == GamePhase::Finished {
            return None;
        }
        let pose_dl = (!self.pose_lost).then_some(self.last_valid_pose_ms + POSE_LOST_MS);
        let session_dl = self
            .clock_running_since_ms
            .zip(self.time_left_ms)
            .map(|(since, left)| since + u64::from(left));
        let phase_dl = match self.phase {
            GamePhase::Prompt => self.answer_deadline_ms,
            GamePhase::Feedback => self.feedback_deadline_ms,
            _ => None,
        };
        [pose_dl, session_dl, phase_dl].into_iter().flatten().min()
    }

    pub(crate) fn step(&mut self, now_ms: u64, input: GameInput) -> Vec<GameOutput> {
        if self.phase == GamePhase::Finished {
            return match input {
                GameInput::Pause | GameInput::Resume | GameInput::End => vec![no_active_game_error()],
                _ => Vec::new(),
            };
        }
        let mut out = Vec::new();
        match input {
            GameInput::Timeout => self.poll_timeouts(now_ms, &mut out),
            GameInput::Trigger { side, pressed } => {
                match side {
                    Side::Left => self.left_pressed = pressed,
                    Side::Right => self.right_pressed = pressed,
                }
                if !self.left_pressed && !self.right_pressed {
                    self.awaiting_release = false;
                }
                match self.phase {
                    GamePhase::WaitCenter if !self.left_pressed && !self.right_pressed => {
                        self.issue_prompt(now_ms, &mut out);
                    }
                    GamePhase::Prompt if pressed && !self.awaiting_release => {
                        self.on_prompt_press(now_ms, side, &mut out);
                    }
                    _ => {}
                }
            }
            GameInput::Link(next_link) => {
                let prev = self.snapshot();
                self.link_state = next_link;
                if self.active_anomaly().is_some() {
                    self.apply_anomaly(now_ms, prev, &mut out);
                } else if self.phase == GamePhase::AnomalyPaused && self.snapshot() != prev {
                    out.push(self.state_output(now_ms));
                }
            }
            GameInput::Pose(PoseQuality::Valid) => {
                let prev = self.snapshot();
                self.last_valid_pose_ms = now_ms;
                if self.pose_lost {
                    self.pose_lost = false;
                    if self.phase == GamePhase::AnomalyPaused {
                        if let Some(reason) = self.active_anomaly() {
                            self.last_anomaly = Some(reason);
                        }
                        if self.snapshot() != prev {
                            out.push(self.state_output(now_ms));
                        }
                    }
                }
            }
            GameInput::Pose(_) => {}
            GameInput::Pause => match self.phase {
                GamePhase::WaitCenter | GamePhase::Prompt | GamePhase::Feedback => {
                    self.pause_timers(now_ms);
                    self.phase = GamePhase::Paused;
                    out.push(self.state_output(now_ms));
                }
                _ => out.push(GameOutput::GameError { error: "目前不能暫停".into() }),
            },
            GameInput::Resume => {
                if self.is_resumable() {
                    self.last_anomaly = None;
                    if self.trial_index >= 1 && self.time_left_ms.is_some() {
                        self.clock_running_since_ms = Some(now_ms);
                    }
                    self.enter_wait_center(now_ms, &mut out);
                } else {
                    out.push(GameOutput::GameError { error: "目前不能繼續".into() });
                }
            }
            GameInput::End | GameInput::AppClosed => {
                let reason = if input == GameInput::AppClosed { "AppClosed" } else { "Manual" };
                self.finish(now_ms, SessionStatus::Aborted, Some(reason.into()), &mut out);
            }
        }
        out
    }

    fn poll_timeouts(&mut self, now_ms: u64, out: &mut Vec<GameOutput>) {
        while let Some(dl) = self.next_deadline_ms() {
            if dl > now_ms || self.phase == GamePhase::Finished {
                break;
            }
            if let (Some(since), Some(left)) = (self.clock_running_since_ms, self.time_left_ms) {
                if now_ms >= since + u64::from(left) {
                    self.time_left_ms = Some(0);
                    self.clock_running_since_ms = None;
                    self.finish(now_ms, SessionStatus::Completed, None, out);
                    break;
                }
            }
            if !self.pose_lost && now_ms >= self.last_valid_pose_ms + POSE_LOST_MS {
                let prev = self.snapshot();
                self.pose_lost = true;
                self.apply_anomaly(now_ms, prev, out);
                continue;
            }
            if self.phase == GamePhase::Prompt && self.answer_deadline_ms.is_some_and(|d| now_ms >= d) {
                if let Some(spec) = self.pending_prompt.take() {
                    self.streak = 0;
                    let res = self.enter_feedback(now_ms, spec, false, false);
                    out.push(GameOutput::TrialResult(res));
                    out.push(self.state_output(now_ms));
                }
                continue;
            }
            if self.phase == GamePhase::Feedback && self.feedback_deadline_ms.is_some_and(|d| now_ms >= d) {
                self.feedback_deadline_ms = None;
                if self.config.format == Format::Trials
                    && self.results.len() as u32 >= self.config.trials.unwrap_or(0)
                {
                    self.finish(now_ms, SessionStatus::Completed, None, out);
                    break;
                }
                self.enter_wait_center(now_ms, out);
                continue;
            }
            break;
        }
    }

    fn active_anomaly(&self) -> Option<PauseReason> {
        match self.link_state {
            LinkState::Disconnected | LinkState::NeverConnected => Some(PauseReason::Disconnected),
            LinkState::Stale => Some(PauseReason::Stale),
            LinkState::Connected if self.pose_lost => Some(PauseReason::PoseLost),
            LinkState::Connected => None,
        }
    }

    fn is_resumable(&self) -> bool {
        match self.phase {
            GamePhase::Paused => true,
            GamePhase::AnomalyPaused => self.active_anomaly().is_none(),
            _ => false,
        }
    }

    fn snapshot(&self) -> (GamePhase, Option<PauseReason>, bool) {
        (self.phase, self.current_pause_reason(), self.is_resumable())
    }

    fn pause_timers(&mut self, now_ms: u64) {
        if let (Some(since), Some(left)) = (self.clock_running_since_ms.take(), self.time_left_ms) {
            let elapsed = now_ms.saturating_sub(since).min(u64::from(u32::MAX)) as u32;
            self.time_left_ms = Some(left.saturating_sub(elapsed));
        }
        self.answer_deadline_ms = None;
        self.feedback_deadline_ms = None;
    }

    fn current_remaining_ms(&self, now_ms: u64) -> Option<u32> {
        let left = self.time_left_ms?;
        match self.clock_running_since_ms {
            Some(since) => Some(left.saturating_sub(now_ms.saturating_sub(since).min(u64::from(u32::MAX)) as u32)),
            None => Some(left),
        }
    }

    fn apply_anomaly(
        &mut self,
        now_ms: u64,
        prev: (GamePhase, Option<PauseReason>, bool),
        out: &mut Vec<GameOutput>,
    ) {
        self.pause_timers(now_ms);
        self.phase = GamePhase::AnomalyPaused;
        if let Some(reason) = self.active_anomaly() {
            self.last_anomaly = Some(reason);
        }
        if self.snapshot() != prev {
            out.push(self.state_output(now_ms));
        }
    }

    fn enter_wait_center(&mut self, now_ms: u64, out: &mut Vec<GameOutput>) {
        if self.left_pressed || self.right_pressed {
            self.phase = GamePhase::WaitCenter;
            out.push(self.state_output(now_ms));
        } else {
            self.issue_prompt(now_ms, out);
        }
    }

    fn issue_prompt(&mut self, now_ms: u64, out: &mut Vec<GameOutput>) {
        let spec = if let Some(existing) = self.pending_prompt {
            existing
        } else {
            let Some(next) = self.deck.next_prompt() else {
                self.finish(now_ms, SessionStatus::Completed, None, out);
                return;
            };
            self.trial_index += 1;
            self.pending_prompt = Some(next);
            next
        };
        if self.time_left_ms.is_some() && self.clock_running_since_ms.is_none() {
            self.clock_running_since_ms = Some(now_ms);
        }
        self.phase = GamePhase::Prompt;
        self.prompt_at_ms = now_ms.saturating_sub(self.session_started_ms);
        self.wrong_shots = 0;
        self.first_side = None;
        self.first_at_ms = None;
        self.awaiting_release = false;
        self.answer_deadline_ms = Some(now_ms + u64::from(self.config.answer_ms));
        self.feedback_deadline_ms = None;

        out.push(self.state_output(now_ms));
        out.push(GameOutput::Prompt {
            session_id: self.session_id.clone(),
            trial_index: self.trial_index,
            target: spec.target,
            left_dist: spec.left_dist,
            right_dist: spec.right_dist,
            highlight: spec.highlight,
            answer_ms: self.config.answer_ms,
        });
    }

    fn on_prompt_press(&mut self, now_ms: u64, side: Side, out: &mut Vec<GameOutput>) {
        let Some(spec) = self.pending_prompt else { return };
        if self.first_side.is_none() {
            self.first_side = Some(side);
            self.first_at_ms = Some(now_ms.saturating_sub(self.session_started_ms));
        }
        if side == spec.target {
            let first_try = self.wrong_shots == 0;
            self.score += 1;
            self.streak = if first_try { self.streak + 1 } else { 0 };
            self.pending_prompt = None;
            let res = self.enter_feedback(now_ms, spec, true, first_try);
            out.push(GameOutput::Shot { session_id: self.session_id.clone(), trial_index: self.trial_index, side, hit: true });
            out.push(GameOutput::TrialResult(res));
            out.push(self.state_output(now_ms));
        } else {
            self.wrong_shots += 1;
            self.awaiting_release = true;
            out.push(GameOutput::Shot { session_id: self.session_id.clone(), trial_index: self.trial_index, side, hit: false });
        }
    }

    fn enter_feedback(&mut self, now_ms: u64, spec: PromptSpec, hit: bool, first_try: bool) -> TrialResult {
        self.answer_deadline_ms = None;
        self.phase = GamePhase::Feedback;
        self.feedback_deadline_ms = Some(now_ms + FEEDBACK_MS);
        let result = TrialResult {
            session_id: self.session_id.clone(),
            trial_index: self.trial_index,
            target: spec.target,
            left_dist: spec.left_dist,
            right_dist: spec.right_dist,
            hit,
            first_try,
            wrong_shots: self.wrong_shots,
            first_side: self.first_side,
            prompt_at_ms: self.prompt_at_ms,
            first_at_ms: self.first_at_ms,
            reaction_ms: self.first_at_ms.map(|t| t.saturating_sub(self.prompt_at_ms)),
        };
        self.results.push(result.clone());
        result
    }

    fn finish(&mut self, now_ms: u64, status: SessionStatus, abort_reason: Option<String>, out: &mut Vec<GameOutput>) {
        self.pause_timers(now_ms);
        self.last_anomaly = None;
        self.phase = GamePhase::Finished;
        out.push(self.state_output(now_ms));
        out.push(GameOutput::SessionResult(summarize(
            self.session_id.clone(),
            &self.config,
            status,
            abort_reason,
            &self.results,
        )));
    }

    fn current_pause_reason(&self) -> Option<PauseReason> {
        match self.phase {
            GamePhase::Paused => Some(PauseReason::Manual),
            GamePhase::AnomalyPaused => self.active_anomaly().or(self.last_anomaly),
            _ => None,
        }
    }

    fn state_output(&self, now_ms: u64) -> GameOutput {
        GameOutput::GameState {
            session_id: self.session_id.clone(),
            phase: self.phase,
            trial_index: self.trial_index,
            trials: self.config.trials,
            score: self.score,
            streak: self.streak,
            remaining_ms: self.current_remaining_ms(now_ms),
            pause_reason: self.current_pause_reason(),
            resumable: self.is_resumable(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(difficulty: Difficulty, format: Format) -> StartParams {
        StartParams {
            user_id: "K01".into(),
            difficulty,
            format,
            trials: None,
            duration_ms: None,
            answer_ms: None,
        }
    }

    fn make_trial(
        idx: u32,
        target: Side,
        hit: bool,
        first_try: bool,
        reaction_ms: Option<u64>,
    ) -> TrialResult {
        let (left_dist, right_dist) = match target {
            Side::Left => (2, 6),
            Side::Right => (6, 2),
        };
        let wrong_shots = u32::from(hit && !first_try);
        let first_side = reaction_ms.map(|_| {
            if first_try {
                target
            } else {
                match target {
                    Side::Left => Side::Right,
                    Side::Right => Side::Left,
                }
            }
        });
        TrialResult {
            session_id: "S1000".into(),
            trial_index: idx,
            target,
            left_dist,
            right_dist,
            hit,
            first_try,
            wrong_shots,
            first_side,
            prompt_at_ms: u64::from(idx) * 1000,
            first_at_ms: reaction_ms.map(|rt| u64::from(idx) * 1000 + rt),
            reaction_ms,
        }
    }

    #[test]
    fn start_params_defaults_boundaries_and_rejections() {
        let basic_trials = GameConfig::from_params(params(Difficulty::Basic, Format::Trials)).unwrap();
        assert_eq!(basic_trials.trials, Some(10));
        assert_eq!(basic_trials.duration_ms, None);
        assert_eq!(basic_trials.answer_ms, 6_000);

        let adv_timed = GameConfig::from_params(params(Difficulty::Advanced, Format::Timed)).unwrap();
        assert_eq!(adv_timed.trials, None);
        assert_eq!(adv_timed.duration_ms, Some(30_000));
        assert_eq!(adv_timed.answer_ms, 4_000);

        for ok_trials in [2, 50] {
            let mut p = params(Difficulty::Basic, Format::Trials);
            p.trials = Some(ok_trials);
            assert_eq!(GameConfig::from_params(p).unwrap().trials, Some(ok_trials));
        }
        for bad_trials in [0, 1, 3, 9, 49, 51, 52] {
            let mut p = params(Difficulty::Basic, Format::Trials);
            p.trials = Some(bad_trials);
            assert!(GameConfig::from_params(p).is_err());
        }

        for ok_dur in [10_000, 300_000] {
            let mut p = params(Difficulty::Basic, Format::Timed);
            p.duration_ms = Some(ok_dur);
            assert_eq!(GameConfig::from_params(p).unwrap().duration_ms, Some(ok_dur));
        }
        for bad_dur in [0, 9_999, 300_001] {
            let mut p = params(Difficulty::Basic, Format::Timed);
            p.duration_ms = Some(bad_dur);
            assert!(GameConfig::from_params(p).is_err());
        }

        for ok_ans in [1_000, 15_000] {
            let mut p = params(Difficulty::Advanced, Format::Trials);
            p.answer_ms = Some(ok_ans);
            assert_eq!(GameConfig::from_params(p).unwrap().answer_ms, ok_ans);
        }
        for bad_ans in [0, 999, 15_001] {
            let mut p = params(Difficulty::Advanced, Format::Trials);
            p.answer_ms = Some(bad_ans);
            assert!(GameConfig::from_params(p).is_err());
        }

        let mut extra_dur = params(Difficulty::Basic, Format::Trials);
        extra_dur.duration_ms = Some(30_000);
        assert!(GameConfig::from_params(extra_dur).is_err());

        let mut extra_trials = params(Difficulty::Basic, Format::Timed);
        extra_trials.trials = Some(10);
        assert!(GameConfig::from_params(extra_trials).is_err());
    }

    #[test]
    fn prompt_generation_respects_distance_diff_highlight_and_balance() {
        let basic_cfg = GameConfig::from_params(params(Difficulty::Basic, Format::Trials)).unwrap();
        let mut deck_a = Deck::new(&basic_cfg, 42);
        let mut deck_b = Deck::new(&basic_cfg, 42);
        let mut prompts = Vec::new();
        while let Some(p) = deck_a.next_prompt() {
            assert_eq!(Some(p), deck_b.next_prompt());
            assert!(p.highlight);
            assert!((1..=8).contains(&p.left_dist) && (1..=8).contains(&p.right_dist));
            let diff = match p.target {
                Side::Left => {
                    assert!(p.left_dist < p.right_dist);
                    p.right_dist - p.left_dist
                }
                Side::Right => {
                    assert!(p.right_dist < p.left_dist);
                    p.left_dist - p.right_dist
                }
            };
            assert!((3..=5).contains(&diff));
            prompts.push(p);
        }
        assert_eq!(deck_b.next_prompt(), None);
        assert_eq!(prompts.len(), 10);
        assert_eq!(prompts.iter().filter(|p| p.target == Side::Left).count(), 5);
        assert_eq!(prompts.iter().filter(|p| p.target == Side::Right).count(), 5);

        let adv_cfg = GameConfig::from_params(params(Difficulty::Advanced, Format::Timed)).unwrap();
        let mut timed_deck = Deck::new(&adv_cfg, 0);
        let mut saw_lr = false;
        let mut saw_rl = false;
        for _ in 0..100 {
            let p1 = timed_deck.next_prompt().unwrap();
            let p2 = timed_deck.next_prompt().unwrap();
            assert_ne!(p1.target, p2.target);
            if p1.target == Side::Left {
                saw_lr = true;
            } else {
                saw_rl = true;
            }
            for p in [p1, p2] {
                assert!(!p.highlight);
                assert!((1..=8).contains(&p.left_dist) && (1..=8).contains(&p.right_dist));
                let diff = p.left_dist.abs_diff(p.right_dist);
                assert!((1..=2).contains(&diff));
                if p.target == Side::Left {
                    assert!(p.left_dist < p.right_dist);
                } else {
                    assert!(p.right_dist < p.left_dist);
                }
            }
        }
        assert!(saw_lr && saw_rl);
    }

    #[test]
    fn summarize_handles_empty_stats_reaction_time_and_badge_boundaries() {
        let cfg = GameConfig::from_params(params(Difficulty::Basic, Format::Trials)).unwrap();
        let zero = summarize("S0".into(), &cfg, SessionStatus::Aborted, Some("Manual".into()), &[]);
        assert_eq!(zero.questions, 0);
        assert_eq!(zero.hits, 0);
        assert_eq!(zero.first_try, 0);
        assert_eq!(zero.misses, 0);
        assert_eq!(zero.left_hits, 0);
        assert_eq!(zero.right_hits, 0);
        assert_eq!(zero.best_streak, 0);
        assert_eq!(zero.rt_left_ms, None);
        assert_eq!(zero.rt_left_n, 0);
        assert_eq!(zero.rt_right_ms, None);
        assert_eq!(zero.rt_right_n, 0);
        assert!(zero.badges.is_empty());

        // 差一題沒拿到徽章：最高連續首次選對 = 2（中間被重試命中打斷），左命中 3、右命中 2
        let near_miss = vec![
            make_trial(1, Side::Left, true, true, Some(400)),
            make_trial(2, Side::Right, true, true, Some(500)),
            make_trial(3, Side::Left, true, false, Some(300)), // 重試命中：算 left_hits，不算 first_try / rt_left
            make_trial(4, Side::Left, true, true, Some(500)),
            make_trial(5, Side::Right, true, true, Some(700)),
            make_trial(6, Side::Right, false, false, Some(250)), // 踩錯後漏擊：不算命中也不算 rt
        ];
        let res_near = summarize("S1".into(), &cfg, SessionStatus::Completed, None, &near_miss);
        assert_eq!(res_near.questions, 6);
        assert_eq!(res_near.hits, 5);
        assert_eq!(res_near.first_try, 4);
        assert_eq!(res_near.misses, 1);
        assert_eq!(res_near.left_hits, 3);
        assert_eq!(res_near.right_hits, 2);
        assert_eq!(res_near.best_streak, 2);
        assert_eq!(res_near.rt_left_n, 2);
        assert_eq!(res_near.rt_left_ms, Some(450.0));
        assert_eq!(res_near.rt_right_n, 2);
        assert_eq!(res_near.rt_right_ms, Some(600.0));
        assert!(res_near.badges.is_empty());

        // 剛好達標兩種徽章：連續 3 題首次選對，且左右各命中 3 題
        let exact = vec![
            make_trial(1, Side::Left, true, true, Some(300)),
            make_trial(2, Side::Right, true, true, Some(400)),
            make_trial(3, Side::Left, true, true, Some(500)),
            make_trial(4, Side::Right, false, false, None),
            make_trial(5, Side::Left, true, false, Some(200)),
            make_trial(6, Side::Right, true, false, Some(250)),
            make_trial(7, Side::Right, true, true, Some(600)),
        ];
        let res_exact = summarize("S2".into(), &cfg, SessionStatus::Completed, None, &exact);
        assert_eq!(res_exact.questions, 7);
        assert_eq!(res_exact.hits, 6);
        assert_eq!(res_exact.first_try, 4);
        assert_eq!(res_exact.misses, 1);
        assert_eq!(res_exact.left_hits, 3);
        assert_eq!(res_exact.right_hits, 3);
        assert_eq!(res_exact.best_streak, 3);
        assert_eq!(res_exact.rt_left_n, 2);
        assert_eq!(res_exact.rt_left_ms, Some(400.0));
        assert_eq!(res_exact.rt_right_n, 2);
        assert_eq!(res_exact.rt_right_ms, Some(500.0));
        assert_eq!(res_exact.badges, vec!["SharpGuard", "SideCaptain"]);
    }

    fn other_side(side: Side) -> Side {
        match side {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    fn last_prompt(out: &[GameOutput]) -> (u32, Side, u8, u8) {
        out.iter()
            .rev()
            .find_map(|ev| match ev {
                GameOutput::Prompt {
                    trial_index,
                    target,
                    left_dist,
                    right_dist,
                    ..
                } => Some((*trial_index, *target, *left_dist, *right_dist)),
                _ => None,
            })
            .expect("expected Prompt output")
    }

    #[test]
    fn first_try_retry_miss_and_wait_center_flow() {
        let mut p = params(Difficulty::Basic, Format::Trials);
        p.trials = Some(4);
        p.answer_ms = Some(2_000);
        let cfg = GameConfig::from_params(p).unwrap();

        // 開局時左側踩著：先停在 WaitCenter (trial_index = 0)
        let (mut game, out) = GameSession::start("S10".into(), cfg, 7, 100, 100, (true, false));
        assert_eq!(
            out,
            vec![GameOutput::GameState {
                session_id: "S10".into(),
                phase: GamePhase::WaitCenter,
                trial_index: 0,
                trials: Some(4),
                score: 0,
                streak: 0,
                remaining_ms: None,
                pause_reason: None,
                resumable: false,
            }]
        );

        // 放開才出第 1 題
        let out = game.step(300, GameInput::Trigger { side: Side::Left, pressed: false });
        let (idx1, t1, l1, r1) = last_prompt(&out);
        assert_eq!(idx1, 1);

        // 第 1 題：首次選對（t=650，距出題 350 ms）
        let _ = game.step(600, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(650, GameInput::Trigger { side: t1, pressed: true });
        assert!(matches!(out[0], GameOutput::Shot { hit: true, trial_index: 1, .. }));
        assert_eq!(
            out[1],
            GameOutput::TrialResult(TrialResult {
                session_id: "S10".into(),
                trial_index: 1,
                target: t1,
                left_dist: l1,
                right_dist: r1,
                hit: true,
                first_try: true,
                wrong_shots: 0,
                first_side: Some(t1),
                prompt_at_ms: 200,
                first_at_ms: Some(550),
                reaction_ms: Some(350),
            })
        );
        assert!(matches!(
            out[2],
            GameOutput::GameState {
                phase: GamePhase::Feedback,
                score: 1,
                streak: 1,
                ..
            }
        ));

        // Feedback 1 秒到（t=1650），但 t1 仍踩著 → 停在 WaitCenter，不出下一題
        let _ = game.step(1400, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(1650, GameInput::Timeout);
        assert_eq!(out.len(), 1);
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::WaitCenter,
                trial_index: 1,
                ..
            }
        ));

        // 放開 t1 → 出第 2 題
        let out = game.step(1800, GameInput::Trigger { side: t1, pressed: false });
        let (idx2, t2, _, _) = last_prompt(&out);
        assert_eq!(idx2, 2);

        // 第 2 題：先踩錯，沒放開前踩另一側不觸發，放開後再踩目標側命中
        let wrong = other_side(t2);
        let _ = game.step(2000, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(2100, GameInput::Trigger { side: wrong, pressed: true });
        assert_eq!(
            out,
            vec![GameOutput::Shot {
                session_id: "S10".into(),
                trial_index: 2,
                side: wrong,
                hit: false,
            }]
        );
        assert!(game
            .step(2150, GameInput::Trigger { side: t2, pressed: true })
            .is_empty());
        let _ = game.step(2180, GameInput::Trigger { side: t2, pressed: false });
        let _ = game.step(2200, GameInput::Trigger { side: wrong, pressed: false });
        let out = game.step(2400, GameInput::Trigger { side: t2, pressed: true });
        assert!(matches!(out[0], GameOutput::Shot { hit: true, .. }));
        assert!(matches!(
            &out[1],
            GameOutput::TrialResult(r)
                if r.hit && !r.first_try && r.wrong_shots == 1 && r.first_side == Some(wrong) && r.reaction_ms == Some(300)
        ));
        assert!(matches!(
            out[2],
            GameOutput::GameState {
                phase: GamePhase::Feedback,
                score: 2,
                streak: 0,
                ..
            }
        ));

        // 放開並走完 Feedback → 出第 3 題，整題不踩到時間到（漏擊）
        let _ = game.step(2500, GameInput::Trigger { side: t2, pressed: false });
        let _ = game.step(2900, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(3400, GameInput::Timeout);
        let (idx3, _, _, _) = last_prompt(&out);
        assert_eq!(idx3, 3);
        let _ = game.step(3800, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(4700, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(5400, GameInput::Timeout);
        assert!(matches!(
            &out[0],
            GameOutput::TrialResult(r)
                if !r.hit && !r.first_try && r.wrong_shots == 0 && r.first_side.is_none() && r.first_at_ms.is_none() && r.reaction_ms.is_none()
        ));

        // 第 4 題命中後，Feedback 1 秒結束直接 Completed（即使仍踩著也不用等放開）
        let _ = game.step(5600, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(6400, GameInput::Timeout);
        let (idx4, t4, _, _) = last_prompt(&out);
        assert_eq!(idx4, 4);
        let _ = game.step(6500, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(6600, GameInput::Trigger { side: t4, pressed: true });
        let _ = game.step(7300, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(7600, GameInput::Timeout);
        assert!(game.is_finished());
        assert!(matches!(
            out.as_slice(),
            [
                GameOutput::GameState { phase: GamePhase::Finished, score: 3, .. },
                GameOutput::SessionResult(SessionResult {
                    status: SessionStatus::Completed,
                    abort_reason: None,
                    questions: 4,
                    hits: 3,
                    first_try: 2,
                    misses: 1,
                    ..
                })
            ]
        ));
    }

    #[test]
    fn timed_mode_freezes_clock_during_pause_and_discards_unfinished_prompt() {
        let mut p = params(Difficulty::Advanced, Format::Timed);
        p.duration_ms = Some(10_000);
        p.answer_ms = Some(5_000);
        let cfg = GameConfig::from_params(p).unwrap();

        // 開局踩著停在 WaitCenter 2 秒：整局時間還沒開始扣
        let (mut game, out) = GameSession::start("ST".into(), cfg, 11, 0, 0, (false, true));
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::WaitCenter,
                trial_index: 0,
                trials: None,
                remaining_ms: Some(10_000),
                ..
            }
        ));
        let _ = game.step(900, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(1800, GameInput::Pose(PoseQuality::Valid));

        // t=2000 放開出第 1 題，整局時鐘才從 t=2000 起算
        let out = game.step(2000, GameInput::Trigger { side: Side::Right, pressed: false });
        let (_, t1, _, _) = last_prompt(&out);
        let _ = game.step(2500, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(2600, GameInput::Trigger { side: t1, pressed: true });
        let _ = game.step(2700, GameInput::Trigger { side: t1, pressed: false });
        let _ = game.step(3400, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(3600, GameInput::Timeout); // 出第 2 題，已消耗 1600 ms，剩 8400 ms
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::Prompt,
                remaining_ms: Some(8_400),
                ..
            }
        ));

        // t=4000 手動暫停（剩 8000 ms），暫停 5 秒到 t=9000 再繼續：剩餘時間仍為 8000 ms
        let out = game.step(4000, GameInput::Pause);
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::Paused,
                remaining_ms: Some(8_000),
                pause_reason: Some(PauseReason::Manual),
                resumable: true,
                ..
            }
        ));
        let _ = game.step(8900, GameInput::Pose(PoseQuality::Valid));
        let out = game.step(9000, GameInput::Resume);
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::Prompt,
                trial_index: 2,
                remaining_ms: Some(8_000),
                ..
            }
        ));

        // 持續補 Valid Pose 直到 t=17000 整局時間到（第 2 題還在 Prompt 中，不計入）
        for ms in (9500..17000).step_by(800) {
            let _ = game.step(ms, GameInput::Pose(PoseQuality::Valid));
        }
        // 中間若第 2 題在 t=14000 漏擊，先推進一題讓 t=17000 剛好在下一題 Prompt 中到期
        let _ = game.step(14000, GameInput::Timeout); // 第 2 題漏擊 (questions=2)
        let _ = game.step(15000, GameInput::Timeout); // 出第 3 題 (Prompt 中)
        let out = game.step(17000, GameInput::Timeout); // 整局時間到：第 3 題不計入！
        assert!(matches!(
            out.as_slice(),
            [
                GameOutput::GameState {
                    phase: GamePhase::Finished,
                    remaining_ms: Some(0),
                    ..
                },
                GameOutput::SessionResult(SessionResult {
                    status: SessionStatus::Completed,
                    questions: 2,
                    hits: 1,
                    misses: 1,
                    ..
                })
            ]
        ));
    }

    #[test]
    fn pauses_anomalies_priorities_commands_and_abort() {
        let cfg = GameConfig::from_params(params(Difficulty::Basic, Format::Trials)).unwrap();
        let (mut game, out) = GameSession::start("SP".into(), cfg.clone(), 99, 0, 0, (false, false));
        let orig_q1 = last_prompt(&out);
        let wrong1 = other_side(orig_q1.1);

        // 在 Prompt 先踩錯一發，測試四種暫停（手動、斷線、逾時、姿態失效 1 秒）都會重出同一題且清掉之前的錯誤發射
        for kind in ["manual", "disconnected", "stale", "pose_lost"] {
            let _ = game.step(100, GameInput::Trigger { side: wrong1, pressed: true });
            let _ = game.step(150, GameInput::Trigger { side: wrong1, pressed: false });
            match kind {
                "manual" => {
                    let out = game.step(200, GameInput::Pause);
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::Paused,
                            pause_reason: Some(PauseReason::Manual),
                            resumable: true,
                            ..
                        }
                    ));
                    let _ = game.step(250, GameInput::Pose(PoseQuality::Valid));
                    let out = game.step(300, GameInput::Resume);
                    assert_eq!(last_prompt(&out), orig_q1);
                }
                "disconnected" => {
                    // 斷線時伴隨踩住，恢復後送 Resume 應先停在 WaitCenter
                    let _ = game.step(350, GameInput::Trigger { side: wrong1, pressed: true });
                    let out = game.step(400, GameInput::Link(LinkState::Disconnected));
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::AnomalyPaused,
                            pause_reason: Some(PauseReason::Disconnected),
                            resumable: false,
                            ..
                        }
                    ));
                    // resumable=false 時送 ResumeGame 回 GameError
                    assert_eq!(
                        game.step(420, GameInput::Resume),
                        vec![GameOutput::GameError { error: "目前不能繼續".into() }]
                    );
                    let _ = game.step(450, GameInput::Pose(PoseQuality::Valid));
                    let out = game.step(460, GameInput::Link(LinkState::Connected));
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::AnomalyPaused,
                            resumable: true,
                            ..
                        }
                    ));
                    // 不會自動繼續；送 ResumeGame 時仍踩著 → WaitCenter
                    let out = game.step(480, GameInput::Resume);
                    assert!(matches!(out[0], GameOutput::GameState { phase: GamePhase::WaitCenter, .. }));
                    let out = game.step(500, GameInput::Trigger { side: wrong1, pressed: false });
                    assert_eq!(last_prompt(&out), orig_q1);
                }
                "stale" => {
                    let out = game.step(600, GameInput::Link(LinkState::Stale));
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::AnomalyPaused,
                            pause_reason: Some(PauseReason::Stale),
                            resumable: false,
                            ..
                        }
                    ));
                    let _ = game.step(650, GameInput::Pose(PoseQuality::Valid));
                    let _ = game.step(660, GameInput::Link(LinkState::Connected));
                    let out = game.step(700, GameInput::Resume);
                    assert_eq!(last_prompt(&out), orig_q1);
                }
                "pose_lost" => {
                    // 連續 1 秒沒有 Valid Pose（t=650 之後到 t=1650）
                    let _ = game.step(1000, GameInput::Pose(PoseQuality::LowConfidence));
                    let out = game.step(1650, GameInput::Timeout);
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::AnomalyPaused,
                            pause_reason: Some(PauseReason::PoseLost),
                            resumable: false,
                            ..
                        }
                    ));
                    let out = game.step(1700, GameInput::Pose(PoseQuality::Valid));
                    assert!(matches!(
                        out[0],
                        GameOutput::GameState {
                            phase: GamePhase::AnomalyPaused,
                            resumable: true,
                            ..
                        }
                    ));
                    let out = game.step(1750, GameInput::Resume);
                    assert_eq!(last_prompt(&out), orig_q1);
                }
                _ => unreachable!(),
            }
        }

        // 重新開始的第 1 題一發命中：之前的錯誤發射不算，所以 first_try 為 true、wrong_shots 為 0
        let out = game.step(1900, GameInput::Trigger { side: orig_q1.1, pressed: true });
        assert!(matches!(
            &out[1],
            GameOutput::TrialResult(r) if r.hit && r.first_try && r.wrong_shots == 0
        ));

        // 異常發生在 Feedback：成績保留，繼續並放開後出第 2 題
        let _ = game.step(2000, GameInput::Link(LinkState::Stale));
        let _ = game.step(2100, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(2150, GameInput::Link(LinkState::Connected));
        let out = game.step(2200, GameInput::Resume);
        assert!(matches!(out[0], GameOutput::GameState { phase: GamePhase::WaitCenter, trial_index: 1, score: 1, .. }));

        // 異常發生在 WaitCenter：成績保留，恢復並放開後出第 2 題
        let _ = game.step(2250, GameInput::Link(LinkState::Disconnected));
        let _ = game.step(2300, GameInput::Pose(PoseQuality::Valid));
        let _ = game.step(2320, GameInput::Link(LinkState::Connected));
        let _ = game.step(2350, GameInput::Resume);
        let out = game.step(2400, GameInput::Trigger { side: orig_q1.1, pressed: false });
        assert_eq!(last_prompt(&out).0, 2);

        // 不合時機的指令：在 Prompt 送 ResumeGame → 目前不能繼續
        assert_eq!(
            game.step(2450, GameInput::Resume),
            vec![GameOutput::GameError { error: "目前不能繼續".into() }]
        );

        // 手動暫停中發生多重異常：Paused → AnomalyPaused，且 Disconnected > Stale > PoseLost
        let _ = game.step(2500, GameInput::Pause);
        assert_eq!(
            game.step(2510, GameInput::Pause),
            vec![GameOutput::GameError { error: "目前不能暫停".into() }]
        );
        let out = game.step(3300, GameInput::Timeout); // t=2300 + 1000 → PoseLost
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::AnomalyPaused,
                pause_reason: Some(PauseReason::PoseLost),
                resumable: false,
                ..
            }
        ));
        let out = game.step(3350, GameInput::Link(LinkState::Stale));
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                pause_reason: Some(PauseReason::Stale),
                resumable: false,
                ..
            }
        ));
        let out = game.step(3400, GameInput::Link(LinkState::Disconnected));
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                pause_reason: Some(PauseReason::Disconnected),
                resumable: false,
                ..
            }
        ));
        // 只恢復連線，姿態尚未恢復：resumable 仍為 false，原因降回 PoseLost
        let out = game.step(3450, GameInput::Link(LinkState::Connected));
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                pause_reason: Some(PauseReason::PoseLost),
                resumable: false,
                ..
            }
        ));
        // 姿態也恢復：resumable 才變 true
        let out = game.step(3500, GameInput::Pose(PoseQuality::Valid));
        assert!(matches!(
            out[0],
            GameOutput::GameState {
                phase: GamePhase::AnomalyPaused,
                resumable: true,
                ..
            }
        ));

        // 提前結束 (EndGame)：保留已完成第 1 題，status: Aborted, abort_reason: "Manual"
        let out = game.step(3550, GameInput::End);
        assert!(game.is_finished());
        assert!(matches!(
            out.as_slice(),
            [
                GameOutput::GameState { phase: GamePhase::Finished, score: 1, .. },
                GameOutput::SessionResult(SessionResult {
                    status: SessionStatus::Aborted,
                    abort_reason: Some(ref r),
                    questions: 1,
                    hits: 1,
                    ..
                })
            ] if r == "Manual"
        ));

        // 已結束後再送指令 → 沒有進行中的遊戲
        for cmd in [GameInput::Pause, GameInput::Resume, GameInput::End] {
            assert_eq!(game.step(3600, cmd), vec![no_active_game_error()]);
        }
    }

    #[test]
    fn pose_lost_counts_from_last_valid_pose_before_start() {
        let cfg = GameConfig::from_params(params(Difficulty::Basic, Format::Trials)).unwrap();
        let (mut game, _) = GameSession::start("SP0".into(), cfg, 5, 1_000, 100, (false, false));
        assert_eq!(game.next_deadline_ms(), Some(1_100));
        assert!(game.step(1_099, GameInput::Timeout).is_empty());
        let out = game.step(1_101, GameInput::Timeout);
        assert!(matches!(out.as_slice(), [GameOutput::GameState { phase: GamePhase::AnomalyPaused, pause_reason: Some(PauseReason::PoseLost), resumable: false, .. }]));
    }

    #[test]
    fn timed_mode_streak_and_expiry_in_feedback_or_wait_center() {
        let mut p = params(Difficulty::Basic, Format::Timed);
        p.duration_ms = Some(10_000);
        p.answer_ms = Some(4_000);
        let cfg = GameConfig::from_params(p).unwrap();

        let (mut game, out) = GameSession::start("ST1".into(), cfg.clone(), 3, 0, 0, (false, false));
        assert!(matches!(out[0], GameOutput::GameState { phase: GamePhase::Prompt, streak: 0, .. }));
        let mut target = last_prompt(&out).1;
        for (press_ms, release_ms, next_ms, first_try, exp_streak) in [
            (400u64, 500u64, 1_400u64, true, 1u32),
            (1_800, 1_900, 2_800, true, 2),
            (3_400, 3_500, 4_400, false, 0),
        ] {
            let _ = game.step(press_ms - 300, GameInput::Pose(PoseQuality::Valid));
            if !first_try {
                let wrong = other_side(target);
                assert!(matches!(game.step(press_ms - 200, GameInput::Trigger { side: wrong, pressed: true }).as_slice(), [GameOutput::Shot { hit: false, .. }]));
                let _ = game.step(press_ms - 150, GameInput::Trigger { side: wrong, pressed: false });
            }
            let out = game.step(press_ms, GameInput::Trigger { side: target, pressed: true });
            assert!(matches!(out[2], GameOutput::GameState { phase: GamePhase::Feedback, streak, .. } if streak == exp_streak));
            let _ = game.step(release_ms, GameInput::Trigger { side: target, pressed: false });
            let _ = game.step(next_ms - 400, GameInput::Pose(PoseQuality::Valid));
            let out = game.step(next_ms, GameInput::Timeout);
            assert!(matches!(out[0], GameOutput::GameState { phase: GamePhase::Prompt, streak, .. } if streak == exp_streak));
            target = last_prompt(&out).1;
        }
        for ms in [4_800, 5_600, 6_400, 7_200, 8_000] {
            let _ = game.step(ms, GameInput::Pose(PoseQuality::Valid));
        }
        let _ = game.step(8_400, GameInput::Timeout);
        let _ = game.step(8_800, GameInput::Pose(PoseQuality::Valid));
        let t5 = last_prompt(&game.step(9_400, GameInput::Timeout)).1;
        let _ = game.step(9_500, GameInput::Pose(PoseQuality::Valid));
        assert!(matches!(game.step(9_600, GameInput::Trigger { side: t5, pressed: true })[2], GameOutput::GameState { phase: GamePhase::Feedback, streak: 1, .. }));
        assert!(matches!(
            game.step(10_000, GameInput::Timeout).as_slice(),
            [GameOutput::GameState { phase: GamePhase::Finished, streak: 1, remaining_ms: Some(0), .. }, GameOutput::SessionResult(SessionResult { status: SessionStatus::Completed, questions: 5, hits: 4, first_try: 3, misses: 1, best_streak: 2, .. })]
        ));

        let (mut game2, out) = GameSession::start("ST2".into(), cfg, 9, 0, 0, (false, false));
        let t1 = last_prompt(&out).1;
        for (ms, ev) in [
            (500, GameInput::Trigger { side: t1, pressed: true }),
            (600, GameInput::Trigger { side: t1, pressed: false }),
            (900, GameInput::Pose(PoseQuality::Valid)),
            (1_500, GameInput::Timeout),
            (1_800, GameInput::Pose(PoseQuality::Valid)),
            (2_000, GameInput::Pause),
            (2_100, GameInput::Trigger { side: Side::Left, pressed: true }),
            (2_400, GameInput::Pose(PoseQuality::Valid)),
        ] {
            let _ = game2.step(ms, ev);
        }
        assert!(matches!(game2.step(2_500, GameInput::Resume).as_slice(), [GameOutput::GameState { phase: GamePhase::WaitCenter, trial_index: 2, .. }]));
        for ms in (3_000..10_500).step_by(800) {
            let _ = game2.step(ms, GameInput::Pose(PoseQuality::Valid));
        }
        assert!(matches!(
            game2.step(10_500, GameInput::Timeout).as_slice(),
            [GameOutput::GameState { phase: GamePhase::Finished, remaining_ms: Some(0), .. }, GameOutput::SessionResult(SessionResult { status: SessionStatus::Completed, questions: 1, hits: 1, .. })]
        ));
    }
}
