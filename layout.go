package main

import (
	"fmt"
	"os/exec"
	"sort"
	"strings"
)

type tile struct {
	id, index, title string
	x, y, w, h       int
}

func layout(target string, width, height int) []tile {
	format := "#{pane_id} #{pane_index} #{pane_left} #{pane_top} #{pane_width} #{pane_height} " +
		"#{window_width} #{window_height}\t#{pane_title}"
	data, err := exec.Command("tmux", "list-panes", "-t", target, "-F", format).Output()
	if err != nil {
		return nil
	}
	var tiles []tile
	for _, line := range strings.Split(strings.TrimSuffix(string(data), "\n"), "\n") {
		meta, title, _ := strings.Cut(line, "\t")
		var t tile
		var x, y, w, h, ww, wh int
		if _, err := fmt.Sscan(meta, &t.id, &t.index, &x, &y, &w, &h, &ww, &wh); err != nil || ww < 1 || wh < 1 {
			continue
		}
		t.title = clean(title)
		t.x = x * width / ww
		t.y = y * height / wh
		t.w = min(width, (x+w+1)*width/ww) - t.x
		t.h = min(height, (y+h+1)*height/wh) - t.y
		if t.x >= 0 && t.y >= 0 && t.w > 0 && t.h > 0 {
			tiles = append(tiles, t)
		}
	}
	sort.Slice(tiles, func(i, j int) bool { return tiles[i].x < tiles[j].x })
	return tiles
}

func capture(id string) []string {
	data, err := exec.Command("tmux", "capture-pane", "-peN", "-t", id).Output()
	if err != nil {
		// Older tmux versions lack -N.
		data, err = exec.Command("tmux", "capture-pane", "-pe", "-t", id).Output()
	}
	if err != nil {
		return []string{"Pane unavailable"}
	}
	return previewLines(string(data))
}

func (m model) groupPreview(p pane, group string) []string {
	session, rest, _ := strings.Cut(p.target, ":")
	window, _, _ := strings.Cut(rest, ".")
	target := session + ":"
	if group != p.branch().session {
		target += window
	}
	width, height := m.width-m.listWidth()-4, m.height-3
	tiles := layout(target, width, height)
	if len(tiles) == 0 {
		return []string{"Preview unavailable"}
	}
	canvas := make([]string, height)
	for _, t := range tiles {
		part := make([]string, t.h)
		part[0] = m.style(t.index+": "+t.title, blue)
		if t.h > 1 {
			lines := capture(t.id)
			copy(part[1:], lines[max(0, len(lines)-(t.h-1)):])
		}
		for i, s := range part {
			if t.x > 0 {
				s = m.style("│", blue) + s
			}
			canvas[t.y+i] += fit(s, t.w) + "\033[0m"
		}
	}
	return canvas
}
