package main

import (
	"context"
	"crypto/sha256"
	"fmt"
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
var detectors = map[string]func([]string) (status, int){
	"codex": screenDetector(
		"(?:[▸▹‣⏵▶▷] *)?(?:worked for|work completed in)",
		"would you like to (?:run|make|apply|allow|proceed)|press enter to confirm",
		"›",
	),
	"claude": screenDetector(
		"(?:cooked|baked|worked|sautéed|churned|brewed|cogitated|crunched|thought|simmered) for",
		"do you want to (?:proceed|allow|make|create|edit|run)|enter to select",
		"❯",
	),
}

func screenDetector(completion, approval, prompt string) func([]string) (status, int) {
	wait := regexp.MustCompile("(?i)^(?:" + approval + "|allow this action|是否允许|是否继续)")
	finish := regexp.MustCompile("(?i)^(?:" + completion + ") +[0-9]")
	active := regexp.MustCompile("(?i)esc to (interrupt|cancel|stop)|^working[.… ]*\\(")
	failure := regexp.MustCompile("(?i)^(api error:|error:|request failed:|stream disconnected|you.ve hit your usage limit)")
	return func(lines []string) (status, int) {
		fallback := unknown
		// The bottom prompt is the input box. The next one up starts this turn.
		for i := len(lines) - 1; i >= 0; i-- {
			line := strings.TrimSpace(lines[i])
			if strings.HasPrefix(line, prompt) {
				if fallback == idle {
					break
				}
				fallback = idle
				continue
			}
			// Without a visible input box, avoid stale status messages in older output.
			if fallback == unknown && len(lines)-i > 18 {
				break
			}
			line = strings.TrimLeft(line, " ─━•●✶✻✽✳✢✦✧✷✸✹✺✼✾✿❋⏺⚠■")
			switch {
			case wait.MatchString(line):
				return waiting, -1
			case active.MatchString(line):
				return working, -1
			case failure.MatchString(line):
				return failed, -1
			case finish.MatchString(line):
				return done, i
			}
		}
		return fallback, -1
	}
}

const readOption = "@tmux-agents-seen"

func detectStatus(command, screen string) (status, string) {
	detect := detectors[command]
	if detect == nil {
		return unknown, ""
	}
	lines := strings.Split(strings.TrimSpace(screen), "\n")
	state, i := detect(lines)
	if state != done {
		return state, ""
	}
	// Keep the same ID when the reply or footer grows below the completion.
	context := strings.Join(lines[max(0, i-3):i+1], "\n")
	return done, fmt.Sprintf("%x", sha256.Sum256([]byte(command+"\n"+context)))
}

func paneStatus(ctx context.Context, p pane, viewed bool) status {
	if detectors[p.command] == nil {
		return unknown
	}
	data, err := exec.CommandContext(ctx, "tmux", "capture-pane", "-p", "-t", p.id).Output()
	if err != nil {
		return unknown
	}
	state, id := detectStatus(p.command, string(data))
	if state != done {
		return state
	}
	if viewed {
		if exec.CommandContext(ctx, "tmux", "set-option", "-p", "-t", p.id, readOption, id).Run() == nil {
			return idle
		}
	} else {
		saved, err := exec.CommandContext(ctx, "tmux", "show-options", "-pqv", "-t", p.id, readOption).Output()
		if err == nil && strings.TrimSpace(string(saved)) == id {
			return idle
		}
	}
	return done
}

func markViewed(p pane) {
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	paneStatus(ctx, p, true)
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
		if _, ok := result[p.id]; ok {
			continue
		}
		result[p.id] = paneStatus(ctx, p, false)
		if ctx.Err() != nil {
			break
		}
	}
	return result
}

func scheduleStatus() tea.Cmd {
	return tea.Tick(time.Second, func(time.Time) tea.Msg { return refreshStatus{} })
}
