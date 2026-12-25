use crate::{
    status::{self, Status},
    store::io,
    tmux::run,
    Result,
};
use ansi_to_tui::IntoText;
use crossterm::{
    event::{self, Event, KeyCode as K, KeyEventKind, KeyModifiers},
    execute, terminal,
};
use ratatui::{
    prelude::*,
    widgets::{Block, List, ListItem, ListState, Paragraph},
};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const AGENTS:&str="agy aider amp claude cline codex copilot crush cursor-agent droid gemini goose grok kilo kilocode kimi kimi-code kiro-cli kiro-cli-chat llm ollama opencode openhands pi qwen vibe";
const HELP:&str="j / k     选择窗格\nh / l     折叠与展开分组\nZ / z     全部折叠与展开\nEnter     跳转或展开\nb         与选中窗格通信\n/         搜索项目和窗格\np         预览开关\na         全部 / Agent\nr         刷新\n? / Esc   关闭帮助\nq         退出";
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub id: String,
    pub target: String,
    pub cmd: String,
    session: String,
    window: String,
    index: String,
    project: String,
    title: String,
    group: u8,
}
impl Row {
    fn key(&self) -> String {
        format!("{}:{}", self.session, self.window)
    }
    fn label(&self, state: Status, wide: bool, preview: bool, folded: bool) -> String {
        let icon = if folded { "▸" } else { "▾" };
        match self.group {
            1 => format!(" {icon} {}", self.session),
            2 => format!("   {icon} Window {}", self.window),
            _ => {
                let (symbol, label) = state.badge();
                let badge = if !AGENTS.split_whitespace().any(|cmd| cmd == self.cmd) {
                    String::new()
                } else if wide {
                    format!("{symbol} {label}")
                } else {
                    symbol.into()
                };
                let suffix = if preview { "" } else { &self.title };
                format!(
                    "   {} {} {}  {}  {}",
                    self.id, self.cmd, badge, self.project, suffix
                )
            }
        }
    }
}
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}
fn parse(raw: &str, all: bool) -> Vec<Row> {
    raw.lines()
        .filter_map(|line| {
            let a: Vec<_> = line.splitn(8, '\t').collect();
            if a.len() != 8
                || a[2].is_empty()
                || (!all && !AGENTS.split_whitespace().any(|x| x == a[2]))
            {
                return None;
            }
            Some(Row {
                id: a[0].into(),
                target: a[1].into(),
                cmd: clean(a[2]),
                session: clean(a[3]),
                window: a[4].into(),
                index: a[5].into(),
                project: clean(a[6]),
                title: clean(a[7]),
                group: 0,
            })
        })
        .collect()
}
pub fn rows(all: bool) -> Result<Vec<Row>> {
    let fmt = concat!(
        "#{pane_id}\t#{session_id}:#{window_id}.#{pane_id}\t#{b:pane_current_command}\t",
        "#{session_name}\t#{window_index}\t#{pane_index}\t#{b:pane_current_path}\t#{pane_title}"
    );
    Ok(parse(
        &run(&["list-panes", "-a", "-f", "#{==:#{pane_dead},0}", "-F", fmt])?,
        all,
    ))
}
pub fn cycle(rows: Vec<Row>, current: &str, next: bool) -> Option<Row> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let index = rows
        .iter()
        .position(|p| p.id == current)
        .map(|i| if next { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(if next { 0 } else { n - 1 });
    rows.into_iter().nth(index)
}

#[derive(Default)]
struct Model {
    data: Vec<Row>,
    folds: HashSet<String>,
    cursor: usize,
    all: bool,
    preview: bool,
    color: bool,
    query: Option<String>,
    help: Option<u16>,
    states: HashMap<String, Status>,
}
impl Model {
    fn visible(&self) -> Vec<Row> {
        let mut out = Vec::new();
        let mut last = String::new();
        let mut win = String::new();
        for p in &self.data {
            if let Some(q) = &self.query {
                let s = format!(
                    "{} {} {}:{}.{} {} {}",
                    p.id, p.cmd, p.session, p.window, p.index, p.project, p.title
                );
                if !s.to_lowercase().contains(&q.to_lowercase()) {
                    continue;
                }
            }
            if last != p.session {
                last = p.session.clone();
                out.push(Row {
                    group: 1,
                    ..p.clone()
                })
            }
            if self.query.is_none() && self.folds.contains(&last) {
                continue;
            }
            if win != p.key() {
                win = p.key();
                out.push(Row {
                    group: 2,
                    ..p.clone()
                })
            }
            if self.query.is_none() && self.folds.contains(&win) {
                continue;
            }
            out.push(p.clone())
        }
        out
    }
    fn first(&mut self) {
        self.cursor = self
            .visible()
            .iter()
            .position(|p| p.group == 0)
            .unwrap_or(0)
    }
    fn fold(&mut self, p: &Row, close: bool) {
        if self.query.is_some() {
            return;
        }
        let session = p.group == 1 || (p.group == 2 && self.folds.contains(&p.key()) && close);
        let key = if session { p.session.clone() } else { p.key() };
        if close {
            self.folds.insert(key.clone());
        } else {
            self.folds.remove(&key);
        }
        self.cursor = self
            .visible()
            .iter()
            .position(|r| {
                if session {
                    r.group == 1 && r.session == key
                } else {
                    r.group == 2 && r.key() == key
                }
            })
            .unwrap_or_default()
    }
    fn draw(&self, frame: &mut Frame, items: &[Row], tiles: &[Tile]) {
        let area = frame.area();
        if area.width < 6 || area.height < 4 {
            return;
        }
        let accent = if self.color {
            Style::new().fg(Color::Rgb(138, 173, 244)).bold()
        } else {
            Style::new().bold()
        };
        if let Some(scroll) = self.help {
            frame.render_widget(
                Paragraph::new(HELP)
                    .block(Block::bordered().title(" tmux-agent "))
                    .scroll((scroll, 0)),
                area,
            );
            return;
        }
        let [body, foot] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        let left = if self.preview && area.width >= 48 {
            (area.width / 3).clamp(20, 44)
        } else {
            area.width
        };
        let [tree, right] =
            Layout::horizontal([Constraint::Length(left), Constraint::Min(0)]).areas(body);
        let title = if let Some(q) = &self.query {
            format!(" / {q}")
        } else {
            format!(
                " {} · {}",
                if self.all { "Panes" } else { "Agents" },
                self.data.len()
            )
        };
        let [head, tree] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(tree);
        frame.render_widget(Paragraph::new(title).style(accent), head);
        let lines = items.iter().map(|r| {
            let status = self.states.get(&r.id).copied().unwrap_or_default();
            let folded = self.query.is_none()
                && self.folds.contains(&if r.group == 1 {
                    r.session.clone()
                } else {
                    r.key()
                });
            let label = r.label(status, tree.width >= 32, self.preview, folded);
            let style = if r.group != 0 {
                accent
            } else if self.color {
                Style::new().fg(match status {
                    Status::Done => Color::LightGreen,
                    Status::Error => Color::LightRed,
                    Status::Waiting => Color::LightYellow,
                    Status::Working => Color::LightCyan,
                    _ => Color::Reset,
                })
            } else {
                Style::new()
            };
            ListItem::new(label).style(style)
        });
        let list = List::new(lines)
            .highlight_style(Style::new().reversed())
            .highlight_symbol("▌");
        frame.render_stateful_widget(
            list,
            tree,
            &mut ListState::default().with_selected(Some(self.cursor)),
        );
        if items.is_empty() {
            frame.render_widget(Paragraph::new(" No matches"), tree)
        }
        for tile in tiles {
            tile.draw(frame, right, accent)
        }
        frame.render_widget(
            Paragraph::new(" ? Help   b Bridge   / Search   p Preview   Esc Back").style(accent),
            foot,
        );
    }
}

fn preview(raw: &str) -> Text<'static> {
    // Accept only numeric SGR sequences. Never echo OSC, DCS or cursor controls.
    let mut text = String::new();
    let mut input = raw.chars().peekable();
    while let Some(ch) = input.next() {
        match ch {
            '\x1b' => match input.next() {
                Some('[') => {
                    let mut args = String::new();
                    for c in input.by_ref() {
                        if c.is_ascii_digit() || c == ';' || c == ':' {
                            args.push(c)
                        } else {
                            if c == 'm' && args.len() < 128 {
                                text.push_str(&format!("\x1b[{args}m"))
                            }
                            break;
                        }
                    }
                }
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(c) = input.next() {
                        if c == '\x07' || (c == '\x1b' && input.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => (),
            },
            '\n' => text.push(ch),
            _ if !ch.is_control() => text.push(ch),
            _ => (),
        }
    }
    let mut parsed = text.into_text().unwrap_or_default();
    while parsed
        .lines
        .last()
        .is_some_and(|l| l.to_string().trim().is_empty())
    {
        parsed.lines.pop();
    }
    parsed
}
struct Tile {
    title: String,
    rect: [u32; 6],
    text: Text<'static>,
}
impl Tile {
    fn capture(id: &str, title: String, rect: [u32; 6]) -> Self {
        let raw = run(&["capture-pane", "-peN", "-t", id])
            .or_else(|_| run(&["capture-pane", "-pe", "-t", id]))
            .unwrap_or_else(|_| "Pane unavailable".into());
        Self {
            title,
            rect,
            text: preview(&raw),
        }
    }
    fn draw(&self, f: &mut Frame, right: Rect, accent: Style) {
        let [x, y, w, h, ww, wh] = self.rect;
        let cx = |v: u32| right.x + (v.min(ww) * right.width as u32 / ww.max(1)) as u16;
        let cy = |v: u32| right.y + (v.min(wh) * right.height as u32 / wh.max(1)) as u16;
        let r = Rect::new(cx(x), cy(y), cx(x + w + 1) - cx(x), cy(y + h + 1) - cy(y));
        if r.width < 2 || r.height < 2 {
            return;
        }
        let n = self.text.height().saturating_sub(usize::from(r.height - 2)) as u16;
        let block = Block::bordered()
            .title(self.title.as_str())
            .border_style(accent);
        f.render_widget(
            Paragraph::new(self.text.clone())
                .block(block)
                .scroll((n, 0)),
            r,
        )
    }
}
fn capture(row: &Row) -> Vec<Tile> {
    if row.group == 0 {
        return vec![Tile::capture(
            &row.id,
            format!(" {} {} · {} ", row.cmd, row.id, row.title),
            [0, 0, 1, 1, 1, 1],
        )];
    }
    let window = row.target.split('.').next().unwrap_or("");
    let dest = if row.group == 1 {
        format!("{}:", window.split(':').next().unwrap_or(""))
    } else {
        window.to_owned()
    };
    let fmt="#{pane_id} #{pane_left} #{pane_top} #{pane_width} #{pane_height} #{window_width} #{window_height}\t#{pane_title}";
    run(&["list-panes", "-t", &dest, "-F", fmt])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (meta, title) = line.split_once('\t')?;
            let mut fields = meta.split_whitespace();
            let id = fields.next()?;
            let rect = fields
                .map(str::parse)
                .collect::<std::result::Result<Vec<u32>, _>>()
                .ok()?
                .try_into()
                .ok()?;
            Some(Tile::capture(id, format!("{id} {}", clean(title)), rect))
        })
        .collect()
}
pub(crate) struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            std::io::stdout(),
            event::DisableBracketedPaste,
            terminal::LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}
