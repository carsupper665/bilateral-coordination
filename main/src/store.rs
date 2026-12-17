use crate::{
    game::{summarize, GameConfig},
    summary::{AiDraft, DraftStatus, Review, NOTICE},
    Calibration, Difficulty, Error, Format, SessionResult, SessionStatus, Side, Source, TrialResult,
};
use serde::{Deserialize, Serialize};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    Row, SqlitePool,
};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_CONNECTIONS: u32 = 4;
const MAX_USER_ID_LEN: usize = 32;
pub(crate) const GARDEN_ROOKIE: &str = "GardenRookie";
const GOAL_BADGES: [&str; 3] = [GARDEN_ROOKIE, "SharpGuard", "SideCaptain"];
const SESSION_COLUMNS: &str = "session_id, user_id, started_at_ms, source, calibration_version,
    difficulty, format, trials, duration_ms, answer_ms, status, abort_reason, questions, hits,
    first_try, misses, left_hits, right_hits, best_streak, rt_left_ms, rt_left_n, rt_right_ms,
    rt_right_n, badges, score";

pub(crate) async fn connect(url: &str, debug: bool) -> Result<SqlitePool, Error> {
    let options = if !url.is_empty() {
        url.parse::<SqliteConnectOptions>()?
    } else if debug {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = manifest.with_file_name("data");
        std::fs::create_dir_all(&dir)?;
        SqliteConnectOptions::new()
            .filename(dir.join("dev.sqlite"))
            .create_if_missing(true)
    } else {
        return Err("DATABASE_URL is required when DEBUG is disabled".into());
    };
    // 記憶體資料庫每條連線各有一份，只能用單一連線且不可回收，否則資料會消失。
    let pool = if url.contains(":memory:") {
        SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
    } else {
        SqlitePoolOptions::new().max_connections(MAX_CONNECTIONS)
    }
    .connect_with(options)
    .await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

pub(crate) async fn latest(db: &SqlitePool) -> Result<Option<Calibration>, sqlx::Error> {
    let row = sqlx::query("SELECT * FROM calibrations ORDER BY version DESC LIMIT 1")
        .fetch_optional(db)
        .await?;
    row.map(|row| {
        let values = |prefix: &str| {
            let mut values = [None; 4];
            for (slot, channel) in values.iter_mut().zip(["fl", "fr", "rl", "rr"]) {
                *slot = row.try_get(format!("{prefix}_{channel}").as_str())?;
            }
            Ok::<_, sqlx::Error>(values)
        };
        Ok(Calibration {
            version: row.try_get("version")?,
            created_at_ms: row.try_get("created_at_ms")?,
            offset: values("offset")?,
            scale: values("scale")?,
            weight_kg: values("weight_kg")?,
            step: row.try_get("step")?,
        })
    })
    .transpose()
}

pub(crate) async fn append(db: &SqlitePool, next: &mut Calibration) -> Result<(), Error> {
    next.created_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?;
    let mut insert = sqlx::query(
        "INSERT INTO calibrations (
            version, created_at_ms, step, offset_fl, offset_fr, offset_rl, offset_rr,
            scale_fl, scale_fr, scale_rl, scale_rr, weight_kg_fl, weight_kg_fr, weight_kg_rl, weight_kg_rr
        ) VALUES ((SELECT COALESCE(MAX(version), 0) + 1 FROM calibrations),
            $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
        RETURNING version",
    ).bind(next.created_at_ms).bind(&next.step);
    for value in next
        .offset
        .into_iter()
        .chain(next.scale)
        .chain(next.weight_kg)
    {
        insert = insert.bind(value);
    }
    let rows = insert.fetch_all(db).await?;
    let row = rows.first().ok_or(sqlx::Error::RowNotFound)?;
    next.version = row.try_get("version")?;
    Ok(())
}

fn parse_enum<T: Copy + std::fmt::Debug>(text: &str, all: &[T]) -> Result<T, Error> {
    all.iter()
        .copied()
        .find(|value| format!("{value:?}") == text)
        .ok_or_else(|| format!("資料庫內有無法辨識的值：{text}").into())
}

pub(crate) async fn add_user(db: &SqlitePool, user_id: &str) -> Result<(), Error> {
    let valid = !user_id.is_empty()
        && user_id.len() <= MAX_USER_ID_LEN
        && user_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid {
        return Err("代號只能用英文字母、數字、底線與連字號，長度 1 到 32 個字".into());
    }
    let done = sqlx::query("INSERT INTO users (user_id, created_at_ms) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(user_id)
        .bind(i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err("這個代號已經存在".into());
    }
    Ok(())
}

pub(crate) async fn list_users(db: &SqlitePool) -> Result<Vec<String>, Error> {
    let rows = sqlx::query("SELECT user_id FROM users ORDER BY created_at_ms, user_id")
        .fetch_all(db)
        .await?;
    Ok(rows.iter().map(|row| row.try_get("user_id")).collect::<Result<_, _>>()?)
}

pub(crate) async fn user_exists(db: &SqlitePool, user_id: &str) -> Result<bool, Error> {
    let row = sqlx::query("SELECT 1 FROM users WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    Ok(row.is_some())
}

pub(crate) async fn save_session(
    db: &SqlitePool,
    result: &SessionResult,
    trials: &[TrialResult],
    recording_csv: Option<&str>,
) -> Result<(), Error> {
    let mut tx = db.begin().await?;
    sqlx::query(&format!(
        "INSERT INTO sessions ({SESSION_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
            $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25)"
    ))
    .bind(&result.session_id).bind(&result.user_id).bind(result.started_at_ms)
    .bind(format!("{:?}", result.source))
    .bind(result.calibration_version)
    .bind(format!("{:?}", result.difficulty)).bind(format!("{:?}", result.format))
    .bind(result.trials).bind(result.duration_ms).bind(result.answer_ms)
    .bind(format!("{:?}", result.status))
    .bind(&result.abort_reason)
    .bind(result.questions).bind(result.hits).bind(result.first_try).bind(result.misses)
    .bind(result.left_hits).bind(result.right_hits).bind(result.best_streak)
    .bind(result.rt_left_ms).bind(result.rt_left_n).bind(result.rt_right_ms).bind(result.rt_right_n)
    .bind(result.badges.join(","))
    .bind(result.score)
    .execute(&mut *tx)
    .await?;
    for trial in trials {
        sqlx::query(
            "INSERT INTO trials (session_id, trial_index, target, left_dist, right_dist, hit, first_try,
                wrong_shots, first_side, prompt_at_ms, first_at_ms, reaction_ms)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(&trial.session_id).bind(trial.trial_index)
        .bind(format!("{:?}", trial.target)).bind(trial.left_dist).bind(trial.right_dist)
        .bind(trial.hit).bind(trial.first_try).bind(trial.wrong_shots)
        .bind(trial.first_side.map(|side| format!("{side:?}")))
        .bind(trial.prompt_at_ms as i64)
        .bind(trial.first_at_ms.map(|value| value as i64))
        .bind(trial.reaction_ms.map(|value| value as i64))
        .execute(&mut *tx)
        .await?;
    }
    if let Some(csv) = recording_csv {
        sqlx::query("UPDATE sessions SET recording_csv = $1 WHERE session_id = $2")
            .bind(csv)
            .bind(&result.session_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn get_session_recording(db: &SqlitePool, id: &str) -> Result<Option<String>, Error> {
    Ok(sqlx::query_scalar::<_, Option<String>>("SELECT recording_csv FROM sessions WHERE session_id = $1")
        .bind(id)
        .fetch_optional(db)
        .await?
        .flatten())
}

fn session_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<SessionResult, Error> {
    let number = |name: &str| row.try_get::<i64, _>(name).map(|value| value as u32);
    let optional = |name: &str| {
        row.try_get::<Option<i64>, _>(name)
            .map(|value| value.map(|value| value as u32))
    };
    let badges: String = row.try_get("badges")?;
    Ok(SessionResult {
        session_id: row.try_get("session_id")?,
        user_id: row.try_get("user_id")?,
        difficulty: parse_enum(&row.try_get::<String, _>("difficulty")?, &[Difficulty::Basic, Difficulty::Advanced, Difficulty::Infinite])?,
        format: parse_enum(&row.try_get::<String, _>("format")?, &[Format::Trials, Format::Timed, Format::Endless])?,
        trials: optional("trials")?,
        duration_ms: optional("duration_ms")?,
        answer_ms: number("answer_ms")?,
        status: parse_enum(
            &row.try_get::<String, _>("status")?,
            &[SessionStatus::Completed, SessionStatus::Aborted],
        )?,
        abort_reason: row.try_get("abort_reason")?,
        questions: number("questions")?,
        hits: number("hits")?,
        first_try: number("first_try")?,
        misses: number("misses")?,
        left_hits: number("left_hits")?,
        right_hits: number("right_hits")?,
        best_streak: number("best_streak")?,
        score: optional("score")?,
        rt_left_ms: row.try_get("rt_left_ms")?,
        rt_left_n: number("rt_left_n")?,
        rt_right_ms: row.try_get("rt_right_ms")?,
        rt_right_n: number("rt_right_n")?,
        badges: badges.split(',').filter(|badge| !badge.is_empty()).map(String::from).collect(),
        started_at_ms: row.try_get("started_at_ms")?,
        source: parse_enum(&row.try_get::<String, _>("source")?, &[Source::Simulated, Source::Device])?,
        calibration_version: row.try_get("calibration_version")?,
    })
}

fn trial_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<TrialResult, Error> {
    let sides = [Side::Left, Side::Right];
    let optional = |name: &str| {
        row.try_get::<Option<i64>, _>(name)
            .map(|value| value.map(|value| value as u64))
    };
    Ok(TrialResult {
        session_id: row.try_get("session_id")?,
        trial_index: row.try_get::<i64, _>("trial_index")? as u32,
        target: parse_enum(&row.try_get::<String, _>("target")?, &sides)?,
        left_dist: row.try_get::<i64, _>("left_dist")? as u8,
        right_dist: row.try_get::<i64, _>("right_dist")? as u8,
        hit: row.try_get("hit")?,
        first_try: row.try_get("first_try")?,
        wrong_shots: row.try_get::<i64, _>("wrong_shots")? as u32,
        first_side: row
            .try_get::<Option<String>, _>("first_side")?
            .map(|text| parse_enum(&text, &sides))
            .transpose()?,
        prompt_at_ms: row.try_get::<i64, _>("prompt_at_ms")? as u64,
        first_at_ms: optional("first_at_ms")?,
        reaction_ms: optional("reaction_ms")?,
    })
}

/// 讀回單場與逐題明細，並用結算函式重算，與存下的結算不一致就回錯誤。
pub(crate) async fn get_session(
    db: &SqlitePool,
    session_id: &str,
) -> Result<(SessionResult, Vec<TrialResult>), Error> {
    let row = sqlx::query(&format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE session_id = $1"))
        .bind(session_id)
        .fetch_optional(db)
        .await?
        .ok_or("找不到這個場次")?;
    let result = session_from_row(&row)?;
    if result.best_streak > result.hits {
        return Err("場次的結算與逐題明細不一致".into());
    }
    if result.format == Format::Endless {
        return Ok((result, Vec::new()));
    }
    let rows = sqlx::query("SELECT * FROM trials WHERE session_id = $1 ORDER BY trial_index")
        .bind(session_id)
        .fetch_all(db)
        .await?;
    let trials = rows.iter().map(trial_from_row).collect::<Result<Vec<_>, _>>()?;
    let config = GameConfig {
        user_id: result.user_id.clone(),
        difficulty: result.difficulty,
        format: result.format,
        trials: result.trials,
        duration_ms: result.duration_ms,
        answer_ms: result.answer_ms,
    };
    let mut expected = summarize(
        result.session_id.clone(),
        &config,
        result.status,
        result.abort_reason.clone(),
        &trials,
    );
    expected.started_at_ms = result.started_at_ms;
    expected.source = result.source;
    expected.calibration_version = result.calibration_version;
    // 逐題明細無法還原暫停重出前的斷連擊，保留場次記錄的最高值。
    expected.best_streak = result.best_streak;
    let mut stored = result.clone();
    stored.badges.retain(|badge| badge != GARDEN_ROOKIE);
    if stored != expected {
        return Err("場次的結算與逐題明細不一致".into());
    }
    Ok((result, trials))
}

pub(crate) async fn query_sessions(
    db: &SqlitePool,
    user_id: &str,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    difficulty: Option<Difficulty>,
    format: Option<Format>,
) -> Result<Vec<SessionResult>, Error> {
    let rows = sqlx::query(&format!(
        "SELECT {SESSION_COLUMNS} FROM sessions
        WHERE user_id = $1
            AND ($2 IS NULL OR started_at_ms >= $2)
            AND ($3 IS NULL OR started_at_ms <= $3)
            AND ($4 IS NULL OR difficulty = $4)
            AND ($5 IS NULL OR format = $5)
        ORDER BY started_at_ms DESC, session_id DESC"
    ))
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .bind(difficulty.map(|value| format!("{value:?}")))
    .bind(format.map(|value| format!("{value:?}")))
    .fetch_all(db)
    .await?;
    rows.iter().map(session_from_row).collect()
}

pub(crate) async fn get_goal_badge(db: &SqlitePool, user_id: &str) -> Result<Option<String>, Error> {
    let row = sqlx::query("SELECT goal_badge FROM users WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .ok_or("找不到這個代號")?;
    Ok(row.try_get("goal_badge")?)
}

pub(crate) async fn set_goal_badge(
    db: &SqlitePool,
    user_id: &str,
    badge: Option<&str>,
) -> Result<(), Error> {
    if badge.is_some_and(|badge| !GOAL_BADGES.contains(&badge)) {
        return Err("不認得這個徽章".into());
    }
    let done = sqlx::query("UPDATE users SET goal_badge = $1 WHERE user_id = $2")
        .bind(badge)
        .bind(user_id)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err("找不到這個代號".into());
    }
    Ok(())
}

/// `CompareSessions` 的一組：五項設定相同的場次，依開始時間舊到新。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComparableGroup {
    pub difficulty: Difficulty,
    pub format: Format,
    pub trials: Option<u32>,
    pub duration_ms: Option<u32>,
    pub answer_ms: u32,
    pub items: Vec<SessionResult>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardEntry {
    pub rank: u32,
    pub user_id: String,
    pub result: SessionResult,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffMember {
    pub staff_id: String,
    pub name: String,
}

type RankKey = fn(&SessionResult) -> (u32, u32);

/// 成績最好的排法：先比命中，再比首次選對；兩項都相同並列同名次（1、1、3），並列依開始時間舊到新。
pub(crate) fn rank_sessions(items: Vec<SessionResult>) -> Vec<(u32, SessionResult)> {
    rank_by(items, |item| (item.hits, item.first_try))
}

fn rank_by(
    mut items: Vec<SessionResult>,
    score: RankKey,
) -> Vec<(u32, SessionResult)> {
    items.sort_by(|a, b| {
        score(b).cmp(&score(a))
            .then(a.started_at_ms.cmp(&b.started_at_ms))
            .then(a.session_id.cmp(&b.session_id))
    });
    let mut ranked: Vec<(u32, SessionResult)> = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let rank = match ranked.last() {
            Some((rank, last)) if score(last) == score(&item) => *rank,
            _ => index as u32 + 1,
        };
        ranked.push((rank, item));
    }
    ranked
}

pub(crate) async fn compare_sessions(
    db: &SqlitePool,
    user_id: &str,
    difficulty: Option<Difficulty>,
    format: Option<Format>,
) -> Result<Vec<ComparableGroup>, Error> {
    let mut items = query_sessions(db, user_id, None, None, difficulty, format).await?;
    items.reverse();
    let mut groups: Vec<ComparableGroup> = Vec::new();
    for item in items {
        let same = |g: &&mut ComparableGroup| {
            (g.difficulty, g.format, g.trials, g.duration_ms, g.answer_ms)
                == (item.difficulty, item.format, item.trials, item.duration_ms, item.answer_ms)
        };
        match groups.iter_mut().find(same) {
            Some(group) => group.items.push(item),
            None => groups.push(ComparableGroup {
                difficulty: item.difficulty,
                format: item.format,
                trials: item.trials,
                duration_ms: item.duration_ms,
                answer_ms: item.answer_ms,
                items: vec![item],
            }),
        }
    }
    Ok(groups)
}

/// 相同設定（五項，null 與 null 視為相同）、已完成的場次；`user_id` 為 None 時不限使用者。
async fn completed_with_settings(
    db: &SqlitePool,
    user_id: Option<&str>,
    settings: (Difficulty, Format, Option<u32>, Option<u32>, u32),
) -> Result<Vec<SessionResult>, Error> {
    let (difficulty, format, trials, duration_ms, answer_ms) = settings;
    let rows = sqlx::query(&format!(
        "SELECT {SESSION_COLUMNS} FROM sessions
        WHERE status = 'Completed' AND ($1 IS NULL OR user_id = $1)
            AND difficulty = $2 AND format = $3 AND answer_ms = $6
            AND (($4 IS NULL AND trials IS NULL) OR trials = $4)
            AND (($5 IS NULL AND duration_ms IS NULL) OR duration_ms = $5)"
    ))
    .bind(user_id)
    .bind(format!("{difficulty:?}"))
    .bind(format!("{format:?}"))
    .bind(trials)
    .bind(duration_ms)
    .bind(answer_ms)
    .fetch_all(db)
    .await?;
    rows.iter().map(session_from_row).collect()
}

/// 同一使用者、相同設定、已完成的場次中（不含這場本身）成績最好的一場。
pub(crate) async fn personal_best(db: &SqlitePool, session_id: &str) -> Result<Option<SessionResult>, Error> {
    let (this, _) = get_session(db, session_id).await?;
    let settings = (this.difficulty, this.format, this.trials, this.duration_ms, this.answer_ms);
    let others = completed_with_settings(db, Some(&this.user_id), settings)
        .await?
        .into_iter()
        .filter(|item| item.session_id != session_id)
        .collect();
    Ok(rank_sessions(others).into_iter().next().map(|(_, best)| best))
}

/// 每位使用者只列相同設定下最好的一場，名次照 `rank_sessions`。
pub(crate) async fn leaderboard(
    db: &SqlitePool,
    settings: (Difficulty, Format, Option<u32>, Option<u32>, u32),
) -> Result<Vec<LeaderboardEntry>, Error> {
    let (items, score): (Vec<SessionResult>, RankKey) =
        if settings.0 == Difficulty::Infinite && settings.1 == Format::Endless {
            let rows = sqlx::query(&format!(
                "SELECT {SESSION_COLUMNS} FROM sessions
                 WHERE difficulty = 'Infinite' AND format = 'Endless'
                   AND score IS NOT NULL AND (status = 'Completed' OR abort_reason = 'Manual')"
            ))
            .fetch_all(db).await?;
            (rows.iter().map(session_from_row).collect::<Result<_, _>>()?,
             |item| (item.score.unwrap_or_default(), item.best_streak))
        } else {
            (completed_with_settings(db, None, settings).await?, |item| (item.hits, item.first_try))
        };

    let mut seen = std::collections::HashSet::new();
    let bests = rank_by(items, score)
        .into_iter()
        .filter(|(_, item)| seen.insert(item.user_id.clone()))
        .map(|(_, item)| item)
        .collect();
    Ok(rank_by(bests, score)
        .into_iter()
        .map(|(rank, result)| LeaderboardEntry { rank, user_id: result.user_id.clone(), result })
        .collect())
}

pub(crate) async fn list_staff(db: &SqlitePool) -> Result<Vec<StaffMember>, Error> {
    let rows = sqlx::query("SELECT staff_id, name FROM staff ORDER BY staff_id")
        .fetch_all(db)
        .await?;
    rows.iter()
        .map(|row| {
            Ok(StaffMember {
                staff_id: row.try_get("staff_id")?,
                name: row.try_get("name")?,
            })
        })
        .collect()
}

pub(crate) async fn list_granted_users(db: &SqlitePool, staff_id: &str) -> Result<Vec<String>, Error> {
    let exists = sqlx::query("SELECT 1 FROM staff WHERE staff_id = $1")
        .bind(staff_id)
        .fetch_optional(db)
        .await?;
    if exists.is_none() {
        return Err("找不到這位人員".into());
    }
    let rows = sqlx::query("SELECT user_id FROM grants WHERE staff_id = $1 ORDER BY user_id")
        .bind(staff_id)
        .fetch_all(db)
        .await?;
    Ok(rows.iter().map(|row| row.try_get("user_id")).collect::<Result<_, _>>()?)
}

pub(crate) async fn has_grant(db: &SqlitePool, staff_id: &str, user_id: &str) -> Result<bool, Error> {
    let row = sqlx::query("SELECT 1 FROM grants WHERE staff_id = $1 AND user_id = $2")
        .bind(staff_id)
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    Ok(row.is_some())
}

/// 草稿 ID：開局時間毫秒＋奈秒尾數，避免同一毫秒撞號。
pub(crate) fn new_draft_id(now_ms: i64) -> String {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    format!("D{now_ms}-{nonce:09}")
}

pub(crate) async fn save_draft(db: &SqlitePool, d: &AiDraft) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO drafts (draft_id, user_id, staff_id, question, used_sessions, text, facts, limits,
         unverified_numbers, model, created_at_ms) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(&d.draft_id)
    .bind(&d.user_id)
    .bind(&d.staff_id)
    .bind(&d.question)
    .bind(serde_json::to_string(&d.used_sessions)?)
    .bind(&d.text)
    .bind(serde_json::to_string(&d.facts)?)
    .bind(serde_json::to_string(&d.limits)?)
    .bind(serde_json::to_string(&d.unverified_numbers)?)
    .bind(&d.model)
    .bind(d.created_at_ms)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn add_review(db: &SqlitePool, draft_id: &str, r: &Review) -> Result<(), Error> {
    sqlx::query("INSERT INTO draft_reviews (draft_id, staff_id, edited_text, approved, at_ms) VALUES ($1, $2, $3, $4, $5)")
        .bind(draft_id)
        .bind(&r.staff_id)
        .bind(&r.edited_text)
        .bind(r.approved)
        .bind(r.at_ms)
        .execute(db)
        .await?;
    Ok(())
}

async fn draft_from_row(db: &SqlitePool, row: &sqlx::sqlite::SqliteRow) -> Result<AiDraft, Error> {
    let draft_id: String = row.try_get("draft_id")?;
    let reviews = sqlx::query("SELECT staff_id, edited_text, approved, at_ms FROM draft_reviews WHERE draft_id = $1 ORDER BY review_id")
        .bind(&draft_id)
        .fetch_all(db)
        .await?
        .iter()
        .map(|r| {
            Ok(Review {
                staff_id: r.try_get("staff_id")?,
                edited_text: r.try_get("edited_text")?,
                approved: r.try_get("approved")?,
                at_ms: r.try_get("at_ms")?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let json = |col: &str| -> Result<String, Error> { Ok(row.try_get(col)?) };
    Ok(AiDraft {
        draft_id,
        user_id: row.try_get("user_id")?,
        staff_id: row.try_get("staff_id")?,
        status: if reviews.iter().any(|r| r.approved) { DraftStatus::Approved } else { DraftStatus::Pending },
        question: row.try_get("question")?,
        used_sessions: serde_json::from_str(&json("used_sessions")?)?,
        text: row.try_get("text")?,
        facts: serde_json::from_str(&json("facts")?)?,
        limits: serde_json::from_str(&json("limits")?)?,
        unverified_numbers: serde_json::from_str(&json("unverified_numbers")?)?,
        model: row.try_get("model")?,
        notice: NOTICE.into(),
        created_at_ms: row.try_get("created_at_ms")?,
        reviews,
    })
}

pub(crate) async fn get_draft(db: &SqlitePool, draft_id: &str) -> Result<Option<AiDraft>, Error> {
    match sqlx::query("SELECT * FROM drafts WHERE draft_id = $1").bind(draft_id).fetch_optional(db).await? {
        Some(row) => Ok(Some(draft_from_row(db, &row).await?)),
        None => Ok(None),
    }
}

/// 某位使用者的草稿，新到舊。
pub(crate) async fn list_drafts(db: &SqlitePool, user_id: &str) -> Result<Vec<AiDraft>, Error> {
    let rows = sqlx::query("SELECT * FROM drafts WHERE user_id = $1 ORDER BY created_at_ms DESC, draft_id DESC")
        .bind(user_id)
        .fetch_all(db)
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(draft_from_row(db, row).await?);
    }
    Ok(out)
}

pub(crate) async fn find_session(db: &SqlitePool, session_id: &str) -> Result<Option<SessionResult>, Error> {
    let row = sqlx::query(&format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE session_id = $1"))
        .bind(session_id)
        .fetch_optional(db)
        .await?;
    row.as_ref().map(session_from_row).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn memory() -> SqlitePool {
        connect("sqlite::memory:", false).await.unwrap()
    }

    fn trial(session_id: &str, index: u32, target: Side, hit: bool, first_try: bool, rt: Option<u64>) -> TrialResult {
        TrialResult {
            session_id: session_id.into(),
            trial_index: index,
            target,
            left_dist: 2,
            right_dist: 6,
            hit,
            first_try,
            wrong_shots: u32::from(!first_try),
            first_side: rt.map(|_| target),
            prompt_at_ms: u64::from(index) * 3000,
            first_at_ms: rt.map(|rt| u64::from(index) * 3000 + rt),
            reaction_ms: rt,
        }
    }

    fn config(difficulty: Difficulty, format: Format, user_id: &str) -> GameConfig {
        GameConfig {
            user_id: user_id.into(),
            difficulty,
            format,
            trials: (format == Format::Trials).then_some(10),
            duration_ms: (format == Format::Timed).then_some(30_000),
            answer_ms: 6000,
        }
    }

    fn sample_trials(session_id: &str) -> Vec<TrialResult> {
        vec![
            trial(session_id, 1, Side::Left, true, true, Some(400)),
            trial(session_id, 2, Side::Right, true, true, Some(500)),
            trial(session_id, 3, Side::Left, true, true, Some(300)),
            trial(session_id, 4, Side::Right, false, false, None),
            trial(session_id, 5, Side::Left, true, false, Some(900)),
        ]
    }

    fn session(config: &GameConfig, id: &str, started_at_ms: i64, trials: &[TrialResult]) -> SessionResult {
        let mut result = summarize(id.into(), config, SessionStatus::Completed, None, trials);
        result.started_at_ms = started_at_ms;
        result.source = Source::Device;
        result.calibration_version = Some(3);
        result
    }

    async fn save(db: &SqlitePool, cfg: &GameConfig, id: &str, started_at_ms: i64) -> SessionResult {
        let trials = sample_trials(id);
        let result = session(cfg, id, started_at_ms, &trials);
        save_session(db, &result, &trials, None).await.unwrap();
        result
    }

    #[tokio::test]
    async fn saved_session_reads_back_identically_and_matches_recomputation() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        let cfg = config(Difficulty::Basic, Format::Trials, "K01");
        let trials = sample_trials("S1");
        let mut result = session(&cfg, "S1", 1_700_000_000_000, &trials);
        result.badges.insert(0, GARDEN_ROOKIE.into());
        save_session(&db, &result, &trials, None).await.unwrap();
        let (read, read_trials) = get_session(&db, "S1").await.unwrap();
        assert_eq!(read, result);
        assert_eq!(read_trials, trials);
        assert_eq!(read.badges, ["GardenRookie", "SharpGuard"]);
        assert_eq!(get_session(&db, "S9").await.unwrap_err().to_string(), "找不到這個場次");
    }

    #[tokio::test]
    async fn saved_combo_survives_one_wrong_then_hit() {
        check_saved_combo(false, 2).await;
    }

    #[tokio::test]
    async fn saved_combo_keeps_reset_before_pause_and_replay() {
        check_saved_combo(true, 1).await;
    }

    async fn check_saved_combo(replay: bool, expected_best: u32) {
        use crate::game::{GameInput::*, GameOutput, GameSession};

        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        let mut cfg = config(Difficulty::Basic, Format::Trials, "K01");
        cfg.trials = Some(2);
        let (mut game, start) = GameSession::start("S1".into(), cfg, 7, 0, (false, false));
        let GameOutput::Prompt { target: first, .. } = start[1] else { panic!() };
        let hit = game.step(400, Trigger { side: first, pressed: true });
        game.step(600, Trigger { side: first, pressed: false });
        let next = game.step(1_400, Timeout);
        let GameOutput::Prompt { target, .. } = next[1] else { panic!() };
        let wrong = if target == Side::Left { Side::Right } else { Side::Left };
        game.step(1_800, Trigger { side: wrong, pressed: true });
        game.step(2_000, Trigger { side: wrong, pressed: false });
        if replay {
            game.step(2_400, Trigger { side: wrong, pressed: true });
            game.step(2_600, Trigger { side: wrong, pressed: false });
            game.step(2_800, Pause);
            let resumed = game.step(4_000, Resume);
            assert_eq!(resumed[1], next[1]);
        }
        let retry = game.step(4_400, Trigger { side: target, pressed: true });
        let (GameOutput::TrialResult(a), GameOutput::TrialResult(b)) = (&hit[1], &retry[1]) else {
            panic!()
        };
        let trials = vec![a.clone(), b.clone()];
        game.step(4_600, Trigger { side: target, pressed: false });
        let end = game.step(5_400, Timeout);
        let GameOutput::SessionResult(result) = &end[1] else { panic!() };
        assert_eq!((result.hits, result.best_streak), (2, expected_best));
        save_session(&db, result, &trials, None).await.unwrap();
        assert_eq!(get_session(&db, "S1").await.unwrap(), (result.clone(), trials));
    }

    #[tokio::test]
    async fn best_streak_above_hits_is_rejected_on_read() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        save(&db, &config(Difficulty::Basic, Format::Trials, "K01"), "S1", 1).await;
        sqlx::query("UPDATE sessions SET best_streak = hits + 1").execute(&db).await.unwrap();
        assert_eq!(
            get_session(&db, "S1").await.unwrap_err().to_string(),
            "場次的結算與逐題明細不一致"
        );
    }

    #[tokio::test]
    async fn aborted_session_keeps_finished_trials_and_reason() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        let cfg = config(Difficulty::Advanced, Format::Timed, "K01");
        let trials = sample_trials("S1")[..2].to_vec();
        let mut result = summarize("S1".into(), &cfg, SessionStatus::Aborted, Some("Manual".into()), &trials);
        result.started_at_ms = 5;
        save_session(&db, &result, &trials, None).await.unwrap();
        let (read, read_trials) = get_session(&db, "S1").await.unwrap();
        assert_eq!((read.status, read.abort_reason.as_deref(), read.questions), (SessionStatus::Aborted, Some("Manual"), 2));
        assert_eq!(read.duration_ms, Some(30_000));
        assert_eq!(read.trials, None);
        assert_eq!(read_trials, trials);
        assert_eq!(read, result);
    }

    #[tokio::test]
    async fn tampered_totals_are_detected_on_read() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        save(&db, &config(Difficulty::Basic, Format::Trials, "K01"), "S1", 1).await;
        sqlx::query("UPDATE sessions SET hits = hits + 1").execute(&db).await.unwrap();
        assert_eq!(
            get_session(&db, "S1").await.unwrap_err().to_string(),
            "場次的結算與逐題明細不一致"
        );
    }

    #[tokio::test]
    async fn query_sessions_filters_by_user_dates_difficulty_and_format() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        add_user(&db, "K02").await.unwrap();
        let basic = config(Difficulty::Basic, Format::Trials, "K01");
        let advanced = config(Difficulty::Advanced, Format::Timed, "K01");
        save(&db, &basic, "A", 1000).await;
        save(&db, &advanced, "B", 2000).await;
        save(&db, &basic, "C", 3000).await;
        save(&db, &config(Difficulty::Basic, Format::Trials, "K02"), "D", 2500).await;
        let ids = |items: Vec<SessionResult>| items.into_iter().map(|r| r.session_id).collect::<Vec<_>>();
        let all = query_sessions(&db, "K01", None, None, None, None).await.unwrap();
        assert_eq!(ids(all), ["C", "B", "A"]);
        let ranged = query_sessions(&db, "K01", Some(1000), Some(2000), None, None).await.unwrap();
        assert_eq!(ids(ranged), ["B", "A"]);
        let after = query_sessions(&db, "K01", Some(2001), None, None, None).await.unwrap();
        assert_eq!(ids(after), ["C"]);
        let before = query_sessions(&db, "K01", None, Some(999), None, None).await.unwrap();
        assert!(before.is_empty());
        let by_difficulty = query_sessions(&db, "K01", None, None, Some(Difficulty::Advanced), None).await.unwrap();
        assert_eq!(ids(by_difficulty), ["B"]);
        let by_format = query_sessions(&db, "K01", None, None, None, Some(Format::Trials)).await.unwrap();
        assert_eq!(ids(by_format), ["C", "A"]);
        let none = query_sessions(&db, "K01", None, None, Some(Difficulty::Advanced), Some(Format::Trials)).await.unwrap();
        assert!(none.is_empty());
        assert!(query_sessions(&db, "K09", None, None, None, None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn goal_badge_sets_overwrites_clears_and_rejects_bad_input() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        assert_eq!(get_goal_badge(&db, "K01").await.unwrap(), None);
        set_goal_badge(&db, "K01", Some("SharpGuard")).await.unwrap();
        assert_eq!(get_goal_badge(&db, "K01").await.unwrap().as_deref(), Some("SharpGuard"));
        set_goal_badge(&db, "K01", Some("SideCaptain")).await.unwrap();
        assert_eq!(get_goal_badge(&db, "K01").await.unwrap().as_deref(), Some("SideCaptain"));
        set_goal_badge(&db, "K01", None).await.unwrap();
        assert_eq!(get_goal_badge(&db, "K01").await.unwrap(), None);
        assert_eq!(set_goal_badge(&db, "K01", Some("Nope")).await.unwrap_err().to_string(), "不認得這個徽章");
        assert_eq!(set_goal_badge(&db, "K09", Some("SharpGuard")).await.unwrap_err().to_string(), "找不到這個代號");
        assert_eq!(set_goal_badge(&db, "K09", None).await.unwrap_err().to_string(), "找不到這個代號");
        assert_eq!(get_goal_badge(&db, "K09").await.unwrap_err().to_string(), "找不到這個代號");
    }

    #[tokio::test]
    async fn add_user_validates_and_rejects_duplicates() {
        let db = memory().await;
        for bad in ["", &"a".repeat(33), "K 01", "小明", "K.01"] {
            assert_eq!(
                add_user(&db, bad).await.unwrap_err().to_string(),
                "代號只能用英文字母、數字、底線與連字號，長度 1 到 32 個字",
                "{bad}"
            );
        }
        add_user(&db, &"a".repeat(32)).await.unwrap();
        add_user(&db, "K_01-x").await.unwrap();
        assert_eq!(add_user(&db, "K_01-x").await.unwrap_err().to_string(), "這個代號已經存在");
        let mut users = list_users(&db).await.unwrap();
        users.sort();
        assert_eq!(users, ["K_01-x".to_string(), "a".repeat(32)]);
        assert!(user_exists(&db, "K_01-x").await.unwrap());
        assert!(!user_exists(&db, "K01").await.unwrap());
    }

    #[tokio::test]
    async fn failed_trial_write_leaves_no_session_behind() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        let cfg = config(Difficulty::Basic, Format::Trials, "K01");
        let mut trials = sample_trials("S1");
        trials[3].trial_index = 1;
        let result = session(&cfg, "S1", 1, &trials);
        assert!(save_session(&db, &result, &trials, None).await.is_err());
        assert!(get_session(&db, "S1").await.is_err());
        assert!(query_sessions(&db, "K01", None, None, None, None).await.unwrap().is_empty());
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM trials").fetch_one(&db).await.unwrap();
        assert_eq!(count, 0);
        // 沒有這位使用者時整場也寫不進去。
        let orphan = session(&config(Difficulty::Basic, Format::Trials, "K77"), "S2", 1, &[]);
        assert!(save_session(&db, &orphan, &[], None).await.is_err());
    }

    #[tokio::test]
    async fn data_survives_reopening_a_file_database() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("c3-{}-{nonce}.sqlite", std::process::id()));
        let url = format!("sqlite://{}?mode=rwc", path.display());
        let db = connect(&url, false).await.unwrap();
        add_user(&db, "K01").await.unwrap();
        set_goal_badge(&db, "K01", Some("SharpGuard")).await.unwrap();
        let saved = save(&db, &config(Difficulty::Basic, Format::Trials, "K01"), "S1", 42).await;
        db.close().await;
        let db = connect(&url, false).await.unwrap();
        assert_eq!(list_users(&db).await.unwrap(), ["K01"]);
        assert_eq!(get_goal_badge(&db, "K01").await.unwrap().as_deref(), Some("SharpGuard"));
        assert_eq!(get_session(&db, "S1").await.unwrap().0, saved);
        db.close().await;
        std::fs::remove_file(path).unwrap();
    }

    /// 命中 `hits` 題、其中 `first_try` 題一次選對，另加一題漏擊。
    fn scored_trials(session_id: &str, hits: u32, first_try: u32) -> Vec<TrialResult> {
        let mut trials: Vec<_> = (1..=hits)
            .map(|i| {
                let side = if i % 2 == 1 { Side::Left } else { Side::Right };
                trial(session_id, i, side, true, i <= first_try, Some(400))
            })
            .collect();
        trials.push(trial(session_id, hits + 1, Side::Left, false, false, None));
        trials
    }

    async fn save_scored(
        db: &SqlitePool,
        cfg: &GameConfig,
        id: &str,
        started_at_ms: i64,
        (hits, first_try): (u32, u32),
        status: SessionStatus,
    ) -> SessionResult {
        let trials = scored_trials(id, hits, first_try);
        let mut result = summarize(id.into(), cfg, status, (status == SessionStatus::Aborted).then(|| "Manual".into()), &trials);
        result.started_at_ms = started_at_ms;
        save_session(db, &result, &trials, None).await.unwrap();
        result
    }

    fn ids(items: &[SessionResult]) -> Vec<&str> {
        items.iter().map(|item| item.session_id.as_str()).collect()
    }

    #[test]
    fn ranking_orders_by_hits_then_first_try_with_shared_ranks() {
        let cfg = config(Difficulty::Basic, Format::Trials, "K01");
        let make = |id: &str, started: i64, hits: u32, first_try: u32| {
            let trials = scored_trials(id, hits, first_try);
            let mut result = summarize(id.into(), &cfg, SessionStatus::Completed, None, &trials);
            result.started_at_ms = started;
            result
        };
        let ranked = rank_sessions(vec![
            make("late-tie", 30, 6, 5),
            make("low", 10, 3, 3),
            make("top", 20, 7, 2),
            make("early-tie", 5, 6, 5),
            make("fewer-first", 1, 6, 4),
        ]);
        let order: Vec<_> = ranked.iter().map(|(rank, item)| (*rank, item.session_id.as_str())).collect();
        assert_eq!(
            order,
            [(1, "top"), (2, "early-tie"), (2, "late-tie"), (4, "fewer-first"), (5, "low")]
        );
        assert!(rank_sessions(Vec::new()).is_empty());
    }

    #[tokio::test]
    async fn compare_sessions_groups_by_all_five_settings_oldest_first() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        add_user(&db, "K02").await.unwrap();
        let basic = config(Difficulty::Basic, Format::Trials, "K01");
        let mut other_answer = basic.clone();
        other_answer.answer_ms = 4000;
        let mut other_trials = basic.clone();
        other_trials.trials = Some(20);
        let timed = config(Difficulty::Basic, Format::Timed, "K01");
        let mut timed_other_duration = timed.clone();
        timed_other_duration.duration_ms = Some(60_000);
        let advanced = config(Difficulty::Advanced, Format::Trials, "K01");
        let done = SessionStatus::Completed;
        save_scored(&db, &basic, "b2", 2000, (5, 4), done).await;
        save_scored(&db, &other_answer, "oa", 2500, (5, 4), done).await;
        save_scored(&db, &basic, "b1", 1000, (4, 3), done).await;
        save_scored(&db, &other_trials, "ot", 1500, (5, 4), done).await;
        save_scored(&db, &timed, "t1", 3000, (5, 4), done).await;
        save_scored(&db, &timed_other_duration, "td", 3500, (5, 4), done).await;
        save_scored(&db, &timed, "t2", 4000, (6, 4), SessionStatus::Aborted).await;
        save_scored(&db, &advanced, "a1", 5000, (5, 4), done).await;
        save_scored(&db, &config(Difficulty::Basic, Format::Trials, "K02"), "x", 1200, (5, 4), done).await;

        let groups = compare_sessions(&db, "K01", None, None).await.unwrap();
        let summary: Vec<_> = groups
            .iter()
            .map(|g| (g.difficulty, g.format, g.trials, g.duration_ms, g.answer_ms, ids(&g.items)))
            .collect();
        assert_eq!(
            summary,
            [
                (Difficulty::Basic, Format::Trials, Some(10), None, 6000, vec!["b1", "b2"]),
                (Difficulty::Basic, Format::Trials, Some(20), None, 6000, vec!["ot"]),
                (Difficulty::Basic, Format::Trials, Some(10), None, 4000, vec!["oa"]),
                (Difficulty::Basic, Format::Timed, None, Some(30_000), 6000, vec!["t1", "t2"]),
                (Difficulty::Basic, Format::Timed, None, Some(60_000), 6000, vec!["td"]),
                (Difficulty::Advanced, Format::Trials, Some(10), None, 6000, vec!["a1"]),
            ]
        );
        let only_timed = compare_sessions(&db, "K01", None, Some(Format::Timed)).await.unwrap();
        assert_eq!(only_timed.len(), 2);
        let only_advanced = compare_sessions(&db, "K01", Some(Difficulty::Advanced), None).await.unwrap();
        assert_eq!(ids(&only_advanced[0].items), ["a1"]);
        assert!(compare_sessions(&db, "K09", None, None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn personal_best_skips_itself_aborted_and_other_settings() {
        let db = memory().await;
        add_user(&db, "K01").await.unwrap();
        add_user(&db, "K02").await.unwrap();
        let cfg = config(Difficulty::Basic, Format::Trials, "K01");
        let done = SessionStatus::Completed;
        save_scored(&db, &cfg, "only", 1, (5, 4), done).await;
        assert_eq!(personal_best(&db, "only").await.unwrap(), None);
        save_scored(&db, &cfg, "aborted", 2, (9, 9), SessionStatus::Aborted).await;
        assert_eq!(personal_best(&db, "only").await.unwrap(), None);
        let mut other = cfg.clone();
        other.answer_ms = 4000;
        save_scored(&db, &other, "other-setting", 3, (9, 9), done).await;
        save_scored(&db, &config(Difficulty::Basic, Format::Trials, "K02"), "other-user", 4, (9, 9), done).await;
        assert_eq!(personal_best(&db, "only").await.unwrap(), None);
        save_scored(&db, &cfg, "a", 5, (6, 3), done).await;
        save_scored(&db, &cfg, "b", 6, (6, 5), done).await;
        save_scored(&db, &cfg, "c", 7, (4, 4), done).await;
        assert_eq!(personal_best(&db, "only").await.unwrap().unwrap().session_id, "b");
        // 這場本身最好時，比的是其餘場次。
        assert_eq!(personal_best(&db, "b").await.unwrap().unwrap().session_id, "a");
        // 提前結束的場次也能查，比的仍是完成的場次。
        assert_eq!(personal_best(&db, "aborted").await.unwrap().unwrap().session_id, "b");
        assert_eq!(personal_best(&db, "nope").await.unwrap_err().to_string(), "找不到這個場次");
        // 同分同首次選對：取開始時間較早的一場。
        save_scored(&db, &cfg, "b-later", 8, (6, 5), done).await;
        assert_eq!(personal_best(&db, "c").await.unwrap().unwrap().session_id, "b");
    }

    #[tokio::test]
    async fn infinite_board_ranks_one_round_per_user_by_score_then_combo() {
        let db = memory().await;
        for id in ["A", "B", "C", "D", "E"] {
            add_user(&db, id).await.unwrap();
        }
        for (id, user, elapsed, hits, streak, reason) in [
            ("R1", "A", 9000, 6, 2, None),
            ("R2", "A", 8000, 4, 4, None),
            ("R3", "B", 6000, 6, 4, Some("Manual")),
            ("R4", "C", 7500, 5, 5, None),
            ("R5", "D", 7700, 5, 5, None),
            ("R6", "E", 10000, 10, 10, Some("AppClosed")),
        ] {
            let record = crate::rhythm_record::RhythmRecording {
                id: id.into(),
                user_id: user.into(),
                started_at_ms: i64::from(elapsed),
                source: Source::Simulated,
                calibration_version: 1,
                samples: crate::recording::SessionRecording::new(tokio::time::Instant::now()),
                finished: None,
            };
            let score = record.summarize(crate::RhythmSummary {
                elapsed_ms: elapsed,
                left_hits: hits,
                right_hits: 0,
                misses: if reason.is_some() { 1 } else { 5 },
                best_streak: streak,
                closed: reason == Some("AppClosed"),
            }).unwrap();
            save_session(&db, &score, &[], None).await.unwrap();
        }
        let board = leaderboard(&db, (Difficulty::Infinite, Format::Endless, None, None, 0))
            .await.unwrap();
        let order: Vec<_> = board.iter().map(|entry| {
            (entry.rank, entry.user_id.as_str(), entry.result.score, entry.result.best_streak)
        }).collect();
        assert_eq!(order, [(1, "B", Some(600), 4), (2, "A", Some(600), 2),
                           (3, "C", Some(500), 5), (3, "D", Some(500), 5)]);
        let basic = leaderboard(&db, (Difficulty::Basic, Format::Trials, Some(10), None, 6000))
            .await.unwrap();
        assert!(basic.is_empty());
    }

    #[tokio::test]
    async fn leaderboard_lists_best_completed_session_per_user_with_shared_ranks() {
        let db = memory().await;
        let settings = (Difficulty::Basic, Format::Trials, Some(10), None, 6000);
        assert!(leaderboard(&db, settings).await.unwrap().is_empty());
        for user in ["A", "B", "C", "D", "E"] {
            add_user(&db, user).await.unwrap();
        }
        let cfg = |user: &str| config(Difficulty::Basic, Format::Trials, user);
        let done = SessionStatus::Completed;
        save_scored(&db, &cfg("A"), "a1", 10, (5, 3), done).await;
        save_scored(&db, &cfg("A"), "a2", 20, (7, 6), done).await;
        save_scored(&db, &cfg("B"), "b1", 30, (7, 6), done).await;
        save_scored(&db, &cfg("B"), "b2", 15, (2, 2), done).await;
        save_scored(&db, &cfg("C"), "c1", 40, (4, 4), done).await;
        save_scored(&db, &cfg("D"), "d1", 50, (9, 9), SessionStatus::Aborted).await;
        let mut other = cfg("E");
        other.trials = Some(20);
        save_scored(&db, &other, "e1", 60, (9, 9), done).await;
        let board = leaderboard(&db, settings).await.unwrap();
        let rows: Vec<_> = board.iter().map(|e| (e.rank, e.user_id.as_str(), e.result.session_id.as_str())).collect();
        assert_eq!(rows, [(1, "A", "a2"), (1, "B", "b1"), (3, "C", "c1")]);
        let timed = (Difficulty::Basic, Format::Timed, None, Some(30_000), 6000);
        assert!(leaderboard(&db, timed).await.unwrap().is_empty());
        let other_settings = (Difficulty::Basic, Format::Trials, Some(20), None, 6000);
        assert_eq!(leaderboard(&db, other_settings).await.unwrap()[0].user_id, "E");
    }

    #[tokio::test]
    async fn staff_and_grants_seed_data_and_queries() {
        let db = memory().await;
        assert_eq!(
            list_staff(&db).await.unwrap(),
            vec![
                StaffMember { staff_id: "T01".into(), name: "林治療師".into() },
                StaffMember { staff_id: "T02".into(), name: "陳老師".into() },
            ]
        );
        assert_eq!(list_granted_users(&db, "T01").await.unwrap(), ["K01", "K02"]);
        assert_eq!(list_granted_users(&db, "T02").await.unwrap(), ["K02", "K03"]);
        assert_eq!(list_granted_users(&db, "T99").await.unwrap_err().to_string(), "找不到這位人員");
        assert!(has_grant(&db, "T01", "K01").await.unwrap());
        assert!(has_grant(&db, "T01", "K02").await.unwrap());
        assert!(!has_grant(&db, "T01", "K03").await.unwrap());
        assert!(!has_grant(&db, "T02", "K01").await.unwrap());
        assert!(has_grant(&db, "T02", "K03").await.unwrap());
        assert!(!has_grant(&db, "T99", "K01").await.unwrap());
        assert_eq!(find_session(&db, "NOPE").await.unwrap(), None);
    }
}
