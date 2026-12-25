use super::*;
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, List, ListItem, ListState, Padding, Paragraph, Wrap},
};

const HELP: &str = "发起协作

  ↑ ↓ / j k    选择同一会话中的其他窗格
  Enter / n    输入任务，再按回车确认
  i            只放入收件箱，不写入窗格
  Esc          放弃输入并返回

Claude Code 和 Codex 默认只填入草稿。切到目标窗格检查后按回车提交。其他程序仅使用收件箱。

查看与回复

  Tab / ← →    切换窗格和任务列表
  Enter        展开任务正文和回复
  r            在接收窗格回复选中的任务
  ↑ ↓ / PgDn   滚动详情或帮助

高级操作

  :            进入命令模式，输入 ? 查看命令
  q            返回上一层或退出";

pub(super) fn too_small(area: Rect) -> bool {
    area.width < 26 || area.height < 8
}

fn status(state: State) -> (&'static str, Color) {
    match state {
        State::Queued => ("排队中", Color::Blue),
        State::Manual => ("收件箱", Color::Cyan),
        State::Sending => ("投递中", Color::Blue),
        State::Draft => ("待提交", Color::Yellow),
        State::Sent => ("待回复", Color::Cyan),
        State::Review => ("待核实", Color::Yellow),
        State::TimedOut => ("已超时", Color::Red),
        State::Done => ("已回复", Color::Green),
        State::Cancelled => ("已取消", Color::DarkGray),
    }
}

impl Board {
    fn accent(&self) -> Style {
        let style = Style::new().bold();
        if self.color {
            style.fg(Color::Rgb(138, 173, 244))
        } else {
            style
        }
    }

