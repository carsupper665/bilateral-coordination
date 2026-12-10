//! 打真實 LLM 中繼伺服器（`/v1/chat/completions`）的 contract test。設 `LLM_CONTRACT=1` 才跑，
//! 位址、model（provider ID）、token 從環境變數 `LLM_BASE_URL`、`LLM_MODEL`、`LLM_API_KEY` 讀。

use main::llm::{LlmClient, Message, ToolDef, TIMEOUT};
use serde_json::json;

fn client() -> Option<LlmClient> {
    if std::env::var("LLM_CONTRACT").as_deref() != Ok("1") {
        eprintln!("略過：沒設 LLM_CONTRACT=1");
        return None;
    }
    let var = |name| std::env::var(name).unwrap_or_default();
    Some(LlmClient::new(&var("LLM_BASE_URL"), &var("LLM_MODEL"), &var("LLM_API_KEY"), TIMEOUT).expect("LLM 設定不完整"))
}

#[tokio::test]
async fn real_text_reply() {
    let Some(client) = client() else { return };
    let reply = client
        .chat(&[Message::System("用繁體中文回答。".into()), Message::User("只回「好」一個字。".into())], &[])
        .await
        .unwrap();
    assert!(reply.content.is_some_and(|c| !c.trim().is_empty()));
    assert!(reply.tool_calls.is_empty());
}

#[tokio::test]
async fn real_tool_call_round_trip() {
    let Some(client) = client() else { return };
    let tools = [ToolDef {
        name: "get_recent_sessions".into(),
        description: "取得某位使用者最近幾場的練習紀錄".into(),
        parameters: json!({
            "type": "object",
            "properties": {"user_id": {"type": "integer"}, "limit": {"type": "integer"}},
            "required": ["user_id", "limit"]
        }),
    }];
    let mut messages = vec![
        Message::System("你是兒童復健報告助理，用繁體中文回答。需要資料時呼叫工具。".into()),
        Message::User("幫我看使用者 3 最近 2 場的成績。".into()),
    ];
    let reply = client.chat(&messages, &tools).await.unwrap();
    assert_eq!(reply.tool_calls.len(), 1, "{reply:?}");
    let call = reply.tool_calls[0].clone();
    assert_eq!(call.name, "get_recent_sessions");
    assert_eq!(call.arguments["user_id"], 3);

    messages.push(Message::Assistant { content: reply.content, tool_calls: vec![call.clone()] });
    messages.push(Message::Tool {
        tool_call_id: call.id,
        content: r#"[{"date":"2026-12-08","score":12},{"date":"2026-12-09","score":15}]"#.into(),
    });
    let reply = client.chat(&messages, &tools).await.unwrap();
    assert!(reply.tool_calls.is_empty(), "{reply:?}");
    assert!(reply.content.is_some_and(|c| !c.trim().is_empty()));
}
