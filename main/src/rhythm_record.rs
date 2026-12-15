
use crate::{recording::SessionRecording, Difficulty, Format, SessionResult, SessionStatus, Source};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct RhythmSummary {
    pub elapsed_ms: u32,
    pub left_hits: u32,
    pub right_hits: u32,
    pub misses: u32,
    pub best_streak: u32,
    pub closed: bool,
}

pub(crate) struct RhythmRecording {
    pub id: String,
    pub user_id: String,
    pub started_at_ms: i64,
    pub source: Source,
    pub calibration_version: i64,
    pub samples: SessionRecording,
    pub finished: Option<SessionResult>,
}

impl RhythmRecording {
    pub fn summarize(&self, summary: RhythmSummary) -> Result<SessionResult, &'static str> {
        let hits = summary.left_hits.checked_add(summary.right_hits).ok_or("命中數超出範圍")?;
        let score = hits.checked_mul(100).ok_or("分數超出範圍")?;
        if summary.misses > 5 || summary.best_streak > hits {
            return Err("無限模式的結算資料有誤");
        }
        let complete = summary.misses == 5;
        Ok(SessionResult {
            session_id: self.id.clone(),
            user_id: self.user_id.clone(),
            difficulty: Difficulty::Infinite,
            format: Format::Endless,
            trials: None,
            duration_ms: Some(summary.elapsed_ms),
            answer_ms: 0,
            status: if complete { SessionStatus::Completed } else { SessionStatus::Aborted },
            abort_reason: (!complete).then(|| if summary.closed { "AppClosed" } else { "Manual" }.into()),
            questions: hits + summary.misses,
            hits,
            first_try: 0,
            misses: summary.misses,
            left_hits: summary.left_hits,
            right_hits: summary.right_hits,
            best_streak: summary.best_streak,
            score: Some(score),
            rt_left_ms: None,
            rt_left_n: 0,
            rt_right_ms: None,
            rt_right_n: 0,
            badges: Vec::new(),
            started_at_ms: self.started_at_ms,
            source: self.source,
            calibration_version: Some(self.calibration_version),
        })
    }

    pub fn csv(&self, score: u32, best_streak: u32) -> String {
        let summary = format!("{score},{best_streak}");
        let headings = "session_score,best_combo";
        let Some(samples) = self.samples.csv() else {
            return format!("{headings}\n{summary}\n");
        };
        let mut rows = samples.lines();
        let mut csv = format!("{},{headings}\n", rows.next().unwrap_or_default());
        for row in rows {
            writeln!(csv, "{row},{summary}").unwrap();
        }
        csv
    }
}
