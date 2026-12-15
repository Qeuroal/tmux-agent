package main

import (
	"fmt"
	"os"
	"os/exec"
	"strings"
	"unicode"

	tea "github.com/charmbracelet/bubbletea"
)

type pane struct{ id, target, command, location, project, title string }

const commands = "agy aider amp claude cline codex copilot crush cursor-agent droid gemini goose grok " +
	"kilo kilocode kimi kimi-code kiro-cli kiro-cli-chat llm ollama opencode openhands pi qwen vibe"

func isAgent(command string) bool {
	return strings.Contains(" "+commands+" ", " "+command+" ") || detectors[command] != nil
}

func clean(s string) string {
	return strings.Map(func(r rune) rune {
		if unicode.IsControl(r) {
			return ' '
		}
		return r
	}, s)
}

func parsePanes(data string, all bool) []pane {
	var result []pane
	for _, line := range strings.Split(data, "\n") {
		f := strings.SplitN(line, "\t", 6)
		if len(f) != 6 || f[2] == "" {
			continue
		}
		if !all && !isAgent(f[2]) {
			continue
		}
		result = append(result, pane{f[0], f[1], clean(f[2]), clean(f[3]), clean(f[4]), strings.TrimSpace(clean(f[5]))})
	}
	return result
}

func list(all bool) ([]pane, error) {
	format := "#{pane_id}\t#{session_id}:#{window_id}.#{pane_id}\t#{pane_current_command}\t" +
		"#{session_name}:#{window_index}.#{pane_index}\t#{b:pane_current_path}\t#{pane_title}"
	out, err := exec.Command("tmux", "list-panes", "-a", "-f", "#{==:#{pane_dead},0}", "-F", format).Output()
	if err != nil {
		return nil, fmt.Errorf("list-panes: %w", err)
	}
	return parsePanes(string(out), all), nil
}

func cycle(rows []pane, current string, delta int) string {
	if len(rows) == 0 {
		return ""
	}
	for i, p := range rows {
		if p.id == current {
			return rows[(i+delta+len(rows))%len(rows)].target
		}
	}
	if delta < 0 {
		return rows[len(rows)-1].target
	}
	return rows[0].target
}

func run(client, current string, args []string) error {
	if args[0] == "scroll" && len(args) == 2 {
		markViewed(pane{id: current, command: args[1]})
		return nil
	}
	rows, err := list(false)
	if err != nil {
		return err
	}
	var target string
	switch args[0] {
	case "open":
		if len(args) != 3 {
			return fmt.Errorf("missing theme or preview")
		}
		m := model{rows: rows, color: args[1] != "default", preview: args[2] == "on"}
		final, err := tea.NewProgram(m, tea.WithAltScreen()).Run()
		if err != nil {
			return err
		}
		target = final.(model).target
		rows = final.(model).rows
		if target == "" {
			return nil
		}
	case "prev", "next":
		step := 1
		if args[0] == "prev" {
			step = -1
		}
		target = cycle(rows, current, step)
		if target == "" {
			return fmt.Errorf("no agent panes found")
		}
	default:
		return fmt.Errorf("unknown action")
	}
	if out, err := exec.Command("tmux", "switch-client", "-c", client, "-t", target).CombinedOutput(); err != nil {
		return fmt.Errorf("cannot switch to %s: %s", target, strings.TrimSpace(string(out)))
	}
	if args[0] == "open" {
		for _, p := range rows {
			if p.target == target {
				markViewed(p)
				break
			}
		}
	}
	return nil
}

func main() {
	if len(os.Args) < 4 {
		fmt.Fprintln(os.Stderr, "Load agents.tmux from tmux")
		os.Exit(2)
	}
	client := os.Args[1]
	if err := run(client, os.Args[2], os.Args[3:]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		_ = exec.Command("tmux", "display-message", "-c", client, "tmux_agents: "+err.Error()).Run()
		os.Exit(1)
	}
}
