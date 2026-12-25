mod bridge;
mod picker;
mod plugin;
mod schedule;
mod status;
mod store;
mod tmux;
use std::{
    collections::{HashMap, HashSet},
    env,
    io::{self as stdio, IsTerminal, Read, Write},
    os::unix::process::CommandExt,
    process::Command,
    thread,
    time::Duration,
};
use store::*;
use tmux::Context;

type Result<T> = std::result::Result<T, String>;
const HELP: &str = "tmux-agent 0.2
  ls | jobs | inbox | outbox         列出窗格、任务、收件箱、发件箱
  ask %2 [--queue|--submit] 正文      默认只填入草稿
  flow [--auto] [--after=秒] [--timeout=秒] [--no-start] 路线 任务 :: 后续指令
  flow %2,%3>%1 分别审查 :: 综合结论  面板按 : 后输入，Shell 请给路线加单引号
  read ID | wait ID [秒]              查看任务或等待单步结果
  result ID [秒]                    等待流程并返回最后一阶段的全部回复
  reply ID 正文                       显式回复，推进下一阶段
  retry ID | deliver ID [--submit]   重新排队或手动投递
  cancel ID | done ID                取消整条流程或清理流程
  daemon start|stop|status | tick     调度器管理或单次调度
  recover %旧=%新 ...                 重建后按原角色绑定已有窗格
  save 名称 %窗格 原生会话ID           保存 Claude 或 Codex 书签
  sessions | resume 名称 | forget 名称              列出书签或从当前 Shell 恢复
  ui [目标]                           协作面板，Enter 写任务，Tab 切换，: 命令
ID 支持唯一的末 4 位或更长后缀。CLI 正文可用 - 从标准输入读取。";

const MAX_BODY: usize = 16384;

