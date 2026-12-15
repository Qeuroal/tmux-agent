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
		if got := detectors[c.cmd](c.screen); got != c.want {
			t.Errorf("%q got %v want %v", c.screen, got, c.want)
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
