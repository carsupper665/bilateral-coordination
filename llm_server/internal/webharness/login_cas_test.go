package webharness

import (
	"os"
	"path/filepath"
	"testing"
)

func TestHarnessLoginWritebackPreservesNewLogin(t *testing.T) {
	for _, name := range []string{"claude", "codex"} {
		t.Run(name, func(t *testing.T) {
			directory := t.TempDir()
			source := filepath.Join(directory, "source.json")
			destination := filepath.Join(directory, "snapshot.json")
			snapshot := []byte(`{"test_login":"a"}`)
			newLogin := []byte(`{"test_login":"b"}`)
			if err := os.WriteFile(source, snapshot, 0o600); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(destination, []byte(`{"test_login":"rotated"}`), 0o600); err != nil {
				t.Fatal(err)
			}
			// The user logs in again while the CLI holds the old snapshot.
			if err := os.WriteFile(source, newLogin, 0o600); err != nil {
				t.Fatal(err)
			}
			before, err := os.Stat(source)
			if err != nil {
				t.Fatal(err)
			}
			mu := &claudeLoginMu
			if name == "codex" {
				mu = &codexLoginMu
			}
			mu.Lock()
			writeHarnessLogin(source, destination, snapshot)
			mu.Unlock()
			data, err := os.ReadFile(source)
			if err != nil {
				t.Fatal(err)
			}
			after, err := os.Stat(source)
			if err != nil {
				t.Fatal(err)
			}
			if string(data) != string(newLogin) || !after.ModTime().Equal(before.ModTime()) {
				t.Fatal("writeback must preserve the user's new login and modification time")
			}
		})
	}
}

func TestClaudeSessionLoginWritebackUsesProvidedSnapshot(t *testing.T) {
	directory := t.TempDir()
	source := filepath.Join(t.TempDir(), "source.json")
	snapshot := []byte(`{"test_login":"a"}`)
	newLogin := []byte(`{"test_login":"b"}`)
	if err := os.WriteFile(source, newLogin, 0o600); err != nil {
		t.Fatal(err)
	}
	finish, err := beginClaudeLogin(source, directory, snapshot)
	if err != nil {
		t.Fatal(err)
	}
	// Run the assertion after the deferred writeback has released the lock.
	defer func() {
		data, err := os.ReadFile(source)
		if err != nil {
			t.Error(err)
		} else if string(data) != string(newLogin) {
			t.Error("session writeback must preserve the user's newer login")
		}
	}()
	// This also releases the mutex if an assertion aborts the test.
	defer finish()
	destination := filepath.Join(directory, ".credentials.json")
	data, err := os.ReadFile(destination)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != string(snapshot) {
		t.Fatal("session must retain its provided login snapshot")
	}
	if err := os.WriteFile(destination, []byte(`{"test_login":"rotated"}`), 0o600); err != nil {
		t.Fatal(err)
	}
}