fn validate(text: &str) -> Result<()> {
    if text.trim().is_empty()
        || text.len() > MAX_BODY
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err("正文应为 1 到 16384 字节，且不含终端控制码".into());
    }
    Ok(())
}
fn body(words: &[String], interactive: bool) -> Result<String> {
    let mut s = String::new();
    if !interactive && words == ["-"] {
        io(stdio::stdin()
            .take(MAX_BODY as u64 + 1)
            .read_to_string(&mut s))?;
    } else {
        s = words.join(" ")
    }
    validate(&s)?;
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

fn agent(p: &tmux::Pane) -> Result<Binding> {
    if !matches!(p.cmd.as_str(), "claude" | "codex") {
        return Err(format!(
            "{} 前台不是 claude 或 codex，请用 ask --queue 手动交接",
            p.id
        ));
    }
    tmux::binding(p)
}
fn resolve(c: &Context, target: &str) -> Result<Binding> {
    let mut matches = c.panes.iter().filter(|p| p.id == target || p.cmd == target);
    let p = matches
        .next()
        .ok_or_else(|| format!("当前会话找不到 {target}"))?;
    if matches.next().is_some() {
        return Err("同名目标，请改用 %ID".into());
    }
    agent(p)
}
fn queue(c: &Context, d: &mut Data, args: &[String], ui: bool) -> Result<(String, bool)> {
    let (mut auto, mut hold, mut after, mut timeout) = (false, false, 0, 1800);
    let mut rest = args;
    while let Some((k, tail)) = rest.split_first() {
        if k == "--auto" {
            auto = true
        } else if k == "--no-start" {
            hold = true
        } else if let Some(x) = k.strip_prefix("--after=") {
            after = x.parse::<u64>().map_err(|_| "延迟秒数无效")?
        } else if let Some(x) = k.strip_prefix("--timeout=") {
            timeout = x.parse::<u64>().map_err(|_| "超时秒数无效")?
        } else {
            break;
        }
        rest = tail;
    }
    if timeout == 0 || timeout > 2592000 || after > 2592000 {
        return Err("超时和延迟最多 30 天，超时须大于零".into());
    }
    let (route, words) = rest.split_first().ok_or("缺少路线")?;
    let text = body(words, ui)?;
    let mut prompts: Vec<String> = text.split("::").map(|s| s.trim().to_owned()).collect();
    let stages: Vec<_> = route.split('>').collect();
    if stages.len() > 32 {
        return Err("流程最多 32 个阶段".into());
    }
    if prompts.len() == 1 {
        prompts.resize(
            stages.len(),
            "根据上一步回复继续原始任务，核对结果并回复。".into(),
        )
    }
    if prompts.len() != stages.len() || prompts.iter().any(String::is_empty) {
        return Err("每阶段一段指令，用 :: 分隔；也可只提供总任务".into());
    }
    let mut jobs = Vec::new();
    for (stage, targets) in stages.iter().enumerate() {
        let mut used = HashSet::new();
        for name in targets.split(',') {
            if jobs.len() >= 32 {
                return Err("单次流程最多 32 个任务".into());
            }
            let target = resolve(c, name)?;
            if !used.insert(target.pane.clone()) {
                return Err("同一阶段不能重复同一窗格".into());
            }
            jobs.push(Job {
                id: d.id(),
                stage,
                target,
                state: State::Queued,
                reply: None,
                reason: String::new(),
                attempts: 0,
                next: now() + after,
                since: now(),
            });
        }
    }
    let id = jobs[0].id.clone();
    d.flows.push(Flow {
        id: id.clone(),
        owner: c.me.id.clone(),
        prompts,
        auto,
        timeout,
        jobs,
    });
    Ok((id, hold))
}

fn show(d: &Data, c: &Context, mode: &str) {
    for flow in &d.flows {
        for j in &flow.jobs {
            if (mode == "inbox" && j.target.pane != c.me.id)
                || (mode == "outbox" && flow.owner != c.me.id)
            {
                continue;
            }
            let reason = if j.state == State::Queued && !flow.ready(j.stage) {
                "等待上游".to_string()
            } else if j.state == State::Queued && j.next > now() {
                format!("{} {}s", j.reason, j.next.saturating_sub(now()))
            } else {
                j.reason.clone()
            };
            println!(
                "{}  #{} {} → {} {}  {:?} {}  {}",
                j.id,
                j.stage + 1,
                flow.owner,
                j.target.pane,
                j.target.command,
                j.state,
                reason,
                flow.prompts[j.stage]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(40)
                    .collect::<String>()
            );
        }
    }
}
fn recover(d: &mut Data, s: &Store, c: &Context, args: &[String]) -> Result<()> {
    let fresh = d.epoch != s.epoch;
    let mut map = HashMap::new();
    let mut seen = HashSet::new();
    for arg in args {
        let (src, dst) = arg.split_once('=').ok_or("使用 %旧=%新")?;
        if !src.starts_with('%')
            || !dst.starts_with('%')
            || !seen.insert(dst)
            || map.insert(src, dst).is_some()
        {
            return Err("映射须为一对一 %旧=%新".into());
        }
        if !d
            .flows
            .iter()
            .any(|f| f.owner == src || f.jobs.iter().any(|j| j.pending() && j.target.pane == src))
        {
            return Err(format!("没有可映射的旧窗格 {src}"));
        }
        tmux::lookup(&s.session, dst)?;
    }
    if !fresh && map.is_empty() {
        return Err("缺少窗格映射".into());
    }
    // Unchanged roles are implicit identity mappings. Reserve their destinations too.
    if !fresh {
        for flow in d.flows.iter().filter(|flow| flow.active()) {
            let targets = flow
                .jobs
                .iter()
                .filter(|j| j.pending())
                .map(|j| &j.target.pane);
            for pane in std::iter::once(&flow.owner).chain(targets) {
                if !map.contains_key(pane.as_str()) && seen.contains(pane.as_str()) {
                    return Err(format!("恢复后会与未映射的窗格 {pane} 冲突"));
                }
            }
        }
    }
    for flow in &mut d.flows {
        if fresh && flow.active() && !map.contains_key(flow.owner.as_str()) {
            return Err(format!("请显式映射发起窗格 {}", flow.owner));
        }
        if let Some(dst) = map.get(flow.owner.as_str()) {
            flow.owner = dst.to_string()
        } else if fresh {
            flow.owner = c.me.id.clone()
        }
        for j in &mut flow.jobs {
            if !j.pending() {
                continue;
            }
            let src = j.target.pane.clone();
            if let Some(dst) = map.get(src.as_str()) {
                let b = tmux::binding(&tmux::lookup(&s.session, dst)?)?;
                if b.command != j.target.command || b.cwd != j.target.cwd {
                    return Err(format!(
                        "{} 需要相同程序 {} 与目录 {}",
                        src, j.target.command, j.target.cwd
                    ));
                }
                j.target = b;
                if !matches!(j.state, State::Queued | State::Manual) {
                    j.change(State::Review, "恢复前可能已投递，确认后补交回复或 retry")
                }
            } else if fresh {
                return Err(format!("请映射未完成窗格 {src}"));
            }
        }
    }
    d.epoch = s.epoch.clone();
    d.enabled = false;
    println!("已恢复任务。核对 jobs 后运行 daemon start");
    Ok(())
}
fn resume_args(provider: &str, id: &str) -> Result<Vec<String>> {
    if id.len() < 4
        || id.len() > 160
        || id.starts_with('-')
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err("请输入确切的原生会话 ID".into());
    }
    let flag = match provider {
        "claude" => "--resume",
        "codex" => "resume",
        _ => return Err("不支持的程序".into()),
    };
    Ok(vec![flag.into(), id.into()])
}

