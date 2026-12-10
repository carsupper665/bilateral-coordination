//! 摘要草稿與人工審核：呼叫 `agent::ask` 取得文字與 facts，檢查文字裡查不到的數字，存成待審核草稿。
//! 本模組不直接呼叫 LLM；審核只新增紀錄，原稿不改。

use crate::{
    agent::{self, Fact, Scope},
    llm::LlmClient,
    store, Error,
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// 草稿與畫面都要顯示的提醒。
pub const NOTICE: &str = "草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷";
pub const ERR_NOT_FOUND: &str = "找不到這份草稿";
pub const ERR_ALREADY_APPROVED: &str = "草稿已確認，不能再審核";
pub const ERR_SCOPE_BOTH: &str = "場次與日期區間只能擇一";
pub const ERR_EMPTY_EDIT: &str = "修改內容不可為空";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftStatus {
    Pending,
    Approved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub staff_id: String,
    pub edited_text: Option<String>,
    pub approved: bool,
    pub at_ms: i64,
}

/// AIDraft：原稿欄位寫入後不再更新；`status` 由審核紀錄推得（有一筆確認就是 `Approved`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiDraft {
    pub draft_id: String,
    pub user_id: String,
    pub staff_id: String,
    pub status: DraftStatus,
    pub question: String,
    pub used_sessions: Vec<String>,
    pub text: String,
    pub facts: Vec<Fact>,
    pub limits: Vec<String>,
    pub unverified_numbers: Vec<String>,
    pub model: Option<String>,
    pub notice: String,
    pub created_at_ms: i64,
    pub reviews: Vec<Review>,
}

/// 依 `session_ids` 或日期區間組查詢範圍（兩者擇一；都沒給就是不限日期）。
pub fn scope(session_ids: Option<Vec<String>>, from_ms: Option<i64>, to_ms: Option<i64>) -> Result<Scope, String> {
    match session_ids {
        Some(_) if from_ms.is_some() || to_ms.is_some() => Err(ERR_SCOPE_BOTH.into()),
        Some(ids) => Ok(Scope::Sessions(ids)),
        None => Ok(Scope::DateRange { from_ms, to_ms }),
    }
}

