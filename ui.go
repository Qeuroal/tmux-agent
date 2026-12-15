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
	case tea.KeyMsg:
		k := key.String()
		if !m.searching && key.Type == tea.KeyRunes && strings.HasPrefix(k, "/") {
			m.group = ""
			m.searching = true
			m.query = clean(strings.TrimPrefix(k, "/"))
			m.cursor = 0
			m.refreshPreview()
			return m, nil
		}
		if k == "ctrl+c" {
			return m, tea.Quit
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

func (m model) View() string {
	if m.width < 4 || m.height < 6 {
		return "…"
	}
	rows := m.filtered()
	width := m.listWidth()
	lines := m.listLines(rows, width, m.height-2)
	if width < m.width {
		m.addPreview(lines, rows, width)
	}
	footer := " / find  p preview  a all  r reload"
	if m.searching {
		footer = " ↑↓ select  Enter jump  Esc back"
	}
	if m.notice != "" {
		footer = m.notice
	}
	lines = append(lines, ansi.Truncate(footer, m.width, "…"),
		ansi.Truncate(" j/k move  h/l fold  Z/z all  Enter jump  Esc close", m.width, "…"))
	return strings.Join(lines, "\n")
}
