//! 摘要草稿與人工審核：呼叫 `agent::ask` 取得文字與 facts，檢查文字裡查不到的數字，存成待審核草稿。
//! 本模組不直接呼叫 LLM；審核只新增紀錄，原稿不改。

use crate::{
    agent::{self, Fact, Scope},
    llm::LlmClient,
    store, Error, Format,
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

pub const FORBIDDEN_TERMS: &[&str] = &["確診", "診斷為", "疾病", "治療", "療效", "治癒", "處方", "病症"];
pub const DRAFT_FORMAT: &str = "請固定分為四段，每段用段名開頭：任務表現／可比變化／來源場次／待確認事項。所有數字一律寫阿拉伯數字。提到有幾場時，只能用「共 3 場」「2 場有效」「1 場異常」這三種寫法（數字換成實際場數），各自獨立成句並用逗號隔開；其他情況不要寫場數，直接列場次 ID。除了工具給的數值，不要寫自己數出來的數量（例如「這 3 項指標」「重做 1 場」），直接列出名稱。只寫摘要內容，不要複述或引用任何整理規則（例如「不可用 0 代替」「依規則不自行計算」這類說明）。";
pub const ERR_REJECTED: &str = "草稿已退回，不能再審核或退回";
/// 草稿與畫面都要顯示的提醒。
pub const NOTICE: &str = "草稿僅整理任務紀錄，診斷與訓練調整由專業人員判斷";
pub const ERR_NOT_FOUND: &str = "找不到這份草稿";
pub const ERR_ALREADY_APPROVED: &str = "草稿已確認，不能再審核";
pub const ERR_SCOPE_BOTH: &str = "場次與日期區間只能擇一";
const ANSWER_KEYWORDS: &[&str] = &["作答時間"];
const DURATION_KEYWORDS: &[&str] = &["整局時間", "限時"];
const TRIALS_KEYWORDS: &[&str] = &["每局", "每局題數"];
const VERSION_KEYWORDS: &[&str] = &["校正版本"];

pub const ERR_EMPTY_EDIT: &str = "修改內容不可為空";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftStatus {
    Pending,
    Approved,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub staff_id: String,
    pub edited_text: Option<String>,
    pub approved: bool,
    pub at_ms: i64,
}

/// AIDraft：原稿欄位寫入後不再更新；`status` 由審核紀錄推得（有一筆確認就是 `Approved`）。
#[derive(Clone, Debug, PartialEq, Deserialize)]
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

impl Serialize for AiDraft {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = serializer.serialize_struct("AiDraft", 15)?;
        out.serialize_field("draft_id", &self.draft_id)?;
        out.serialize_field("user_id", &self.user_id)?;
        out.serialize_field("staff_id", &self.staff_id)?;
        out.serialize_field("status", &self.status)?;
        out.serialize_field("question", &self.question)?;
        out.serialize_field("used_sessions", &self.used_sessions)?;
        out.serialize_field("text", &self.text)?;
        out.serialize_field("facts", &self.facts)?;
        out.serialize_field("limits", &self.limits)?;
        out.serialize_field("unverified_numbers", &self.unverified_numbers)?;
        out.serialize_field("model", &self.model)?;
        out.serialize_field("notice", &self.notice)?;
        out.serialize_field("created_at_ms", &self.created_at_ms)?;
        out.serialize_field("reviews", &self.reviews)?;
        out.serialize_field("forbidden_terms", &forbidden_terms(&self.text))?;
        out.end()
    }
}

pub fn forbidden_terms(text: &str) -> Vec<String> {
    let text = text.replace(NOTICE, "");
    FORBIDDEN_TERMS.iter().filter(|term| text.contains(**term)).map(|s| (*s).into()).collect()
}

pub async fn get(db: &SqlitePool, draft_id: &str, staff_id: &str) -> Result<AiDraft, Error> {
    let mut draft = store::get_draft(db, draft_id).await?.ok_or(ERR_NOT_FOUND)?;
    if !store::has_grant(db, staff_id, &draft.user_id).await? {
        return Err(agent::ERR_ACCESS_DENIED.into());
    }
    let rejected: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM draft_rejections WHERE draft_id = $1)")
        .bind(draft_id).fetch_one(db).await?;
    if rejected { draft.status = DraftStatus::Rejected; }
    Ok(draft)
}

pub async fn list(db: &SqlitePool, user_id: &str, staff_id: &str) -> Result<Vec<AiDraft>, Error> {
    if !store::has_grant(db, staff_id, user_id).await? { return Err(agent::ERR_ACCESS_DENIED.into()); }
    let mut items = Vec::new();
    for draft in store::list_drafts(db, user_id).await? { items.push(get(db, &draft.draft_id, staff_id).await?); }
    Ok(items)
}

pub async fn reject(db: &SqlitePool, draft_id: &str, staff_id: &str, reason: &str, now_ms: i64) -> Result<AiDraft, Error> {
    let draft = get(db, draft_id, staff_id).await?;
    ensure_pending(&draft)?;
    if reason.trim().is_empty() { return Err("退回原因不可為空".into()); }
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO draft_reviews (draft_id, staff_id, edited_text, approved, at_ms) VALUES ($1, $2, $3, 0, $4)")
        .bind(draft_id).bind(staff_id).bind(reason).bind(now_ms).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO draft_rejections (draft_id) VALUES ($1)").bind(draft_id).execute(&mut *tx).await?;
    tx.commit().await?;
    get(db, draft_id, staff_id).await
}

