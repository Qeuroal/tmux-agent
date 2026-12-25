//! Keyboard-driven collaboration in the existing tmux popup.
#[cfg(test)]
mod tests;
mod view;

use crate::{picker, schedule, store::*, tmux::Context, Result};
use crossterm::{
    event::{self, Event, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
};
use std::time::{Duration, Instant};

struct Session {
    context: Context,
    data: Data,
    running: bool,
    warning: Option<String>,
}

impl Session {
    fn load() -> Result<Self> {
        let mut context = Context::current()?;
        context.panes.retain(|p| p.id != context.me.id);
        let store = Store::open(&context.me.session)?;
        let mut data = match store.lock("state.lock", false) {
            Ok(_guard) => schedule::load_locked(&store)?,
            Err(_) => store.load()?,
        };
        let warning = store.check(&data).err();
        if warning.is_some() {
            data.flows.clear();
        }
        Ok(Self {
            context,
            data,
            running: schedule::running(&store)?,
            warning,
        })
    }

    fn jobs(&self) -> impl Iterator<Item = (&Flow, &Job)> {
        self.data
            .flows
            .iter()
            .rev()
            .flat_map(|f| f.jobs.iter().map(move |j| (f, j)))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Panes,
    Tasks,
    Detail,
    Help,
}

enum Action {
    Draft,
    Inbox,
    Reply,
}

struct Editor {
    action: Action,
    id: String,
    text: String,
    cursor: usize,
}

impl Editor {
    fn args(&self) -> Vec<String> {
        let mut args = match self.action {
            Action::Draft => vec!["ask".into(), self.id.clone(), "--".into()],
            Action::Inbox => vec!["ask".into(), self.id.clone(), "--queue".into()],
            Action::Reply => vec!["reply".into(), self.id.clone()],
        };
        args.push(self.text.clone());
        args
    }

    fn insert(&mut self, s: &str) -> Result<()> {
        if self.text.len() + s.len() > crate::MAX_BODY {
            return Err("正文最多 16384 字节，本次输入未插入".into());
        }
        if s.chars().any(char::is_control) {
            return Err("请粘贴单行纯文本".into());
        }
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        Ok(())
    }

    fn edit(&mut self, k: KeyEvent) -> Result<()> {
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.cursor
            + self.text[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        match k.code {
            K::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.text.clear();
                self.cursor = 0;
            }
            K::Char(c)
                if !k
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.insert(c.encode_utf8(&mut [0; 4]))?
            }
            K::Left => self.cursor = prev,
            K::Right => self.cursor = next,
            K::Home => self.cursor = 0,
            K::End => self.cursor = self.text.len(),
            K::Backspace => {
                self.text.drain(prev..self.cursor);
                self.cursor = prev;
            }
            K::Delete => {
                self.text.drain(self.cursor..next);
            }
            _ => {}
        }
        Ok(())
    }
}

struct Board {
    session: Session,
    pane: Option<String>,
    job: Option<String>,
    page: Page,
    help_from: Page,
    scroll: u16,
    editor: Option<Editor>,
    notice: String,
    color: bool,
}

fn agent(cmd: &str) -> bool {
    matches!(cmd, "claude" | "codex")
}

impl Board {
    fn new(session: Session, target: Option<&String>, color: bool) -> Self {
        let panes = &session.context.panes;
        let mut notice = String::new();
        let pane = if let Some(id) = target {
            match session.context.resolve(id) {
                Ok(p) => Some(p.id.clone()),
                Err(e) => {
                    notice = e;
                    None
                }
            }
        } else {
            panes
                .iter()
                .find(|p| agent(&p.cmd))
                .or(panes.first())
                .map(|p| p.id.clone())
        };
        let job = session.jobs().next().map(|(_, j)| j.id.clone());
        let page = if panes.is_empty() {
            Page::Tasks
        } else {
            Page::Panes
        };
        Self {
            session,
            pane,
            job,
            page,
            help_from: page,
            scroll: 0,
            editor: None,
            notice,
            color,
        }
    }

    fn destination(&self) -> Option<&crate::tmux::Pane> {
        self.session
            .context
            .panes
            .iter()
            .find(|p| Some(&p.id) == self.pane.as_ref())
    }

    fn selected(&self) -> Option<(&Flow, &Job)> {
        self.session
            .jobs()
            .find(|(_, j)| Some(&j.id) == self.job.as_ref())
    }

    fn can_reply(&self) -> bool {
        self.selected().is_some_and(|(f, j)| {
            j.target.pane == self.session.context.me.id && f.ready(j.stage) && j.can_reply()
        })
    }

    fn can_read(&self) -> bool {
        let me = &self.session.context.me.id;
        self.selected()
            .is_some_and(|(f, j)| &f.owner == me || (&j.target.pane == me && f.ready(j.stage)))
    }

    fn refresh(&mut self) -> Result<()> {
        self.session = Session::load()?;
        if self.pane.is_some() && self.destination().is_none() {
            self.pane = None;
            self.notice = "目标窗格已关闭，请重新选择".into();
        }
        if self.page == Page::Detail && !self.can_read() {
            self.page = Page::Tasks;
        }
        if self.selected().is_none() {
            self.job = self.session.jobs().next().map(|(_, j)| j.id.clone());
        }
        Ok(())
    }

    fn step(&mut self, delta: isize) {
        let ids: Vec<_> = match self.page {
            Page::Panes => self.session.context.panes.iter().map(|p| &p.id).collect(),
            Page::Tasks => self.session.jobs().map(|(_, j)| &j.id).collect(),
            _ => {
                self.scroll = self.scroll.saturating_add_signed(delta as i16);
                return;
            }
        };
        if ids.is_empty() {
            return;
        }
        let selected = if self.page == Page::Panes {
            &mut self.pane
        } else {
            &mut self.job
        };
        let index = ids
            .iter()
            .position(|id| Some(*id) == selected.as_ref())
            .map_or(0, |i| i.saturating_add_signed(delta).min(ids.len() - 1));
        *selected = Some(ids[index].clone());
    }

    fn compose(&mut self, inbox: bool) {
        let (action, id) = if self.page == Page::Panes {
            let Some(p) = self.destination() else {
                self.notice = "请用 ↑ ↓ 选择其他窗格".into();
                return;
            };
            let action = if inbox || !agent(&p.cmd) {
                Action::Inbox
            } else {
                Action::Draft
            };
            (action, p.id.clone())
        } else if self.can_reply() {
            (Action::Reply, self.job.clone().unwrap())
        } else {
            self.notice = "只能在接收窗格回复待处理的任务".into();
            return;
        };
        self.editor = Some(Editor {
            action,
            id,
            text: String::new(),
            cursor: 0,
        });
    }

    fn submit(&mut self) {
        let Some(editor) = &self.editor else { return };
        if let Err(e) = crate::validate(&editor.text) {
            self.notice = e;
            return;
        }
        let mut created = None;
        let result = crate::dispatch(&editor.args(), true, |id| created = Some(id.to_owned()));
        self.notice = match result {
            Err(e) if created.is_none() => {
                self.notice = e;
                return;
            }
            Err(e) => format!("已保存，请核对投递状态 · {e}"),
            Ok(()) => match editor.action {
                Action::Reply => "已回复，发起方可在任务详情中查看".into(),
                Action::Inbox => "已放入收件箱，目标窗格可打开协作面板查看".into(),
                Action::Draft => "已填入草稿，请切到目标窗格核对并按回车".into(),
            },
        };
        if created.is_some() {
            self.job = created;
        }
        self.editor = None;
        self.page = Page::Tasks;
    }

    fn key(&mut self, k: KeyEvent) {
        self.notice.clear();
        if let Some(editor) = &mut self.editor {
            match k.code {
                K::Esc => self.editor = None,
                K::Enter => self.submit(),
                _ => {
                    if let Err(e) = editor.edit(k) {
                        self.notice = e;
                    }
                }
            }
            return;
        }
        match k.code {
            K::Up | K::Char('k') => self.step(-1),
            K::Down | K::Char('j') => self.step(1),
            K::PageUp => self.step(-8),
            K::PageDown => self.step(8),
            K::Esc | K::Char('q' | '?') if self.page == Page::Help => self.page = self.help_from,
            K::Char('?') => {
                self.help_from = self.page;
                self.page = Page::Help;
                self.scroll = 0;
            }
            _ if self.page == Page::Help => {}
            K::Char('r') if self.page != Page::Panes => self.compose(false),
            K::Esc | K::Char('q') | K::Enter if self.page == Page::Detail => {
                self.page = Page::Tasks
            }
            K::Tab | K::BackTab => {
                self.page = if self.page == Page::Panes {
                    Page::Tasks
                } else {
                    Page::Panes
                };
            }
            K::Left => self.page = Page::Panes,
            K::Right => self.page = Page::Tasks,
            K::Enter if self.page == Page::Tasks => {
                if self.can_read() {
                    self.page = Page::Detail;
                    self.scroll = 0;
                } else if self.job.is_none() {
                    self.page = Page::Panes;
                } else {
                    self.notice = "请从发起窗格或已轮到的接收窗格查看".into();
                }
            }
            K::Enter | K::Char('n' | 'i') => {
                self.page = Page::Panes;
                self.compose(k.code == K::Char('i'));
            }
            _ => {}
        }
    }
}

pub fn open(target: Option<&String>, color: bool) -> Result<()> {
    let mut board = Board::new(Session::load()?, target, color);
    while browse(&mut board)? {
        crate::console(board.pane.as_ref())?;
        board.refresh()?;
    }
    Ok(())
}

// Drop the alternate screen and raw mode before opening the line console.
fn browse(board: &mut Board) -> Result<bool> {
    let (_guard, mut term) = picker::screen()?;
    io(execute!(std::io::stdout(), event::EnableBracketedPaste))?;
    let mut refresh = Instant::now() + Duration::from_secs(1);
    loop {
        if Instant::now() >= refresh {
            if board.editor.is_none() && board.page != Page::Help {
                board.refresh()?;
            }
            refresh = Instant::now() + Duration::from_secs(1);
        }
        let size = io(term.draw(|frame| board.draw(frame)))?.area;
        if !io(event::poll(
            refresh.saturating_duration_since(Instant::now()),
        ))? {
            continue;
        }
        match io(event::read())? {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if k.code == K::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(false);
                }
                if view::too_small(size) {
                    if matches!(k.code, K::Char('q') | K::Esc) {
                        return Ok(false);
                    }
                    continue;
                }
                if board.editor.is_none() && matches!(board.page, Page::Panes | Page::Tasks) {
                    match k.code {
                        K::Char('q') | K::Esc => return Ok(false),
                        K::Char(':') => return Ok(true),
                        _ => {}
                    }
                }
                board.key(k);
                if k.code == K::Enter {
                    refresh = Instant::now();
                }
            }
            Event::Paste(text) if !view::too_small(size) => {
                if let Some(editor) = &mut board.editor {
                    board.notice = editor.insert(&text).err().unwrap_or_default();
                }
            }
            _ => {}
        }
    }
}
