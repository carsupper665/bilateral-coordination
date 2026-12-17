//! Agent 查詢模組：管理對話歷史、tool call 迴圈、工具層權限檢查與四個查詢工具。

use crate::{
    llm::{LlmClient, Message, ToolDef},
    store, Difficulty, Format, SessionResult, SessionStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::fmt;

pub const CHAT_MAX_TURNS: usize = 10;
/// tool call 迴圈最多幾輪（超過回「查詢步驟過多」）。
pub const MAX_TOOL_ROUNDS: usize = 7;
/// 題數制場次的最低完成題數比例（完成題數小於設定題數的一半即標為異常）。
pub const MIN_COMPLETION_RATIO: f64 = 0.5;
pub const ERR_ACCESS_DENIED: &str = "無存取權";
pub const ERR_NO_VALID_DATA: &str = "沒有有效資料";
pub const ERR_TOO_MANY_ROUNDS: &str = "查詢步驟過多";
/// 示範問題（錄 `tests/fixtures/agent/` 用）。
pub const DEMO_QUESTION: &str = "請整理這兩次的命中題數、首次選對和左右反應時間，並指出缺少的資料";

pub const SYSTEM_PROMPT: &str = "\
你是兒童雙側協調按壓訓練系統的任務紀錄整理助理（本系統為篩檢與訓練輔助工具，非醫療器材）。請一律使用繁體中文（台灣用語）回答。\n\
規則：\n\
1. 請用「按壓」、「左側」與「右側」描述操作；感測器只記錄受力位置，不推斷使用了哪隻手或腳。必須呼叫工具取得場次、指標、資料品質或歷史比較結果；所有數值與前後差異皆由工具計算，嚴禁自行計算、推估或編造工具未提供的數字。\n\
2. 引用數值時須附單位、來源場次 ID 與場次完成量；無限模式的 questions 表示已結算光球數（接住與漏接之和）。缺值（null）必須如實說明缺少該項資料，不可用 0 代替。\n\
3. 不同遊戲設定（難度、局長、題數、整局時間、作答時間）的場次必須分開呈現，不可混算。\n\
4. 若工具標出異常場次或資料限制，須清楚說明異常排除理由與限制。\n\
5. Endless／Infinite 一律稱為無限模式，依工具列出的光球、分數和連擊指標整理。首次選對及左右反應時間在此模式不適用，不寫成 0 或缺值。作答時間與固定題數也不適用。這些工具不提供攝影機節點，不能用左右命中分布推論關節晃動或不平衡。\n\
6. 請使用純文字，不使用 markdown 標題、星號、連字號開頭清單或表格。僅整理任務紀錄，不得寫出醫療診斷、療效或治癒宣稱；診斷與訓練調整由專業人員判斷。";

const METRIC_SPECS: [(&str, &str); 7] = [
    ("命中題數", "題"), ("首次選對", "題"), ("漏擊題數", "題"),
    ("左側命中", "題"), ("右側命中", "題"),
    ("左側反應時間", "ms"), ("右側反應時間", "ms"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    Sessions(Vec<String>),
    DateRange { from_ms: Option<i64>, to_ms: Option<i64> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub name: String,
    pub value: Option<f64>,
    pub unit: String,
    pub session_id: String,
    pub questions: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentReply {
    pub tools: Vec<String>,
    pub used_sessions: Vec<String>,
    pub text: Option<String>,
    pub facts: Vec<Fact>,
    pub limits: Vec<String>,
    pub error: Option<String>,
    /// 最後一次 LLM 回覆的 model；還沒拿到回覆就出錯時為 null。
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole { User, Assistant }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn { pub role: ChatRole, pub text: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    AccessDenied,
    InvalidArgs(String),
    Db(String),
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccessDenied => write!(f, "{ERR_ACCESS_DENIED}"),
            Self::InvalidArgs(msg) | Self::Db(msg) => write!(f, "{msg}"),
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct ToolTrace {
    pub tools: Vec<String>,
    pub used_sessions: Vec<String>,
    pub facts: Vec<Fact>,
    pub limits: Vec<String>,
}

impl ToolTrace {
    fn record_session(&mut self, id: &str) {
        if !self.used_sessions.iter().any(|s| s == id) {
            self.used_sessions.push(id.to_string());
        }
    }

    fn record_limit(&mut self, limit: String) {
        if !self.limits.contains(&limit) {
            self.limits.push(limit);
        }
    }

    fn record_fact(&mut self, fact: Fact) {
        if !self.facts.iter().any(|f| f.session_id == fact.session_id && f.name == fact.name) {
            self.facts.push(fact);
        }
    }

    fn into_err(self, msg: impl Into<String>) -> AgentReply {
        AgentReply {
            tools: self.tools, used_sessions: self.used_sessions, text: None,
            facts: self.facts, limits: self.limits, error: Some(msg.into()), model: None,
        }
    }
}

/// 回傳提供給 LLM 的四個工具定義（OpenAI function schema，欄位 `parameters`）。
pub fn tools() -> Vec<ToolDef> {
    let filter_props = || json!({
        "user_id": {"type": "string", "description": "使用者代號"},
        "session_ids": {"type": "array", "items": {"type": "string"}, "description": "指定場次 ID 清單"},
        "from_ms": {"type": "integer", "description": "起始開局時間（Unix 毫秒，含）"},
        "to_ms": {"type": "integer", "description": "結束開局時間（Unix 毫秒，含）"},
        "difficulty": {"type": "string", "enum": ["Basic", "Advanced", "Infinite"], "description": "難度（Infinite 為無限模式）"},
        "format": {"type": "string", "enum": ["Trials", "Timed", "Endless"], "description": "局長模式（Endless 為無限模式）"}
    });
    let ids_schema = || json!({
        "type": "object",
        "properties": {"session_ids": {"type": "array", "items": {"type": "string"}, "description": "場次 ID 清單"}},
        "required": ["session_ids"]
    });
    vec![
        ToolDef {
            name: "query_sessions".into(),
            description: "查詢使用者的練習場次清單、遊戲設定、完成題數與是否異常".into(),
            parameters: json!({"type": "object", "properties": filter_props(), "required": ["user_id"]}),
        },
        ToolDef {
            name: "get_metrics".into(),
            description: "依模式查詢指定場次的表現指標。初階和進階包含題目與反應時間，無限模式包含光球、分數與最高連擊。結果附單位及來源場次 ID。".into(),
            parameters: ids_schema(),
        },
        ToolDef {
            name: "check_quality".into(),
            description: "檢查指定場次的資料品質、是否為異常場次及排除理由、資料來源、校正版本與缺少的資料".into(),
            parameters: ids_schema(),
        },
        ToolDef {
            name: "compare_history".into(),
            description: "依相同遊戲設定分組比較歷史場次，排除異常場次並由後端計算各場數值與前後差異".into(),
            parameters: json!({"type": "object", "properties": filter_props(), "required": ["user_id"]}),
        },
    ]
}

/// 判定場次是否為異常場次；若是，回傳排除理由。
pub fn anomaly_reason(session: &SessionResult) -> Option<String> {
    if session.status == SessionStatus::Aborted {
        return Some(match session.abort_reason.as_deref() {
            Some(r) if !r.is_empty() => format!("場次提前結束（{r}）"),
            _ => "場次提前結束".into(),
        });
    }
    if session.format == Format::Trials {
        if let Some(trials) = session.trials {
            if f64::from(session.questions) < f64::from(trials) * MIN_COMPLETION_RATIO {
                return Some(format!("題數制完成題數不足設定題數的一半（{}/{trials}）", session.questions));
            }
        }
    }
    None
}

/// 提取單場適用的指標與資料限制。
pub fn session_metrics(s: &SessionResult) -> (Vec<Fact>, Vec<String>) {
    if s.format == Format::Endless {
        let metrics = [
            ("接住光球", "顆", Some(s.hits)),
            ("漏接光球", "顆", Some(s.misses)),
            ("左側命中", "顆", Some(s.left_hits)),
            ("右側命中", "顆", Some(s.right_hits)),
            ("分數", "分", s.score),
            ("最高連擊", "次", Some(s.best_streak)),
        ]
        .into_iter()
        .map(|(name, unit, value)| session_fact(s, name, unit, value.map(f64::from)))
        .collect();
        return (metrics, vec![
            format!("場次 {} 為無限模式，首次選對與左右反應時間不適用", s.session_id),
        ]);
    }

    let mut limits = Vec::new();
    let values: [Option<f64>; 7] = if s.questions == 0 {
        limits.push(format!("場次 {} 完成題數為 0，無可計算指標", s.session_id));
        [None; 7]
    } else {
        if s.rt_left_ms.is_none() {
            limits.push(format!("場次 {} 無左側首次選對紀錄，缺少左側反應時間", s.session_id));
        }
        if s.rt_right_ms.is_none() {
            limits.push(format!("場次 {} 無右側首次選對紀錄，缺少右側反應時間", s.session_id));
        }
        [
            Some(f64::from(s.hits)), Some(f64::from(s.first_try)), Some(f64::from(s.misses)),
            Some(f64::from(s.left_hits)), Some(f64::from(s.right_hits)), s.rt_left_ms, s.rt_right_ms,
        ]
    };
    let facts = METRIC_SPECS.into_iter().zip(values)
        .map(|((name, unit), value)| session_fact(s, name, unit, value))
        .collect();
    (facts, limits)
}

fn session_fact(session: &SessionResult, name: &str, unit: &str, value: Option<f64>) -> Fact {
    Fact {
        name: name.into(),
        value,
        unit: unit.into(),
        session_id: session.session_id.clone(),
        questions: session.questions,
    }
}

/// 組出對話起始訊息（系統提示＋使用者範圍與提問）。
pub fn initial_messages(user_id: &str, scope: &Scope, question: &str) -> Vec<Message> {
    let scope_desc = match scope {
        Scope::Sessions(ids) => format!("指定場次 ID：{}", ids.join(", ")),
        Scope::DateRange { from_ms, to_ms } => {
            let fmt = |v: Option<i64>| v.map_or_else(|| "不限".into(), |n| n.to_string());
            format!("開局時間區間（Unix 毫秒）：{} 至 {}", fmt(*from_ms), fmt(*to_ms))
        }
    };
    vec![
        Message::System(SYSTEM_PROMPT.into()),
        Message::User(format!("使用者代號：{user_id}\n查詢範圍：{scope_desc}\n問題：{question}")),
    ]
}

/// 執行單一工具呼叫（含工具層權限檢查）。
pub async fn execute_tool(
    pool: &SqlitePool, staff_id: &str, name: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    match name {
        "query_sessions" => tool_query_sessions(pool, staff_id, args, trace).await,
        "get_metrics" => tool_get_metrics(pool, staff_id, args, trace).await,
        "check_quality" => tool_check_quality(pool, staff_id, args, trace).await,
        "compare_history" => tool_compare_history(pool, staff_id, args, trace).await,
        _ => Err(ToolError::InvalidArgs(format!("未知的工具：{name}"))),
    }
}

/// 本次查詢的工具只能存取指定孩子，包含以場次 ID 查詢的工具。
pub async fn execute_user_tool(
    pool: &SqlitePool, staff_id: &str, user_id: &str, name: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    if args.get("user_id").and_then(Value::as_str).is_some_and(|id| id != user_id) {
        return Err(ToolError::AccessDenied);
    }
    if let Some(ids) = parse_opt_ids(args)? {
        load_authorized_sessions(pool, staff_id, Some(user_id), &ids).await?;
    }
    execute_tool(pool, staff_id, name, args, trace).await
}

/// 核心內部查詢入口：檢查權限與有效資料後，執行最多 `MAX_TOOL_ROUNDS` 輪 tool call 對話。
pub async fn ask(
    pool: &SqlitePool, llm: &LlmClient, staff_id: &str, user_id: &str, scope: Scope, question: &str,
) -> AgentReply {
    ask_with_history(pool, llm, staff_id, user_id, scope, question, &[]).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ask_with_history(
    pool: &SqlitePool, llm: &LlmClient, staff_id: &str, user_id: &str,
    scope: Scope, question: &str, history: &[ChatTurn],
) -> AgentReply {
    let mut trace = ToolTrace::default();
    if let Err(e) = ensure_user_grant(pool, staff_id, user_id).await {
        return trace.into_err(e.to_string());
    }
    let effective_scope = match validate_scope(pool, staff_id, user_id, scope, &mut trace).await {
        Ok(s) => s,
        Err(msg) => return trace.into_err(msg),
    };
    if question.trim().is_empty() {
        return trace.into_err("問題不可為空");
    }

    let tool_defs = tools();
    let mut messages = initial_messages(user_id, &effective_scope, question);
    let prior = history.iter().skip(history.len().saturating_sub(CHAT_MAX_TURNS)).map(|turn| match turn.role {
        ChatRole::User => Message::User(turn.text.clone()),
        ChatRole::Assistant => Message::Assistant { content: Some(turn.text.clone()), tool_calls: vec![] },
    });
    messages.splice(1..1, prior);
    let mut model = None;
    let fail = |trace: ToolTrace, msg: &str, model: &Option<String>| AgentReply { model: model.clone(), ..trace.into_err(msg) };
    for round in 0..=MAX_TOOL_ROUNDS {
        let reply = match llm.chat(&messages, &tool_defs).await {
            Ok(r) => r,
            Err(e) => return fail(trace, &e.to_string(), &model),
        };
        model = Some(reply.model.clone());
        if reply.tool_calls.is_empty() {
            let text = reply.content.unwrap_or_default();
            if text.trim().is_empty() {
                return fail(trace, "LLM 回應內容為空", &model);
            }
            return AgentReply {
                tools: trace.tools, used_sessions: trace.used_sessions, text: Some(text),
                facts: trace.facts, limits: trace.limits, error: None, model,
            };
        }
        if round == MAX_TOOL_ROUNDS {
            return fail(trace, ERR_TOO_MANY_ROUNDS, &model);
        }
        messages.push(Message::Assistant { content: reply.content, tool_calls: reply.tool_calls.clone() });
        for call in reply.tool_calls {
            trace.tools.push(call.name.clone());
            let content = match execute_user_tool(pool, staff_id, user_id, &call.name, &call.arguments, &mut trace).await {
                Ok(val) => val.to_string(),
                Err(ToolError::AccessDenied) => return fail(trace, ERR_ACCESS_DENIED, &model),
                Err(ToolError::Db(e)) => return fail(trace, &e, &model),
                Err(ToolError::InvalidArgs(msg)) => json!({"error": msg}).to_string(),
            };
            messages.push(Message::Tool { tool_call_id: call.id, content });
        }
    }
    fail(trace, ERR_TOO_MANY_ROUNDS, &model)
}

async fn validate_scope(
    pool: &SqlitePool, staff_id: &str, user_id: &str, scope: Scope, trace: &mut ToolTrace,
) -> Result<Scope, String> {
    match scope {
        Scope::Sessions(ids) => {
            if ids.is_empty() {
                return Err(ERR_NO_VALID_DATA.into());
            }
            let (mut valid, mut missing) = (Vec::new(), Vec::new());
            for id in ids {
                match store::find_session(pool, &id).await.map_err(|e| e.to_string())? {
                    Some(s) => {
                        if ensure_user_grant(pool, staff_id, &s.user_id).await.is_err() || s.user_id != user_id {
                            return Err(ERR_ACCESS_DENIED.into());
                        }
                        if !valid.contains(&id) {
                            valid.push(id);
                        }
                    }
                    None => missing.push(id),
                }
            }
            if valid.is_empty() {
                return Err(ERR_NO_VALID_DATA.into());
            }
            for id in missing {
                trace.record_limit(format!("找不到場次 {id}"));
            }
            Ok(Scope::Sessions(valid))
        }
        Scope::DateRange { from_ms, to_ms } => {
            if from_ms.zip(to_ms).is_some_and(|(f, t)| f > t) {
                return Err(ERR_NO_VALID_DATA.into());
            }
            let found = store::query_sessions(pool, user_id, from_ms, to_ms, None, None)
                .await
                .map_err(|e| e.to_string())?;
            if found.is_empty() {
                return Err(ERR_NO_VALID_DATA.into());
            }
            Ok(Scope::DateRange { from_ms, to_ms })
        }
    }
}

struct SessionQueryArgs {
    user_id: String,
    session_ids: Option<Vec<String>>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    difficulty: Option<Difficulty>,
    format: Option<Format>,
}

fn parse_opt_i64(args: &Value, key: &str) -> Result<Option<i64>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).ok_or_else(|| ToolError::InvalidArgs(format!("{key} 必須是整數"))),
    }
}

fn parse_opt_ids(args: &Value) -> Result<Option<Vec<String>>, ToolError> {
    match args.get("session_ids") {
        None | Some(Value::Null) => match args.get("session_id") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(vec![s.clone()])),
            _ => Err(ToolError::InvalidArgs("session_id 必須是非空字串".into())),
        },
        Some(Value::Array(arr)) => {
            let mut ids = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| ToolError::InvalidArgs("session_ids 內必須是非空字串".into()))?;
                if !ids.iter().any(|x| x == s) {
                    ids.push(s.to_string());
                }
            }
            Ok(Some(ids))
        }
        _ => Err(ToolError::InvalidArgs("session_ids 必須是字串陣列".into())),
    }
}

