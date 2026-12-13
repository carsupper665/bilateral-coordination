package webharness

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"stock-ai/llm-provider-server/internal/providers"
)

// Only transport acknowledgements/errors are synthesized; no model response is used.
func init() {
	if !strings.HasPrefix(filepath.Base(os.Args[0]), "t30-fake-codex-") {
		return
	}
	if len(os.Args) > 1 && os.Args[1] == "--version" {
		fmt.Println(CodexHarnessVersion)
		os.Exit(0)
	}
	auth := filepath.Join(os.Getenv("CODEX_HOME"), "auth.json")
	login, err := os.ReadFile(auth)
	if err != nil {
		os.Exit(2)
	}
	file, err := os.OpenFile(os.Args[0]+".starts", os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o600)
	if err != nil {
		os.Exit(3)
	}
	if _, err := fmt.Fprintln(file, string(login)); err != nil {
		os.Exit(4)
	}
	if file.Close() != nil {
		os.Exit(5)
	}
	turn := 0
	scanner := bufio.NewScanner(os.Stdin)
	for scanner.Scan() {
		var message rpcMessage
		if json.Unmarshal(scanner.Bytes(), &message) != nil {
			os.Exit(6)
		}
		switch message.Method {
		case "initialize":
			_ = json.NewEncoder(os.Stdout).Encode(rpcMessage{ID: message.ID, Result: json.RawMessage(`{}`)})
		case "account/read":
			_ = json.NewEncoder(os.Stdout).Encode(rpcMessage{ID: message.ID, Result: json.RawMessage(`{"account":{"type":"chatgpt"}}`)})
		case "thread/start":
			turn++
			if os.WriteFile(auth, []byte(fmt.Sprintf(`{"test_login":"rotation-%d"}`, turn)), 0o600) != nil {
				os.Exit(7)
			}
			_ = json.NewEncoder(os.Stdout).Encode(rpcMessage{ID: message.ID, Error: &rpcError{Code: -32000, Message: "測試傳輸失敗"}})
		}
	}
	os.Exit(0)
}

func t30Server(t *testing.T) (*CodexAppServer, HarnessSetup, context.Context) {
	t.Helper()
	testExecutable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	binary, err := os.ReadFile(testExecutable)
	if err != nil {
		t.Fatal(err)
	}
	directory := t.TempDir()
	setup := HarnessSetup{Executable: filepath.Join(directory, "t30-fake-codex-live.exe"), AuthFile: filepath.Join(directory, "source.json")}
	if err := os.WriteFile(setup.Executable, binary, 0o700); err != nil {
		t.Fatal(err)
	}
	t30Write(t, setup.AuthFile, `{"test_login":"original"}`)
	t.Setenv("LLM_SERVER_CODEX_EXECUTABLE", setup.Executable)
	t.Setenv("LLM_SERVER_CODEX_AUTH_FILE", setup.AuthFile)
	server := NewCodexAppServer()
	t.Cleanup(server.Close)
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	t.Cleanup(cancel)
	return server, setup, ctx
}

func t30Write(t *testing.T, path, value string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(value), 0o600); err != nil {
		t.Fatal(err)
	}
}

func t30Read(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func t30Complete(t *testing.T, ctx context.Context, server *CodexAppServer) {
	t.Helper()
	_, err := server.Complete(ctx, providers.Model{ID: "test", Config: json.RawMessage(`{"auth_mode":"local_login"}`)}, providers.GenerateRequest{}, providers.Options{IdleTimeout: 5 * time.Second})
	if err == nil {
		t.Fatal("假 CLI 傳輸失敗必須回報錯誤")
	}
}

func TestCodexLiveLoginWritesBackAndReusesProcess(t *testing.T) {
	server, setup, ctx := t30Server(t)
	for turn := 1; turn <= 2; turn++ {
		t30Complete(t, ctx, server)
		want := fmt.Sprintf(`{"test_login":"rotation-%d"}`, turn)
		if got := t30Read(t, setup.AuthFile); got != want {
			t.Fatalf("第 %d 次請求寫回 = %s，預期 %s", turn, got, want)
		}
		for _, process := range server.processes {
			if process.closed() || string(process.login) != want || process.active != 0 {
				t.Fatal("程序應保持存活，並保存已寫回的快照")
			}
		}
	}
	if got := t30Read(t, setup.Executable+".starts"); got != "{\"test_login\":\"original\"}\n" {
		t.Fatalf("連續請求應只啟動一次：%q", got)
	}
}

func TestCodexLiveLoginExternalChangeRestartsProcess(t *testing.T) {
	server, setup, ctx := t30Server(t)
	old, err := server.acquire(ctx, setup)
	if err != nil {
		t.Fatal(err)
	}
	server.release(old)
	t30Write(t, filepath.Join(old.home, "auth.json"), `{"test_login":"stale"}`)
	external := `{"test_login":"external"}`
	t30Write(t, setup.AuthFile, external)
	next, err := server.acquire(ctx, setup)
	if err != nil {
		t.Fatal(err)
	}
	defer server.release(next)
	if next == old || !old.closed() || t30Read(t, setup.AuthFile) != external || t30Read(t, filepath.Join(next.home, "auth.json")) != external {
		t.Fatal("外部新登入必須保留，舊程序必須先結束")
	}
	if got := t30Read(t, setup.Executable+".starts"); got != "{\"test_login\":\"original\"}\n"+external+"\n" {
		t.Fatalf("新程序啟動時沒有讀到外部登入：%q", got)
	}
}

func TestCodexLiveLoginIdleRecycleReadsAfterWriteback(t *testing.T) {
	server, setup, ctx := t30Server(t)
	old, err := server.acquire(ctx, setup)
	if err != nil {
		t.Fatal(err)
	}
	server.release(old)
	rotated := `{"test_login":"idle-rotation"}`
	t30Write(t, filepath.Join(old.home, "auth.json"), rotated)
	server.mu.Lock()
	old.lastUsed = time.Now().Add(-codexAppServerIdle - time.Second)
	server.mu.Unlock()
	next, err := server.acquire(ctx, setup)
	if err != nil {
		t.Fatal(err)
	}
	defer server.release(next)
	if next == old || !old.closed() || t30Read(t, setup.AuthFile) != rotated || t30Read(t, filepath.Join(next.home, "auth.json")) != rotated {
		t.Fatal("閒置回收必須先完成寫回，再啟動新程序")
	}
	if got := t30Read(t, setup.Executable+".starts"); got != "{\"test_login\":\"original\"}\n"+rotated+"\n" {
		t.Fatalf("閒置回收後使用了舊登入：%q", got)
	}
}