fn wait(s: &Store, c: &Context, key: &str, timeout: u64, entire: bool) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        // A concurrent sender may hold the lock longer than the caller's
        // timeout. In that case read its last atomic snapshot without edits.
        let d = match s.lock("state.lock", false) {
            Ok(_lock) => schedule::load_locked(s)?,
            Err(_) => s.load()?,
        };
        s.check(&d)?;
        let (f, i) = d.find(key)?;
        let flow = &d.flows[f];
        let j = &flow.jobs[i];
        if c.me.id != flow.owner {
            return Err("请从发起窗格等待".into());
        }
        let relevant = |x: &&Job| entire || x.id == j.id;
        if let Some(blocked) = flow
            .jobs
            .iter()
            .filter(relevant)
            .find(|x| matches!(x.state, State::Cancelled | State::TimedOut | State::Review))
        {
            return Err(format!(
                "{} {:?} {}",
                blocked.id, blocked.state, blocked.reason
            ));
        }
        if flow
            .jobs
            .iter()
            .filter(relevant)
            .all(|x| x.state == State::Done)
        {
            let answers: Vec<_> = flow
                .jobs
                .iter()
                .filter(relevant)
                .filter(|x| !entire || x.stage + 1 == flow.prompts.len())
                .collect();
            for task in &answers {
                if answers.len() > 1 {
                    println!("{} ({})", task.target.pane, task.id)
                }
                println!("{}", task.reply.as_deref().ok_or("回复丢失")?);
            }
            return Ok(());
        }
        if start.elapsed().as_secs() >= timeout {
            return Err("等待超时，任务仍保留".into());
        }
        thread::sleep(Duration::from_millis(500))
    }
}
fn execute(args: &[String], interactive: bool) -> Result<()> {
    dispatch(args, interactive, |id| println!("{id}"))
}