fn parse_required_ids(args: &Value) -> Result<Vec<String>, ToolError> {
    parse_opt_ids(args)?.filter(|ids| !ids.is_empty())
        .ok_or_else(|| ToolError::InvalidArgs("必須提供至少一個 session_id".into()))
}

fn parse_query_args(args: &Value) -> Result<SessionQueryArgs, ToolError> {
    let user_id = args.get("user_id").and_then(Value::as_str).filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ToolError::InvalidArgs("缺少 user_id".into()))?.to_string();
    let difficulty = match args.get("difficulty") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "Basic" => Some(Difficulty::Basic),
        Some(Value::String(s)) if s == "Advanced" => Some(Difficulty::Advanced),
        Some(Value::String(s)) if s == "Infinite" => Some(Difficulty::Infinite),
        _ => return Err(ToolError::InvalidArgs("difficulty 必須是 Basic、Advanced 或 Infinite".into())),
    };
    let format = match args.get("format") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "Trials" => Some(Format::Trials),
        Some(Value::String(s)) if s == "Timed" => Some(Format::Timed),
        Some(Value::String(s)) if s == "Endless" => Some(Format::Endless),
        _ => return Err(ToolError::InvalidArgs("format 必須是 Trials、Timed 或 Endless".into())),
    };
    Ok(SessionQueryArgs {
        user_id, session_ids: parse_opt_ids(args)?,
        from_ms: parse_opt_i64(args, "from_ms")?, to_ms: parse_opt_i64(args, "to_ms")?,
        difficulty, format,
    })
}

