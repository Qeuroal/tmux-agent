package main

import (
	"context"
	"os/exec"
	"regexp"
	"strings"
	"time"

	tea "github.com/charmbracelet/bubbletea"
)

type status int

const (
	unknown status = iota
	working
	waiting
	done
	idle
	failed
)

var badges = [...]struct{ icon, label, color string }{
	unknown: {"?", "Unknown", "38;2;147;154;183"},
	working: {"●", "Working", "38;2;138;173;244"},
	waiting: {"◉", "Waiting", "38;2;238;212;159"},
	done:    {"✓", "Done", "38;2;166;218;149"},
	idle:    {"○", "Idle", "38;2;165;173;203"},
	failed:  {"×", "Error", "38;2;237;135;150"},
}

// Register new detectors here. Input is a plain-text snapshot, oldest line first.
var detectors = map[string]func(string) status{
	"codex": screenDetector(
		"(?:worked for|work completed in)",
		"would you like to (?:run|make|apply|allow|proceed)|press enter to confirm",
		"›",
	),
	"claude": screenDetector(
		"(?:cooked|baked|worked|sautéed|churned|brewed|cogitated|crunched|thought|simmered) for",
		"do you want to (?:proceed|allow|make|create|edit|run)|enter to select",
		"❯",
	),
}

func screenDetector(completion, approval, prompt string) func(string) status {
	wait := regexp.MustCompile("(?i)^(?:" + approval + "|allow this action|是否允许|是否继续)")
	finish := regexp.MustCompile("(?i)^(?:" + completion + ") +[0-9]")
	active := regexp.MustCompile("(?i)esc to (interrupt|cancel|stop)|^working[.… ]*\\(")
	failure := regexp.MustCompile("(?i)^(api error:|error:|request failed:|stream disconnected|you.ve hit your usage limit)")
	return func(screen string) status {
		lines := strings.Split(strings.TrimSpace(screen), "\n")
		fallback := unknown
		for i := len(lines) - 1; i >= max(0, len(lines)-18); i-- {
			line := strings.TrimSpace(lines[i])
			if strings.HasPrefix(line, prompt) {
				fallback = idle
				continue
			}
			line = strings.TrimLeft(line, " ─━•●✶✻✽✳✢✦✧✷✸✹✺✼✾✿❋⏺⚠■")
			switch {
			case wait.MatchString(line):
				return waiting
			case active.MatchString(line):
				return working
			case failure.MatchString(line):
				return failed
			case finish.MatchString(line):
				return done
			}
		}
		return fallback
	}
}

type statusResult map[string]status
type refreshStatus struct{}

// Collect off the UI thread. Only a completed scan schedules the next one.
func scanStatus() tea.Msg {
	result := statusResult{}
	rows, err := list(false)
	if err != nil {
		return result
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	for _, p := range rows {
		detect := detectors[p.command]
		if detect == nil {
			continue
		}
		if _, ok := result[p.id]; ok {
			continue
		}
		result[p.id] = unknown
		out, err := exec.CommandContext(ctx, "tmux", "capture-pane", "-p", "-t", p.id).Output()
		if err == nil {
			result[p.id] = detect(string(out))
		}
		if ctx.Err() != nil {
			break
		}
	}
	return result
}

func scheduleStatus() tea.Cmd {
	return tea.Tick(time.Second, func(time.Time) tea.Msg { return refreshStatus{} })
}