    fn block(&self, title: String, active: bool) -> Block<'static> {
        let border = if active {
            self.accent()
        } else {
            Style::new().dark_gray()
        };
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(border)
            .title(Span::styled(
                format!(" {title} "),
                if active {
                    self.accent()
                } else {
                    Style::new().bold()
                },
            ))
            .padding(Padding::horizontal(1))
    }

    fn header(&self, frame: &mut Frame, area: Rect) {
        let me = &self.session.context.me;
        let mut title = Line::from(vec![
            Span::styled(" 协作面板 ", self.accent().reversed()),
            format!("  当前 {}  {}", me.id, me.cmd.escape_debug()).into(),
        ]);
        if area.width >= 52 {
            let (text, style) = if self.session.running {
                ("● 后台调度中 ", Style::new().green())
            } else {
                ("○ 后台调度关闭 ", Style::new().dim())
            };
            let space = area.width as usize - Span::raw(text).width();
            let left = title.width();
            if left < space {
                title.push_span(" ".repeat(space - left));
                title.push_span(Span::styled(text, style));
            }
        }
        frame.render_widget(title, area);
    }

    fn list(&self, frame: &mut Frame, area: Rect, page: Page) {
        let active = self.page == page;
        let mut selected = None;
        let mut items = Vec::new();
        let (title, empty) = if page == Page::Panes {
            for p in &self.session.context.panes {
                if Some(&p.id) == self.pane.as_ref() {
                    selected = Some(items.len());
                }
                let mut line = Line::from(vec![
                    format!("{:<5}", p.id).into(),
                    p.cmd.escape_debug().to_string().bold(),
                ]);
                let end = (area.width as usize).saturating_sub(6 + p.position.len());
                if line.width() < end {
                    line.push_span(" ".repeat(end - line.width()));
                    line.push_span(p.position.clone().dim());
                }
                items.push(ListItem::new(line));
            }
            ("目标窗格", "暂无其他窗格")
        } else {
            for (f, j) in self.session.jobs() {
                if Some(&j.id) == self.job.as_ref() {
                    selected = Some(items.len());
                }
                let (label, color) = status(j.state);
                let text = f.prompts[j.stage]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(40)
                    .collect::<String>();
                let line = Line::from(vec![
                    if self.color {
                        label.fg(color).bold()
                    } else {
                        label.bold()
                    },
                    format!("  {} → {}   ", f.owner, j.target.pane).into(),
                    text.into(),
                ]);
                items.push(ListItem::new(line));
            }
            ("最近任务", "暂无任务")
        };
        let block = self.block(format!("{title} · {}", items.len()), active);
        if items.is_empty() {
            let inner = block.inner(area);
            frame.render_widget(block, area);
            if inner.is_empty() {
                return;
            }
            let mut y = inner.top() + inner.height.saturating_sub(2) / 2;
            frame.render_widget(
                Line::from(empty).centered().dim(),
                Rect::new(inner.x, y, inner.width, 1),
            );
            if page == Page::Tasks && inner.width >= 26 && inner.height >= 3 {
                y += 1;
                let hint = if self.session.context.panes.is_empty() {
                    "请先在 tmux 中打开另一个窗格"
                } else {
                    "选择窗格，按 Enter 写任务"
                };
                frame.render_widget(
                    Line::from(hint).centered(),
                    Rect::new(inner.x, y, inner.width, 1),
                );
            }
            return;
        }
        let highlight = if !active {
            Style::new()
        } else if self.color {
            Style::new().bg(Color::Rgb(54, 58, 79)).bold()
        } else {
            Style::new().reversed()
        };
        let list = List::new(items)
            .block(block)
            .highlight_symbol(if active { "› " } else { "  " })
            .highlight_style(highlight);
        frame.render_stateful_widget(
            list,
            area,
            &mut ListState::default().with_selected(selected),
        );
    }

    fn reader(&mut self, frame: &mut Frame, area: Rect) {
        let (title, text) = if self.page == Page::Help {
            ("快捷键".into(), HELP.into())
        } else if let Some((f, j)) = self.selected() {
            let title = format!("{} → {} · {}", f.owner, j.target.pane, status(j.state).0);
            let mut text = format!("{}   {}\n\n{}", j.id, j.reason, f.prompt(j.stage));
            if let Some(reply) = &j.reply {
                text.push_str(&format!("\n\n回复\n{reply}"));
            }
            (title, text)
        } else {
            return;
        };
        let block = self.block(title, true);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let content = Paragraph::new(text).wrap(Wrap { trim: false });
        let end = content
            .line_count(inner.width)
            .saturating_sub(inner.height as usize);
        self.scroll = self.scroll.min(end.min(u16::MAX as usize) as u16);
        frame.render_widget(content.scroll((self.scroll, 0)), inner);
    }

    fn composer(&self, frame: &mut Frame, area: Rect, editor: &Editor) {
        let title = match editor.action {
            Action::Draft => format!("写给 {} · 仅填入草稿", editor.id),
            Action::Inbox => format!("写给 {} · 仅放入收件箱", editor.id),
            Action::Reply => "回复任务".into(),
        };
        let block = self.block(title, true);
        let input = block.inner(area);
        frame.render_widget(block, area);
        let x = Span::raw(&editor.text[..editor.cursor]).width() as u16;
        let offset = x.saturating_sub(input.width.saturating_sub(1));
        let line = Paragraph::new(editor.text.as_str()).scroll((0, offset));
        frame.render_widget(line, input);
        frame.set_cursor_position((input.x + x - offset, input.y));
    }

    fn hint(&self) -> String {
        if let Some(warning) = &self.session.warning {
            return warning.clone();
        }
        if !self.notice.is_empty() {
            return self.notice.clone();
        }
        if self.editor.is_some() {
            return String::new();
        }
        if self.page == Page::Panes {
            return match self.destination() {
                Some(p) if agent(&p.cmd) => format!("发给 {} · 草稿需在目标窗格确认", p.id),
                Some(p) => format!("发给 {} · 仅放入收件箱", p.id),
                None => "请选择本会话内的其他窗格".into(),
            };
        }
        match self.selected() {
            Some((f, j)) if !f.ready(j.stage) => "等待上一步完成".into(),
            Some((_, j)) if self.can_reply() => format!("收到任务 · {} · 按 r 回复", j.reason),
            Some((_, j)) => j.reason.clone(),
            None => "按 Tab 选择窗格".into(),
        }
    }

    fn footer(&self, frame: &mut Frame, area: Rect) {
        let keys = if self.editor.is_some() {
            vec![("Enter", "确认"), ("Esc", "取消"), ("Ctrl+U", "清空")]
        } else {
            match self.page {
                Page::Help => vec![("Esc", "返回"), ("↑↓", "滚动")],
                Page::Detail => {
                    let mut keys = vec![("Esc", "返回"), ("↑↓", "滚动")];
                    if self.can_reply() {
                        keys.push(("r", "回复"));
                    }
                    keys
                }
                page => {
                    let mut keys = vec![
                        (
                            "Enter",
                            if page == Page::Panes {
                                "写任务"
                            } else {
                                "查看"
                            },
                        ),
                        (
                            "Tab",
                            if page == Page::Panes {
                                "任务"
                            } else {
                                "窗格"
                            },
                        ),
                    ];
                    if page == Page::Tasks && self.can_reply() {
                        keys.push(("r", "回复"));
                    }
                    keys.extend([("?", "帮助"), ("q", "退出"), ("↑↓", "选择"), (":", "命令")]);
                    if page == Page::Panes {
                        keys.push(("i", "仅收件箱"));
                    }
                    keys
                }
            }
        };
        let mut line = Line::default();
        for (key, label) in keys {
            let key = Span::styled(format!(" {key} "), self.accent().reversed());
            let label = Span::raw(if area.width < 42 {
                format!("{label} ")
            } else {
                format!(" {label}  ")
            });
            if line.width() + key.width() + label.width() > area.width as usize {
                break;
            }
            line.push_span(key);
            line.push_span(label);
        }
        frame.render_widget(line, area);
    }

    pub(super) fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if too_small(area) {
            frame.render_widget(Paragraph::new("请放大浮窗 · q 退出"), area);
            return;
        }
        let editing = self.editor.is_some();
        let reader = matches!(self.page, Page::Help | Page::Detail);
        let extra = if editing { 3 } else { 0 };
        let hint = if (reader || editing) && self.notice.is_empty() {
            0
        } else {
            1
        };
        let [header, body, entry, message, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(extra),
            Constraint::Length(hint),
            Constraint::Length(1),
        ])
        .areas(area);
        self.header(frame, header);
        if reader {
            self.reader(frame, body);
        } else if body.width >= 66 {
            let [left, right] = Layout::horizontal([
                Constraint::Length((body.width / 3).clamp(24, 38)),
                Constraint::Min(1),
            ])
            .spacing(1)
            .areas(body);
            self.list(frame, left, Page::Panes);
            self.list(frame, right, Page::Tasks);
        } else {
            self.list(frame, body, self.page);
        }
        if let Some(editor) = &self.editor {
            self.composer(frame, entry, editor);
        }
        if hint > 0 {
            let mut line = Line::from(self.hint());
            if !self.notice.is_empty() || self.session.warning.is_some() {
                line = line.yellow();
            }
            frame.render_widget(line, message);
        }
        self.footer(frame, footer);
    }
}