async fn ensure_user_grant(pool: &SqlitePool, staff_id: &str, user_id: &str) -> Result<(), ToolError> {
    if !store::has_grant(pool, staff_id, user_id).await.map_err(|e| ToolError::Db(e.to_string()))? {
        return Err(ToolError::AccessDenied);
    }
    Ok(())
}

async fn load_authorized_sessions(
    pool: &SqlitePool, staff_id: &str, expected_user: Option<&str>, session_ids: &[String],
) -> Result<Vec<SessionResult>, ToolError> {
    let (mut loaded, mut missing) = (Vec::with_capacity(session_ids.len()), None);
    for id in session_ids {
        match store::find_session(pool, id).await.map_err(|e| ToolError::Db(e.to_string()))? {
            Some(s) => {
                ensure_user_grant(pool, staff_id, &s.user_id).await?;
                if expected_user.is_some_and(|uid| s.user_id != uid) {
                    return Err(ToolError::InvalidArgs(format!("場次 {} 不屬於指定使用者", s.session_id)));
                }
                loaded.push(s);
            }
            None if missing.is_none() => missing = Some(id.clone()),
            None => {}
        }
    }
    if let Some(id) = missing {
        return Err(ToolError::InvalidArgs(format!("找不到場次：{id}")));
    }
    Ok(loaded)
}

