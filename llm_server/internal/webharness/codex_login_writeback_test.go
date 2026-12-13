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

// Run the copied test binary as a CLI before the existing TestMain.
func init() {
	name := filepath.Base(os.Args[0])
	if !strings.HasPrefix(name, "t28-fake-codex-") {
		return
	}
	if len(os.Args) > 1 && os.Args[1] == "--version" {
		fmt.Println(CodexHarnessVersion)
		os.Exit(0)
	}
	var data []byte
	if strings.Contains(name, "-changed.") {
		data = []byte(`{"test_login":"after"}`)
	} else if strings.Contains(name, "-invalid.") {
		data = []byte("{invalid")
	}
	if data != nil {
		if err := os.WriteFile(filepath.Join(os.Getenv("CODEX_HOME"), "auth.json"), data, 0o600); err != nil {
			os.Exit(2)
		}
	}
	os.Exit(1)
}

func TestCodexLoginWriteback(t *testing.T) {
	testExecutable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	binary, err := os.ReadFile(testExecutable)
	if err != nil {
		t.Fatal(err)
	}
	for _, change := range []string{"changed", "unchanged", "invalid"} {
		t.Run(change, func(t *testing.T) {
			directory := t.TempDir()
			source := filepath.Join(directory, "login.json")
			original := `{"test_login":"before"}`
			if err := os.WriteFile(source, []byte(original), 0o644); err != nil {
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
			executable := filepath.Join(directory, "t28-fake-codex-"+change+".exe")
			if err := os.WriteFile(executable, binary, 0o700); err != nil {
				t.Fatal(err)
			}
			server := NewCodexAppServer()
			defer server.Close()
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			_, err = server.acquire(ctx, HarnessSetup{Executable: executable, AuthFile: source})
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
				if string(data) != `{"test_login":"after"}` || (runtime.GOOS != "windows" && after.Mode().Perm() != 0o600) {
					t.Fatal("rotated login must be written back with mode 0600")
				}
			} else if string(data) != original || !after.ModTime().Equal(before.ModTime()) {
				t.Fatal("unchanged or invalid login must leave source and modification time intact")
			}
		})
	}
}
