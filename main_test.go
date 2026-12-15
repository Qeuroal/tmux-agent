package main

import (
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
)

func TestListAndCycle(t *testing.T) {
	raw := "%1\t$0:@1.%1\tzsh\tdev:1.0\twork\t\n" +
		"%2\t$1:@2.%2\tcodex\tmy project:2.1\ttwo words\tReview UI\n" +
		"%3\t$2:@4.%3\tclaude\tother:1.0\twork\t\n"
	rows := parsePanes(raw, false)
	if len(rows) != 2 || rows[0].project != "two words" || rows[0].title != "Review UI" ||
		len(parsePanes(raw, true)) != 3 {
		t.Fatal(rows)
	}
	if cycle(rows, "%3", 1) != rows[0].target || cycle(rows, "%2", -1) != rows[1].target {
		t.Fatal("wrap")
	}
	if cycle(nil, "", 1) != "" || cycle(rows, "%1", -1) != rows[1].target {
		t.Fatal("outside")
	}
}

func TestSearch(t *testing.T) {
	m := model{
		rows:  []pane{{command: "codex"}, {command: "claude", target: "$2:@4.%3", project: "论文"}},
		width: 12, height: 8,
	}
	for _, r := range "/论文" {
		next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{r}})
		m = next.(model)
	}
	if len(m.filtered()) != 1 {
		t.Fatal("filter")
	}
	for _, line := range strings.Split(m.View(), "\n") {
		if ansi.StringWidth(line) > m.width {
			t.Fatal(line)
		}
	}
	next, _ := m.Update(tea.KeyMsg{Type: tea.KeyEnter})
	if next.(model).target != "$2:@4.%3" {
		t.Fatal("wrong selection")
	}
}

func TestPreviewLayout(t *testing.T) {
	m := model{
		rows:   []pane{{command: "codex", location: "论文:1.2", project: "实验"}},
		height: 9, preview: true, color: true, lines: []string{"snapshot", strings.Repeat("图", 80)},
	}
	for _, width := range []int{35, 47, 48, 70, 180} {
		m.width = width
		lines := strings.Split(ansi.Strip(m.View()), "\n")
		if len(lines) != m.height {
			t.Fatal("height", len(lines))
		}
		for _, line := range lines {
			if ansi.StringWidth(line) > width {
				t.Fatal("overflow", width, line)
			}
		}
		if width >= 48 {
			_, right, ok := strings.Cut(lines[1], "│")
			left, _, _ := strings.Cut(lines[3], "│")
			if !ok || !strings.Contains(left, "codex") || !strings.Contains(right, "snapshot") {
				t.Fatal(lines)
			}
		} else if strings.Contains(m.View(), "snapshot") {
			t.Fatal("narrow preview")
		}
	}
	m.preview = false
	if strings.Contains(m.View(), "snapshot") {
		t.Fatal("disabled preview")
	}
}
