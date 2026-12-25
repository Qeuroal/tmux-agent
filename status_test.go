package main

import (
	"github.com/charmbracelet/x/ansi"
	"strings"
	"testing"
)

func TestScreenDetector(t *testing.T) {
	cases := []struct {
		cmd, screen string
		want        status
	}{
		{"codex", "• Working (5s • esc to interrupt)\n› ", working},
		{"codex", "Working (esc to interrupt)\nWould you like to run the following command?\n› 1. Yes", waiting},
		{"codex", "─ Worked for 8s ─────\n› Ask anything", done},
		{"codex", "› Ask anything", idle},
		{"codex", "■ Error: request timed out\n›", failed},
		{"claude", "✻ Thinking… (esc to interrupt)", working},
		{"claude", "Do you want to proceed?\n❯ 1. Yes", waiting},
		{"claude", "✻ Cooked for 36s\n❯", done},
		{"claude", "❯ ", idle},
		{"claude", "API Error: 429", failed},
		{"claude", "❯ Do you want to proceed?", idle},
		{"codex", "Error: old\n" + strings.Repeat("line\n", 20) + "no signal", unknown},
		{"codex", "", unknown},
	}
	for _, c := range cases {
		if got, _ := detectStatus(c.cmd, c.screen); got != c.want {
			t.Errorf("%q got %v want %v", c.screen, got, c.want)
		}
	}
}

func TestCodexCompletionMarker(t *testing.T) {
	for _, marker := range "▸▹‣⏵▶▷" {
		screen := string(marker) + " Worked for 1m 28s • 9:45 AM\n› Ask Codex anything"
		if got, _ := detectStatus("codex", screen); got != done {
			t.Errorf("%q got %v, want Done", marker, got)
		}
		if completionID("codex", screen) == "" {
			t.Errorf("%q missing completion ID", marker)
		}
	}
}

func TestStatusRefresh(t *testing.T) {
	m := model{width: 100, height: 10, preview: true, searching: true, query: "claude",
		rows: []pane{{id: "%1", command: "claude", location: "论文:1.2"}}}
	for _, s := range []status{working, waiting, done, idle, failed, unknown} {
		next, cmd := m.Update(statusResult{"%1": s})
		m = next.(model)
		if cmd == nil || m.query != "claude" || !strings.Contains(m.View(), badges[s].label) {
			t.Fatal(m.View())
		}
		for _, line := range strings.Split(m.View(), "\n") {
			if ansi.StringWidth(line) > m.width {
				t.Fatal(line)
			}
		}
	}
}

func completionID(command, screen string) string {
	_, id := detectStatus(command, screen)
	return id
}

func TestCompletionID(t *testing.T) {
	for cmd, marker := range map[string]string{"codex": "─ Worked for 8s", "claude": "✻ Cooked for 36s"} {
		first := "Result A\n" + marker
		id := completionID(cmd, first)
		if len(id) != 64 || completionID(cmd, first+"\n› Ask anything\n12:00") != id {
			t.Fatal("unstable ID", cmd)
		}
		if completionID(cmd, first+"\nResult B\n"+marker) == id {
			t.Fatal("new result missed", cmd)
		}
		if completionID(cmd, "working...") == id || completionID(cmd, "no completion") != "" {
			t.Fatal(cmd)
		}
	}
}

func TestLatestTurn(t *testing.T) {
	for _, c := range []struct{ command, prompt, marker string }{
		{"codex", "›", "▸ Worked for 1m 28s"},
		{"claude", "❯", "✻ Cooked for 15s"},
	} {
		first := c.prompt + " First\n" + c.marker + "\n" + strings.Repeat("response\n", 19) + c.prompt
		for _, tc := range []struct {
			screen string
			want   status
		}{
			{first, done},
			{c.marker + "\n" + c.prompt + " Next\nresponse\n" + c.prompt, idle},
			{first + " Next\nresponse\n" + c.prompt, idle},
			{first + " Next\nWorking (esc to interrupt)\n" + c.prompt, working},
			{first + " Next\nError: timeout\n" + c.prompt, failed},
			{first + " Next\nAllow this action\n" + c.prompt, waiting},
			{first + " Next\n" + c.marker + "\n" + strings.Repeat("response\n", 40) + c.prompt, done},
		} {
			got, id := detectStatus(c.command, tc.screen)
			if (id != "") != (tc.want == done) {
				t.Errorf("%s wrong completion ID for %v", c.command, tc.want)
			}
			if got != tc.want {
				t.Errorf("%s got %v want %v", c.command, got, tc.want)
			}
		}
		if completionID(c.command, first) == "" {
			t.Errorf("%s missing long turn ID", c.command)
		}
	}
}