async fn resolve_filtered_sessions(
    pool: &SqlitePool, staff_id: &str, q: &SessionQueryArgs,
) -> Result<Vec<SessionResult>, ToolError> {
    ensure_user_grant(pool, staff_id, &q.user_id).await?;
    match &q.session_ids {
        Some(ids) if !ids.is_empty() => {
            let mut items = load_authorized_sessions(pool, staff_id, Some(&q.user_id), ids).await?;
            items.retain(|s| {
                q.from_ms.is_none_or(|f| s.started_at_ms >= f)
                    && q.to_ms.is_none_or(|t| s.started_at_ms <= t)
                    && q.difficulty.is_none_or(|d| s.difficulty == d)
                    && q.format.is_none_or(|f| s.format == f)
            });
            items.sort_by(|a, b| (b.started_at_ms, &b.session_id).cmp(&(a.started_at_ms, &a.session_id)));
            Ok(items)
        }
        Some(_) => Ok(Vec::new()),
        None => store::query_sessions(pool, &q.user_id, q.from_ms, q.to_ms, q.difficulty, q.format)
            .await
            .map_err(|e| ToolError::Db(e.to_string())),
    }
}

async fn tool_query_sessions(
    pool: &SqlitePool, staff_id: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    let q = parse_query_args(args)?;
    let sessions = resolve_filtered_sessions(pool, staff_id, &q).await?;
    let items: Vec<_> = sessions.into_iter().map(|s| {
        trace.record_session(&s.session_id);
        let anomaly = anomaly_reason(&s);
        if let Some(ref r) = anomaly {
            trace.record_limit(format!("場次 {} 為異常場次：{r}", s.session_id));
        }
        json!({
            "session_id": s.session_id, "user_id": s.user_id, "started_at_ms": s.started_at_ms,
            "source": s.source, "difficulty": s.difficulty, "format": s.format,
            "trials": s.trials, "duration_ms": s.duration_ms,
            "answer_ms": (s.format != Format::Endless).then_some(s.answer_ms),
            "status": s.status, "abort_reason": s.abort_reason, "questions": s.questions,
            "is_anomaly": anomaly.is_some(), "anomaly_reason": anomaly,
        })
    }).collect();
    Ok(json!({"user_id": q.user_id, "sessions": items}))
}

async fn tool_get_metrics(
    pool: &SqlitePool, staff_id: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    let sessions = load_authorized_sessions(pool, staff_id, None, &parse_required_ids(args)?).await?;
    let items: Vec<_> = sessions.into_iter().map(|s| {
        trace.record_session(&s.session_id);
        let anomaly = anomaly_reason(&s);
        if let Some(ref r) = anomaly {
            trace.record_limit(format!("場次 {} 為異常場次：{r}", s.session_id));
        }
        let (facts, missing) = session_metrics(&s);
        for limit in &missing {
            trace.record_limit(limit.clone());
        }
        for fact in &facts {
            trace.record_fact(fact.clone());
        }
        json!({
            "session_id": s.session_id, "questions": s.questions, "format": s.format,
            "is_anomaly": anomaly.is_some(), "anomaly_reason": anomaly,
            "metrics": facts, "limits": missing,
        })
    }).collect();
    Ok(json!({"items": items}))
}

async fn tool_check_quality(
    pool: &SqlitePool, staff_id: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    let sessions = load_authorized_sessions(pool, staff_id, None, &parse_required_ids(args)?).await?;
    let items: Vec<_> = sessions.into_iter().map(|s| {
        trace.record_session(&s.session_id);
        let anomaly = anomaly_reason(&s);
        let (_, mut session_limits) = session_metrics(&s);
        if let Some(ref r) = anomaly {
            session_limits.insert(0, format!("場次 {} 為異常場次：{r}", s.session_id));
        }
        if s.calibration_version.is_none() {
            session_limits.push(format!("場次 {} 缺少校正版本紀錄", s.session_id));
        }
        for msg in &session_limits {
            trace.record_limit(msg.clone());
        }
        json!({
            "session_id": s.session_id, "status": s.status, "abort_reason": s.abort_reason,
            "source": s.source, "calibration_version": s.calibration_version,
            "questions": s.questions, "trials": s.trials, "duration_ms": s.duration_ms,
            "format": s.format, "is_anomaly": anomaly.is_some(), "anomaly_reason": anomaly, "limits": session_limits,
        })
    }).collect();
    Ok(json!({"items": items}))
}

type SettingsKey = (Difficulty, Format, Option<u32>, Option<u32>, Option<u32>);

