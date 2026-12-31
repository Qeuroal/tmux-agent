package main

import (
	tea "github.com/charmbracelet/bubbletea"
	"github.com/charmbracelet/x/ansi"
	"os/exec"
	"strings"
)

type model struct {
	folds                          map[string]bool
	group                          string
	help, jumping                  bool
	helpOffset                     int
	rows                           []pane
	cursor, width, height          int
	all, searching, preview, color bool
	query, target, notice          string
	lines                          []string
	previewTitle                   string
	statuses                       statusResult
}

func (m *model) refreshPreview() {
	m.lines = nil
	m.previewTitle = ""
	rows := m.filtered()
	if m.listWidth() == m.width || len(rows) == 0 || m.height < 6 {
		return
	}
	p := rows[m.cursor]
	if group := m.selectedGroup(p); group != "" {
		m.lines = m.groupPreview(p, group)
		return
	}
	title, _ := exec.Command("tmux", "display-message", "-p", "-t", p.id, "#{pane_title}").Output()
	m.previewTitle = clean(strings.TrimSpace(string(title)))
	if m.previewTitle == "" {
		m.previewTitle = p.command
	}
	m.lines = capture(p.id)
}

func (m model) Init() tea.Cmd { return scanStatus }

func (m model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch key := msg.(type) {
	case refreshStatus:
		return m, scanStatus
	case statusResult:
		m.statuses = key
		return m, scheduleStatus()
	case tea.WindowSizeMsg:
		m.width, m.height = key.Width, key.Height
		m.helpOffset = 0
	case tea.KeyMsg:
		k := key.String()
		if m.help {
			switch k {
			case "?", "esc":
				m.help = false
				m.helpOffset = 0
			case "q", "ctrl+c":
				return m, tea.Quit
			case "j", "down":
				m.helpOffset = min(m.helpOffset+1, max(0, len(shortcuts)-m.height+2))
			case "k", "up":
				m.helpOffset = max(0, m.helpOffset-1)
			}
			return m, nil
		}
		if k == "ctrl+c" {
			return m, tea.Quit
		}
		// Bubble Tea may deliver a fast two-key jump in one rune event.
		if !m.searching && !m.jumping && key.Type == tea.KeyRunes && len(k) <= 2 && strings.HasPrefix(k, "g") {
			m.jumping = true
			k = k[1:]
		}
		if m.jumping {
			switch k {
			case "esc":
				m.jumping = false
				return m, nil
			case "up", "down":
				// Keep the arrow keys available to scroll through long lists.
			default:
				if len(k) == 1 {
					rows := m.filtered()
					targets := m.jumpRows(rows)
					if n := strings.IndexByte(jumpKeys, k[0]); n >= 0 && n < len(targets) {
						m.target = rows[targets[n]].target
						return m, tea.Quit
					}
				}
				return m, nil
			}
		}
		if !m.searching && key.Type == tea.KeyRunes && strings.HasPrefix(k, "/") {
			m.group = ""
			m.searching = true
			m.query = clean(strings.TrimPrefix(k, "/"))
			m.cursor = 0
			m.refreshPreview()
			return m, nil
		}
		if m.searching && k != "up" && k != "down" && k != "enter" {
			switch k {
			case "esc":
				m.searching = false
				m.query = ""
			case "backspace":
				r := []rune(m.query)
				if len(r) > 0 {
					m.query = string(r[:len(r)-1])
				}
			default:
				if key.Type == tea.KeyRunes || key.Type == tea.KeySpace {
					m.query += clean(string(key.Runes))
				}
			}
			m.cursor = 0
		} else {
			rows := m.filtered()
			switch k {
			case "?":
				m.help = true
				return m, nil
			case "q", "esc":
				return m, tea.Quit
			case "z", "Z":
				m.foldAll(rows, k == "Z")
			case "h", "left":
				m.fold(rows, true)
			case "l", "right":
				m.fold(rows, false)
			case "enter":
				if len(rows) > 0 && m.selectedGroup(rows[m.cursor]) != "" {
					m.fold(rows, false)
				} else if len(rows) > 0 {
					m.target = rows[m.cursor].target
					return m, tea.Quit
				}
			case "up", "k", "ctrl+k":
				m.group = ""
				if m.cursor > 0 {
					m.cursor--
				}
			case "down", "j", "ctrl+j":
				m.group = ""
				if m.cursor+1 < len(rows) {
					m.cursor++
				}
			case "p":
				m.preview = !m.preview
			case "r", "a":
				all := m.all
				if k == "a" {
					all = !all
				}
				updated, err := list(all)
				if err != nil {
					m.notice = err.Error()
					return m, nil
				}
				m.group = ""
				m.all, m.rows, m.cursor, m.notice = all, updated, 0, ""
			default:
				return m, nil
			}
		}
	default:
		return m, nil
	}
	m.refreshPreview()
	return m, nil
}

func (m model) listWidth() int {
	if !m.preview || m.width < 48 {
		return m.width
	}
	return max(20, min(40, m.width/3))
}

func (m model) style(s, code string) string {
	if !m.color || code == "" {
		return s
	}
	return "\033[" + code + "m" + s + "\033[0m"
}

var shortcuts = [][2]string{
	{"g + key", "Jump by label"},
	{"j/k  ↓/↑", "Move selection"},
	{"h/l  ←/→", "Collapse / expand"},
	{"Z/z", "Collapse / expand all"},
	{"Enter", "Jump or expand group"},
	{"/", "Search"},
	{"Esc", "Cancel search or close"},
	{"p", "Toggle preview"},
	{"a", "All panes / agents only"},
	{"r", "Reload list"},
	{"q", "Close popup"},
}

func (m model) helpView() string {
	lines := make([]string, m.height)
	count := min(len(shortcuts), m.height-2)
	top := (m.height - count - 2) / 2
	indent := strings.Repeat(" ", max(0, (m.width-34)/2))
	lines[top] = indent + m.style("Keyboard shortcuts", blue)
	for i, entry := range shortcuts[m.helpOffset : m.helpOffset+count] {
		key := entry[0]
		lines[top+1+i] = indent + m.style(key, green) + strings.Repeat(" ", 11-ansi.StringWidth(key)) + entry[1]
	}
	back := "? / Esc  Back"
	if count < len(shortcuts) {
		back += "    j/k  Scroll"
	}
	lines[top+count+1] = indent + m.style(back, blue)
	for i, line := range lines {
		lines[i] = ansi.Truncate(line, m.width, "…")
	}
	return strings.Join(lines, "\n")
}

func (m model) View() string {
	if m.width < 4 || m.height < 6 {
		return "…"
	}
	if m.help {
		return m.helpView()
	}
	rows := m.filtered()
	width := m.listWidth()
	lines := m.listLines(rows, width, m.height-1)
	if width < m.width {
		m.addPreview(lines, rows, width)
	}
	footer := " g Jump / ? Help / Esc Back"
	if m.jumping {
		footer = " 1-9 0 a-z Jump / Esc Cancel"
	} else if m.notice != "" {
		footer = m.notice
	}
	lines = append(lines, ansi.Truncate(footer, m.width, "…"))
	return strings.Join(lines, "\n")
}
