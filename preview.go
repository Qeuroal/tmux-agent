package main

import (
	"regexp"
	"strings"

	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/cellbuf"
)

// Only replay SGR, never other terminal commands.
var sgr = regexp.MustCompile("^\\x1b\\[[0-9:;]*m$")

func previewLines(raw string) []string {
	parser := ansi.GetParser()
	defer ansi.PutParser(parser)
	var style cellbuf.Style
	var lines []string
	var line strings.Builder
	for len(raw) > 0 {
		seq, width, n, _ := ansi.DecodeSequence(raw, 0, parser)
		if n == 0 {
			break
		}
		raw = raw[n:]
		// tmux emits style changes across rows, but each preview row is drawn independently.
		if line.Len() == 0 && seq != "\n" && !style.Empty() {
			line.WriteString(style.Sequence())
		}
		switch {
		case seq == "\n":
			if line.Len() > 0 && !style.Empty() {
				line.WriteString(ansi.ResetStyle)
			}
			lines = append(lines, line.String())
			line.Reset()
		case width > 0:
			line.WriteString(seq)
		case sgr.MatchString(seq):
			cellbuf.ReadStyle(parser.Params(), &style)
			line.WriteString(seq)
		}
	}
	if line.Len() > 0 {
		lines = append(lines, line.String())
	}
	for len(lines) > 0 && strings.TrimSpace(lines[len(lines)-1]) == "" {
		lines = lines[:len(lines)-1]
	}
	return lines
}

// Pad by terminal cells so wide characters do not shift the frame.
func fit(text string, width int) string {
	text = ansi.Truncate(text, width, "")
	return text + strings.Repeat(" ", max(0, width-ansi.StringWidth(text)))
}

func (m model) previewHeading(rows []pane) string {
	if len(rows) == 0 {
		return "Preview"
	}
	p := rows[m.cursor]
	if group := m.selectedGroup(p); group != "" {
		return group
	}
	name := p.command
	if isAgent(name) {
		name = "❋ " + name
	}
	label := p.branch().index
	if m.previewTitle != "" && m.previewTitle != p.command {
		label += ": " + m.previewTitle
	}
	return name + " ─ " + label
}

func (m model) addPreview(lines []string, rows []pane, left int) {
	width := m.width - left - 4
	height := len(lines) - 2
	start := max(0, len(m.lines)-height)
	title := " " + ansi.Truncate(m.previewHeading(rows), width-2, "…") + " "
	border := func(s string) string { return m.style(s, "38;2;128;135;162") }
	for i, line := range lines {
		frame := ""
		switch i {
		case 0:
			tail := strings.Repeat("─", width+1-ansi.StringWidth(title))
			frame = border("╭─") + m.style(title, blue) + border(tail+"╮")
		case len(lines) - 1:
			frame = border("╰" + strings.Repeat("─", width+2) + "╯")
		default:
			text := ""
			if idx := start + i - 1; idx < len(m.lines) {
				text = m.lines[idx]
			}
			frame = border("│") + " " + fit(text, width) + "\033[0m " + border("│")
		}
		lines[i] = line + strings.Repeat(" ", left-ansi.StringWidth(line)) + frame
	}
}