/// 文字裡查不到的數字（去重、照出現順序）。某個 fact 的值或完成題數，四捨五入到該數字的小數位數後相等，就算查得到。
/// 黏在英數字或底線上的數字（場次 ID、`v2` 這類）不算。
pub fn unverified_numbers(text: &str, facts: &[Fact]) -> Vec<String> {
    let candidates: Vec<f64> = facts.iter().flat_map(|f| f.value.into_iter().chain([f64::from(f.questions)])).collect();
    let chars: Vec<char> = text.chars().collect();
    let attached = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        if attached(start.checked_sub(1).and_then(|p| chars.get(p))) || attached(chars.get(i)) {
            continue;
        }
        let token: String = chars[start..i].iter().collect();
        let decimals = token.split_once('.').map_or(0, |(_, d)| d.len());
        let Ok(number) = token.parse::<f64>() else { continue };
        let scale = 10f64.powi(decimals as i32);
        let found = candidates.iter().any(|v| ((v * scale).round() / scale - number).abs() < 1e-9);
        if !found && !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

/// 產生草稿：agent 出錯回錯誤訊息，不存草稿。
pub async fn generate(
    db: &SqlitePool, llm: &LlmClient, staff_id: &str, user_id: &str, scope: Scope, question: &str, now_ms: i64,
) -> Result<AiDraft, String> {
    let reply = agent::ask(db, llm, staff_id, user_id, scope, question).await;
    if let Some(error) = reply.error {
        return Err(error);
    }
    let text = reply.text.unwrap_or_default();
    let draft = AiDraft {
        draft_id: store::new_draft_id(now_ms),
        user_id: user_id.into(),
        staff_id: staff_id.into(),
        status: DraftStatus::Pending,
        question: question.into(),
        used_sessions: reply.used_sessions,
        unverified_numbers: unverified_numbers(&text, &reply.facts),
        text,
        facts: reply.facts,
        limits: reply.limits,
        model: reply.model,
        notice: NOTICE.into(),
        created_at_ms: now_ms,
        reviews: Vec::new(),
    };
    store::save_draft(db, &draft).await.map_err(|e| e.to_string())?;
    Ok(draft)
}

/// 審核：有授權的 staff 才能審；已確認的草稿不能再審；每次審核新增一筆紀錄。
pub async fn review(
    db: &SqlitePool, draft_id: &str, staff_id: &str, edited_text: Option<String>, approve: bool, now_ms: i64,
) -> Result<AiDraft, Error> {
    let draft = store::get_draft(db, draft_id).await?.ok_or(ERR_NOT_FOUND)?;
    if !store::has_grant(db, staff_id, &draft.user_id).await? {
        return Err(agent::ERR_ACCESS_DENIED.into());
    }
    if draft.status == DraftStatus::Approved {
        return Err(ERR_ALREADY_APPROVED.into());
    }
    if edited_text.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ERR_EMPTY_EDIT.into());
    }
    let item = Review { staff_id: staff_id.into(), edited_text, approved: approve, at_ms: now_ms };
    store::add_review(db, draft_id, &item).await?;
    store::get_draft(db, draft_id).await?.ok_or_else(|| ERR_NOT_FOUND.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tests::{replay_server, seed_demo};
    use crate::agent::DEMO_QUESTION;

    async fn memory_db() -> SqlitePool {
        let db = store::connect("sqlite::memory:", false).await.unwrap();
        for uid in ["K01", "K02", "K03"] {
            store::add_user(&db, uid).await.unwrap();
        }
        db
    }

    async fn demo_draft(db: &SqlitePool) -> AiDraft {
        let ids = seed_demo(db).await;
        let (client, _) = replay_server(&["demo_1_response.json", "demo_2_response.json"]);
        generate(db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION, 1_765_400_000_000).await.unwrap()
    }

    fn fact(value: Option<f64>, questions: u32) -> Fact {
        Fact { name: "命中題數".into(), value, unit: "題".into(), session_id: "S1".into(), questions }
    }

    #[test]
    fn unverified_numbers_rounds_to_the_text_precision_and_skips_ids() {
        let facts = [fact(Some(906.666_666_666_666_6), 10), fact(None, 8)];
        assert!(unverified_numbers("約 906.7 ms，共 10 題、8 題，S_DEMO_1 與 v2 不算", &facts).is_empty());
        assert_eq!(unverified_numbers("906.67 ms、906.6 ms、12 題、12 題、0 題", &facts), ["906.6", "12", "0"]);
    }

    #[test]
    fn scope_takes_session_ids_or_dates_but_not_both() {
        assert_eq!(scope(Some(vec!["S1".into()]), None, None), Ok(Scope::Sessions(vec!["S1".into()])));
        assert_eq!(scope(None, Some(1), None), Ok(Scope::DateRange { from_ms: Some(1), to_ms: None }));
        assert_eq!(scope(Some(vec![]), None, Some(2)), Err(ERR_SCOPE_BOTH.into()));
    }

    #[tokio::test]
    async fn replayed_demo_draft_is_pending_and_every_number_traces_back_to_facts() {
        let db = memory_db().await;
        let draft = demo_draft(&db).await;
        assert_eq!(draft.status, DraftStatus::Pending);
        assert_eq!(draft.used_sessions, ["S_DEMO_1", "S_DEMO_2"]);
        assert_eq!(draft.facts.len(), 14);
        assert!(draft.facts.iter().any(|f| f.session_id == "S_DEMO_2" && f.name == "右側反應時間" && f.value.is_none()));
        assert!(draft.unverified_numbers.is_empty(), "{:?}", draft.unverified_numbers);
        assert!(draft.text.contains("906.7") && draft.text.contains("667.5"));
        assert_eq!((draft.model.as_deref(), draft.notice.as_str()), (Some("claude-code-main"), NOTICE));
        assert_eq!(store::get_draft(&db, &draft.draft_id).await.unwrap(), Some(draft.clone()));
        assert_eq!(store::list_drafts(&db, "K01").await.unwrap(), [draft]);
        assert!(store::list_drafts(&db, "K02").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn reviews_append_rows_keep_the_original_and_lock_after_approval() {
        let db = memory_db().await;
        let draft = demo_draft(&db).await;
        let id = draft.draft_id.clone();

        let edited = review(&db, &id, "T01", Some("改過的文字".into()), false, 10).await.unwrap();
        assert_eq!((edited.status, edited.text.as_str()), (DraftStatus::Pending, draft.text.as_str()));
        let approved = review(&db, &id, "T01", None, true, 20).await.unwrap();
        assert_eq!(approved.status, DraftStatus::Approved);
        assert_eq!(approved.text, draft.text);
        assert_eq!(
            approved.reviews,
            [
                Review { staff_id: "T01".into(), edited_text: Some("改過的文字".into()), approved: false, at_ms: 10 },
                Review { staff_id: "T01".into(), edited_text: None, approved: true, at_ms: 20 },
            ]
        );
        assert_eq!(review(&db, &id, "T01", None, true, 30).await.unwrap_err().to_string(), ERR_ALREADY_APPROVED);
        assert_eq!(store::get_draft(&db, &id).await.unwrap().unwrap().reviews.len(), 2);
    }

    #[tokio::test]
    async fn edit_and_approve_in_one_review() {
        let db = memory_db().await;
        let id = demo_draft(&db).await.draft_id;
        let done = review(&db, &id, "T01", Some("定稿".into()), true, 5).await.unwrap();
        assert_eq!(done.status, DraftStatus::Approved);
        assert_eq!(done.reviews[0].edited_text.as_deref(), Some("定稿"));
    }

    #[tokio::test]
    async fn review_rejects_unauthorized_staff_unknown_draft_and_blank_edit() {
        let db = memory_db().await;
        let id = demo_draft(&db).await.draft_id;
        assert_eq!(review(&db, &id, "T02", None, true, 1).await.unwrap_err().to_string(), agent::ERR_ACCESS_DENIED);
        assert_eq!(review(&db, "D_NONE", "T01", None, true, 1).await.unwrap_err().to_string(), ERR_NOT_FOUND);
        assert_eq!(review(&db, &id, "T01", Some("  ".into()), true, 1).await.unwrap_err().to_string(), ERR_EMPTY_EDIT);
        assert!(store::get_draft(&db, &id).await.unwrap().unwrap().reviews.is_empty());
    }

    #[tokio::test]
    async fn llm_error_returns_error_and_saves_nothing() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let (client, _) = replay_server(&["../llm/error_401.json"]);
        let err = generate(&db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION, 1).await.unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(store::list_drafts(&db, "K01").await.unwrap().is_empty());
    }

    /// 打真實 LLM 服務產生示範草稿（`LLM_CONTRACT=1` 才跑）：草稿數值要能在 facts 回查。
    #[tokio::test]
    async fn real_demo_draft() {
        if std::env::var("LLM_CONTRACT").as_deref() != Ok("1") {
            eprintln!("略過：沒設 LLM_CONTRACT=1");
            return;
        }
        let var = |name| std::env::var(name).unwrap_or_default();
        let client = LlmClient::new(&var("LLM_BASE_URL"), &var("LLM_MODEL"), &var("LLM_API_KEY"), crate::llm::TIMEOUT).unwrap();
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let draft = generate(&db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION, 1).await.unwrap();
        eprintln!("DRAFT {}", serde_json::to_string(&draft).unwrap());
        assert_eq!((draft.status, draft.used_sessions.len()), (DraftStatus::Pending, 2));
        assert!(draft.unverified_numbers.is_empty(), "{:?}", draft.unverified_numbers);
    }
}
