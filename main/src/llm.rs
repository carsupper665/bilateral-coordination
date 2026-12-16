//! LLM provider：呼叫 OpenAI 相容的 `POST /v1/chat/completions`（預設接本機 `llm_server`）。
//! 只負責「送訊息與工具進去，拿回文字或 tool call」；對話歷史與工具迴圈在 agent 模組。

use serde_json::{json, Value};
use std::{fmt, time::Duration};

/// 正式呼叫的逾時。Claude Code CLI 一次約 6～30 秒。
pub const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    System(String),
    User(String),
    Assistant { content: Option<String>, tool_calls: Vec<ToolCall> },
    Tool { tool_call_id: String, content: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub content: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LlmError {
    NotConfigured,
    Timeout,
    Http { status: u16, message: String },
    Network(String),
    BadResponse(String),
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "LLM 服務尚未設定"),
            Self::Timeout => write!(f, "LLM 服務逾時"),
            Self::Http { status, message } => write!(f, "LLM 服務回應錯誤（{status}）：{message}"),
            Self::Network(e) => write!(f, "連不上 LLM 服務：{e}"),
            Self::BadResponse(e) => write!(f, "LLM 服務回應格式不對：{e}"),
        }
    }
}

impl std::error::Error for LlmError {}

pub struct LlmClient {
    url: String,
    model: String,
    api_key: String,
    http: reqwest::Client,
}

impl LlmClient {
    /// `model` 送進 OpenAI 的 `model` 欄位（接 `llm_server` 時為其 provider ID，對應 `LLM_MODEL`）。
    pub fn new(base_url: &str, model: &str, api_key: &str, timeout: Duration) -> Result<Self, LlmError> {
        let (base_url, model) = (base_url.trim(), model.trim());
        if base_url.is_empty() || model.is_empty() {
            return Err(LlmError::NotConfigured);
        }
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| LlmError::Network(e.to_string()))?;
        Ok(Self {
            url: format!("{}/v1/chat/completions", base_url.trim_end_matches('/')),
            model: model.to_string(),
            api_key: api_key.trim().to_string(),
            http,
        })
    }

    pub async fn chat(&self, messages: &[Message], tools: &[ToolDef]) -> Result<Reply, LlmError> {
        let mut request = self.http.post(&self.url).json(&request_body(&self.model, messages, tools));
        if !self.api_key.is_empty() {
            request = request.bearer_auth(&self.api_key);
        }
        let response = request.send().await.map_err(map_reqwest)?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(map_reqwest)?;
        let mut reply = parse_response(status, &body)?;
        if reply.model.is_empty() {
            reply.model.clone_from(&self.model);
        }
        Ok(reply)
    }
}

fn map_reqwest(e: reqwest::Error) -> LlmError {
    if e.is_timeout() {
        LlmError::Timeout
    } else {
        LlmError::Network(e.to_string())
    }
}

/// 組出 OpenAI `/v1/chat/completions` 的請求本文。
pub fn request_body(model: &str, messages: &[Message], tools: &[ToolDef]) -> Value {
    let messages: Vec<Value> = messages
        .iter()
        .map(|m| match m {
            Message::System(c) => json!({"role": "system", "content": c}),
            Message::User(c) => json!({"role": "user", "content": c}),
            Message::Assistant { content, tool_calls } => {
                let mut v = json!({"role": "assistant", "content": content});
                if !tool_calls.is_empty() {
                    let calls: Vec<Value> = tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.arguments.to_string()}
                            })
                        })
                        .collect();
                    v["tool_calls"] = Value::Array(calls);
                }
                v
            }
            Message::Tool { tool_call_id, content } => {
                json!({"role": "tool", "tool_call_id": tool_call_id, "content": content})
            }
        })
        .collect();
    let mut body = json!({"model": model, "messages": messages});
    if !tools.is_empty() {
        let tools: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {"name": t.name, "description": t.description, "parameters": t.parameters}
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }
    body
}

