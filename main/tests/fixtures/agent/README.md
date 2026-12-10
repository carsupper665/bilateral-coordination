# agent 示範問題的真實錄音

2026-12-11 主控錄（`llm_server`，provider `claude-code-main`）。
資料：`agent.rs` 測試的 `seed_demo()`（K01 兩場、初階、題數制 10 題；`S_DEMO_2` 右側全漏，右側反應時間缺值）。
呼叫：`ask(db, client, "T01", "K01", Scope::Sessions(["S_DEMO_1","S_DEMO_2"]), DEMO_QUESTION)`。
重錄：開 `llm_server`，`LLM_CONTRACT=1 cargo test --lib real_agent_demo_question -- --nocapture`，中間用錄音代理存 body。

| 檔案 | 內容 |
|---|---|
| `demo_1_request.json` | 第 1 輪送出的 OpenAI request body（系統提示＋問題＋四個工具） |
| `demo_1_response.json` | `{status, body}`：模型同時要 `get_metrics`、`check_quality`（兩場） |
| `demo_2_request.json` | 第 2 輪 request body（含兩個工具結果） |
| `demo_2_response.json` | `{status, body}`：模型最終回答文字 |

格式和 `tests/fixtures/llm/` 一樣：`body` 是伺服器原文，不含 header／token。

這次 `ask` 的結果（重播時可對）：`used_sessions` = `["S_DEMO_1","S_DEMO_2"]`；`facts` 14 筆（每場 7 項），`S_DEMO_2` 右側反應時間為 null；`limits` = `["場次 S_DEMO_2 無右側首次選對紀錄，缺少右側反應時間"]`；`error` = null。
