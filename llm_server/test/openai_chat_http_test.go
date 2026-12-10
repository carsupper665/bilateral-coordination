package test

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestOpenAIChatCompletionsTextAndUsageTranslation(t *testing.T) {
	var upstreamRequest map[string]any
	provider := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if err := json.NewDecoder(r.Body).Decode(&upstreamRequest); err != nil {
			t.Errorf("decode provider request: %v", err)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{
			"choices":[{"message":{"content":"你好，歡迎開始踩踏練習！","reasoning_content":"internal thought"},"finish_reason":"stop"}],
			"usage":{"prompt_tokens":12,"completion_tokens":8},
			"num_turns":1,
			"total_cost_usd":0.01
		}`))
	}))
	defer provider.Close()

	server := openTestServer(t, time.Second)
	defer server.Close()
	createProviderWithID(t, server.Handler(), "claude-code-main", "Claude Main", provider.URL+"/v1", "fixture-default-model", true)

	reqBody := []byte(`{
		"model":"claude-code-main",
		"messages":[
			{"role":"system","content":"你是兒童協調訓練助手。"},
			{"role":"user","content":[{"type":"text","text":"請打聲"},{"type":"text","text":"招呼"}]}
		],
		"temperature":0.3,
		"max_tokens":256
	}`)
	req := httptest.NewRequest(http.MethodPost, "/v1/chat/completions", bytes.NewReader(reqBody))
	req.Header.Set("Authorization", "Bearer "+runtimeToken)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/x-ndjson")
	response := httptest.NewRecorder()
	server.Handler().ServeHTTP(response, req)

	if response.Code != http.StatusOK {
		t.Fatalf("status = %d, body = %s", response.Code, response.Body.String())
	}
	if got := response.Header().Get("Content-Type"); got != "application/json" {
		t.Fatalf("Content-Type = %q, want application/json", got)
	}

	var decoded map[string]any
	if err := json.Unmarshal(response.Body.Bytes(), &decoded); err != nil {
		t.Fatalf("invalid response JSON: %v", err)
	}
	id, _ := decoded["id"].(string)
	if !strings.HasPrefix(id, "chatcmpl-") || len(id) <= len("chatcmpl-") {
		t.Errorf("id = %q, want chatcmpl-*", id)
	}
	if created, ok := decoded["created"].(float64); !ok || created <= 0 {
		t.Errorf("created = %v, want positive unix timestamp", decoded["created"])
	}
	assertJSON(t, response.Body.Bytes(), map[string]any{
		"object": "chat.completion",
		"model":  "claude-code-main",
		"choices": []any{
			map[string]any{
				"index":         float64(0),
				"message":       map[string]any{"role": "assistant", "content": "你好，歡迎開始踩踏練習！"},
				"finish_reason": "stop",
			},
		},
		"usage": map[string]any{
			"prompt_tokens":     float64(12),
			"completion_tokens": float64(8),
			"total_tokens":      float64(20),
		},
	})
	for _, forbidden := range []string{"reasoning", "num_turns", "total_cost_usd"} {
		if _, exists := decoded[forbidden]; exists {
			t.Errorf("unexpected top-level field %q in %s", forbidden, response.Body.String())
		}
	}
	choiceMsg := decoded["choices"].([]any)[0].(map[string]any)["message"].(map[string]any)
	if _, hasToolCalls := choiceMsg["tool_calls"]; hasToolCalls {
		t.Errorf("message must omit tool_calls when none exist: %+v", choiceMsg)
	}
	if upstreamRequest["model"] != "fixture-default-model" {
		t.Errorf("upstream model = %v, want provider default_model fixture-default-model", upstreamRequest["model"])
	}
	wantUpstreamMessages := []any{
		map[string]any{"role": "system", "content": "你是兒童協調訓練助手。"},
		map[string]any{"role": "user", "content": "請打聲招呼"},
	}
	wantJSON, _ := json.Marshal(wantUpstreamMessages)
	gotJSON, _ := json.Marshal(upstreamRequest["messages"])
	if !bytes.Equal(gotJSON, wantJSON) {
		t.Errorf("upstream messages = %s, want %s", gotJSON, wantJSON)
	}
}

func TestOpenAIChatCompletionsUsageNullAndPartial(t *testing.T) {
	var round atomic.Int32
	provider := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if round.Add(1) == 1 {
			_, _ = w.Write([]byte(`{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}`))
			return
		}
		_, _ = w.Write([]byte(`{"choices":[{"message":{"content":"ok"},"finish_reason":"length"}],"usage":{"prompt_tokens":9}}`))
	}))
	defer provider.Close()

	server := openTestServer(t, time.Second)
	defer server.Close()
	createProvider(t, server.Handler(), provider.URL+"/v1", "model", true)

	first := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken,
		[]byte(`{"model":"fixture","messages":[{"role":"user","content":"hi"}]}`))
	if first.Code != http.StatusOK {
		t.Fatalf("first status = %d, body = %s", first.Code, first.Body.String())
	}
	assertJSON(t, first.Body.Bytes(), map[string]any{"usage": nil})

	second := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken,
		[]byte(`{"model":"fixture","messages":[{"role":"user","content":"hi"}]}`))
	if second.Code != http.StatusOK {
		t.Fatalf("second status = %d, body = %s", second.Code, second.Body.String())
	}
	assertJSON(t, second.Body.Bytes(), map[string]any{
		"choices": []any{map[string]any{
			"index": float64(0), "message": map[string]any{"role": "assistant", "content": "ok"}, "finish_reason": "length",
		}},
		"usage": map[string]any{"prompt_tokens": float64(9)},
	})
}

func TestOpenAIChatCompletionsToolCallAndResultRoundTrip(t *testing.T) {
	var requestNumber atomic.Int32
	provider := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var body map[string]any
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			t.Errorf("decode provider request: %v", err)
		}
		w.Header().Set("Content-Type", "application/json")
		switch requestNumber.Add(1) {
		case 1:
			tools := body["tools"].([]any)
			fn := tools[0].(map[string]any)["function"].(map[string]any)
			if tools[0].(map[string]any)["type"] != "function" || fn["name"] != "get_records" ||
				fn["description"] != "查詢最近場次" || fn["parameters"].(map[string]any)["type"] != "object" {
				t.Errorf("upstream tools = %+v", tools)
			}
			_, _ = w.Write([]byte(`{
				"choices":[{
					"message":{
						"content":null,
						"tool_calls":[{"id":"call_1","type":"function","function":{"name":"get_records","arguments":"{\"limit\":5}"}}]
					},
					"finish_reason":"tool_calls"
				}],
				"usage":{"prompt_tokens":15,"completion_tokens":6}
			}`))
		case 2:
			messages := body["messages"].([]any)
			if len(messages) != 3 {
				t.Fatalf("upstream messages count = %d, want 3: %+v", len(messages), messages)
			}
			assistant := messages[1].(map[string]any)
			calls := assistant["tool_calls"].([]any)
			fn := calls[0].(map[string]any)["function"].(map[string]any)
			// White-spaced input JSON string was parsed into a JSON object and re-encoded compactly.
			if assistant["content"] != nil || calls[0].(map[string]any)["id"] != "call_1" ||
				fn["name"] != "get_records" || fn["arguments"] != `{"limit":5}` {
				t.Errorf("upstream assistant tool_calls = %+v", assistant)
			}
			var parsedArgs map[string]any
			if err := json.Unmarshal([]byte(fn["arguments"].(string)), &parsedArgs); err != nil || parsedArgs["limit"] != float64(5) {
				t.Errorf("upstream arguments not valid JSON object: %v", fn["arguments"])
			}
			toolMsg := messages[2].(map[string]any)
			if toolMsg["role"] != "tool" || toolMsg["tool_call_id"] != "call_1" || toolMsg["content"] != `{"sessions":2}` {
				t.Errorf("upstream tool message = %+v", toolMsg)
			}
			_, _ = w.Write([]byte(`{
				"choices":[{"message":{"content":"最近共有 2 場練習紀錄。"},"finish_reason":"stop"}],
				"usage":{"prompt_tokens":25,"completion_tokens":10}
			}`))
		default:
			t.Errorf("unexpected upstream request %d", requestNumber.Load())
		}
	}))
	defer provider.Close()

	// Also verify via an anthropic provider that internal GenerateRequest.Messages[].ToolCalls[].Arguments is an object.
	var anthropicSawObject atomic.Bool
	anthropicUpstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var body map[string]any
		_ = json.NewDecoder(r.Body).Decode(&body)
		msgs := body["messages"].([]any)
		assistantBlocks := msgs[1].(map[string]any)["content"].([]any)
		toolUse := assistantBlocks[0].(map[string]any)
		if inputObj, ok := toolUse["input"].(map[string]any); ok && inputObj["limit"] == float64(5) {
			anthropicSawObject.Store(true)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{
			"id":"msg_1","type":"message","role":"assistant","model":"claude-3",
			"content":[{"type":"text","text":"完成"}],
			"stop_reason":"end_turn",
			"usage":{"input_tokens":10,"output_tokens":2}
		}`))
	}))
	defer anthropicUpstream.Close()

	server := openTestServer(t, time.Second)
	defer server.Close()
	createProvider(t, server.Handler(), provider.URL+"/v1", "model", true)
	createAnthropicProvider(t, server.Handler(), anthropicUpstream.URL+"/v1", "claude-3")
	createToken(t, server.Handler(), "anthropic-main", "main", "sk-ant-test-token")

	first := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken, []byte(`{
		"model":"fixture",
		"messages":[{"role":"user","content":"幫我查最近 5 場"}],
		"tools":[{"type":"function","function":{"name":"get_records","description":"查詢最近場次","parameters":{"type":"object","properties":{"limit":{"type":"integer"}}}}}]
	}`))
	if first.Code != http.StatusOK {
		t.Fatalf("first status = %d, body = %s", first.Code, first.Body.String())
	}
	assertJSON(t, first.Body.Bytes(), map[string]any{
		"object": "chat.completion",
		"model":  "fixture",
		"choices": []any{
			map[string]any{
				"index": float64(0),
				"message": map[string]any{
					"role":    "assistant",
					"content": nil,
					"tool_calls": []any{
						map[string]any{
							"id":   "call_1",
							"type": "function",
							"function": map[string]any{
								"name":      "get_records",
								"arguments": `{"limit":5}`,
							},
						},
					},
				},
				"finish_reason": "tool_calls",
			},
		},
		"usage": map[string]any{
			"prompt_tokens":     float64(15),
			"completion_tokens": float64(6),
			"total_tokens":      float64(21),
		},
	})

	secondPayload := func(model string) []byte {
		return []byte(`{
			"model":"` + model + `",
			"messages":[
				{"role":"user","content":"幫我查最近 5 場"},
				{"role":"assistant","content":null,"tool_calls":[
					{"id":"call_1","type":"function","function":{"name":"get_records","arguments":" { \"limit\" : 5 } "}}
				]},
				{"role":"tool","tool_call_id":"call_1","content":"{\"sessions\":2}"}
			],
			"tools":[{"type":"function","function":{"name":"get_records","description":"查詢最近場次","parameters":{"type":"object"}}}]
		}`)
	}

	second := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken, secondPayload("fixture"))
	if second.Code != http.StatusOK {
		t.Fatalf("second status = %d, body = %s", second.Code, second.Body.String())
	}
	assertJSON(t, second.Body.Bytes(), map[string]any{
		"choices": []any{
			map[string]any{
				"index":         float64(0),
				"message":       map[string]any{"role": "assistant", "content": "最近共有 2 場練習紀錄。"},
				"finish_reason": "stop",
			},
		},
	})

	anthResp := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken, secondPayload("anthropic-main"))
	if anthResp.Code != http.StatusOK || !anthropicSawObject.Load() {
		t.Fatalf("anthropic round-trip status = %d, sawObject = %v, body = %s", anthResp.Code, anthropicSawObject.Load(), anthResp.Body.String())
	}
}

