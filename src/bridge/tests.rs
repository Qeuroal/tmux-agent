use super::*;
use crate::tmux::parse;
use ratatui::{backend::TestBackend, Terminal};

fn board(target: Option<&str>) -> Board {
    let context = Context {
        me: parse("$0:%0:0.0:0:0:0:0:0:claude").unwrap(),
        panes: vec![
            parse("$0:%1:0.1:0:0:0:0:0:zsh").unwrap(),
            parse("$0:%2:0.2:0:0:0:0:0:codex").unwrap(),
        ],
    };
    let session = Session {
        context,
        data: Data::default(),
        running: false,
        warning: None,
    };
    Board::new(session, target.map(String::from).as_ref(), true)
}

fn render(board: &mut Board, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|frame| board.draw(frame)).unwrap();
    term.backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .filter(|s| *s != " ")
        .collect()
}

#[test]
fn layout_and_navigation() {
    let mut b = board(None);
    let wide = render(&mut b, 90, 14);
    assert!(wide.contains("目标窗格") && wide.contains("最近任务") && wide.contains("暂无任务"));
    assert!(wide.contains("写任务") && !wide.contains("flow"));
    b.color = false;
    assert!(!render(&mut b, 48, 10).contains("最近任务"));
    b.key(K::Tab.into());
    let narrow = render(&mut b, 48, 10);
    assert!(narrow.contains("最近任务") && !narrow.contains("目标窗格"));
    b.key(K::Char('?').into());
    assert!(render(&mut b, 48, 10).contains("快捷键"));
    b.key(K::Esc.into());
    assert!(b.page == Page::Tasks);
    assert!(render(&mut b, 22, 6).contains("请放大浮窗"));
}

#[test]
fn compose_preserves_literal_text() {
    let mut b = board(None);
    b.key(K::Enter.into());
    assert!(render(&mut b, 66, 8).contains("仅填入草稿"));
    let e = b.editor.as_mut().unwrap();
    e.insert("--submit  审核").unwrap();
    e.edit(K::Left.into()).unwrap();
    e.edit(K::Delete.into()).unwrap();
    e.edit(K::Char('查').into()).unwrap();
    assert!(e.insert("a\nb").is_err());
    assert!(e.insert(&"x".repeat(crate::MAX_BODY)).is_err());
    assert_eq!(e.args(), ["ask", "%2", "--", "--submit  审查"]);
    b.key(K::Esc.into());
    b.key(K::Char('i').into());
    assert_eq!(b.editor.unwrap().args(), ["ask", "%2", "--queue", ""]);
}

#[test]
fn preselection_never_redirects_a_missing_target() {
    let mut b = board(Some("%9"));
    b.key(K::Enter.into());
    assert!(b.editor.is_none());
    b.key(K::Down.into());
    b.key(K::Enter.into());
    assert_eq!(b.editor.unwrap().args(), ["ask", "%1", "--queue", ""]);
    assert_eq!(board(Some("%1")).pane.as_deref(), Some("%1"));
}

#[test]
fn details_and_reply_require_the_right_pane() {
    let mut b = board(None);
    let id = "0123456789abcdef".to_string();
    let job = Job {
        id: id.clone(),
        stage: 0,
        target: Binding {
            pane: "%2".into(),
            command: "codex".into(),
            pid: "1".into(),
            cwd: "/".into(),
        },
        state: State::Manual,
        reply: None,
        reason: "收件箱".into(),
        attempts: 0,
        next: 0,
        since: 0,
    };
    b.session.data.flows.push(Flow {
        id: id.clone(),
        owner: "%1".into(),
        prompts: vec!["检查\n仅详情可见".into()],
        auto: false,
        timeout: 1800,
        jobs: vec![job],
    });
    b.job = Some(id.clone());
    b.key(K::Tab.into());
    b.key(K::Enter.into());
    assert!(!render(&mut b, 60, 12).contains("仅详情可见"));
    assert!(!b.can_reply());
    b.session.context.me.id = "%2".into();
    b.key(K::Enter.into());
    assert!(render(&mut b, 60, 12).contains("仅详情可见"));
    b.key(K::Char('r').into());
    assert_eq!(b.editor.unwrap().args(), ["reply", &id, ""]);
}