async fn tool_compare_history(
    pool: &SqlitePool, staff_id: &str, args: &Value, trace: &mut ToolTrace,
) -> Result<Value, ToolError> {
    let q = parse_query_args(args)?;
    let mut sessions = resolve_filtered_sessions(pool, staff_id, &q).await?;
    sessions.sort_by(|a, b| (a.started_at_ms, &a.session_id).cmp(&(b.started_at_ms, &b.session_id)));

    let (mut excluded, mut groups): (Vec<Value>, Vec<(SettingsKey, Vec<SessionResult>)>) = (Vec::new(), Vec::new());
    for s in sessions {
        trace.record_session(&s.session_id);
        if let Some(reason) = anomaly_reason(&s) {
            trace.record_limit(format!("場次 {} 為異常場次已排除：{reason}", s.session_id));
            excluded.push(json!({"session_id": s.session_id, "questions": s.questions, "reason": reason}));
            continue;
        }
        let endless = s.format == Format::Endless;
        let key = (
            s.difficulty,
            s.format,
            s.trials,
            if endless { None } else { s.duration_ms },
            (!endless).then_some(s.answer_ms),
        );
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(s),
            None => groups.push((key, vec![s])),
        }
    }
    if groups.len() > 1 {
        trace.record_limit("場次包含不同遊戲設定，已依設定分開呈現，不跨組混算".into());
    }

    let mut json_groups = Vec::with_capacity(groups.len());
    for ((difficulty, format, trials, duration_ms, answer_ms), list) in groups {
        let mut session_entries = Vec::with_capacity(list.len());
        let mut per_session_facts = Vec::with_capacity(list.len());
        for s in &list {
            let (facts, missing) = session_metrics(s);
            for limit in missing {
                trace.record_limit(limit);
            }
            for fact in &facts {
                trace.record_fact(fact.clone());
            }
            session_entries.push(json!({
                "session_id": s.session_id, "started_at_ms": s.started_at_ms,
                "questions": s.questions, "metrics": facts,
                "elapsed_ms": if s.format == Format::Endless { s.duration_ms } else { None },
            }));
            per_session_facts.push((s, facts));
        }
        if list.len() == 1 {
            trace.record_limit(format!("本次選取範圍內，場次 {} 缺少相同設定的其他有效場次可比較", list[0].session_id));
        }
        let comparisons: Vec<_> = per_session_facts.windows(2).map(|pair| {
            let ((prev_s, prev_f), (curr_s, curr_f)) = (&pair[0], &pair[1]);
            let diffs: Vec<_> = prev_f.iter().zip(curr_f.iter()).map(|(pf, cf)| {
                let delta = pf.value.zip(cf.value).map(|(a, b)| ((b - a) * 1000.0).round() / 1000.0);
                trace.record_fact(Fact {
                    name: format!("{}變化（較 {}）", cf.name, prev_s.session_id),
                    value: delta, unit: cf.unit.clone(),
                    session_id: curr_s.session_id.clone(), questions: curr_s.questions,
                });
                json!({"name": cf.name, "from": pf.value, "to": cf.value, "delta": delta, "unit": cf.unit})
            }).collect();
            json!({
                "from_session_id": prev_s.session_id, "from_questions": prev_s.questions,
                "to_session_id": curr_s.session_id, "to_questions": curr_s.questions, "diffs": diffs,
            })
        }).collect();
        json_groups.push(json!({
            "difficulty": difficulty, "format": format, "trials": trials,
            "duration_ms": duration_ms, "answer_ms": answer_ms,
            "sessions": session_entries, "comparisons": comparisons,
        }));
    }
    Ok(json!({"user_id": q.user_id, "groups": json_groups, "excluded_anomalies": excluded, "limits": trace.limits}))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{game::{summarize, GameConfig}, Side, Source, TrialResult};
    use std::{sync::{atomic::{AtomicUsize, Ordering}, Arc}, time::Duration};

    async fn memory_db() -> SqlitePool {
        let db = store::connect("sqlite::memory:", false).await.unwrap();
        for uid in ["K01", "K02", "K03"] {
            store::add_user(&db, uid).await.unwrap();
        }
        db
    }

    fn cfg(user_id: &str, difficulty: Difficulty, format: Format) -> GameConfig {
        GameConfig {
            user_id: user_id.into(), difficulty, format,
            trials: (format == Format::Trials).then_some(10),
            duration_ms: (format == Format::Timed).then_some(30_000),
            answer_ms: 6000,
        }
    }

    fn mk_trial(sid: &str, idx: u32, target: Side, hit: bool, first_try: bool, rt: Option<u64>) -> TrialResult {
        TrialResult {
            session_id: sid.into(), trial_index: idx, target, left_dist: 2, right_dist: 6,
            hit, first_try, wrong_shots: u32::from(!first_try), first_side: rt.map(|_| target),
            prompt_at_ms: u64::from(idx) * 2000, first_at_ms: rt.map(|v| u64::from(idx) * 2000 + v), reaction_ms: rt,
        }
    }

    async fn save_custom(
        db: &SqlitePool, c: &GameConfig, sid: &str, started: i64,
        status: SessionStatus, reason: Option<&str>, trials: &[TrialResult],
    ) -> SessionResult {
        let mut res = summarize(sid.into(), c, status, reason.map(Into::into), trials);
        res.started_at_ms = started;
        res.source = Source::Simulated;
        res.calibration_version = Some(2);
        store::save_session(db, &res, trials, None).await.unwrap();
        res
    }

    #[test]
    fn tool_definitions_and_constants_match_spec() {
        assert_eq!((MAX_TOOL_ROUNDS, MIN_COMPLETION_RATIO), (7, 0.5));
        assert!(SYSTEM_PROMPT.contains("繁體中文"));
        let defs = tools();
        let names: Vec<_> = defs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["query_sessions", "get_metrics", "check_quality", "compare_history"]);
        let allowed = ["user_id", "session_ids", "from_ms", "to_ms", "difficulty", "format"];
        for def in &defs {
            assert_eq!(def.parameters["type"], "object");
            let props = def.parameters["properties"].as_object().unwrap();
            assert!(!props.is_empty());
            for key in props.keys() {
                assert!(allowed.contains(&key.as_str()), "unexpected param {key} in {}", def.name);
            }
        }
        let msgs = initial_messages("K01", &Scope::Sessions(vec!["S1".into(), "S2".into()]), "請整理");
        assert_eq!(msgs.len(), 2);
        assert!(matches!(&msgs[0], Message::System(s) if s == SYSTEM_PROMPT));
        assert!(matches!(&msgs[1], Message::User(u) if u.contains("K01") && u.contains("S1, S2") && u.contains("請整理")));
    }

    #[test]
    fn anomaly_detection_covers_aborted_and_under_half_trials() {
        let base = cfg("K01", Difficulty::Basic, Format::Trials);
        let four: Vec<_> = (1..=4).map(|i| mk_trial("S1", i, Side::Left, true, true, Some(400))).collect();
        let five: Vec<_> = (1..=5).map(|i| mk_trial("S2", i, Side::Left, true, true, Some(400))).collect();
        let aborted = summarize("SA".into(), &base, SessionStatus::Aborted, Some("Manual".into()), &five);
        assert_eq!(anomaly_reason(&aborted).as_deref(), Some("場次提前結束（Manual）"));
        let under_half = summarize("S1".into(), &base, SessionStatus::Completed, None, &four);
        assert!(anomaly_reason(&under_half).is_some_and(|r| r.contains("4/10")));
        let exact_half = summarize("S2".into(), &base, SessionStatus::Completed, None, &five);
        assert_eq!(anomaly_reason(&exact_half), None);
        let timed_zero = summarize("ST".into(), &cfg("K01", Difficulty::Basic, Format::Timed), SessionStatus::Completed, None, &[]);
        assert_eq!(anomaly_reason(&timed_zero), None);
    }

    #[tokio::test]
    async fn get_metrics_and_query_sessions_return_exact_values_units_sources_and_missing_rt() {
        let db = memory_db().await;
        let trials = vec![
            mk_trial("S1", 1, Side::Left, true, true, Some(300)),
            mk_trial("S1", 2, Side::Left, true, true, Some(500)),
            mk_trial("S1", 3, Side::Left, true, false, Some(700)),
            mk_trial("S1", 4, Side::Right, true, false, Some(600)),
            mk_trial("S1", 5, Side::Right, false, false, None),
            mk_trial("S1", 6, Side::Right, false, false, None),
        ];
        save_custom(&db, &cfg("K01", Difficulty::Basic, Format::Trials), "S1", 1000, SessionStatus::Completed, None, &trials).await;

        let mut trace = ToolTrace::default();
        let q_out = execute_tool(&db, "T01", "query_sessions", &json!({"user_id": "K01"}), &mut trace).await.unwrap();
        assert_eq!((q_out["sessions"][0]["session_id"].as_str(), q_out["sessions"][0]["is_anomaly"].as_bool()), (Some("S1"), Some(false)));

        let out = execute_tool(&db, "T01", "get_metrics", &json!({"session_ids": ["S1"]}), &mut trace).await.unwrap();
        assert_eq!(trace.used_sessions, ["S1"]);
        let expected = [
            ("命中題數", Some(4.0), "題"), ("首次選對", Some(2.0), "題"), ("漏擊題數", Some(2.0), "題"),
            ("左側命中", Some(3.0), "題"), ("右側命中", Some(1.0), "題"),
            ("左側反應時間", Some(400.0), "ms"), ("右側反應時間", None, "ms"),
        ];
        assert_eq!(
            trace.facts,
            expected.into_iter().map(|(n, v, u)| Fact { name: n.into(), value: v, unit: u.into(), session_id: "S1".into(), questions: 6 }).collect::<Vec<_>>()
        );
        assert_eq!(out["items"][0]["questions"], 6);
        assert!(trace.limits.iter().any(|l| l.contains("S1") && l.contains("缺少右側反應時間")));
    }

    #[tokio::test]
    async fn zero_question_session_outputs_null_metrics_and_limit_explanation() {
        let db = memory_db().await;
        save_custom(&db, &cfg("K01", Difficulty::Basic, Format::Timed), "SZ", 2000, SessionStatus::Completed, None, &[]).await;
        let mut trace = ToolTrace::default();
        execute_tool(&db, "T01", "get_metrics", &json!({"session_ids": ["SZ"]}), &mut trace).await.unwrap();
        assert_eq!(trace.facts.len(), 7);
        assert!(trace.facts.iter().all(|f| f.value.is_none() && f.questions == 0 && f.session_id == "SZ"));
        assert!(trace.limits.iter().any(|l| l.contains("SZ") && l.contains("完成題數為 0")));
    }

    #[tokio::test]
    async fn infinite_metrics_use_recorded_score_and_skip_untracked_trial_metrics() {
        let db = memory_db().await;
        for (id, started, elapsed_ms, left_hits, right_hits, best_streak) in [
            ("R_A", 1000, 25_432, 6, 5, 9),
            ("R_B", 2000, 36_000, 9, 10, 12),
        ] {
            let record = crate::rhythm_record::RhythmRecording {
                id: id.into(),
                user_id: "K01".into(),
                started_at_ms: started,
                source: Source::Device,
                calibration_version: 60,
                samples: crate::recording::SessionRecording::new(tokio::time::Instant::now()),
                finished: None,
            };
            let round = record.summarize(crate::RhythmSummary {
                elapsed_ms, left_hits, right_hits, best_streak, misses: 5, closed: false,
            }).unwrap();
            store::save_session(&db, &round, &[], None).await.unwrap();
        }
        let mut trace = ToolTrace::default();
        let metrics = execute_tool(&db, "T01", "get_metrics", &json!({"session_ids": ["R_A"]}), &mut trace)
            .await.unwrap();
        assert_eq!(metrics["items"][0]["questions"], 16);
        let items: Vec<_> = trace.facts.iter().map(|fact| (fact.name.as_str(), fact.value, fact.unit.as_str())).collect();
        assert_eq!(items, [
            ("接住光球", Some(11.0), "顆"), ("漏接光球", Some(5.0), "顆"),
            ("左側命中", Some(6.0), "顆"), ("右側命中", Some(5.0), "顆"),
            ("分數", Some(1100.0), "分"), ("最高連擊", Some(9.0), "次"),
        ]);
        assert!(trace.limits[0].contains("不適用"));
        let text = "接住光球 11 顆，漏接光球 5 顆，分數 1,100 分，最高連擊 9 次";
        let flags = crate::summary::check_numbers(&db, "T01", "K01", &["R_A".into()], text, &trace.facts).await.unwrap();
        assert!(flags.is_empty(), "{flags:?}");

        let result = execute_tool(&db, "T01", "compare_history",
            &json!({"user_id": "K01", "format": "Endless", "difficulty": "Infinite"}), &mut ToolTrace::default())
            .await.unwrap();
        assert_eq!(result["groups"].as_array().unwrap().len(), 1);
        assert_eq!(result["groups"][0]["sessions"][0]["elapsed_ms"], 25_432);
        assert_eq!(result["groups"][0]["sessions"][1]["elapsed_ms"], 36_000);
        assert_eq!(result["groups"][0]["comparisons"][0]["diffs"][4]["delta"], 800.0);
    }

    #[tokio::test]
    async fn check_quality_and_compare_history_separate_settings_and_exclude_anomalies() {
        let db = memory_db().await;
        let (basic, adv) = (cfg("K01", Difficulty::Basic, Format::Trials), cfg("K01", Difficulty::Advanced, Format::Timed));
        let alt = |sid: &str, n: u32, ft: u32, rt: u64| -> Vec<_> {
            (1..=n).map(|i| mk_trial(sid, i, if i % 2 == 1 { Side::Left } else { Side::Right }, true, i <= ft, Some(rt))).collect()
        };
        save_custom(&db, &basic, "S2", 2000, SessionStatus::Completed, None, &alt("S2", 8, 6, 420)).await;
        save_custom(&db, &basic, "S1", 1000, SessionStatus::Completed, None, &alt("S1", 6, 4, 500)).await;
        save_custom(&db, &basic, "SA", 1500, SessionStatus::Aborted, Some("Disconnected"), &alt("SA", 1, 1, 400)).await;
        save_custom(&db, &basic, "SB", 1800, SessionStatus::Completed, None, &alt("SB", 3, 3, 400)).await;
        save_custom(&db, &adv, "ST", 3000, SessionStatus::Completed, None, &alt("ST", 5, 5, 380)).await;

        let mut q_trace = ToolTrace::default();
        let q_val = execute_tool(&db, "T01", "check_quality", &json!({"session_ids": ["S1", "SA", "SB"]}), &mut q_trace).await.unwrap();
        assert_eq!(q_val["items"][0]["is_anomaly"], false);
        assert!(q_val["items"][1]["anomaly_reason"].as_str().unwrap().contains("Disconnected"));
        assert!(q_val["items"][2]["anomaly_reason"].as_str().unwrap().contains("3/10"));

        let mut c_trace = ToolTrace::default();
        let cmp = execute_tool(&db, "T01", "compare_history", &json!({"user_id": "K01"}), &mut c_trace).await.unwrap();
        assert_eq!(cmp["excluded_anomalies"].as_array().unwrap().len(), 2);
        let groups = cmp["groups"].as_array().unwrap();
        assert_eq!((groups.len(), groups[0]["sessions"].as_array().unwrap().len(), groups[1]["sessions"].as_array().unwrap().len()), (2, 2, 1));
        assert!(c_trace.limits.iter().any(|l| l.contains("不同遊戲設定")));
        let diffs = groups[0]["comparisons"][0]["diffs"].as_array().unwrap();
        assert_eq!((&diffs[0]["delta"], &diffs[1]["delta"], &diffs[5]["delta"]), (&json!(2.0), &json!(2.0), &json!(-80.0)));
    }

    #[tokio::test]
    async fn unauthorized_staff_is_rejected_and_zero_data_is_sent_to_llm() {
        let db = memory_db().await;
        let t1: Vec<_> = (1..=6).map(|i| mk_trial("S_K1", i, Side::Left, true, true, Some(400))).collect();
        let t2: Vec<_> = (1..=6).map(|i| mk_trial("S_K2", i, Side::Left, true, true, Some(400))).collect();
        save_custom(&db, &cfg("K01", Difficulty::Basic, Format::Trials), "S_K1", 1000, SessionStatus::Completed, None, &t1).await;
        save_custom(&db, &cfg("K02", Difficulty::Basic, Format::Trials), "S_K2", 1000, SessionStatus::Completed, None, &t2).await;

        for (tool, args) in [
            ("query_sessions", json!({"user_id": "K01"})),
            ("compare_history", json!({"user_id": "K01"})),
            ("get_metrics", json!({"session_ids": ["S_K1"]})),
            ("check_quality", json!({"session_ids": ["S_K2", "S_K1"]})),
        ] {
            let mut trace = ToolTrace::default();
            assert_eq!(execute_tool(&db, "T02", tool, &args, &mut trace).await.unwrap_err(), ToolError::AccessDenied, "{tool}");
            assert!(trace.used_sessions.is_empty() && trace.facts.is_empty());
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                hits_bg.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });
        let client = LlmClient::new(&format!("http://127.0.0.1:{port}"), "m", "k", Duration::from_secs(1)).unwrap();

        let denied_user = ask(&db, &client, "T02", "K01", Scope::DateRange { from_ms: None, to_ms: None }, "整理").await;
        assert_eq!((denied_user.error.as_deref(), denied_user.text), (Some("無存取權"), None));
        let denied_session = ask(&db, &client, "T02", "K02", Scope::Sessions(vec!["S_K1".into()]), "整理").await;
        assert_eq!((denied_session.error.as_deref(), denied_session.text), (Some("無存取權"), None));
        let no_data = ask(&db, &client, "T02", "K03", Scope::DateRange { from_ms: None, to_ms: None }, "整理").await;
        assert_eq!((no_data.error.as_deref(), no_data.text), (Some("沒有有效資料"), None));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        let llm_err = ask(&db, &client, "T02", "K02", Scope::Sessions(vec!["S_K2".into()]), "整理").await;
        assert_eq!((hits.load(Ordering::SeqCst), llm_err.text.is_none(), llm_err.error.is_some()), (1, true, true));
    }

    /// 示範資料：K01 兩場相同設定（初階、題數制 10 題）的場次；第二場右側全部漏擊，右側反應時間缺值。
    /// 錄回應（`tests/fixtures/agent/`）與之後重播都用這份資料，場次 ID 與時間固定。
    pub(crate) async fn seed_demo(db: &SqlitePool) -> Vec<String> {
        let c = cfg("K01", Difficulty::Basic, Format::Trials);
        let s1 = [
            (Side::Left, true, true, Some(820)), (Side::Right, true, true, Some(910)),
            (Side::Left, true, false, Some(1040)), (Side::Right, true, true, Some(880)),
            (Side::Left, true, true, Some(760)), (Side::Right, false, false, None),
            (Side::Left, true, true, Some(700)), (Side::Right, true, false, Some(1150)),
            (Side::Left, false, false, None), (Side::Right, true, true, Some(930)),
        ];
        let s2 = [
            (Side::Left, true, true, Some(690)), (Side::Right, false, false, None),
            (Side::Left, true, true, Some(720)), (Side::Right, false, false, None),
            (Side::Left, true, false, Some(880)), (Side::Right, false, false, None),
            (Side::Left, true, true, Some(650)), (Side::Right, false, false, None),
            (Side::Left, true, true, Some(610)), (Side::Right, false, false, None),
        ];
        let mut ids = Vec::new();
        for (sid, started, rows) in [("S_DEMO_1", 1_764_547_200_000_i64, s1), ("S_DEMO_2", 1_765_152_000_000_i64, s2)] {
            let trials: Vec<_> = rows.iter().enumerate()
                .map(|(i, &(side, hit, first, rt))| mk_trial(sid, i as u32 + 1, side, hit, first, rt)).collect();
            save_custom(db, &c, sid, started, SessionStatus::Completed, None, &trials).await;
            ids.push(sid.to_owned());
        }
        ids
    }

    /// 打真實 LLM 服務問示範問題（`LLM_CONTRACT=1` 才跑；位址、model、token 讀 `LLM_BASE_URL`、`LLM_MODEL`、`LLM_API_KEY`）。
    #[tokio::test]
    async fn real_agent_demo_question() {
        if std::env::var("LLM_CONTRACT").as_deref() != Ok("1") {
            eprintln!("略過：沒設 LLM_CONTRACT=1");
            return;
        }
        let var = |name| std::env::var(name).unwrap_or_default();
        let client = LlmClient::new(&var("LLM_BASE_URL"), &var("LLM_MODEL"), &var("LLM_API_KEY"), crate::llm::TIMEOUT).unwrap();
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let reply = ask(&db, &client, "T01", "K01", Scope::Sessions(ids.clone()), DEMO_QUESTION).await;
        eprintln!("AGENT_REPLY {}", serde_json::to_string(&reply).unwrap());
        assert_eq!(reply.error, None);
        assert!(reply.text.as_deref().is_some_and(|t| !t.trim().is_empty()));
        assert!(ids.iter().all(|id| reply.used_sessions.contains(id)), "{:?}", reply.used_sessions);
        assert!(reply.facts.iter().any(|f| f.session_id == "S_DEMO_2" && f.name == "右側反應時間" && f.value.is_none()));
    }

    /// 重播錄好的 LLM 回應：本機假伺服器依序回 `tests/fixtures/agent/` 的檔（用完就重複回最後一個），
    /// 收到的 request body 依序存起來。只重播錄音，不手寫回應。
    pub(crate) fn replay_server(files: &[&str]) -> (LlmClient, Arc<std::sync::Mutex<Vec<String>>>) {
        let (url, requests) = replay_url(files);
        (LlmClient::new(&url, "claude-code-main", "", Duration::from_secs(5)).unwrap(), requests)
    }

    /// 同 `replay_server`，回假伺服器網址（給要自己建 client 的測試，例如整個核心）。
    pub(crate) fn replay_url(files: &[&str]) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let responses: Vec<(u16, String)> = files.iter().map(|f| {
            let path = format!("{}/tests/fixtures/agent/{f}", env!("CARGO_MANIFEST_DIR"));
            let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            (v["status"].as_u64().unwrap() as u16, v["body"].to_string())
        }).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for (i, stream) in listener.incoming().flatten().enumerate() {
                let mut reader = BufReader::new(stream);
                let (mut line, mut len) = (String::new(), 0usize);
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                }
                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() { continue; }
                seen.lock().unwrap().push(String::from_utf8_lossy(&body).into_owned());
                let (status, resp) = &responses[i.min(responses.len() - 1)];
                let mut stream = reader.into_inner();
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}", resp.len());
            }
        });
        (format!("http://127.0.0.1:{port}"), requests)
    }

    #[tokio::test]
    async fn replayed_demo_round_trip_returns_sessions_facts_limits_and_text() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let (client, requests) = replay_server(&["demo_1_response.json", "demo_2_response.json"]);
        let reply = ask(&db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION).await;

        assert_eq!(reply.error, None);
        assert_eq!(reply.used_sessions, ["S_DEMO_1", "S_DEMO_2"]);
        assert_eq!(reply.limits, ["場次 S_DEMO_2 無右側首次選對紀錄，缺少右側反應時間"]);
        assert_eq!(reply.model.as_deref(), Some("claude-code-main"));
        assert_eq!(reply.facts.len(), 14);
        let fact = |sid: &str, name: &str| reply.facts.iter().find(|f| f.session_id == sid && f.name == name).unwrap().value;
        assert_eq!((fact("S_DEMO_1", "命中題數"), fact("S_DEMO_2", "命中題數")), (Some(8.0), Some(5.0)));
        assert_eq!((fact("S_DEMO_2", "左側反應時間"), fact("S_DEMO_2", "右側反應時間")), (Some(667.5), None));
        assert!(reply.facts.iter().all(|f| f.questions == 10));
        let recorded: Value = serde_json::from_str(&std::fs::read_to_string(
            format!("{}/tests/fixtures/agent/demo_2_response.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        assert_eq!(reply.text.as_deref(), recorded["body"]["choices"][0]["message"]["content"].as_str());

        let reqs = requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        let second: Value = serde_json::from_str(&reqs[1]).unwrap();
        let tool_ids: Vec<_> = second["messages"].as_array().unwrap().iter()
            .filter(|m| m["role"] == "tool").map(|m| m["tool_call_id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(tool_ids, ["call_get_metrics_1", "call_check_quality_1"]);
    }

    #[tokio::test]
    async fn ask_replay_denies_recorded_sessions_of_another_authorized_child() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let c = cfg("K02", Difficulty::Basic, Format::Trials);
        let trials: Vec<_> = (1..=10).map(|i| mk_trial("OTHER", i, Side::Left, true, true, Some(400))).collect();
        save_custom(&db, &c, "OTHER", 5, SessionStatus::Completed, None, &trials).await;
        assert!(store::has_grant(&db, "T01", "K01").await.unwrap());
        assert!(store::has_grant(&db, "T01", "K02").await.unwrap());
        let mut trace = ToolTrace::default();
        assert!(execute_tool(&db, "T01", "get_metrics", &json!({"session_ids": ids}), &mut trace).await.is_ok());
        let (client, requests) = replay_server(&["demo_1_response.json", "demo_2_response.json"]);
        let reply = ask(&db, &client, "T01", "K02", Scope::Sessions(vec!["OTHER".into()]), DEMO_QUESTION).await;
        assert_eq!(reply.error, None);
        assert_eq!(reply.tools, ["get_metrics", "check_quality"]);
        assert!(reply.facts.is_empty());
        assert!(!reply.used_sessions.iter().any(|id| id.starts_with("S_DEMO_")));
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let second: Value = serde_json::from_str(&requests[1]).unwrap();
        let results: Vec<_> = second["messages"].as_array().unwrap().iter()
            .filter(|m| m["role"] == "tool").collect();
        assert_eq!(results.len(), 2);
        for result in results {
            let content: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
            assert_eq!(content["error"], "場次 S_DEMO_1 不屬於指定使用者");
        }
    }

    #[tokio::test]
    async fn replayed_endless_tool_calls_stop_at_round_limit() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let (client, requests) = replay_server(&["demo_1_response.json"]);
        let reply = ask(&db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION).await;
        assert_eq!((reply.error.as_deref(), reply.text), (Some(ERR_TOO_MANY_ROUNDS), None));
        assert_eq!(reply.model.as_deref(), Some("claude-code-main"));
        assert_eq!(requests.lock().unwrap().len(), MAX_TOOL_ROUNDS + 1);
    }
    #[tokio::test]
    async fn chat_replays_recording_and_keeps_only_last_ten_history_messages() {
        let db = memory_db().await;
        seed_demo(&db).await;
        let (client, requests) = replay_server(&["demo_1_response.json", "demo_2_response.json"]);
        let history: Vec<_> = (0..14).map(|i| ChatTurn {
            role: if i % 2 == 0 { ChatRole::User } else { ChatRole::Assistant }, text: format!("先前訊息 {i}"),
        }).collect();
        let reply = ask_with_history(&db, &client, "T01", "K01", Scope::DateRange { from_ms: None, to_ms: None }, DEMO_QUESTION, &history).await;
        let recorded: Value = serde_json::from_str(include_str!("../tests/fixtures/agent/demo_2_response.json")).unwrap();
        assert_eq!(reply.error, None);
        assert_eq!(reply.text.as_deref(), recorded["body"]["choices"][0]["message"]["content"].as_str());
        assert_eq!(reply.tools, ["get_metrics", "check_quality"]);
        assert_eq!(reply.used_sessions, ["S_DEMO_1", "S_DEMO_2"]);
        let requests = requests.lock().unwrap();
        let first: Value = serde_json::from_str(&requests[0]).unwrap();
        let messages = first["messages"].as_array().unwrap();
        assert_eq!(messages.len(), CHAT_MAX_TURNS + 2);
        assert_eq!(messages[0]["role"], "system");
        for (message, turn) in messages[1..11].iter().zip(&history[4..]) {
            assert_eq!(message["content"], turn.text);
            assert_eq!(message["role"], serde_json::to_value(&turn.role).unwrap());
        }
        assert!(messages[11]["content"].as_str().unwrap().contains(DEMO_QUESTION));
    }

    #[tokio::test]
    async fn chat_denies_missing_grant_before_contacting_llm() {
        let db = memory_db().await;
        let client = LlmClient::new("http://127.0.0.1:1", "unused", "", Duration::from_secs(1)).unwrap();
        let reply = ask_with_history(&db, &client, "T02", "K01", Scope::DateRange { from_ms: None, to_ms: None }, DEMO_QUESTION, &[]).await;
        assert_eq!(reply.error.as_deref(), Some(ERR_ACCESS_DENIED));
        assert!(reply.tools.is_empty());
    }

    #[tokio::test]
    async fn scoped_tools_deny_another_child_even_when_staff_has_both_grants() {
        let db = memory_db().await;
        seed_demo(&db).await;
        let c = cfg("K02", Difficulty::Basic, Format::Trials);
        save_custom(&db, &c, "OTHER", 5, SessionStatus::Completed, None, &[]).await;
        for (name, args) in [
            ("query_sessions", json!({"user_id":"K02"})),
            ("compare_history", json!({"user_id":"K02"})),
            ("get_metrics", json!({"session_ids":["OTHER"]})),
            ("check_quality", json!({"session_ids":["OTHER"]})),
        ] {
            let mut trace = ToolTrace::default();
            assert!(execute_user_tool(&db, "T01", "K01", name, &args, &mut trace).await.is_err(), "{name}");
            assert!(trace.used_sessions.is_empty());
        }
    }

}