/// 解析 HTTP 狀態碼＋OpenAI `/v1/chat/completions` 回應本文。
pub fn parse_response(status: u16, body: &str) -> Result<Reply, LlmError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| LlmError::BadResponse(format!("本文不是 JSON（HTTP {status}）")))?;
    if !(200..300).contains(&status) {
        let error = &value["error"];
        let code = error["code"].as_str().filter(|s| !s.is_empty());
        let msg = error["message"].as_str().filter(|s| !s.is_empty());
        let message = match (code, msg) {
            (Some(code), Some(msg)) => format!("{code} {msg}"),
            (Some(code), None) => code.to_string(),
            (None, Some(msg)) => msg.to_string(),
            (None, None) => "沒有錯誤說明".to_string(),
        };
        return Err(LlmError::Http { status, message });
    }
    let model = match &value["model"] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        _ => return Err(LlmError::BadResponse("model 不是字串".into())),
    };
    let choice = value["choices"]
        .as_array()
        .and_then(|c| c.first())
        .ok_or_else(|| LlmError::BadResponse("缺 choices".into()))?;
    let message = choice
        .get("message")
        .filter(|m| m.is_object())
        .ok_or_else(|| LlmError::BadResponse("缺 message".into()))?;
    let content = match &message["content"] {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        _ => return Err(LlmError::BadResponse("content 不是字串".into())),
    };
    let tool_calls = match &message["tool_calls"] {
        Value::Null => Vec::new(),
        Value::Array(calls) => calls
            .iter()
            .map(|c| {
                let is_fn = match &c["type"] {
                    Value::Null => true,
                    Value::String(s) => s == "function",
                    _ => false,
                };
                let id = c["id"].as_str().filter(|s| !s.is_empty());
                let func = &c["function"];
                let name = func["name"].as_str().filter(|s| !s.is_empty());
                let args = func["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .filter(Value::is_object);
                match (is_fn, id, name, args) {
                    (true, Some(id), Some(name), Some(arguments)) => Ok(ToolCall {
                        id: id.to_string(),
                        name: name.to_string(),
                        arguments,
                    }),
                    _ => Err(LlmError::BadResponse(
                        "tool call 缺 id、name，或 arguments 不是合法 JSON 物件字串".into(),
                    )),
                }
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(LlmError::BadResponse("tool_calls 不是陣列".into())),
    };
    Ok(Reply { content, tool_calls, model })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (u16, String) {
        let path = format!("{}/tests/fixtures/llm/{name}", env!("CARGO_MANIFEST_DIR"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        (v["status"].as_u64().unwrap() as u16, v["body"].to_string())
    }

    fn parse_fixture(name: &str) -> Result<Reply, LlmError> {
        let (status, body) = fixture(name);
        parse_response(status, &body)
    }

    #[test]
    fn text_reply() {
        let reply = parse_fixture("text.json").unwrap();
        assert!(reply.content.unwrap().contains("踩踏"));
        assert!(reply.tool_calls.is_empty());
        assert_eq!(reply.model, "claude-code-main");
    }

    #[test]
    fn tool_call_reply() {
        let reply = parse_fixture("tool_call.json").unwrap();
        assert_eq!(reply.content, None);
        assert_eq!(
            reply.tool_calls,
            vec![ToolCall {
                id: "toolu_01".into(),
                name: "get_recent_sessions".into(),
                arguments: json!({"user_id": 3, "limit": 5}),
            }]
        );
    }

    #[test]
    fn reply_after_tool_result() {
        let reply = parse_fixture("tool_result_reply.json").unwrap();
        assert!(reply.content.unwrap().contains("15"));
        assert!(reply.tool_calls.is_empty());
    }

    #[test]
    fn error_replies() {
        assert_eq!(
            parse_fixture("error_401.json"),
            Err(LlmError::Http {
                status: 401,
                message: "AUTHENTICATION_FAILED Valid runtime credentials are required.".into()
            })
        );
        assert_eq!(
            parse_fixture("error_400.json"),
            Err(LlmError::Http {
                status: 400,
                message: "REQUEST_INVALID messages must contain at least one message".into()
            })
        );
        // 錯誤本文不是 JSON（例如代理伺服器的 HTML）也要回得出錯。
        assert!(matches!(parse_response(502, "<html>"), Err(LlmError::BadResponse(_))));
        assert_eq!(
            parse_response(500, "{}"),
            Err(LlmError::Http { status: 500, message: "沒有錯誤說明".into() })
        );
        assert_eq!(
            parse_response(400, r#"{"error":{"message":"bad input","type":"invalid_request_error","code":null}}"#),
            Err(LlmError::Http { status: 400, message: "bad input".into() })
        );
        assert_eq!(
            parse_response(403, r#"{"error":{"code":"FORBIDDEN"}}"#),
            Err(LlmError::Http { status: 403, message: "FORBIDDEN".into() })
        );
    }

    #[test]
    fn bad_success_bodies() {
        for body in [
            "not json",
            r#"{"content":"hi"}"#,
            r#"{"choices":[]}"#,
            r#"{"choices":[{}]}"#,
            r#"{"choices":[{"message":{"content":1}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":"bad"}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"f","arguments":{}}}]}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"f","arguments":"{bad"}}]}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"f","arguments":"[]"}}]}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"","type":"function","function":{"name":"f","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"arguments":"{}"}}]}}]}"#,
        ] {
            assert!(matches!(parse_response(200, body), Err(LlmError::BadResponse(_))), "{body}");
        }
    }

    #[test]
    fn blank_config_is_not_configured() {
        let t = Duration::from_secs(1);
        assert!(matches!(LlmClient::new("", "p", "k", t), Err(LlmError::NotConfigured)));
        assert!(matches!(LlmClient::new("http://x", "  ", "k", t), Err(LlmError::NotConfigured)));
        assert!(LlmClient::new("http://x/", "p", "", t).is_ok());
    }

    #[test]
    fn request_json_matches_openai_format() {
        let messages = [
            Message::System("s".into()),
            Message::User("u".into()),
            Message::Assistant {
                content: None,
                tool_calls: vec![ToolCall { id: "c1".into(), name: "f".into(), arguments: json!({"a": 1}) }],
            },
            Message::Tool { tool_call_id: "c1".into(), content: "r".into() },
            Message::Assistant { content: Some("done".into()), tool_calls: vec![] },
        ];
        let tools = [ToolDef { name: "f".into(), description: "d".into(), parameters: json!({"type": "object"}) }];
        assert_eq!(
            request_body("claude-code-main", &messages, &tools).to_string(),
            concat!(
                r#"{"messages":[{"content":"s","role":"system"},{"content":"u","role":"user"},"#,
                r#"{"content":null,"role":"assistant","tool_calls":[{"function":{"arguments":"{\"a\":1}","name":"f"},"id":"c1","type":"function"}]},"#,
                r#"{"content":"r","role":"tool","tool_call_id":"c1"},{"content":"done","role":"assistant"}],"#,
                r#""model":"claude-code-main","tools":[{"function":{"description":"d","name":"f","parameters":{"type":"object"}},"type":"function"}]}"#
            )
        );
        assert_eq!(
            request_body("claude-code-main", &messages[..2], &[]).to_string(),
            r#"{"messages":[{"content":"s","role":"system"},{"content":"u","role":"user"}],"model":"claude-code-main"}"#
        );
    }

    #[tokio::test]
    async fn silent_server_times_out() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // 只 accept、不回應；連線留著直到測試結束。
        std::thread::spawn(move || {
            let _held: Vec<_> = listener.incoming().take(1).collect();
            std::thread::sleep(Duration::from_secs(5));
        });
        let client = LlmClient::new(&format!("http://127.0.0.1:{port}"), "p", "k", Duration::from_millis(200)).unwrap();
        assert_eq!(client.chat(&[Message::User("hi".into())], &[]).await, Err(LlmError::Timeout));
    }

    #[tokio::test]
    async fn closed_port_is_network_error() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let client = LlmClient::new(&format!("http://127.0.0.1:{port}"), "p", "k", Duration::from_secs(10)).unwrap();
        let err = client.chat(&[Message::User("hi".into())], &[]).await.unwrap_err();
        assert!(matches!(err, LlmError::Network(_)), "{err:?}");
    }
}
