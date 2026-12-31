package main

import (
	"fmt"
	"slices"
	"strings"

	"github.com/charmbracelet/x/ansi"
)

type branch struct{ session, window, index string }

func (p pane) branch() branch {
	session, rest, _ := strings.Cut(p.location, ":")
	window, index, _ := strings.Cut(rest, ".")
	return branch{session, window, index}
}

func (b branch) windowKey() string { return b.session + ":" + b.window }

// A collapsed group keeps its first pane as a navigation anchor.
func (m model) collapsed(b branch) string {
	if m.searching {
		return ""
	}
	if m.folds[b.session] {
		return b.session
	}
	if m.folds[b.windowKey()] {
		return b.windowKey()
	}
	return ""
}

func (m model) filtered() []pane {
	var rows []pane
	query := strings.ToLower(m.query)
	previous := ""
	for _, p := range m.rows {
		if query != "" && !strings.Contains(strings.ToLower(p.command+" "+p.project+" "+p.location), query) {
			continue
		}
		key := m.collapsed(p.branch())
		if key == "" || key != previous {
			rows = append(rows, p)
		}
		previous = key
	}
	return rows
}

func (m *model) fold(rows []pane, close bool) {
	if len(rows) == 0 || m.searching {
		return
	}
	b := rows[m.cursor].branch()
	key := m.collapsed(b)
	if !close {
		m.group = key
		delete(m.folds, key)
		return
	}
	if m.folds == nil {
		m.folds = make(map[string]bool)
	}
	if m.group != "" {
		key = m.group
	} else if key == "" {
		key = b.windowKey()
	} else {
		key = b.session
	}
	m.group = ""
	m.folds[key] = true
	for m.cursor > 0 && m.collapsed(rows[m.cursor-1].branch()) == key {
		m.cursor--
	}
}

func (m *model) foldAll(rows []pane, close bool) {
	if len(rows) == 0 {
		return
	}
	current := rows[m.cursor].branch().session
	m.group = current
	m.folds = make(map[string]bool)
	if close {
		m.group = ""
		for _, p := range m.rows {
			b := p.branch()
			m.folds[b.session] = true
			m.folds[b.windowKey()] = true
		}
	}
	for i, p := range m.filtered() {
		if p.branch().session == current {
			m.cursor = i
			break
		}
	}
}

func (m model) selectedGroup(p pane) string {
	if m.group != "" {
		return m.group
	}
	return m.collapsed(p.branch())
}

const jumpKeys = "1234567890abcdefghijklmnopqrstuvwxyz"

// Both drawing and input use the same block of expanded panes. Folded rows
// are navigation anchors, not jump targets.
func (m model) jumpRows(rows []pane) []int {
	var targets []int
	for i, p := range rows {
		if m.collapsed(p.branch()) != "" {
			continue
		}
		if len(targets) == len(jumpKeys) {
			if i > m.cursor {
				break
			}
			targets = targets[:0]
		}
		targets = append(targets, i)
	}
	return targets
}

const blue = "1;38;2;138;173;244"
const green = "1;38;2;166;218;149"

func (m model) treeLine(text, style string, width int, selected bool) string {
	text = ansi.Truncate(text, width-2, "…")
	if !selected {
		return m.style("  "+text, style)
	}
	const background = "48;2;73;77;100"
	marker := m.style("▌", background+";38;2;245;169;127")
	return marker + m.style(" "+fit(text, width-2), background+";"+blue)
}

func (m model) listLines(rows []pane, width, height int) []string {
	lines := make([]string, height)
	heading := "Agents"
	if m.all {
		heading = "All panes"
	}
	count := len(m.rows)
	var targets []int
	if m.searching {
		heading = "/ " + m.query
		count = len(rows)
	} else if m.jumping {
		heading = "Jump"
		targets = m.jumpRows(rows)
		count = len(targets)
	}
	lines[0] = m.style(ansi.Truncate(fmt.Sprintf(" ❋ %s  %d", heading, count), width, "…"), blue)
	if len(rows) == 0 {
		lines[1] = ansi.Truncate(" No matches", width, "…")
		return lines
	}

	var body []string
	active := 0
	add := func(text, style string, selected bool) {
		if selected {
			active = len(body)
		}
		body = append(body, m.treeLine(text, style, width, selected))
	}
	lastWindow := map[string]string{}
	for _, p := range rows {
		b := p.branch()
		lastWindow[b.session] = b.window
	}
	var prev branch
	for i, p := range rows {
		b := p.branch()
		key := m.collapsed(b)
		selected := i == m.cursor
		if i == 0 || prev.session != b.session {
			if key != "" && key == b.session {
				add("▸ "+b.session, blue, selected)
				continue
			}
			add("▾ "+b.session, blue, selected && m.group == b.session)
		}
		connector, indent := "└╴", "  "
		if lastWindow[b.session] != b.window {
			connector, indent = "├╴", "│ "
		}
		if i == 0 || prev.windowKey() != b.windowKey() {
			if key != "" {
				add(connector+"▸ Window "+b.window, "", selected && m.group == "")
				prev = b
				continue
			}
			add(connector+"▾ Window "+b.window, "", selected && m.group == b.windowKey())
		}
		prev = b
		prefix := indent + "└╴"
		if i+1 < len(rows) && rows[i+1].branch().windowKey() == b.windowKey() {
			prefix = indent + "├╴"
		}
		selected = selected && m.group == ""
		if selected {
			active = len(body)
		}
		index := b.index
		if n := slices.Index(targets, i); n >= 0 {
			index = "[" + jumpKeys[n:n+1] + "]"
			if !selected {
				index = m.style(index, green)
			}
		}
		body = append(body, m.paneLine(p, prefix+index, width, selected))
	}
	start := max(0, active-height+2)
	copy(lines[1:], body[start:])
	return lines
}

func (m model) paneLine(p pane, prefix string, width int, selected bool) string {
	name := prefix + " " + p.command
	badge := ""
	if isAgent(p.command) {
		s := badges[m.statuses[p.id]]
		text := s.icon + " " + s.label
		if ansi.StringWidth(name+" "+text) > width-2 {
			text = s.icon
		}
		badge = m.style(text, s.color)
	}
	space := width - ansi.StringWidth(badge) - 3
	if space < 2 {
		return m.treeLine(name, "", width, selected)
	}
	if ansi.StringWidth(name) < space {
		name += "  " + p.project
		if !m.preview && badge != "" {
			title := strings.TrimSuffix(p.title, " | "+p.project)
			if title != "" && title != p.project && !strings.EqualFold(title, p.command) {
				name += "  󰍡  " + title
			}
		}
	}
	name = ansi.Truncate(name, space, "…")
	gap := strings.Repeat(" ", max(0, width-2-ansi.StringWidth(name)-ansi.StringWidth(badge)))
	return m.treeLine(name+gap+badge, "", width, selected)
}
