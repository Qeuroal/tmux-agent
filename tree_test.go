package main

import (
	"fmt"
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
)

func TestJumpLabels(t *testing.T) {
	const keys = "1234567890abcdefghijklmnopqrstuvwxyz"
	m := model{width: 52, height: 45, color: true}
	for i := 1; i <= len(keys)+1; i++ {
		m.rows = append(m.rows, pane{
			command: "codex", location: fmt.Sprintf("test:1.%d", i),
			project: fmt.Sprintf("app-%02d", i), target: fmt.Sprintf("%%%d", i),
		})
	}
	next, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'g'}})
	jump := next.(model)
	if cmd != nil || !jump.jumping || jump.target != "" {
		t.Fatal("g should only show labels")
	}
	view := ansi.Strip(jump.View())
	for i, key := range keys {
		label := fmt.Sprintf("[%c] codex  app-%02d", key, i+1)
		if !strings.Contains(view, label) {
			t.Fatalf("missing %s in %s", label, view)
		}
		next, cmd := jump.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{key}})
		if cmd == nil || next.(model).target != m.rows[i].target {
			t.Fatalf("g%c selected %q", key, next.(model).target)
		}
	}
	jump.cursor = len(keys) - 1
	next, _ = jump.Update(tea.KeyMsg{Type: tea.KeyDown})
	if !strings.Contains(ansi.Strip(next.View()), "[1] codex  app-37") {
		t.Fatal(next.View())
	}
	next, cmd = next.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{'1'}})
	if cmd == nil || next.(model).target != m.rows[36].target {
		t.Fatal("second block must use the displayed labels")
	}
}

func TestJumpModes(t *testing.T) {
	m := model{width: 50, height: 14, folds: map[string]bool{"hidden": true, "dev:1": true}, rows: []pane{
		{command: "codex", location: "hidden:1.1", target: "%1"},
		{command: "codex", location: "dev:1.1", target: "%2"},
		{command: "claude", location: "dev:2.4", target: "%3"},
	}}
	key := func(s string) tea.KeyMsg { return tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(s)} }
	original := m.View()
	next, _ := m.Update(key("g"))
	if !strings.Contains(next.View(), "[1] claude") || strings.Contains(next.View(), "[2]") {
		t.Fatal(next.View())
	}
	next, cmd := next.Update(key("q"))
	if cmd != nil || !next.(model).jumping || next.(model).target != "" {
		t.Fatal("unused label must not run its ordinary command")
	}
	next, cmd = next.Update(tea.KeyMsg{Type: tea.KeyEsc})
	if cmd != nil || next.View() != original {
		t.Fatal("Esc did not restore the list")
	}
	next, cmd = m.Update(key("g1"))
	if cmd == nil || next.(model).target != "%3" {
		t.Fatal("fast jump targeted a folded group")
	}
	next, _ = m.Update(key("/"))
	next, _ = next.Update(key("g1"))
	if next.(model).query != "g1" || next.(model).jumping {
		t.Fatal("jump key intercepted search")
	}
	next, _ = m.Update(key("?"))
	next, _ = next.Update(key("g"))
	if next.(model).jumping || !next.(model).help {
		t.Fatal("jump key intercepted help")
	}
}

