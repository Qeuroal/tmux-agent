//! Optional isolated tmux test. No API credentials, agent processes or personal tmux sockets.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    thread,
    time::Duration,
};

struct Server(PathBuf);
impl Server {
    fn socket(&self) -> PathBuf {
        self.0.join("s")
    }
    fn tmux(&self) -> Command {
        let mut c = Command::new("tmux");
        c.env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env_remove("TMUX_AGENT_SOURCE_PANE")
            .arg("-S")
            .arg(self.socket())
            .args(["-f", "/dev/null", "-u"]);
        c
    }
    fn run(&self, argv: &[&str]) -> String {
        checked(self.tmux().args(argv).output().unwrap())
    }
}
fn checked(out: Output) -> String {
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.tmux().arg("kill-server").output();
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs AF_UNIX, a PTY, UTF-8 and tmux 3.5a+"]
fn existing_panes() {
    use std::os::unix::fs::DirBuilderExt;
    let tmp = std::env::temp_dir().join(format!("ta-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&tmp).unwrap();
    let s = Server(tmp);
    fs::copy("/bin/cat", s.0.join("codex")).unwrap();
    fs::copy("/bin/cat", s.0.join("claude")).unwrap();
    let meta = s.run(&[
        "new-session",
        "-d",
        "-P",
        "-F",
        "#{pane_id},#{pid},#{session_id}",
        "-x",
        "200",
        "-y",
        "40",
        "-s",
        "check",
        "-c",
        s.0.to_str().unwrap(),
        "printf '❯ '; exec ./claude",
    ]);
    let parts: Vec<_> = meta.split(',').collect();
    let origin = parts[0];
    let tmux_env = format!(
        "{},{},{}",
        s.socket().display(),
        parts[1],
        parts[2].trim_start_matches('$')
    );
    let dst = s.run(&[
        "split-window",
        "-v",
        "-d",
        "-P",
        "-F",
        "#{pane_id}",
        "-t",
        origin,
        "-c",
        s.0.to_str().unwrap(),
        "printf '› '; exec ./codex",
    ]);
    let cli = |from: &str, args: &[&str]| {
        checked(
            Command::new(env!("CARGO_BIN_EXE_tmux-agent"))
                .env("TMUX", &tmux_env)
                .env("TMUX_PANE", from)
                .env_remove("TMUX_AGENT_SOURCE_PANE")
                .env("XDG_STATE_HOME", &s.0)
                .args(args)
                .output()
                .unwrap(),
        )
    };
    let layout = || s.run(&["display-message", "-p", "-t", origin, "#{window_layout}"]);
    let before = layout();
    // A running tmux server keeps Go-era bindings across a TPM update.
    let legacy = concat!(
        "bind-key -T root WheelDownPane send-keys -M \\; ",
        "if-shell -F '#{&&:#{m/r:^(codex|claude)$,#{pane_current_command}},",
        "#{!=:#{@tmux-agents-scroll},#{T:#{l:%s}}}}' ",
        r##"{ set-option -pF @tmux-agents-scroll "#{T:#{l:%s}}" ; "##,
        r##"run-shell -b 'exec "$TMUX_AGENTS_BIN" #{q:client_name} #{pane_id} scroll #{q:pane_current_command}' }"##
    );
    let config = s.0.join("legacy.conf");
    fs::write(&config, legacy).unwrap();
    s.run(&["source-file", config.to_str().unwrap()]);
    cli(origin, &["plugin"]);
    let wheel = || s.run(&["list-keys", "-T", "root", "WheelDownPane"]);
    let migrated = wheel();
    assert!(migrated.contains("send-keys -M"), "{migrated}");
    assert!(
        migrated.contains("--tmux #{q:client_name} #{pane_id} scroll"),
        "{migrated}"
    );
    cli(origin, &["plugin"]);
    assert_eq!(wheel(), migrated);
    assert!(s
        .run(&["list-keys", "-T", "prefix", "E"])
        .contains("bridge"));
    let until = |test: &dyn Fn() -> bool| {
        for _ in 0..100 {
            if test() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("{}\n{}", cli(origin, &["ls"]), cli(origin, &["jobs"]));
    };
    until(&|| {
        let panes = cli(origin, &["ls"]);
        panes.contains("codex") && panes.contains("claude")
    });
    s.run(&["set-window-option", "-t", origin, "synchronize-panes", "on"]);
    let blocked = cli(origin, &["flow", "--no-start", &dst, "must stay queued"]);
    cli(origin, &["tick"]);
    assert!(cli(origin, &["jobs"]).contains("Queued"));
    for pane in [origin, dst.as_str()] {
        assert!(!s
            .run(&["capture-pane", "-p", "-t", pane])
            .contains(&blocked));
    }
    cli(origin, &["cancel", &blocked]);
    s.run(&[
        "set-window-option",
        "-t",
        origin,
        "synchronize-panes",
        "off",
    ]);
    let id = cli(origin, &["flow", "--no-start", &dst, "existing pane"]);
    cli(origin, &["tick"]);
    until(&|| s.run(&["capture-pane", "-p", "-t", &dst]).contains(&id));
    assert!(cli(origin, &["jobs"]).contains("Draft"));
    assert!(cli(&dst, &["read", &id]).contains("existing pane"));
    cli(&dst, &["reply", &id, "received"]);
    assert_eq!(cli(origin, &["result", &id, "1"]), "received");
    let reverse = cli(&dst, &["flow", "--auto", origin, "reverse task"]);
    until(&|| {
        cli(&dst, &["jobs"])
            .lines()
            .any(|line| line.starts_with(&reverse) && line.contains(" Sent "))
    });
    // Once Enter reaches the PTY, cat repeats the echoed notification.
    until(&|| {
        s.run(&["capture-pane", "-p", "-t", origin])
            .matches(&reverse)
            .count()
            == 4
    });
    cli(&dst, &["daemon", "stop"]);
    until(&|| cli(&dst, &["daemon", "status"]).starts_with("stopped"));
    assert!(cli(origin, &["read", &reverse]).contains("reverse task"));
    cli(origin, &["reply", &reverse, "confirmed"]);
    assert_eq!(cli(&dst, &["result", &reverse, "1"]), "confirmed");

    // A separate PTY stands in for the popup, using the same --tmux entry point.
    let panel = |from: &str| {
        s.run(&[
            "new-window",
            "-d",
            "-P",
            "-F",
            "#{pane_id}",
            "-e",
            &format!("XDG_STATE_HOME={}", s.0.display()),
            env!("CARGO_BIN_EXE_tmux-agent"),
            "--tmux",
            "test",
            from,
            "bridge",
            "catppuccin-macchiato",
            "on",
        ])
    };
    let screen = |id: &str| s.run(&["capture-pane", "-p", "-t", id]);
    let sender = panel(origin);
    until(&|| screen(&sender).contains("目标窗格"));
    s.run(&["resize-window", "-t", &sender, "-x", "90", "-y", "13"]);
    until(&|| screen(&sender).contains("最近任务") && screen(&sender).lines().count() == 13);
    eprintln!("{}", screen(&sender));
    s.run(&["send-keys", "-t", &sender, "i"]);
    until(&|| screen(&sender).contains("仅放入收件箱"));
    s.run(&["send-keys", "-t", &sender, "-l", "检查  界面"]);
    s.run(&["send-keys", "-t", &sender, "Enter"]);
    until(&|| screen(&sender).contains("已放入收件箱"));
    assert!(!screen(&dst).contains("检查"));
    let receiver = panel(&dst);
    until(&|| screen(&receiver).contains("检查  界面"));
    s.run(&["send-keys", "-t", &receiver, "Tab", "Enter", "r"]);
    until(&|| screen(&receiver).contains("回复任务"));
    s.run(&["send-keys", "-t", &receiver, "-l", "面板验证完成"]);
    s.run(&["send-keys", "-t", &receiver, "Enter"]);
    until(&|| screen(&receiver).contains("发起方可在任务详情中查看"));
    until(&|| {
        screen(&sender)
            .lines()
            .any(|l| l.contains("检查  界面") && l.contains("已回复"))
    });
    s.run(&["send-keys", "-t", &sender, "Enter"]);
    until(&|| screen(&sender).contains("面板验证完成"));
    s.run(&["send-keys", "-t", &sender, "q", ":"]);
    until(&|| screen(&sender).contains("输入 send"));
    s.run(&["send-keys", "-t", &sender, "q", "Enter"]);
    until(&|| screen(&sender).contains("协作面板"));
    for id in [&receiver, &sender] {
        s.run(&["send-keys", "-t", id, "q"]);
    }
    until(&|| {
        s.run(&["list-windows", "-F", "#{window_id}"])
            .lines()
            .count()
            == 1
    });
    assert_eq!(before, layout());
    assert_eq!(s.run(&["list-sessions", "-F", "#{session_name}"]), "check");
}
