package main

import (
	"strings"
	"testing"

	"github.com/charmbracelet/x/ansi"
)

func TestPreviewSGR(t *testing.T) {
	raw := "\033[1;31;44m中文\033[0m\033[2J\033]52;c;test\a\033[?25l\n\033[38;2;1;2;3mRGB\033[m\n\n"
	lines := previewLines(raw)
	if len(lines) != 2 || lines[0] != "\033[1;31;44m中文\033[0m" || lines[1] != "\033[38;2;1;2;3mRGB\033[m" {
		t.Fatal(lines)
	}
}

func TestPreviewFrame(t *testing.T) {
	m := model{rows: []pane{{command: "codex", location: "dev:2.1"}}, height: 16, preview: true,
		color: true, previewTitle: "测试", lines: previewLines(strings.Repeat("\033[31m"+strings.Repeat("图", 65)+"\033[0m\n", 13))}
	for w := 48; w <= 162; w++ {
		m.width = w
		view := m.View()
		header, body, _ := strings.Cut(view, "\n")
		if !strings.Contains(header, "1: 测试") || !strings.Contains(header, "codex") || !strings.Contains(body, "\033[31m") {
			t.Fatal(w, view)
		}
		if strings.Contains(body, "测试") || !strings.Contains(header, "╭─") || !strings.Contains(body, "╯") {
			t.Fatal(view)
		}
		for _, line := range strings.Split(ansi.Strip(body), "\n")[:m.height-3] {
			if !strings.Contains(line, "│ 图") || !strings.HasSuffix(line, " │") {
				t.Fatal(line)
			}
		}
		for _, line := range strings.Split(view, "\n")[:m.height-1] {
			if ansi.StringWidth(line) != w {
				t.Fatal(w, line)
			}
		}
	}
}

func TestPreviewCarriesStyleAcrossRows(t *testing.T) {
	const bg = "\033[48;2;70;73;84m"
	blank := strings.Repeat(" ", 32)
	raw := bg + blank + "\n\033[38;5;111m› \033[39m测试" + strings.Repeat(" ", 26) + "\n" + blank + "\n\033[49mnormal\n"
	lines := previewLines(raw)
	if len(lines) != 4 {
		t.Fatal(lines)
	}
	for i, line := range lines[:3] {
		if !strings.HasPrefix(line, bg) || ansi.StringWidth(line) != 32 {
			t.Fatalf("row %d: %q", i, line)
		}
	}
	if !strings.Contains(lines[3], "\033[49mnormal") {
		t.Fatal("background reset lost")
	}
}

func TestPreviewPartialReset(t *testing.T) {
	lines := previewLines("\033[1;31;44mabc\n\033[39mdef\nghi\033[0m\nplain\n")
	if len(lines) != 4 || !strings.HasPrefix(lines[2], "\033[1;44m") || lines[3] != "plain" {
		t.Fatalf("unexpected inherited style: %q", lines)
	}
}
