package gateway

import (
	"bytes"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime"
	"net/http"
	"net/http/httptest"
	"stock-ai/llm-provider-server/internal/providers"
	"strings"
	"sync/atomic"
	"time"
)

var chatCompletionSeq atomic.Uint64

type openAIChatRequest struct {
	Model    string              `json:"model"`
	Messages []openAIChatMessage `json:"messages"`
	Tools    []openAITool        `json:"tools"`
	Stream   *bool               `json:"stream"`
}

type openAIChatMessage struct {
	Role       string           `json:"role"`
	Content    json.RawMessage  `json:"content"`
	ToolCalls  []openAIToolCall `json:"tool_calls"`
	ToolCallID *string          `json:"tool_call_id"`
}

type openAIToolCall struct {
	ID       string              `json:"id"`
	Type     string              `json:"type"`
	Function *openAIFunctionCall `json:"function"`
}

type openAIFunctionCall struct {
	Name      string  `json:"name"`
	Arguments *string `json:"arguments"`
}

type openAITool struct {
	Type     string              `json:"type"`
	Function *openAIToolFunction `json:"function"`
}

type openAIToolFunction struct {
	Name        string          `json:"name"`
	Description string          `json:"description"`
	Parameters  json.RawMessage `json:"parameters"`
}

type openAIChatResponse struct {
	ID      string             `json:"id"`
	Object  string             `json:"object"`
	Created int64              `json:"created"`
	Model   string             `json:"model"`
	Choices []openAIChatChoice `json:"choices"`
	Usage   *openAIUsage       `json:"usage"`
}

type openAIChatChoice struct {
	Index        int                   `json:"index"`
	Message      openAIResponseMessage `json:"message"`
	FinishReason string                `json:"finish_reason"`
}

type openAIResponseMessage struct {
	Role      string                   `json:"role"`
	Content   *string                  `json:"content"`
	ToolCalls []openAIResponseToolCall `json:"tool_calls,omitempty"`
}

type openAIResponseToolCall struct {
	ID       string                 `json:"id"`
	Type     string                 `json:"type"`
	Function openAIResponseFunction `json:"function"`
}

type openAIResponseFunction struct {
	Name      string `json:"name"`
	Arguments string `json:"arguments"`
}

type openAIUsage struct {
	PromptTokens     *int `json:"prompt_tokens,omitempty"`
	CompletionTokens *int `json:"completion_tokens,omitempty"`
	TotalTokens      *int `json:"total_tokens,omitempty"`
}

type openAIErrorDetail struct {
	Message string `json:"message"`
	Type    string `json:"type"`
	Code    string `json:"code"`
}

func (s *Server) chatCompletions(w http.ResponseWriter, r *http.Request) {
	if !authorized(r, s.runtimeToken) {
		writeOpenAIError(w, http.StatusUnauthorized, "AUTHENTICATION_FAILED", "Valid runtime credentials are required.")
		return
	}
	if r.Method != http.MethodPost {
		w.Header().Set("Allow", http.MethodPost)
		writeOpenAIError(w, http.StatusMethodNotAllowed, "REQUEST_INVALID", "Method not allowed.")
		return
	}
	var req openAIChatRequest
	if err := decodeOpenAIJSON(w, r, &req); err != nil {
		writeOpenAIError(w, http.StatusBadRequest, "REQUEST_INVALID", err.Error())
		return
	}
	if req.Stream != nil && *req.Stream {
		writeOpenAIError(w, http.StatusBadRequest, "REQUEST_INVALID", "stream: true is not supported.")
		return
	}
	genReq, err := translateOpenAIRequest(req)
	if err != nil {
		writeOpenAIError(w, http.StatusBadRequest, "REQUEST_INVALID", err.Error())
		return
	}

	cloned := r.Clone(r.Context())
	cloned.Header.Del("Accept")
	recorder := httptest.NewRecorder()
	s.dispatchGenerate(recorder, cloned, genReq, true)

	if recorder.Code < 200 || recorder.Code >= 300 {
		var errEnv struct {
			Error struct {
				Code    string `json:"code"`
				Message string `json:"message"`
			} `json:"error"`
		}
		if json.Unmarshal(recorder.Body.Bytes(), &errEnv) != nil || errEnv.Error.Code == "" {
			writeOpenAIError(w, recorder.Code, "INTERNAL_ERROR", "Unable to complete request.")
			return
		}
		writeOpenAIError(w, recorder.Code, errEnv.Error.Code, errEnv.Error.Message)
		return
	}

	var genResp providers.GenerateResponse
	if err := json.Unmarshal(recorder.Body.Bytes(), &genResp); err != nil {
		writeOpenAIError(w, http.StatusInternalServerError, "INTERNAL_ERROR", "Unable to encode response.")
		return
	}
	writeJSON(w, recorder.Code, translateToOpenAIResponse(genReq.Provider, genResp))
}

func decodeOpenAIJSON(w http.ResponseWriter, r *http.Request, destination *openAIChatRequest) error {
	mediaType, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if err != nil || mediaType != "application/json" {
		return errors.New("Content-Type must be application/json")
	}
	var parsed *openAIChatRequest
	decoder := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxRequestBody))
	if err := decoder.Decode(&parsed); err != nil || parsed == nil {
		return errors.New("Request body must be one valid JSON object.")
	}
	if err := decoder.Decode(&struct{}{}); !errors.Is(err, io.EOF) {
		return errors.New("Request body must contain one JSON object.")
	}
	*destination = *parsed
	return nil
}

