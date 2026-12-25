use crate::{store::Binding, Result};
use std::{env, process::Command, thread, time::Duration};

pub fn run(args: &[&str]) -> Result<String> {
    let out = Command::new("tmux")
        .args(args)
        .output()
        .map_err(|e| format!("tmux: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tmux {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub session: String,
    pub id: String,
    pub position: String,
    pub cmd: String,
    blocked: bool,
    cursor: usize,
}
pub struct Context {
    pub me: Pane,
    pub panes: Vec<Pane>,
}

pub(crate) fn parse(s: &str) -> Option<Pane> {
    let f: Vec<_> = s.splitn(9, ':').collect();
    if f.len() != 9 {
        return None;
    }
    Some(Pane {
        session: f[0].into(),
        id: f[1].into(),
        position: f[2].into(),
        blocked: f[3..7].iter().any(|x| *x != "0"),
        cursor: f[7].parse().ok()?,
        cmd: f[8].into(),
    })
}
fn panes() -> Result<Vec<Pane>> {
    let fmt = concat!(
        "#{session_id}:#{pane_id}:#{window_index}.#{pane_index}:#{pane_dead}:#{pane_in_mode}:",
        "#{pane_synchronized}:#{pane_input_off}:#{cursor_y}:#{b:pane_current_command}"
    );
    Ok(run(&["list-panes", "-a", "-F", fmt])?
        .lines()
        .filter_map(parse)
        .collect())
}

impl Context {
    pub fn current() -> Result<Self> {
        let from = env::var("TMUX_AGENT_SOURCE_PANE")
            .or_else(|_| env::var("TMUX_PANE"))
            .map_err(|_| "请从 tmux 窗格或 插件浮窗中运行")?;
        let mut all = panes()?;
        let mut matched = all.iter().filter(|p| p.id == from);
        let me = matched.next().ok_or("找不到来源窗格")?.clone();
        if matched.next().is_some() {
            return Err("来源窗口链接到多个会话，请从未共享的窗口运行".into());
        }
        all.retain(|p| p.session == me.session);
        Ok(Self { me, panes: all })
    }
    pub fn resolve(&self, target: &str) -> Result<&Pane> {
        let mut found = self
            .panes
            .iter()
            .filter(|p| p.id != self.me.id && (p.id == target || p.cmd == target));
        let p = found
            .next()
            .ok_or("当前会话未找到目标，不能发送给自己。用 ls 查看窗格")?;
        if found.next().is_some() {
            return Err("同名窗格不止一个，请指定 %ID".into());
        }
        Ok(p)
    }
}

pub fn binding(p: &Pane) -> Result<Binding> {
    let raw = run(&[
        "display-message",
        "-p",
        "-t",
        &p.id,
        "#{pane_pid}\t#{pane_current_path}",
    ])?;
    let (pid, cwd) = raw.split_once('\t').ok_or("无法读取窗格身份")?;
    if pid.parse::<u32>().is_err() || !cwd.starts_with('/') || cwd.chars().any(char::is_control) {
        return Err("窗格身份无效".into());
    }
    Ok(Binding {
        pane: p.id.clone(),
        command: p.cmd.clone(),
        pid: pid.into(),
        cwd: cwd.into(),
    })
}

pub fn lookup(session: &str, id: &str) -> Result<Pane> {
    let mut all = panes()?.into_iter().filter(|p| p.id == id);
    let p = all.next().ok_or("窗格已关闭，需 recover")?;
    if all.next().is_some() || p.session != session {
        return Err("目标不在当前会话或窗口被共享".into());
    }
    Ok(p)
}

fn screen(id: &str) -> Result<String> {
    run(&["capture-pane", "-p", "-t", id])
}

// Deliberately conservative. Unknown prompts and drafts stay in the queue.
fn idle(text: &str, y: usize, cmd: &str) -> bool {
    let mark = match cmd {
        "claude" => "❯",
        "codex" => "›",
        _ => return false,
    };
    let lines: Vec<_> = text.lines().collect();
    let Some(line) = lines.get(y) else {
        return false;
    };
    if !matches!(
        crate::status::detect(cmd, text).0,
        crate::status::Status::Idle | crate::status::Status::Done
    ) {
        return false;
    }
    if line.trim() != mark {
        return false;
    }
    !lines.iter().rev().take(14).any(|s| {
        let lower = s.to_lowercase();
        [
            "esc to interrupt",
            "esc to cancel",
            "esc to stop",
            "esc to abort",
            "ctrl+c to interrupt",
            "allow this",
            "do you want to proceed",
        ]
        .iter()
        .any(|k| lower.contains(k))
    })
}

fn verify(p: &Pane) -> Result<()> {
    let current = panes()?;
    let mut matches = current.iter().filter(|v| v.id == p.id);
    if matches.next() != Some(p) || matches.next().is_some() || p.blocked {
        return Err("窗格已变化、被共享、处于复制模式、禁止输入或开启了同步输入".into());
    }
    Ok(())
}

pub fn deliver(
    session: &str,
    target: &Binding,
    id: &str,
    body: &str,
    submit: bool,
    before: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let p = &lookup(session, &target.pane)?;
    if &binding(p)? != target {
        return Err("进程、目录或窗格身份变化，请核对后 recover".into());
    }
    if !matches!(p.cmd.as_str(), "claude" | "codex") {
        return Err("仅向前台进程为 claude 或 codex 的窗格填入草稿".into());
    }
    verify(p)?;
    let snapshot = screen(&p.id)?;
    if !idle(&snapshot, p.cursor, &p.cmd) {
        return Err("无法确认输入框空闲，请清空草稿或直接从 inbox 读取".into());
    }
    // Only a fixed single-line notification is typed automatically. The recipient
    // fetches the actual body from tmux, preserving whitespace and arbitrary text.
    let note = format!(
        "请执行 tmux-agent read {id} 查看任务，完成后用 tmux-agent reply {id} '结果' 回复。"
    );
    let preview = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if submit {
        note
    } else {
        format!(
            "{note} 任务预览「{}」",
            preview.chars().take(300).collect::<String>()
        )
    };
    thread::sleep(Duration::from_millis(100));
    if screen(&p.id)? != snapshot {
        return Err("输入区正在变化".into());
    }
    verify(p)?;
    if &binding(p)? != target {
        return Err("目标已变化".into());
    }
    before()?;
    run(&["send-keys", "-t", &p.id, "-l", "--", &text])?;
    if submit {
        thread::sleep(Duration::from_millis(350));
        let after = &lookup(session, &p.id)?;
        if after.session != p.session || after.cmd != p.cmd {
            return Err("前台进程变化，未按回车".into());
        }
        let shown = screen(&p.id)?;
        let joined = shown
            .lines()
            .skip(p.cursor)
            .take(after.cursor.saturating_sub(p.cursor) + 1)
            .map(str::trim)
            .collect::<String>();
        let squash = |s: &str| s.split_whitespace().collect::<String>();
        let expected = format!("{}{}", if p.cmd == "claude" { "❯" } else { "›" }, text);
        if squash(&joined) != squash(&expected) {
            return Err("无法核对完整输入，未按回车，请手动检查草稿".into());
        }
        verify(after)?;
        if &binding(after)? != target || screen(&p.id)? != shown {
            return Err("输入区已变化，未按回车".into());
        }
        run(&["send-keys", "-t", &p.id, "Enter"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_checks() {
        assert!(idle("test\n❯ ", 1, "claude"));
        assert!(idle("›", 0, "codex"));
        for s in [
            "› draft",
            "›\nesc to interrupt",
            "›\nEsc to cancel",
            "❯",
            "› placeholder",
            "",
        ] {
            assert!(!idle(s, 0, "codex"))
        }
        assert!(!idle("›", 0, "bash"));
    }
    #[test]
    fn parse_and_route() {
        let me = parse("$1:%1:2.1:0:0:0:0:3:bash").unwrap();
        let other = parse("$1:%2:2.2:0:0:1:0:4:claude").unwrap();
        assert!(other.blocked);
        let mut third = other.clone();
        third.id = "%3".into();
        let ctx = Context {
            me: me.clone(),
            panes: vec![me, other, third],
        };
        assert!(ctx.resolve("claude").is_err());
        assert!(ctx.resolve("%1").is_err());
        assert_eq!(ctx.resolve("%2").unwrap().cmd, "claude");
    }
}