func TestOpenAIChatCompletionsErrorsUseOpenAIEnvelope(t *testing.T) {
	var upstreamCalls atomic.Int32
	provider := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {
		upstreamCalls.Add(1)
	}))
	defer provider.Close()

	server := openTestServer(t, time.Second)
	defer server.Close()
	createProvider(t, server.Handler(), provider.URL+"/v1", "model", true)

	// Wrong or missing runtime token -> 401 OpenAI error format
	for _, tok := range []string{"", "wrong-token", adminToken} {
		resp := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", tok,
			[]byte(`{"model":"fixture","messages":[{"role":"user","content":"hi"}]}`))
		assertOpenAIError(t, resp, http.StatusUnauthorized, "AUTHENTICATION_FAILED")
	}

	// Method not allowed -> 405 OpenAI error format
	getResp := request(t, server.Handler(), http.MethodGet, "/v1/chat/completions", runtimeToken, nil)
	assertOpenAIError(t, getResp, http.StatusMethodNotAllowed, "REQUEST_INVALID")

	// Missing provider -> 404 OpenAI error format
	missing := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken,
		[]byte(`{"model":"does-not-exist","messages":[{"role":"user","content":"hi"}]}`))
	assertOpenAIError(t, missing, http.StatusNotFound, "PROVIDER_NOT_FOUND")

	// Invalid requests -> 400 OpenAI error format
	badBodies := []struct {
		name string
		body string
	}{
		{name: "empty messages", body: `{"model":"fixture","messages":[]}`},
		{name: "omitted messages", body: `{"model":"fixture"}`},
		{name: "stream true", body: `{"model":"fixture","stream":true,"messages":[{"role":"user","content":"hi"}]}`},
		{name: "arguments invalid JSON", body: `{"model":"fixture","messages":[{"role":"user","content":"hi"},{"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"f","arguments":"{not-json"}}]},{"role":"tool","tool_call_id":"c1","content":"ok"}]}`},
		{name: "arguments JSON array not object", body: `{"model":"fixture","messages":[{"role":"user","content":"hi"},{"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"f","arguments":"[1,2]"}}]},{"role":"tool","tool_call_id":"c1","content":"ok"}]}`},
		{name: "non-function tool type", body: `{"model":"fixture","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"code_interpreter","function":{"name":"f","parameters":{"type":"object"}}}]}`},
		{name: "unsupported content part type", body: `{"model":"fixture","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://example.com/a.png"}}]}]}`},
		{name: "numeric content", body: `{"model":"fixture","messages":[{"role":"user","content":123}]}`},
		{name: "invalid JSON body", body: `not-json`},
	}
	for _, tc := range badBodies {
		t.Run(tc.name, func(t *testing.T) {
			resp := request(t, server.Handler(), http.MethodPost, "/v1/chat/completions", runtimeToken, []byte(tc.body))
			assertOpenAIError(t, resp, http.StatusBadRequest, "REQUEST_INVALID")
		})
	}

	if got := upstreamCalls.Load(); got != 0 {
		t.Fatalf("upstream calls for rejected requests = %d, want 0", got)
	}
}

func assertOpenAIError(t *testing.T, response *httptest.ResponseRecorder, wantStatus int, wantCode string) {
	t.Helper()
	if response.Code != wantStatus {
		t.Fatalf("status = %d, want %d; body = %s", response.Code, wantStatus, response.Body.String())
	}
	if got := response.Header().Get("Content-Type"); got != "application/json" {
		t.Fatalf("error Content-Type = %q, want application/json", got)
	}
	var envelope struct {
		Error struct {
			Message string `json:"message"`
			Type    string `json:"type"`
			Code    string `json:"code"`
		} `json:"error"`
	}
	if err := json.Unmarshal(response.Body.Bytes(), &envelope); err != nil {
		t.Fatalf("invalid OpenAI error JSON %q: %v", response.Body.String(), err)
	}
	if envelope.Error.Code != wantCode || envelope.Error.Type != wantCode || strings.TrimSpace(envelope.Error.Message) == "" {
		t.Errorf("OpenAI error = %+v, want type/code %q with non-empty message", envelope.Error, wantCode)
	}
}