fn dispatch(args: &[String], interactive: bool, created: impl FnOnce(&str)) -> Result<()> {
    let Some((op, tail)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    let cmd = op.as_str();
    if matches!(cmd, "help" | "?" | "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    let c = Context::current()?;
    if cmd == "ls" {
        for p in &c.panes {
            println!(
                "{} {:<6} {:<7} {}",
                if p.id == c.me.id { "●" } else { " " },
                p.id,
                p.position,
                p.cmd.escape_debug()
            )
        }
        return Ok(());
    }
    let s = Store::open(&c.me.session)?;
    if let ("daemon", [action]) = (cmd, tail) {
        return schedule::daemon(&s, action);
    }
    if let ("wait" | "result", [id, rest @ ..]) = (cmd, tail) {
        if rest.len() > 1 {
            return Err(format!("{cmd} ID [秒]"));
        }
        return wait(
            &s,
            &c,
            id,
            rest.first()
                .map(|x| x.parse())
                .transpose()
                .map_err(|_| "秒数无效")?
                .unwrap_or(120),
            cmd == "result",
        );
    }
    let lock = s.lock("state.lock", true)?;
    let mut d = schedule::load_locked(&s)?;
    match (cmd, tail) {
        ("jobs", []) => {
            println!(
                "{}  {}",
                if schedule::running(&s)? {
                    "running"
                } else {
                    "stopped"
                },
                s.dir.display()
            );
            if s.epoch != d.epoch {
                println!("会话已变化，需要 recover")
            }
            show(&d, &c, cmd);
            return Ok(());
        }
        ("sessions", []) => {
            for (name, (b, id)) in d.bookmarks {
                println!("{name}  {}  {}  {}", b.command, id, b.cwd)
            }
            return Ok(());
        }
        ("resume", [name]) if !interactive => {
            let (b, id) = d.bookmarks.get(name).ok_or("书签不存在")?;
            let argv = resume_args(&b.command, id)?;
            drop(lock);
            return Err(Command::new(&b.command)
                .args(argv)
                .current_dir(&b.cwd)
                .exec()
                .to_string());
        }
        ("recover", args) => {
            recover(&mut d, &s, &c, args)?;
            return s.save(&d);
        }
        _ => s.check(&d)?,
    }
    match (cmd, tail) {
        ("tick", []) => return schedule::tick(&s, &mut d),
        ("inbox" | "outbox", []) => {
            show(&d, &c, cmd);
            return Ok(());
        }
        ("forget", [name]) => {
            d.bookmarks.remove(name).ok_or("书签不存在")?;
        }
        ("save", [name, pane, id]) => {
            validate(name)?;
            let b = resolve(&c, pane)?;
            resume_args(&b.command, id)?;
            d.bookmarks.insert(name.clone(), (b, id.clone()));
        }
        ("flow", args) => {
            let (id, hold) = queue(&c, &mut d, args, interactive)?;
            s.save(&d)?;
            drop(lock);
            created(&id);
            if !hold {
                schedule::daemon(&s, "start")?
            }
            return Ok(());
        }
        ("ask", [dest, rest @ ..]) => {
            let (mode, words) = match rest {
                [flag, words @ ..] if matches!(flag.as_str(), "--queue" | "--submit" | "--") => {
                    (flag.as_str(), words)
                }
                [flag, ..] if flag.starts_with("--") => return Err("未知参数".into()),
                _ => ("", rest),
            };
            let p = c.resolve(dest)?;
            let target = if mode == "--queue" {
                tmux::binding(p)?
            } else {
                agent(p)?
            };
            let text = body(words, interactive)?;
            let id = d.id();
            let auto = mode == "--submit";
            let job = Job {
                id: id.clone(),
                stage: 0,
                target,
                state: State::Manual,
                reply: None,
                reason: "收件箱".into(),
                attempts: 0,
                next: now(),
                since: now(),
            };
            let f = d.flows.len();
            d.flows.push(Flow {
                id: id.clone(),
                owner: c.me.id.clone(),
                prompts: vec![text],
                auto,
                timeout: 1800,
                jobs: vec![job],
            });
            s.save(&d)?;
            created(&id);
            if mode != "--queue" {
                return schedule::send(&s, &mut d, f, 0, auto);
            }
            return Ok(());
        }
        ("reply" | "read" | "retry" | "cancel" | "done" | "deliver", [key, rest @ ..]) => {
            let (f, i) = d.find(key)?;
            let flow = &mut d.flows[f];
            let owner = flow.owner == c.me.id;
            let ready = flow.ready(flow.jobs[i].stage);
            let j = &flow.jobs[i];
            let target = j.target.pane == c.me.id;
            match (cmd, rest) {
                ("read", []) if owner || (target && ready) => {
                    println!(
                        "{} → {}\n{}",
                        flow.owner,
                        j.target.pane,
                        flow.prompt(j.stage)
                    );
                    if let Some(a) = &j.reply {
                        println!("\n回复\n{a}")
                    }
                    return Ok(());
                }
                ("reply", words) if target && ready && j.can_reply() => {
                    let b = tmux::binding(&c.me)?;
                    if b.pid != j.target.pid || b.cwd != j.target.cwd {
                        return Err("接收窗格已变化，需要 recover".into());
                    }
                    let j = &mut flow.jobs[i];
                    j.reply = Some(body(words, interactive)?);
                    j.change(State::Done, "已回复");
                }
                ("cancel", []) if owner => {
                    for j in &mut flow.jobs {
                        if j.pending() {
                            j.change(State::Cancelled, "仅停止调度，不中断正在运行的 CLI")
                        }
                    }
                }
                ("done", []) if owner && (!flow.active() || flow.jobs.len() == 1) => {
                    d.flows.remove(f);
                }
                ("retry", []) if owner && j.pending() && ready => {
                    let j = &mut flow.jobs[i];
                    j.change(State::Queued, "人工重试");
                    j.next = now();
                    j.attempts = 0;
                }
                ("deliver", flags)
                    if owner
                        && ready
                        && j.pending()
                        && (flags.is_empty() || flags == ["--submit"]) =>
                {
                    return schedule::send(&s, &mut d, f, i, !flags.is_empty())
                }
                _ => return Err("检查来源窗格、依赖、状态和参数。未完成的流程须先 cancel".into()),
            }
        }
        _ => return Err("未知命令或参数错误，输入 help 查看用法".into()),
    }
    s.save(&d)
}

fn ui(target: Option<&String>, color: bool) -> Result<()> {
    if stdio::stdin().is_terminal() && stdio::stdout().is_terminal() {
        bridge::open(target, color)
    } else {
        console(target)
    }
}

fn console(target: Option<&String>) -> Result<()> {
    println!("tmux-agent   命令模式   ? 帮助   q 返回");
    execute(&["ls".into()], true)?;
    execute(&["jobs".into()], true)?;
    if let Some(t) = target {
        println!("选择了 {t}，输入 send 内容 或 flow {t} 任务")
    }
    loop {
        print!("› ");
        io(stdio::stdout().flush())?;
        let mut line = String::new();
        if io(stdio::stdin().read_line(&mut line))? == 0
            || matches!(line.trim(), "q" | "quit" | "exit")
        {
            break;
        }
        let mut args: Vec<_> = line.split_whitespace().map(String::from).collect();
        if args.is_empty() {
            continue;
        }
        if args[0] == "send" {
            if let Some(t) = target {
                args[0] = "ask".into();
                args.insert(1, t.clone())
            } else {
                println!("请先从列表选中窗格按 b，或使用 ask %ID 正文");
                continue;
            }
        }
        if let Err(e) = execute(&args, true) {
            eprintln!("{e}")
        }
    }
    Ok(())
}
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let result = match args.as_slice() {
        [cmd] if cmd == "--version" || cmd == "-V" => {
            println!("tmux-agent {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [cmd] if cmd == "plugin" => plugin::configure(),
        [cmd, client, current, rest @ ..] if cmd == "--tmux" => {
            plugin::action(client, current, rest)
        }
        [cmd, session, epoch] if cmd == "--worker" => schedule::worker(session, epoch),
        [cmd, rest @ ..] if cmd == "ui" => ui(rest.first(), true),
        _ => execute(&args, false),
    };
    if let Err(e) = result {
        eprintln!("tmux-agent: {e}");
        std::process::exit(1)
    }
}