fn ensure_pending(draft: &AiDraft) -> Result<(), Error> {
    match draft.status {
        DraftStatus::Approved => Err(ERR_ALREADY_APPROVED.into()),
        DraftStatus::Rejected => Err(ERR_REJECTED.into()),
        DraftStatus::Pending => Ok(()),
    }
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
/// 前面黏在英數字或底線上的數字（場次 ID、`v2` 這類）不算。
pub fn unverified_numbers(text: &str, facts: &[Fact]) -> Vec<String> {
    unverified_numbers_with(text, facts, &[])
}

pub fn unverified_numbers_with(text: &str, facts: &[Fact], extra: &[(f64, &[&str])]) -> Vec<String> {
    unverified_numbers_in(text, facts, extra, None)
}

/// 草稿固定的四個段名。
const SECTIONS: [&str; 4] = ["任務表現", "可比變化", "來源場次", "待確認事項"];

/// 草稿用到的場次數。
struct SessionCounts { total: usize, valid: usize }

impl SessionCounts {
    /// 只認固定寫法的場數（`DRAFT_FORMAT` 要求 AI 這樣寫），數字前後整段都要符合；其他寫法回 `None`，照原本規則核對。
    /// 回傳正確場數，以及寫法是否明確到「對不上就一定要擋」。
    fn expected(&self, before: &str, after: &str) -> Option<(usize, bool)> {
        let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let (mut before, after) = (compact(before), compact(after.split(['（', '）', '(', ')']).next().unwrap_or("")));
        // 括號裡的場數只在補充前一個場數時才認得（「共 4 場（3 場有效）」）；「有效場次（共 4 場）」的意思要連括號外一起看。
        if let Some((outer, inner)) = before.rsplit_once(['（', '(']) {
            let outer = outer.strip_suffix('次').unwrap_or(outer).strip_suffix('場')?;
            if !outer.strip_suffix('個').unwrap_or(outer).ends_with(|c: char| c.is_ascii_digit()) { return None; }
            before = inner.to_string();
        }
        let before = SECTIONS.iter()
            .find_map(|title| before.strip_prefix(*title)).unwrap_or(&before);
        let after = after.strip_prefix('個').unwrap_or(&after);
        let abnormal = self.total - self.valid;

        // 「有效場數 2」「異常場次共 1 場」
        for (word, count) in [("總", self.total), ("有效", self.valid), ("異常", abnormal)] {
            let label = before.strip_prefix(word).and_then(|s| s.strip_prefix("場數").or_else(|| s.strip_prefix("場次")));
            if label.is_some_and(|s| ["", "共", "為", "是", "有", "共有"].contains(&s)) && ["", "場", "場次"].contains(&after) {
                return Some((count, true));
            }
        }
        // 「2 場有效」「1 個異常場次」
        let opening = ["", "共", "共有", "有"].contains(&before);
        for (word, count) in [("有效", self.valid), ("異常", abnormal)] {
            let tail = after.strip_prefix("場次").or_else(|| after.strip_prefix('場'))
                .map(|s| s.trim_start_matches(['均', '皆', '都', '為', '是']).strip_prefix(word))
                .unwrap_or_else(|| after.strip_prefix(word).filter(|s| !s.is_empty()));
            if opening && tail.is_some_and(|s| ["", "場", "場次"].contains(&s)) { return Some((count, true)); }
        }
        // 「共 3 場」「3 個場次分屬不同設定」；後面若在講其中一部分，就不當成總場數。
        let rest = after.strip_prefix("場次").or_else(|| after.strip_prefix('場'))?;
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) || rest.starts_with(['地', '景', '合', '面', '館', '域', '所'])
            || ["效", "正常", "異常", "排除", "扣除", "剩", "相同", "同一", "一致", "中止", "中斷", "提前"].iter().any(|w| rest.contains(w)) {
            return None;
        }
        match before.strip_prefix("本次").unwrap_or(before) {
            "共" | "共有" | "共計" | "總計" | "合計" => Some((self.total, true)),
            "" => Some((self.total, false)),
            _ => None,
        }
    }
}

