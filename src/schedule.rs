use crate::{store::*, tmux, Result};
use std::{
    collections::HashSet,
    env,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

// A handoff may have reached the terminal even when tmux failed. Persist the
// intention before touching the pane, never replay an ambiguous send on restart.
pub fn send(s: &Store, d: &mut Data, f: usize, i: usize, auto: bool) -> Result<()> {
    let target = d.flows[f].jobs[i].target.clone();
    let id = d.flows[f].jobs[i].id.clone();
    if d.flows
        .iter()
        .flat_map(|flow| &flow.jobs)
        .any(|j| j.target.pane == target.pane && j.id != id && j.occupies_pane())
    {
        return Err(format!(
            "{} 有未完成的交接。任务 {id} 已保留，请稍后 deliver",
            target.pane
        ));
    }
    let msg = d.flows[f].prompt(d.flows[f].jobs[i].stage);
    let result = tmux::deliver(&s.session, &target, &id, &msg, auto, || {
        d.flows[f].jobs[i].change(State::Sending, "投递中断时请人工核对");
        s.save(d)
    });
    let j = &mut d.flows[f].jobs[i];
    match &result {
        Ok(()) => j.change(
            if auto { State::Sent } else { State::Draft },
            if auto {
                "等待回复"
            } else {
                "请核对草稿并手动提交"
            },
        ),
        Err(e) if j.state == State::Sending => j.change(State::Review, e),
        Err(e) => {
            j.reason = e.clone();
            j.attempts = j.attempts.saturating_add(1);
            j.next = now() + (1 << j.attempts.min(5));
        }
    }
    s.save(d)?;
    result
}

// Under state.lock, Sending can only be an interrupted handoff. Refresh
// deadlines even for standalone asks without starting or dispatching a flow.
pub fn load_locked(s: &Store) -> Result<Data> {
    let mut d = s.load()?;
    if d.epoch != s.epoch {
        return Ok(d);
    }
    let old = now();
    let mut changed = false;
    for flow in &mut d.flows {
        for j in &mut flow.jobs {
            if j.state == State::Sending {
                j.change(State::Review, "上次发送被中断，请核查，不自动重发");
                changed = true
            }
            if matches!(j.state, State::Draft | State::Sent)
                && old.saturating_sub(j.since) >= flow.timeout
            {
                j.change(State::TimedOut, "回复超时，可补交回复、retry 或 cancel");
                changed = true;
            }
        }
    }
    if changed {
        s.save(&d)?
    }
    Ok(d)
}

pub fn tick(s: &Store, d: &mut Data) -> Result<()> {
    s.check(d)?;
    let old = now();
    let mut occupied: HashSet<_> = d
        .flows
        .iter()
        .flat_map(|flow| &flow.jobs)
        .filter(|j| j.occupies_pane())
        .map(|j| j.target.pane.clone())
        .collect();
    let mut ready = Vec::new();
    for (f, flow) in d.flows.iter().enumerate() {
        for (i, j) in flow.jobs.iter().enumerate() {
            if j.state != State::Queued || !flow.ready(j.stage) {
                continue;
            }
            // A scheduled task reserves nothing until due. A busy task keeps
            // its position during backoff so a later task cannot overtake it.
            if j.attempts == 0 && j.next > old {
                continue;
            }
            if occupied.insert(j.target.pane.clone()) && j.next <= old {
                ready.push((f, i, flow.auto))
            }
        }
    }
    for (f, i, auto) in ready.into_iter().take(8) {
        if let Err(e) = send(s, d, f, i, auto) {
            // Keep waiting for busy targets, but never hide storage errors.
            if d.flows[f].jobs[i].reason != e {
                return Err(e);
            }
        }
    }
    Ok(())
}

pub fn running(s: &Store) -> Result<bool> {
    s.worker_active()
}

pub fn worker(session: &str, epoch: &str) -> Result<()> {
    let s = Store::open(session)?;
    if s.epoch != epoch {
        return Err("会话已变化".into());
    }
    let _leader = s.lock("worker.lock", false)?;
    loop {
        {
            let current = Store::open(session)?;
            if current.epoch != s.epoch || current.dir != s.dir {
                return Ok(());
            }
            let _lock = s.lock("state.lock", true)?;
            let mut d = load_locked(&s)?;
            if !d.enabled {
                return Ok(());
            }
            tick(&s, &mut d)?;
        }
        thread::sleep(Duration::from_millis(1000))
    }
}

pub fn daemon(s: &Store, action: &str) -> Result<()> {
    let _guard = s.lock("state.lock", true)?;
    let mut d = load_locked(s)?;
    if action == "status" {
        println!(
            "{}  {}",
            if running(s)? { "running" } else { "stopped" },
            s.dir.display()
        );
        return Ok(());
    }
    s.check(&d)?;
    match action {
        "stop" => {
            d.enabled = false;
            s.save(&d)?;
            println!("停止请求已保存");
        }
        "start" => {
            d.enabled = true;
            s.save(&d)?;
            if running(s)? {
                eprintln!("running");
                return Ok(());
            }
            let mut cmd = Command::new(io(env::current_exe())?);
            cmd.args(["--worker", &s.session, &s.epoch])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .current_dir("/");
            // Only setsid runs between fork and exec. No worker inherits the popup TTY.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
            let mut child = io(cmd.spawn())?;
            for _ in 0..100 {
                if running(s)? {
                    eprintln!("running");
                    return Ok(());
                }
                if io(child.try_wait())?.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(30))
            }
            d.enabled = false;
            s.save(&d)?;
            return Err("后台进程启动失败，运行 tick 检查会话".into());
        }
        _ => return Err("daemon start | stop | status".into()),
    }
    Ok(())
}