enum Action {
    Exit,
    Jump(Row),
    Bridge(Row),
}
pub(crate) fn screen() -> Result<(Restore, Terminal<CrosstermBackend<std::io::Stdout>>)> {
    io(terminal::enable_raw_mode())?;
    let guard = Restore;
    io(execute!(std::io::stdout(), terminal::EnterAlternateScreen))?;
    let term = io(Terminal::new(CrosstermBackend::new(std::io::stdout())))?;
    Ok((guard, term))
}
fn browse(m: &mut Model) -> Result<Action> {
    let (_guard, mut term) = screen()?;
    let mut last = None;
    let mut tiles = vec![];
    let (tx, rx) = mpsc::channel();
    let mut scanning = false;
    let mut refresh = Instant::now();
    loop {
        if !scanning && Instant::now() >= refresh {
            let tx = tx.clone();
            let data = m.data.clone();
            thread::spawn(move || {
                let states = data
                    .into_iter()
                    .map(|r| (r.id.clone(), status::inspect(&r.id, &r.cmd, false)))
                    .collect();
                let _ = tx.send(states);
            });
            scanning = true;
        }
        if let Ok(states) = rx.try_recv() {
            m.states = states;
            scanning = false;
            refresh = Instant::now() + Duration::from_secs(1)
        }
        let items = m.visible();
        m.cursor = m.cursor.min(items.len().saturating_sub(1));
        let row = items.get(m.cursor);
        let key = row
            .filter(|_| {
                m.preview && m.help.is_none() && terminal::size().is_ok_and(|(w, _)| w >= 48)
            })
            .map(|p| (p.id.clone(), p.group));
        if key != last {
            tiles = if key.is_some() {
                capture(row.unwrap())
            } else {
                vec![]
            };
            last = key
        }
        io(term.draw(|f| m.draw(f, &items, &tiles)))?;
        if !io(event::poll(Duration::from_millis(150)))? {
            continue;
        }
        let Event::Key(k) = io(event::read())? else {
            continue;
        };
        if k.kind == KeyEventKind::Release {
            continue;
        }
        if k.code == K::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Action::Exit);
        }
        if let Some(n) = m.help {
            match k.code {
                K::Char('q') => return Ok(Action::Exit),
                K::Char('j') | K::Down => m.help = Some((n + 1).min(10)),
                K::Char('k') | K::Up => m.help = Some(n.saturating_sub(1)),
                K::Esc | K::Char('?') => m.help = None,
                _ => (),
            }
            continue;
        }
        if m.query.is_some() && !matches!(k.code, K::Down | K::Up | K::Enter) {
            match k.code {
                K::Esc => m.query = None,
                K::Backspace => {
                    m.query.as_mut().unwrap().pop();
                }
                K::Char(ch) => m.query.as_mut().unwrap().push(ch),
                _ => (),
            }
            m.first();
            continue;
        }
        match k.code {
            K::Char('q') | K::Esc => return Ok(Action::Exit),
            K::Char('?') => m.help = Some(0),
            K::Char('/') => {
                m.query = Some(String::new());
                m.first()
            }
            K::Char('j') | K::Down => m.cursor += 1,
            K::Char('k') | K::Up => m.cursor = m.cursor.saturating_sub(1),
            K::Char('p') => m.preview = !m.preview,
            K::Char('a' | 'r') => {
                if k.code == K::Char('a') {
                    m.all = !m.all
                }
                m.data = rows(m.all)?;
                m.first();
                last = None;
                tiles.clear()
            }
            K::Char('z' | 'Z') => {
                m.folds.clear();
                if k.code == K::Char('Z') {
                    for p in &m.data {
                        m.folds.insert(p.session.clone());
                        m.folds.insert(p.key());
                    }
                }
                m.first()
            }
            _ => {
                if let Some(p) = row {
                    match k.code {
                        K::Enter if p.group == 0 => return Ok(Action::Jump(p.clone())),
                        K::Char('b') if p.group == 0 => return Ok(Action::Bridge(p.clone())),
                        K::Char('h') | K::Left => m.fold(p, true),
                        K::Char('l') | K::Right | K::Enter => m.fold(p, false),
                        _ => (),
                    }
                }
            }
        }
    }
}
pub fn select(color: bool, preview: bool) -> Result<Option<Row>> {
    let mut m = Model {
        color,
        preview,
        data: rows(false)?,
        ..Default::default()
    };
    m.first();
    loop {
        match browse(&mut m)? {
            Action::Exit => return Ok(None),
            Action::Jump(r) => return Ok(Some(r)),
            Action::Bridge(r) => crate::ui(Some(&r.id), color)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE:&str="%1\t$0:@0.%1\tbash\tdev\t1\t1\tA\tterm\n%2\t$1:@2.%2\tcodex\t论文\t2\t1\tB\t窗口\n%3\t$1:@2.%3\tclaude\t论文\t2\t2\tB\tother";
    #[test]
    fn navigation() {
        assert_eq!(parse(SAMPLE, true).len(), 3);
        assert_eq!(cycle(parse(SAMPLE, false), "%3", true).unwrap().id, "%2");
        assert_eq!(cycle(parse(SAMPLE, false), "%2", false).unwrap().id, "%3");
        let mut m = Model {
            data: parse(SAMPLE, false),
            ..Default::default()
        };
        let p = m.visible()[2].clone();
        m.fold(&p, true);
        assert_eq!(m.visible().len(), 2);
        m.query = Some("论文:2.2".into());
        assert_eq!(m.visible().last().unwrap().id, "%3");
        m.query = None;
        assert_eq!(m.visible().len(), 2)
    }
    #[test]
    fn strip_controls() {
        let t = preview("\x1b]52;c;bad\x07\x1b[31m你好\x1b[0m\n \n");
        assert_eq!(t.lines[0].to_string(), "你好");
        assert_eq!(t.height(), 1)
    }
    #[test]
    fn render() {
        let m = Model {
            data: parse(SAMPLE, false),
            preview: true,
            color: true,
            ..Default::default()
        };
        for size in [(4, 3), (10, 7), (48, 10), (120, 32)] {
            let mut t = Terminal::new(ratatui::backend::TestBackend::new(size.0, size.1)).unwrap();
            t.draw(|f| m.draw(f, &m.visible(), &[])).unwrap();
        }
    }
}