fn unverified_numbers_in(text: &str, facts: &[Fact], extra: &[(f64, &[&str])], sessions: Option<&SessionCounts>) -> Vec<String> {
    let normalized: String = text.chars().map(|c| match c {
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap(),
        '．' => '.', _ => c,
    }).collect();
    let chars: Vec<char> = normalized.chars().collect();
    let normalized: String = chars.iter().enumerate().filter(|(i, c)| {
        !(**c == ',' && *i > 0 && chars[*i - 1].is_ascii_digit()
            && chars.get(*i + 1..*i + 4).is_some_and(|s| s.iter().all(char::is_ascii_digit))
            && !chars.get(*i + 4).is_some_and(char::is_ascii_digit))
    }).map(|(_, c)| *c).collect();
    let mut chars: Vec<char> = normalized.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() { i += 1; continue; }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
        if chars.get(i).is_some_and(|c| matches!(c, ':' | '：')) && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
            let colon = i;
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            let hour: String = chars[start..colon].iter().collect();
            let minute: String = chars[start + hour.len() + 1..i].iter().collect();
            if !start.checked_sub(1).is_some_and(|p| chars[p].is_ascii_alphanumeric() || chars[p] == '_')
                && hour.len() <= 2 && hour.parse::<u8>().is_ok_and(|v| v <= 23)
                && minute.len() == 2 && minute.parse::<u8>().is_ok_and(|v| v <= 59) {
                chars[start..i].fill(' ');
            }
        }
    }
    let normalized: String = chars.into_iter().collect();
    let mut out = Vec::new();
    let mut consumed = 0;
    let mut previous_clause = "";
    for clause in normalized.split(['，', '。', '；', '：', '、', '\n', ',', ';', ':']) {
        // 冒號前面若不是段名，就是在講別的東西（「命中題數：4 場次 S1」），不當成場數。
        let after_label = normalized[..consumed].ends_with(['：', ':']) && !SECTIONS.contains(&previous_clause.trim());
        consumed += clause.len() + normalized[consumed + clause.len()..].chars().next().map_or(0, char::len_utf8);
        previous_clause = clause;
        let chars: Vec<char> = clause.chars().collect();
        let mut i = 0;
        let mut previous_end = 0;
        let expected_sessions = |start: usize, end: usize| sessions.filter(|_| !after_label).and_then(|s|
            s.expected(&chars[..start].iter().collect::<String>(), &chars[end..].iter().collect::<String>()));
        while i < chars.len() {
            if "一二三四五六七八九十".contains(chars[i]) {
                let start = i;
                while i < chars.len() && "一二三四五六七八九十".contains(chars[i]) { i += 1; }
                let token: String = chars[start..i].iter().collect();
                let valid = if token.contains('十') {
                    let (a, b) = token.split_once('十').unwrap();
                    a.chars().count() <= 1 && b.chars().count() <= 1 && !b.contains('十')
                } else { token.chars().count() == 1 };
                if let (true, Some((count, strict))) = (valid, expected_sessions(start, i)) {
                    let digit = |s: &str, empty: usize| s.chars().next().map_or(empty, |c| "一二三四五六七八九".chars().position(|d| d == c).map_or(0, |p| p + 1));
                    let number = token.split_once('十').map_or_else(|| digit(&token, 0), |(a, b)| digit(a, 1) * 10 + digit(b, 0));
                    if number == count { continue; }
                    if strict {
                        if !out.contains(&token) { out.push(token); }
                        continue;
                    }
                }
                if valid && !start.checked_sub(1).is_some_and(|p| "上下這那同每第再又".contains(chars[p]))
                    && chars.get(i).is_some_and(|c| "題次秒局場顆".contains(*c)) && !out.contains(&token) { out.push(token); }
                continue;
            }
            if !chars[i].is_ascii_digit() { i += 1; continue; }
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            let attached = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
            if attached(start.checked_sub(1).and_then(|p| chars.get(p))) { continue; }
            if chars.windows(10).enumerate().any(|(p, w)| p <= start && start < p + 10
                && w[..4].iter().all(char::is_ascii_digit) && w[4] == '-'
                && w[5..7].iter().all(char::is_ascii_digit) && w[7] == '-'
                && w[8..].iter().all(char::is_ascii_digit)) { continue; }
            let prefix: String = chars[previous_end..start].iter().collect();
            previous_end = i;
            if prefix.trim_end().ends_with('第') { continue; }
            let token: String = chars[start..i].iter().collect();
            if let Some((count, strict)) = expected_sessions(start, i).filter(|_| !token.contains('.')) {
                if token.parse::<usize>() == Ok(count) { continue; }
                if strict {
                    if !out.contains(&token) { out.push(token); }
                    continue;
                }
            }
            let sign = start.checked_sub(1).filter(|p| *p == 0 || !chars[*p - 1].is_ascii_digit()).map(|p| chars[p]);
            let signed = matches!(sign, Some('-' | '−' | '－' | '+' | '＋'));
            let token: String = chars[if signed { start - 1 } else { start }..i].iter().collect();
            let decimals = token.split_once('.').map_or(0, |(_, d)| d.len());
            let Ok(magnitude) = chars[start..i].iter().collect::<String>().parse::<f64>() else { continue };
            let direction = [("縮短", -1.0), ("減少", -1.0), ("下降", -1.0), ("降低", -1.0), ("退步", -1.0),
                ("延長", 1.0), ("增加", 1.0), ("上升", 1.0), ("提高", 1.0), ("進步", 1.0), ("多", 1.0), ("少", -1.0)]
                .into_iter().find_map(|(word, sign)| prefix.rsplit_once(word).and_then(|(head, tail)| {
                    if matches!(word, "多" | "少") && head.ends_with(['至', '最', '不', '很', '差']) { return None; }
                    let tail = if word == "多" { tail.strip_prefix('出').unwrap_or(tail) } else { tail };
                    tail.chars().all(|c| c.is_whitespace() || matches!(c, '了' | '約')).then_some((word, sign))
                }));
            let negative = matches!(sign, Some('-' | '−' | '－')) || (!signed && direction.is_some_and(|(_, sign)| sign == -1.0));
            let allowed = |f: &&Fact| signed || f.name.contains("變化") == direction.is_some();
            let value = |f: &Fact| f.value.map(|v| {
                if !signed && direction.is_some_and(|(word, _)| matches!(word, "進步" | "退步")) && f.unit == "ms" { -v }
                else { v }
            });
            let number = if negative { -magnitude } else { magnitude };
            let mut labels: Vec<(usize, usize, Vec<f64>)> = Vec::new();
            for f in facts {
                let name = f.name.split('（').next().unwrap_or(&f.name);
                // 無限模式的光球指標，AI 也會用其他模式的說法來寫。
                let aliases: &[&str] = match name.trim_end_matches("變化") {
                    "接住光球" => &["接住", "命中", "命中光球"],
                    "漏接光球" => &["漏接", "漏擊", "未接住", "未接住光球"],
                    "左側命中" if f.unit == "顆" => &["左側接住", "左側接住光球", "左側命中光球"],
                    "右側命中" if f.unit == "顆" => &["右側接住", "右側接住光球", "右側命中光球"],
                    _ => &[],
                };
                for label in [f.name.as_str(), name, name.trim_end_matches("變化"), name.trim_end_matches("題數")].into_iter().chain(aliases.iter().copied()) {
                    if let Some(pos) = prefix.rfind(label) {
                        labels.push((pos + label.len(), label.len(), if allowed(&f) || (!signed && direction.is_none() && label.contains("變化")) { value(f).into_iter().collect() } else { vec![] }));
                    }
                }
            }
            if let Some(pos) = prefix.rfind("完成題數") {
                labels.push((pos + "完成題數".len(), "完成題數".len(), if direction.is_none() { facts.iter().map(|f| f64::from(f.questions)).collect() } else { vec![] }));
            }
            for (value, keywords) in extra {
                for label in *keywords {
                    if let Some(pos) = prefix.rfind(label) {
                        if *label != "每局" || prefix[pos + label.len()..].chars().all(char::is_whitespace) {
                            labels.push((pos + label.len(), label.len(), if direction.is_none() { vec![*value] } else { vec![] }));
                        }
                    }
                }
            }
            // 設定或指標標籤存在但沒有值時（無限模式不量首次選對與反應時間），也不能改用其他 fact 的數字。
            for label in ["首次選對", "左側反應時間", "右側反應時間", "每局題數", "每局", "作答時間", "整局時間", "限時", "校正版本"] {
                if let Some(pos) = prefix.rfind(label) {
                    if label != "每局" || prefix[pos + label.len()..].chars().all(char::is_whitespace) {
                        labels.push((pos + label.len(), label.len(), vec![]));
                    }
                }
            }
            let best = labels.iter().map(|(end, len, _)| (*end, *len)).max();
            let candidates: Vec<f64> = if let Some(best) = best {
                labels.into_iter().filter(|(end, len, _)| (*end, *len) == best).flat_map(|(_, _, v)| v).collect()
            } else {
                facts.iter().filter(allowed).flat_map(|f| value(f).into_iter()
                    .chain((direction.is_none() && !f.name.contains("變化")).then_some(f64::from(f.questions))))
                    .chain(extra.iter().filter(|_| direction.is_none()).map(|(v, _)| *v)).collect()
            };
            let scale = 10f64.powi(decimals as i32);
            if !candidates.iter().any(|v| ((v * scale).round() / scale - number).abs() < 1e-9) && !out.contains(&token) {
                out.push(token);
            }
        }
    }
    out
}

