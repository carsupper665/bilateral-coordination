package webharness

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
)

// The copied test binary acts as a CLI without fabricating model responses.
func TestMain(m *testing.M) {
	name := filepath.Base(os.Args[0])
	if strings.HasPrefix(name, "t28-fake-claude-") {
		if len(os.Args) > 1 && os.Args[1] == "--version" {
			fmt.Println(ClaudeCodeHarnessVersion)
			os.Exit(0)
		}
		var data []byte
		if strings.Contains(name, "-changed.") {
			data = []byte(`{"test_login":"after"}`)
		} else if strings.Contains(name, "-invalid.") {
			data = []byte("{invalid")
		}
		if data != nil {
			if err := os.WriteFile(filepath.Join(os.Getenv("CLAUDE_CONFIG_DIR"), ".credentials.json"), data, 0o600); err != nil {
				os.Exit(2)
			}
		}
		os.Exit(1)
	}
	os.Exit(m.Run())
}

func TestClaudeLoginWriteback(t *testing.T) {
	testExecutable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	binary, err := os.ReadFile(testExecutable)
	if err != nil {
		t.Fatal(err)
	}
	for _, sessionMode := range []bool{false, true} {
		for _, change := range []string{"changed", "unchanged", "invalid"} {
			name := change
			if sessionMode {
				name += "/session"
			}
			t.Run(name, func(t *testing.T) {
				directory := t.TempDir()
				source := filepath.Join(directory, "login.json")
				original := []byte(`{"test_login":"before"}`)
				updated := `{"test_login":"after"}`
				if err := os.WriteFile(source, original, 0o644); err != nil {
					t.Fatal(err)
				}
				oldTime := time.Unix(1234567890, 0)
				if err := os.Chtimes(source, oldTime, oldTime); err != nil {
					t.Fatal(err)
				}
				before, err := os.Stat(source)
				if err != nil {
					t.Fatal(err)
				}
				executable := filepath.Join(directory, "t28-fake-claude-"+change+".exe")
				if err := os.WriteFile(executable, binary, 0o700); err != nil {
					t.Fatal(err)
				}
				content := "test"
				request := WebHarnessRequest{Model: "test", Messages: []WebHarnessMessage{{Role: "user", Content: &content}}}
				ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
				defer cancel()
				if sessionMode {
					t.Setenv("LLM_SERVER_CLAUDE_AUTH_FILE", source)
					sessions := NewClaudeSessions(executable, time.Hour)
					defer sessions.Stop()
					_, err = GenerateClaudeSession(ctx, sessions, "test", "", original, "", request, nil)
				} else {
					_, err = (ClaudeCodeWebHarness{Executable: executable, AuthFile: source}).Generate(ctx, "", request)
				}
				if err == nil {
					t.Fatal("CLI failure must be reported")
				}
				data, err := os.ReadFile(source)
				if err != nil {
					t.Fatal(err)
				}
				after, err := os.Stat(source)
				if err != nil {
					t.Fatal(err)
				}
				if change == "changed" {
					if string(data) != updated || (runtime.GOOS != "windows" && after.Mode().Perm() != 0o600) {
						t.Fatal("rotated login must be written back with mode 0600")
					}
				} else if string(data) != string(original) || !after.ModTime().Equal(before.ModTime()) {
					t.Fatal("unchanged or invalid login must leave source and modification time intact")
				}
			})
		}
	}
}