func TestTreeNavigation(t *testing.T) {
	m := model{width: 45, height: 15, rows: []pane{
		{command: "codex", location: "dev:1.1"},
		{command: "claude", location: "dev:1.2", target: "$1:@1.%2"},
		{command: "codex", location: "dev:2.1"},
		{command: "claude", location: "paper:1.1"},
	}}
	press := func(key tea.KeyMsg) { next, _ := m.Update(key); m = next.(model) }
	typeKeys := func(keys string) {
		for _, r := range keys {
			press(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{r}})
		}
	}
	view := m.View()
	if !strings.Contains(view, "  ├╴▾ Window 1") || !strings.Contains(view, "▌ │ ├╴1 codex") || !strings.Contains(view, "  │ └╴2 claude") {
		t.Fatal(view)
	}
	if strings.Count(view, "▾ dev") != 1 || strings.Count(view, "Window 1") != 2 || strings.Contains(view, "dev:1.2") {
		t.Fatal(view)
	}
	typeKeys("jh")
	if len(m.filtered()) != 3 || m.cursor != 0 || !strings.Contains(m.View(), "▸ Window 1") {
		t.Fatal(m.View())
	}
	typeKeys("h")
	if len(m.filtered()) != 2 || !strings.Contains(m.View(), "▸ dev") {
		t.Fatal(m.View())
	}
	typeKeys("/claude")
	if len(m.filtered()) != 2 || m.filtered()[0].location != "dev:1.2" {
		t.Fatal(m.View())
	}
	press(tea.KeyMsg{Type: tea.KeyEsc})
	if !strings.Contains(m.View(), "▸ dev") {
		t.Fatal(m.View())
	}
	press(tea.KeyMsg{Type: tea.KeyEnter})
	if m.target != "" || len(m.filtered()) != 3 {
		t.Fatal(m.View())
	}
	typeKeys("lj")
	press(tea.KeyMsg{Type: tea.KeyEnter})
	if m.target != "$1:@1.%2" {
		t.Fatal(m.View())
	}
}

func TestFoldAll(t *testing.T) {
	m := model{rows: []pane{{location: "a:1.1"}, {location: "a:1.2"}, {location: "b:2.1"}}, cursor: 2}
	press := func(r rune) {
		next, _ := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune{r}})
		m = next.(model)
	}
	press('Z')
	if len(m.filtered()) != 2 || m.cursor != 1 {
		t.Fatal(m)
	}
	press('l')
	if m.group != "b" || !m.folds["b:2"] {
		t.Fatal(m)
	}
	press('l')
	if m.group != "b:2" || m.folds["b:2"] {
		t.Fatal(m)
	}
	press('z')
	if len(m.filtered()) != 3 || m.cursor != 2 || m.group != "b" {
		t.Fatal(m)
	}
	for _, r := range "/zZlh" {
		press(r)
	}
	if m.query != "zZlh" {
		t.Fatal(m)
	}
}

func TestAgentTitleWithoutPreview(t *testing.T) {
	p := pane{id: "%1", command: "codex", location: "dev:1.2", project: "pithyvimart", title: "整理快捷键 | pithyvimart"}
	m := model{statuses: statusResult{"%1": waiting}}
	line := m.paneLine(p, "", 80, false)
	if !strings.Contains(line, "pithyvimart  󰍡  整理快捷键") || strings.Count(line, p.project) != 1 || !strings.HasSuffix(line, "◉ Waiting") {
		t.Fatal(line)
	}
	m.preview = true
	if strings.Contains(m.paneLine(p, "", 80, false), "整理") {
		t.Fatal("duplicate preview title")
	}
	m.preview = false
	p.title = strings.Repeat("测试", 90)
	line = m.paneLine(p, "", 60, false)
	if !strings.Contains(line, "…") || !strings.HasSuffix(line, "◉ Waiting") {
		t.Fatal(line)
	}
	p.title = "codex"
	if strings.Contains(m.paneLine(p, "", 80, false), "󰍡") {
		t.Fatal("duplicate command")
	}
}

func TestTreeHighlight(t *testing.T) {
	m := model{color: true, rows: []pane{{id: "%1", location: "dev:1.1", command: "codex", project: "实验"}}, statuses: statusResult{"%1": waiting}}
	for i, group := range []string{"dev", "dev:1", ""} {
		m.group = group
		for _, width := range []int{4, 20, 40, 80} {
			lines := m.listLines(m.rows, width, 6)
			for j, line := range lines {
				selected := j == i+1
				if strings.Contains(line, "48;2;73;77;100") != selected || strings.HasPrefix(ansi.Strip(line), "▌ ") != selected || selected && ansi.StringWidth(line) != width {
					t.Fatalf("group=%q width=%d line=%q", group, width, line)
				}
				if selected && group == "" && width >= 40 && !strings.Contains(line, badges[waiting].color+"m◉ Waiting") {
					t.Fatal(line)
				}
			}
		}
	}
}