async fn setting_numbers(db: &SqlitePool, staff_id: &str, user_id: &str, ids: &[String]) -> Result<Vec<(f64, &'static [&'static str])>, Error> {
    let mut numbers = Vec::new();
    for id in ids {
        let s = store::find_session(db, id).await?.ok_or_else(|| format!("找不到場次：{id}"))?;
        if !store::has_grant(db, staff_id, &s.user_id).await? { return Err(agent::ERR_ACCESS_DENIED.into()); }
        if s.user_id != user_id { return Err(format!("場次 {} 不屬於指定使用者", s.session_id).into()); }
        numbers.extend(s.trials.map(|v| (f64::from(v), TRIALS_KEYWORDS)));
        numbers.extend(s.duration_ms.map(|v| (f64::from(v), DURATION_KEYWORDS)));
        if s.format != Format::Endless {
            numbers.push((f64::from(s.answer_ms), ANSWER_KEYWORDS));
        }
        numbers.extend(s.calibration_version.map(|v| (v as f64, VERSION_KEYWORDS)));
    }
    Ok(numbers)
}

/// 存取權由 `setting_numbers` 先檢查過。
async fn session_counts(db: &SqlitePool, ids: &[String]) -> Result<SessionCounts, Error> {
    let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
    let mut valid = 0;
    for id in &unique {
        let s = store::find_session(db, id).await?.ok_or_else(|| format!("找不到場次：{id}"))?;
        valid += usize::from(agent::anomaly_reason(&s).is_none());
    }
    Ok(SessionCounts { total: unique.len(), valid })
}

pub async fn check_numbers(db: &SqlitePool, staff_id: &str, user_id: &str, used_sessions: &[String], text: &str, facts: &[Fact]) -> Result<Vec<String>, String> {
    let extra = setting_numbers(db, staff_id, user_id, used_sessions).await.map_err(|e| e.to_string())?;
    let sessions = session_counts(db, used_sessions).await.map_err(|e| e.to_string())?;
    Ok(unverified_numbers_in(text, facts, &extra, Some(&sessions)))
}