func translateOpenAIRequest(req openAIChatRequest) (providers.GenerateRequest, error) {
	messages := make([]providers.Message, 0, len(req.Messages))
	for _, msg := range req.Messages {
		content, err := parseOpenAIContent(msg.Content)
		if err != nil {
			return providers.GenerateRequest{}, err
		}
		if msg.Role == "tool" && content == nil {
			return providers.GenerateRequest{}, errors.New("tool messages require content")
		}
		calls := make([]providers.ToolCall, 0, len(msg.ToolCalls))
		for _, call := range msg.ToolCalls {
			if call.Type != "function" || call.Function == nil || call.Function.Arguments == nil {
				return providers.GenerateRequest{}, errors.New("tool_calls require type \"function\" and string function.arguments")
			}
			rawArgs := json.RawMessage(*call.Function.Arguments)
			if !providers.ValidJSONObject(rawArgs) {
				return providers.GenerateRequest{}, errors.New("tool_calls function.arguments must be a valid JSON object string")
			}
			var compact bytes.Buffer
			if json.Compact(&compact, rawArgs) == nil {
				rawArgs = json.RawMessage(compact.Bytes())
			}
			calls = append(calls, providers.ToolCall{
				ID:        call.ID,
				Name:      call.Function.Name,
				Arguments: rawArgs,
			})
		}
		messages = append(messages, providers.Message{
			Role:       msg.Role,
			Content:    content,
			ToolCalls:  calls,
			ToolCallID: msg.ToolCallID,
		})
	}
	tools := make([]providers.ToolSchema, 0, len(req.Tools))
	for _, tool := range req.Tools {
		if tool.Type != "function" || tool.Function == nil {
			return providers.GenerateRequest{}, errors.New("tools require type \"function\"")
		}
		tools = append(tools, providers.ToolSchema{
			Name:        tool.Function.Name,
			Description: tool.Function.Description,
			InputSchema: tool.Function.Parameters,
		})
	}
	return providers.GenerateRequest{
		Provider: strings.TrimSpace(req.Model),
		Model:    nil,
		Messages: messages,
		Tools:    tools,
	}, nil
}

func parseOpenAIContent(raw json.RawMessage) (*string, error) {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return nil, nil
	}
	if trimmed[0] == '"' {
		var text string
		if err := json.Unmarshal(trimmed, &text); err != nil {
			return nil, errors.New("message content must be a valid string")
		}
		return &text, nil
	}
	if trimmed[0] == '[' {
		var parts []struct {
			Type string  `json:"type"`
			Text *string `json:"text"`
		}
		if err := json.Unmarshal(trimmed, &parts); err != nil {
			return nil, errors.New("message content array is invalid")
		}
		var builder strings.Builder
		for _, part := range parts {
			if part.Type != "text" || part.Text == nil {
				return nil, errors.New("message content array supports only text parts")
			}
			builder.WriteString(*part.Text)
		}
		joined := builder.String()
		return &joined, nil
	}
	return nil, errors.New("message content must be a string, text part array, or null")
}

func translateToOpenAIResponse(model string, resp providers.GenerateResponse) openAIChatResponse {
	finishReason := resp.FinishReason
	if finishReason == "tool_call" {
		finishReason = "tool_calls"
	}
	var toolCalls []openAIResponseToolCall
	if len(resp.ToolCalls) > 0 {
		toolCalls = make([]openAIResponseToolCall, 0, len(resp.ToolCalls))
		for _, call := range resp.ToolCalls {
			args := strings.TrimSpace(string(call.Arguments))
			var compact bytes.Buffer
			if json.Compact(&compact, call.Arguments) == nil {
				args = compact.String()
			}
			toolCalls = append(toolCalls, openAIResponseToolCall{
				ID:   call.ID,
				Type: "function",
				Function: openAIResponseFunction{
					Name:      call.Name,
					Arguments: args,
				},
			})
		}
	}
	var usage *openAIUsage
	if resp.Usage != nil {
		usage = &openAIUsage{
			PromptTokens:     resp.Usage.InputTokens,
			CompletionTokens: resp.Usage.OutputTokens,
		}
		if resp.Usage.InputTokens != nil && resp.Usage.OutputTokens != nil {
			total := *resp.Usage.InputTokens + *resp.Usage.OutputTokens
			usage.TotalTokens = &total
		}
	}
	return openAIChatResponse{
		ID:      newChatCompletionID(),
		Object:  "chat.completion",
		Created: time.Now().Unix(),
		Model:   model,
		Choices: []openAIChatChoice{{
			Index: 0,
			Message: openAIResponseMessage{
				Role:      "assistant",
				Content:   resp.Content,
				ToolCalls: toolCalls,
			},
			FinishReason: finishReason,
		}},
		Usage: usage,
	}
}

func newChatCompletionID() string {
	var randomBytes [12]byte
	if _, err := rand.Read(randomBytes[:]); err == nil {
		return "chatcmpl-" + hex.EncodeToString(randomBytes[:])
	}
	return fmt.Sprintf("chatcmpl-%d", chatCompletionSeq.Add(1))
}

func writeOpenAIError(w http.ResponseWriter, status int, code, message string) {
	writeJSON(w, status, map[string]any{
		"error": openAIErrorDetail{
			Message: message,
			Type:    code,
			Code:    code,
		},
	})
}