/// 產生草稿：agent 出錯回錯誤訊息，不存草稿。
pub async fn generate(
    db: &SqlitePool, llm: &LlmClient, staff_id: &str, user_id: &str, scope: Scope, question: &str, now_ms: i64,
) -> Result<AiDraft, String> {
    let prompt = format!("{question}\n{DRAFT_FORMAT}");
    let reply = agent::ask(db, llm, staff_id, user_id, scope, &prompt).await;
    if let Some(error) = reply.error {
        return Err(error);
    }
    let text = reply.text.unwrap_or_default();
    let numbers = check_numbers(db, staff_id, user_id, &reply.used_sessions, &text, &reply.facts).await?;
    let draft = AiDraft {
        draft_id: store::new_draft_id(now_ms),
        user_id: user_id.into(),
        staff_id: staff_id.into(),
        status: DraftStatus::Pending,
        question: question.into(),
        used_sessions: reply.used_sessions,
        unverified_numbers: numbers,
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
    let draft = get(db, draft_id, staff_id).await?;
    ensure_pending(&draft)?;
    if edited_text.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ERR_EMPTY_EDIT.into());
    }
    if approve {
        let text = edited_text.as_deref().unwrap_or(&draft.text);
        let numbers = check_numbers(db, staff_id, &draft.user_id, &draft.used_sessions, text, &draft.facts).await?;
        if !numbers.is_empty() { return Err(format!("有數值對不上場次資料，不能確認：{}", numbers.join("、")).into()); }
        let terms = forbidden_terms(text);
        if !terms.is_empty() { return Err(format!("含禁止用語，不能確認：{}", terms.join("、")).into()); }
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
    // 原文直接取自既有真實錄音；本 helper 只建立審核用持久化資料，不模擬 LLM 回應。
    async fn recorded_draft(db: &SqlitePool) -> AiDraft {
        let ids = seed_demo(db).await;
        let recording: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/agent/demo_2_response.json")).unwrap();
        let text = recording["body"]["choices"][0]["message"]["content"].as_str().unwrap().to_owned();
        let mut facts = Vec::new();
        for id in &ids {
            facts.extend(agent::session_metrics(&store::find_session(db, id).await.unwrap().unwrap()).0);
        }
        let draft = AiDraft {
            draft_id: "RECORDED".into(), user_id: "K01".into(), staff_id: "T01".into(), status: DraftStatus::Pending,
            question: DEMO_QUESTION.into(), used_sessions: ids, unverified_numbers: unverified_numbers(&text, &facts),
            text, facts, limits: vec![], model: Some("claude-code-main".into()), notice: NOTICE.into(), created_at_ms: 1, reviews: vec![],
        };
        store::save_draft(db, &draft).await.unwrap();
        draft
    }

    #[test]
    fn forbidden_terms_exclude_notice_and_serialize_original_findings() {
        assert!(forbidden_terms(NOTICE).is_empty());
        assert_eq!(forbidden_terms(&format!("{NOTICE}。疾病治療疾病")), ["疾病", "治療"]);
    }

    #[tokio::test]
    async fn approval_checks_final_text_without_saving_failed_reviews() {
        let db = memory_db().await;
        let draft = recorded_draft(&db).await;
        assert_eq!(serde_json::to_value(&draft).unwrap()["forbidden_terms"], serde_json::json!([]));
        let id = &draft.draft_id;
        assert_eq!(review(&db, id, "T01", Some("命中 99999 題".into()), true, 2).await.unwrap_err().to_string(),
            "有數值對不上場次資料，不能確認：99999");
        for term in FORBIDDEN_TERMS {
            assert_eq!(review(&db, id, "T01", Some((*term).into()), true, 3).await.unwrap_err().to_string(),
                format!("含禁止用語，不能確認：{term}"));
        }
        assert!(get(&db, id, "T01").await.unwrap().reviews.is_empty());
        let saved = review(&db, id, "T01", Some("疾病，命中 99999 題".into()), false, 4).await.unwrap();
        assert_eq!(saved.reviews.len(), 1);
        assert_eq!(saved.status, DraftStatus::Pending);
        // 明確送 null 表示照原稿，不能沿用上一筆修改。
        let approved = review(&db, id, "T01", None, true, 5).await.unwrap();
        assert_eq!(approved.status, DraftStatus::Approved);
        assert_eq!(approved.reviews[1].edited_text, None);
        assert_eq!(reject(&db, id, "T01", "原因", 6).await.unwrap_err().to_string(), ERR_ALREADY_APPROVED);
    }

    #[tokio::test]
    async fn rejection_persists_reason_and_locks_further_review_and_rejection() {
        let db = memory_db().await;
        let id = recorded_draft(&db).await.draft_id;
        assert_eq!(reject(&db, &id, "T01", "  ", 2).await.unwrap_err().to_string(), "退回原因不可為空");
        let rejected = reject(&db, &id, "T01", "請核對引用", 3).await.unwrap();
        assert_eq!(rejected.status, DraftStatus::Rejected);
        assert_eq!(rejected.reviews.len(), 1);
        assert_eq!(rejected.reviews[0].edited_text.as_deref(), Some("請核對引用"));
        assert!(!rejected.reviews[0].approved);
        assert_eq!(get(&db, &id, "T01").await.unwrap(), rejected);
        assert_eq!(list(&db, "K01", "T01").await.unwrap(), [rejected]);
        assert_eq!(review(&db, &id, "T01", None, false, 4).await.unwrap_err().to_string(), ERR_REJECTED);
        assert_eq!(reject(&db, &id, "T01", "再退", 5).await.unwrap_err().to_string(), ERR_REJECTED);
        assert_eq!(get(&db, &id, "T01").await.unwrap().reviews.len(), 1);
    }

    #[tokio::test]
    async fn draft_reads_and_rejection_require_child_grant() {
        let db = memory_db().await;
        let id = recorded_draft(&db).await.draft_id;
        assert_eq!(list(&db, "K01", "T02").await.unwrap_err().to_string(), agent::ERR_ACCESS_DENIED);
        assert_eq!(get(&db, &id, "T02").await.unwrap_err().to_string(), agent::ERR_ACCESS_DENIED);
        assert_eq!(reject(&db, &id, "T02", "原因", 2).await.unwrap_err().to_string(), agent::ERR_ACCESS_DENIED);
        assert!(get(&db, &id, "T01").await.unwrap().reviews.is_empty());
    }

    #[test]
    fn extra_settings_verify_only_matching_numbers_without_converting_seconds() {
        let facts = [fact(Some(8.0), 8)];
        assert!(unverified_numbers_with("作答時間 6000 ms，每局 10 題", &facts, &[(6000.0, ANSWER_KEYWORDS), (10.0, TRIALS_KEYWORDS)]).is_empty());
        assert_eq!(unverified_numbers_with("6 秒、12 題", &facts, &[(6000.0, ANSWER_KEYWORDS), (10.0, TRIALS_KEYWORDS)]), ["6", "12"]);
        assert_eq!(unverified_numbers("作答時間 6000 ms，每局 10 題", &facts), ["6000", "10"]);
    }

    #[tokio::test]
    async fn recorded_draft_approves_settings_from_used_sessions_only() {
        let db = memory_db().await;
        let draft = recorded_draft(&db).await;
        let text = format!("{}\n作答時間 6000 ms，每局 10 題，校正版本 2", draft.text);
        assert_eq!(review(&db, &draft.draft_id, "T01", Some("作答時間 4000 ms".into()), true, 2)
            .await.unwrap_err().to_string(), "有數值對不上場次資料，不能確認：4000");
        let approved = review(&db, &draft.draft_id, "T01", Some(text.clone()), true, 3).await.unwrap();
        assert_eq!(approved.status, DraftStatus::Approved);
        assert_eq!(approved.reviews[0].edited_text.as_deref(), Some(text.as_str()));
        assert_eq!(approved.text, draft.text);
    }

    #[tokio::test]
    async fn replayed_draft_checks_settings_on_generation_and_approval() {
        let db = memory_db().await;
        let draft = demo_draft(&db).await;
        let text = format!("{}\n作答時間 6000 ms，每局 10 題，校正版本 2", draft.text);
        let approved = review(&db, &draft.draft_id, "T01", Some(text), true, 2).await.unwrap();
        assert_eq!(approved.status, DraftStatus::Approved);
    }

    #[tokio::test]
    async fn setting_numbers_load_optional_values_and_enforce_session_access() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        assert_eq!(setting_numbers(&db, "T01", "K01", &ids).await.unwrap().into_iter().map(|(v, _)| v).collect::<Vec<_>>(), [10.0, 6000.0, 2.0, 10.0, 6000.0, 2.0]);
        sqlx::query("UPDATE sessions SET trials = NULL, duration_ms = 30000, calibration_version = NULL WHERE session_id = $1")
            .bind(&ids[0]).execute(&db).await.unwrap();
        assert_eq!(setting_numbers(&db, "T01", "K01", &ids[..1]).await.unwrap().into_iter().map(|(v, _)| v).collect::<Vec<_>>(), [30000.0, 6000.0]);
        assert_eq!(setting_numbers(&db, "T02", "K01", &ids).await.unwrap_err().to_string(), agent::ERR_ACCESS_DENIED);
        assert!(setting_numbers(&db, "T01", "K02", &ids).await.unwrap_err().to_string().contains("不屬於指定使用者"));
        assert_eq!(setting_numbers(&db, "T01", "K01", &["MISSING".into()]).await.unwrap_err().to_string(), "找不到場次：MISSING");
    }

    #[test]
    fn settings_use_labels_within_the_same_clause() {
        let facts = [fact(Some(8.0), 8)];
        let extra = [(6000.0, ANSWER_KEYWORDS), (30000.0, DURATION_KEYWORDS),
            (10.0, TRIALS_KEYWORDS), (5.0, VERSION_KEYWORDS), (2.0, VERSION_KEYWORDS)];
        assert!(unverified_numbers_with("作答時間 6000 ms，每局 10 題，校正版本 5", &facts, &extra).is_empty());
        assert_eq!(unverified_numbers_with("命中 10 題，命中 2", &facts, &extra), ["10", "2"]);
        for keyword in ANSWER_KEYWORDS {
            assert!(unverified_numbers_with(&format!("{keyword} 6000"), &facts, &extra).is_empty());
        }
        for keyword in DURATION_KEYWORDS {
            assert!(unverified_numbers_with(&format!("{keyword} 30000"), &facts, &extra).is_empty());
        }
        for keyword in TRIALS_KEYWORDS {
            assert!(unverified_numbers_with(&format!("{keyword} 10"), &facts, &extra).is_empty());
        }
        for keyword in VERSION_KEYWORDS {
            assert!(unverified_numbers_with(&format!("{keyword} 5"), &facts, &extra).is_empty());
        }
        assert_eq!(unverified_numbers_with("命中 10 題每局", &facts, &extra), ["10"]);
        assert!(unverified_numbers_with("命中 8 題", &facts, &extra).is_empty());
    }

    #[tokio::test]
    async fn replayed_generation_and_unedited_review_agree_on_numbers() {
        let db = memory_db().await;
        let draft = demo_draft(&db).await;
        let extra = setting_numbers(&db, "T01", "K01", &draft.used_sessions).await.unwrap();
        assert_eq!(draft.unverified_numbers, unverified_numbers_with(&draft.text, &draft.facts, &extra));
        let approved = review(&db, &draft.draft_id, "T01", None, true, 2).await.unwrap();
        assert_eq!(approved.status, DraftStatus::Approved);
        assert_eq!(approved.text, draft.text);
        assert_eq!(approved.unverified_numbers, draft.unverified_numbers);
    }

    #[test]
    fn tightened_settings_reject_unrelated_counts_and_punctuation() {
        let facts = [fact(Some(8.0), 8)];
        let extra = [(10.0, TRIALS_KEYWORDS), (2.0, VERSION_KEYWORDS), (6000.0, ANSWER_KEYWORDS)];
        for (text, expected) in [
            ("共命中 10 題", "10"), ("命中題數 10 題", "10"),
            ("命中題數為 10 題", "10"), ("依設定，命中 10 題", "10"),
            ("校正版本 2，命中 2 題", "2"), ("作答時間內命中 6000 次", "6000"),
        ] {
            assert_eq!(unverified_numbers_with(text, &facts, &extra), [expected], "{text}");
        }
        for punctuation in "，。、；：,.;:（）()「」\n".chars() {
            assert_eq!(unverified_numbers_with(&format!("每局{punctuation}命中 10 題"), &facts, &extra), ["10"]);
        }
        for text in ["每局 10 題", "作答時間 6000 ms", "校正版本 2"] {
            assert!(unverified_numbers_with(text, &facts, &extra).is_empty(), "{text}");
        }
    }

    #[test]
    fn signed_facts_and_unsigned_magnitudes_match() {
        let facts = [Fact { name: "右側反應時間變化".into(), ..fact(Some(-470.95), 8) },
            Fact { name: "左側命中變化".into(), ..fact(Some(-1.0), 8) },
            Fact { name: "左側反應時間變化".into(), ..fact(Some(754.5), 8) }];
        for text in ["變化 −470.95 ms", "變化 －1 題", "縮短 470.95 ms", "變化 +754.5 ms",
            "變化 -470.95 ms", "變化 ＋754.5 ms"] {
            assert!(unverified_numbers(text, &facts).is_empty(), "{text}");
        }
        assert_eq!(unverified_numbers("+470.95、＋1、−754.5、－754.5、-754.5", &facts),
            ["+470.95", "＋1", "−754.5", "－754.5", "-754.5"]);
        assert_eq!(unverified_numbers_with("每局 -10 題", &[], &[(10.0, TRIALS_KEYWORDS)]), ["-10"]);
    }

    #[test]
    fn direction_scope_thousands_units_and_chinese_numbers() {
        let facts: Vec<Fact> = [("命中題數", 8.0), ("命中題數", 9.0), ("命中題數變化（較 S1）", 1.0),
            ("右側反應時間", 1000.0), ("右側反應時間", 529.05), ("右側反應時間變化", -470.95),
            ("左側反應時間", 400.0), ("左側反應時間", 1154.5), ("左側反應時間變化", 754.5)]
            .into_iter().map(|(name, value)| Fact { name: name.into(), ..fact(Some(value), 10) }).collect();
        let extra = [(10.0, TRIALS_KEYWORDS), (6000.0, ANSWER_KEYWORDS), (30000.0, DURATION_KEYWORDS), (2.0, VERSION_KEYWORDS)];
        for (text, expected) in [
            ("命中題數增加 9 題", "9"), ("命中增加 8 題", "8"),
            ("左側反應時間延長 1154.5 ms", "1154.5"), ("右側反應時間 999ms", "999"),
            ("命中十二題", "十二"), ("命中題數 9 題及 12 題", "12"),
            ("命中九十九次", "九十九"), ("命中一題", "一"), ("命中題數 1 題", "1"),
        ] {
            assert_eq!(unverified_numbers_with(text, &facts, &extra), [expected], "{text}");
        }
        for text in ["右側反應時間由 1000 ms 縮短為 529.05 ms", "右側反應時間縮短 470.95 ms 且命中題數 9 題",
            "整局時間 30,000 ms", "命中題數增加 1 題", "左側反應時間延長 754.5 ms",
            "命中題數增加了約 1 題", "右側反應時間 529.05ms", "S1 T02", "每局平均 9 題"] {
            assert!(unverified_numbers_with(text, &facts, &extra).is_empty(), "{text}");
        }
        assert!(DRAFT_FORMAT.contains("所有數字一律寫阿拉伯數字"));
    }

    #[test]
    fn third_round_direction_labels_and_non_quantities() {
        let facts: Vec<Fact> = [("命中題數", 9.0, "題"), ("命中題數變化", 1.0, "題"),
            ("右側反應時間", 529.05, "ms"), ("右側反應時間變化", -470.95, "ms"),
            ("左側反應時間變化", 754.5, "ms")].into_iter().map(|(name, v, unit)|
                Fact { name: name.into(), unit: unit.into(), ..fact(Some(v), 10) }).collect();
        let extra = [(10.0, TRIALS_KEYWORDS), (30000.0, DURATION_KEYWORDS)];
        for text in ["命中題數 9 題及右側 529.05 ms", "表現十分穩定", "與上一次相比，命中題數增加 1 題",
            "這一次命中 9 題", "第一局命中題數 9 題", "命中題數比上次多 1 題", "較 S1 多 1 題",
            "命中題數變化 1 題", "右側反應時間進步 470.95 ms",
            "左側反應時間退步 754.5 ms", "10:30 開始", "10：30 開始", "第 2 局", "第2次",
            "下一場", "那一次", "同一局", "每一次", "再一次", "又一次"] {
            assert!(unverified_numbers_with(text, &facts, &extra).is_empty(), "{text}");
        }
        for (text, expected) in [("命中題數增加 10 題", vec!["10"]), ("整局時間 30,0000 ms", vec!["30", "0000"]),
            ("右側反應時間變化 470.95 ms", vec!["470.95"]),
            ("命中十二題", vec!["十二"]), ("命中少 1 題", vec!["1"]), ("右側反應時間退步 470.95 ms", vec!["470.95"])] {
            assert_eq!(unverified_numbers_with(text, &facts, &extra), expected, "{text}");
        }
        let counts = [Fact { name: "命中題數變化".into(), ..fact(Some(1.0), 10) }];
        assert!(unverified_numbers("命中題數進步 1 題", &counts).is_empty());
        assert_eq!(unverified_numbers("命中題數退步 1 題", &counts), ["1"]);
    }

    #[test]
    fn sixth_round_times_direction_modifiers_and_unlabeled_counts() {
        let facts: Vec<Fact> = [("命中題數", 8.0), ("命中題數", 9.0), ("完成題數", 10.0),
            ("命中題數變化", 1.0), ("左側反應時間", 400.0), ("右側反應時間變化", -470.95)]
            .into_iter().map(|(name, value)| Fact { name: name.into(), ..fact(Some(value), 10) }).collect();
        let extra = [(10.0, TRIALS_KEYWORDS)];
        for text in ["命中題數至少 8 題", "命中題數最多 9 題", "命中題數差不多 9 題",
            "左側反應時間最少 400 ms", "命中題數多出 1 題", "少了 470.95 ms", "10:30 開始",
            "0：00 開始", "23:59 開始", "命中題數很少 8 題", "命中題數不少 9 題"] {
            assert!(unverified_numbers_with(text, &facts, &extra).is_empty(), "{text}");
        }
        for (text, expected) in [("S1：12 題，S2：9 題", vec!["12"]), ("S1:12 題", vec!["12"]),
            ("9:99", vec!["99"]), ("增加 10 題", vec!["10"]), ("完成題數增加 10 題", vec!["10"]),
            ("_1:12", vec!["12"]), ("24:30", vec!["24", "30"]), ("024:30", vec!["024", "30"]),
            ("10:3", vec!["3"]), ("10:030", vec!["030"])] {
            assert_eq!(unverified_numbers_with(text, &facts, &extra), expected, "{text}");
        }
    }

    #[tokio::test]
    async fn generation_number_check_uses_settings_loaded_from_store() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let extra = setting_numbers(&db, "T01", "K01", &ids).await.unwrap();
        let facts = [fact(Some(8.0), 8)];
        assert!(unverified_numbers_with("每局 10 題", &facts, &extra).is_empty());
        assert_eq!(unverified_numbers_with("每局 10 題", &facts, &[]), ["10"]);
    }


    fn label_facts() -> Vec<Fact> {
        [("命中題數", 9.0), ("命中題數", 9.0), ("完成題數", 10.0),
            ("右側反應時間變化", -470.95), ("左側反應時間變化", 754.5), ("左側命中變化", -1.0)]
            .into_iter().enumerate().map(|(i, (name, value))| Fact {
                name: name.into(), value: Some(value), unit: "".into(), session_id: format!("S{i}"), questions: 10,
            }).collect()
    }

    #[tokio::test]
    async fn check_numbers_checks_all_ticket_examples_with_store_settings() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        sqlx::query("UPDATE sessions SET duration_ms = 30000").execute(&db).await.unwrap();
        let facts = label_facts();
        for (text, expected) in [
            ("命中題數 10 題", "10"), ("共命中 10 題", "10"), ("每局命中 10 題", "10"),
            ("每局10題命中10題", "10"), ("作答時間內命中 6000 次", "6000"), ("命中 1 題", "1"),
            ("右側反應時間增加 470.95 ms", "470.95"), ("左側命中增加 1 題", "1"),
            ("命中 １０ 題", "10"), ("校正版本 2，命中 2 題", "2"),
        ] {
            assert_eq!(check_numbers(&db, "T01", "K01", &ids, text, &facts).await.unwrap(), [expected], "{text}");
        }
        for text in ["命中題數 9 題", "完成題數 10 題", "每局 10 題", "作答時間 6000 ms",
            "整局時間 30000 ms", "校正版本 2", "右側反應時間變化 −470.95 ms",
            "右側反應時間縮短 470.95 ms", "左側反應時間延長 754.5 ms", "左側命中變化 －1 題",
            "日期 2026-12-12", "作答時間 ６０００．０ ms"] {
            assert!(check_numbers(&db, "T01", "K01", &ids, text, &facts).await.unwrap().is_empty(), "{text}");
        }
        assert_eq!(check_numbers(&db, "T01", "K01", &[], "每局 10 題", &facts).await.unwrap(), ["10"]);
        assert_eq!(check_numbers(&db, "T02", "K01", &ids, "每局 10 題", &facts).await.unwrap_err(), agent::ERR_ACCESS_DENIED);
        let range = [fact(Some(7.0), 10), fact(Some(8.0), 10)];
        assert!(unverified_numbers("命中 7-8 題", &range).is_empty());
        assert_eq!(unverified_numbers("日期 2026-12-12 命中 7-9 題", &range), ["9"]);
        assert_eq!(unverified_numbers("右側反應時間變化 470.95 ms", &facts), ["470.95"]);
    }

    #[tokio::test]
    async fn generation_calls_check_numbers_and_reads_store_settings() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        // 保留真實錄音不動；調整 store，讓錄音中的 0 只能由設定值核對。
        sqlx::query("UPDATE sessions SET hits = 9, first_try = 9, misses = 1, left_hits = 4, right_hits = 5, answer_ms = 0")
            .execute(&db).await.unwrap();
        let (client, _) = replay_server(&["demo_1_response.json", "demo_2_response.json"]);
        let draft = generate(&db, &client, "T01", "K01", Scope::Sessions(ids), DEMO_QUESTION, 2).await.unwrap();
        assert!(unverified_numbers(&draft.text, &draft.facts).contains(&"0".into()));
        assert!(!draft.unverified_numbers.contains(&"0".into()));
        assert!(!draft.unverified_numbers.is_empty());
        assert_eq!(draft.unverified_numbers, check_numbers(&db, "T01", "K01", &draft.used_sessions, &draft.text, &draft.facts).await.unwrap());
    }

    #[test]
    fn infinite_mode_metrics_do_not_verify_untracked_labels() {
        let facts: Vec<Fact> = [("接住光球", 11.0), ("漏接光球", 5.0), ("左側命中", 6.0)].into_iter()
            .map(|(name, value)| Fact { name: name.into(), unit: "顆".into(), ..fact(Some(value), 16) }).collect();
        for text in ["接住光球 11 顆，漏接 5 顆，左側命中 6 顆", "未接住光球 5 顆", "未接住 5 顆", "命中 11 顆", "左側接住 6 顆", "左側接住光球 6 顆", "左側命中光球 6 顆", "漏擊 5 顆", "已結算 16 顆"] {
            assert!(unverified_numbers(text, &facts).is_empty(), "{text}");
        }
        for (text, expected) in [("命中 5 顆", "5"), ("接住 5 顆", "5"), ("漏接 11 顆", "11"), ("未接住 11 顆", "11"), ("左側接住 11 顆", "11"), ("左側命中光球 11 顆", "11"), ("首次選對 5 題", "5"), ("首次選對題數為 11 題", "11"), ("左側反應時間 6 ms", "6"), ("右側反應時間 16 ms", "16"), ("漏接九顆", "九")] {
            assert_eq!(unverified_numbers(text, &facts), [expected], "{text}");
        }
    }

    #[test]
    fn session_counts_match_the_sessions_used_by_the_draft() {
        let facts = [fact(Some(8.0), 10)];
        let counts = SessionCounts { total: 4, valid: 3 };
        let settings = [(6000.0, ANSWER_KEYWORDS)];
        let check = |text: &str| unverified_numbers_in(text, &facts, &settings, Some(&counts));
        for text in ["4 個場次分屬不同遊戲設定", "共 4 場", "共４場", "四場", "共四場", "四個場次", "本次共有 4 場", "總場數 4",
            "任務表現　共 4 場，3 場有效，1 場異常", "共 4 場（有效場次 3 場，異常場次 1 場）", "有效場數 3、異常場數 1",
            "3 場均有效", "3 個有效場次", "1 場為異常場次", "來源場次：共 4 場，3 場有效",
            "第 5 場", "第三場", "命中題數 8 場次 SA", "完成題數 10 場次 SA", "作答時間 6000 場次 SA"] {
            assert!(check(text).is_empty(), "{text}");
        }
        for (text, expected) in [("5 個場次", "5"), ("共 3 場", "3"), ("本次共有 2 場", "2"), ("總場數 3", "3"), ("本次使用 1 個場次", "1"),
            ("4 場有效", "4"), ("4 場均有效", "4"), ("4 場均為正常場次", "4"), ("4 場無效", "4"), ("2 場異常", "2"), ("3 場被判定為異常", "3"), ("異常場次 4 場", "4"),
            ("有效場次共 1 場（已排除異常場次）", "1"), ("排除異常後共 4 場", "4"), ("排除 1 場異常後剩 4 場", "1"),
            ("相同遊戲設定下共有 4 場有效紀錄", "4"), ("相同設定下有 3 場有效紀錄", "3"), ("SA 與 SB 這 2 場設定相同", "2"),
            ("場次 SA 在相同設定下僅 2 場有效紀錄", "2"), ("4 場設定相同", "4"), ("五場", "五"), ("共五個場次", "五"), ("共八場", "八"),
            // 8、10 是成績裡有的數字，也不能拿來冒充場數。
            ("有效場次（共 4 場）", "4"), ("命中題數（題）4　場次 SA", "4"), ("命中題數：4 場次 SA", "4"), ("命中題數：4　場次：SA", "4"), ("有效場次：共 4 場", "4"), ("題數制共 2 場，其中 1 場異常", "2"), ("共 4.0000000000000001 場", "4.0000000000000001"),
            ("共 8 場", "8"), ("10 場有效", "10"), ("增加 4 場", "4"), ("增加四場", "四"), ("共使用 4 個場地", "4"), ("4 個場地", "4"),
            ("命中 4 題", "4"), ("命中題數 4 場次 SA", "4"), ("完成題數 3 場次 SA", "3"), ("命中題數四場次 SA", "四"), ("4.5 場", "4.5"), ("-4 場", "-4")] {
            assert_eq!(check(text).first().map(String::as_str), Some(expected), "{text}");
        }
        assert_eq!(check("排除 1 場異常後剩 4 場"), ["1", "4"]);
    }

    /// 沒有固定寫法的句子，結果必須跟沒有場數核對時完全一樣。
    #[test]
    fn unrecognized_session_wording_keeps_the_previous_result() {
        let facts = [fact(Some(2.0), 3)];
        let counts = SessionCounts { total: 5, valid: 4 };
        for text in ["2 場為題數制", "排除 1 場異常後剩 3 場", "SA 與 SB 這 2 場設定相同", "兩場皆為有效場次", "任一場次", "三個場次", "增加 5 場",
            "有效場次（共 2 場）", "有效場次：共 2 場", "場次 SA 在相同設定下僅 3 場有效紀錄", "其中 1 場異常", "其中 2 場有效", "共 2.0 場"] {
            assert_eq!(unverified_numbers_in(text, &facts, &[], Some(&counts)), unverified_numbers(text, &facts), "{text}");
        }
    }

    #[tokio::test]
    async fn check_numbers_counts_used_sessions_from_store() {
        let db = memory_db().await;
        let ids = seed_demo(&db).await;
        let facts = [fact(Some(8.0), 10)];
        let check = |text: &'static str| check_numbers(&db, "T01", "K01", &ids, text, &facts);
        assert!(check("共 2 場，2 場有效，0 場異常").await.unwrap().is_empty());
        assert_eq!(check("共 3 場").await.unwrap(), ["3"]);
        sqlx::query("UPDATE sessions SET status = 'Aborted', abort_reason = 'Manual' WHERE session_id = $1").bind(&ids[1]).execute(&db).await.unwrap();
        assert!(check("2 個場次，1 場有效，1 場異常").await.unwrap().is_empty());
        assert_eq!(check("2 場有效").await.unwrap(), ["2"]);
    }

    #[test]
    fn labels_keep_longest_names_missing_values_and_session_ids() {
        let mut facts = label_facts();
        facts.push(Fact { name: "命中題數變化（較 S1）".into(), value: Some(-2.0), ..fact(None, 10) });
        facts.push(Fact { name: "首次選對".into(), value: None, ..fact(None, 10) });
        assert!(unverified_numbers("命中題數變化（較 S1） −2 題", &facts).is_empty());
        assert_eq!(unverified_numbers("首次選對 9 題", &facts), ["9"]);
        for separator in "，。；：、\n,;:".chars() {
            assert!(unverified_numbers(&format!("首次選對{separator}9 題"), &facts).is_empty());
        }
        assert_eq!(unverified_numbers("左側命中變化 +1 題", &facts), ["+1"]);
        assert!(unverified_numbers("左側反應時間變化 ＋754.5 ms", &facts).is_empty());
    }

}
