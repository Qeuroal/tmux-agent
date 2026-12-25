use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
const BIN: &str = env!("CARGO_BIN_EXE_tmux-agent");
const PANES: &str = "$1:%1:1.1:0:0:0:0:0:claude
$1:%2:1.2:0:0:0:0:0:codex
$1:%3:2.1:0:0:0:0:0:codex
$1:%4:3.1:0:0:0:0:0:bash
$2:%5:1.1:0:0:0:0:0:claude";

struct Lab(PathBuf);
fn fixture() -> &'static Path {
    static BIN_PATH: OnceLock<PathBuf> = OnceLock::new();
    BIN_PATH.get_or_init(|| {
        let dir = env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join(format!("fake-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tmux");
        assert!(Command::new("rustc")
            .args(["--edition=2021", "tests/support/mock.rs", "-o"])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        for name in ["codex", "claude"] {
            std::os::unix::fs::symlink(&path, dir.join(name)).unwrap()
        }
        dir
    })
}
impl Lab {
    fn new() -> Self {
        let dir = fixture().join(thread::current().name().unwrap());
        fs::create_dir(&dir).unwrap();
        let l = Lab(dir);
        l.put("epoch", "100");
        l.put("panes", PANES);
        for n in 1..=5 {
            l.put(&format!("pid%{n}"), &format!("10{n}"))
        }
        l.put("screen%1", "❯ ");
        l.put("screen%2", "› ");
        l.put("screen%3", "› ");
        l
    }
    fn put(&self, name: &str, body: &str) {
        fs::write(self.0.join(name), body).unwrap()
    }
    fn keys(&self) -> String {
        fs::read_to_string(self.0.join("keys")).unwrap_or_default()
    }
    fn invoke(&self, from: &str, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("PATH", fixture())
            .env("TEST_PANES", &self.0)
            .env("XDG_STATE_HOME", &self.0)
            .env("TMUX_PANE", from)
            .env_remove("TMUX_AGENT_SOURCE_PANE")
            .env_remove("TMUX")
            .output()
            .unwrap()
    }
    fn cli(&self, from: &str, args: &[&str]) -> String {
        let o = self.invoke(from, args);
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap().trim().into()
    }
    fn fail(&self, from: &str, args: &[&str]) {
        assert!(!self.invoke(from, args).status.success(), "{args:?}")
    }
    fn cmd(&self, args: &[&str]) -> String {
        self.cli("%1", args)
    }
    fn path(&self) -> PathBuf {
        fs::read_dir(self.0.join("tmux-agent"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path()
            .join("state.json")
    }
    fn data(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }
    fn save(&self, d: &Value) {
        fs::write(self.path(), serde_json::to_vec(d).unwrap()).unwrap()
    }
    fn until(&self, test: impl Fn() -> bool) {
        let start = Instant::now();
        while !test() {
            assert!(
                start.elapsed() < Duration::from_secs(7),
                "timeout: {}",
                self.keys()
            );
            thread::sleep(Duration::from_millis(60));
        }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn plugin_and_switch() {
    let l = Lab::new();
    l.put("rows","%1\t$1:@1.%1\tclaude\tdev\t1\t1\tproject\tAlpha\n%2\t$1:@1.%2\tcodex\tdev\t1\t2\tproject\tBeta\n");
    l.cmd(&["plugin"]);
    l.cmd(&["--tmux", "client", "%1", "next"]);
    let log = fs::read_to_string(l.0.join("bindings")).unwrap();
    assert!(log.contains("switch-client -c client -t $1:@1.%2"));
    for key in ["e", "E", "[", "]"] {
        assert!(log.contains(&format!("bind-key -- {key} run-shell")))
    }
    assert!(!log.contains("new-session"));
}

#[test]
fn guarded_draft_and_reply() {
    let l = Lab::new();
    let text = "第一行\n第二行 $HOME ';' 🦀";
    let id = l.cmd(&["ask", "%2", text]);
    assert_eq!(id.len(), 16);
    assert_eq!(l.keys().lines().count(), 1);
    assert!(l.cli("%2", &["read", &id]).contains(text));
    l.fail("%3", &["reply", &id, "no"]);
    l.fail("%1", &["wait", &id, "0"]);
    l.cli("%2", &["reply", &id[12..], "OK"]);
    l.fail("%2", &["reply", &id, "duplicate"]);
    assert_eq!(l.cmd(&["wait", &id, "0"]), "OK");
    l.cmd(&["done", &id]);
    l.fail("%2", &["read", &id]);
}

#[test]
fn unsafe_targets() {
    let l = Lab::new();
    for p in ["%5", "%1", "%4", "codex"] {
        l.fail("%1", &["ask", p, "被拒绝"])
    }
    l.fail("%1", &["ask", "%2", "\x1b[H"]);
    for screen in ["› 草稿", "›\nEsc to interrupt", "$ "] {
        l.put("screen%2", screen);
        l.fail("%1", &["ask", "%2", "--submit", "不应输入"]);
    }
    l.put("screen%2", "› ");
    l.put("panes", &PANES.replace("%2:1.2:0:0:0", "%2:1.2:0:0:1"));
    l.fail("%1", &["ask", "%2", "--submit", "不应输入"]);
    assert!(l.keys().is_empty());
}

#[test]
fn parallel_join_and_context() {
    let l = Lab::new();
    let first = l.cmd(&[
        "flow",
        "--auto",
        "--no-start",
        "%2,%3>%1",
        "review :: summarize",
    ]);
    l.cmd(&["tick"]);
    let data = l.data();
    let jobs = &data["flows"][0]["jobs"];
    let second = jobs[1]["id"].as_str().unwrap();
    let last = jobs[2]["id"].as_str().unwrap();
    assert_eq!(l.keys().matches(" Enter").count(), 2);
    l.cli("%2", &["reply", &first, "result A"]);
    l.cmd(&["tick"]);
    assert!(!l.keys().contains(last));
    l.fail("%1", &["reply", last, "premature"]);
    l.cli("%3", &["reply", second, "result B"]);
    l.cmd(&["tick"]);
    let prompt = l.cmd(&["read", last]);
    for s in ["summarize", "result A", "result B"] {
        assert!(prompt.contains(s))
    }
    assert_eq!(l.keys().matches(" Enter").count(), 3);
    l.cmd(&["reply", last, "final answer"]);
    assert_eq!(l.cmd(&["result", &first, "0"]), "final answer");
}

#[test]
fn restart_is_not_replay() {
    let l = Lab::new();
    let id = l.cmd(&["flow", "--no-start", "%2", "recover"]);
    l.cmd(&["tick"]);
    let mut d = l.data();
    d["flows"][0]["jobs"][0]["state"] = "Sending".into();
    l.save(&d);
    l.put("screen%2", "› ");
    l.cmd(&["tick"]);
    l.cmd(&["tick"]);
    assert!(l.cmd(&["jobs"]).contains("Review"));
    assert_eq!(l.keys().lines().count(), 1);
    l.put("epoch", "200");
    l.fail("%1", &["tick"]);
    l.fail("%1", &["recover", "%2=%3"]);
    l.fail("%1", &["recover", "%1=%2", "%2=%1"]);
    l.cmd(&["recover", "%1=%1", "%2=%3"]);
    l.cmd(&["tick"]);
    assert_eq!(l.keys().lines().count(), 1);
    l.cli("%3", &["reply", &id, "recovered"]);
    assert_eq!(l.cmd(&["wait", &id, "0"]), "recovered");
}

#[test]
fn timed_out_lane_waits_for_resolution() {
    let l = Lab::new();
    let a = l.cmd(&["flow", "--no-start", "--timeout=1", "%2", "first"]);
    let b = l.cmd(&["flow", "--no-start", "%2", "second"]);
    l.cmd(&["tick"]);
    let mut d = l.data();
    d["flows"][0]["jobs"][0]["since"] = 0.into();
    l.save(&d);
    l.put("screen%2", "› ");
    l.cmd(&["tick"]);
    assert!(l.cmd(&["jobs"]).contains("TimedOut"));
    assert!(!l.keys().contains(&b));
    l.cmd(&["cancel", &a]);
    l.cmd(&["tick"]);
    assert!(l.keys().contains(&b));
}

#[test]
fn uncertain_submission_and_busy_backoff() {
    let l = Lab::new();
    l.put("race", "yes");
    l.put("screen%3", "› typed");
    l.cmd(&["flow", "--auto", "--no-start", "%2,%3", "test"]);
    l.cmd(&["tick"]);
    l.cmd(&["tick"]);
    assert_eq!(l.keys().lines().count(), 1);
    assert!(!l.keys().contains(" Enter"));
    let d = l.data();
    let j = &d["flows"][0]["jobs"];
    assert_eq!(j[0]["state"], "Review");
    assert_eq!(j[1]["state"], "Queued");
    assert!(j[1]["attempts"].as_u64().unwrap() >= 1);
}

#[test]
fn scheduled_worker_restart() {
    let l = Lab::new();
    let id = l.cmd(&["flow", "--after=3600", "%2", "sleep"]);
    l.cmd(&["daemon", "start"]);
    assert!(l.cmd(&["daemon", "status"]).starts_with("running"));
    l.cmd(&["daemon", "stop"]);
    l.until(|| l.cmd(&["daemon", "status"]).starts_with("stopped"));
    assert!(l.keys().is_empty());
    l.cmd(&["retry", &id]);
    l.cmd(&["daemon", "start"]);
    l.until(|| l.keys().contains(&id));
    l.cmd(&["daemon", "stop"]);
    l.until(|| l.cmd(&["daemon", "status"]).starts_with("stopped"));
    assert_eq!(l.keys().lines().count(), 1);
}

#[test]
fn native_resume_is_scoped() {
    let l = Lab::new();
    for (p, name, flag) in [("%1", "claude", "--resume"), ("%2", "codex", "resume")] {
        l.cmd(&["save", name, p, "abcd-1234"]);
        let out = l.cli("%4", &["resume", name]);
        assert!(out.starts_with(&format!("{name} {flag} abcd-1234 ")));
    }
    l.fail("%1", &["save", "bad", "%2", "--help"]);
}
#[test]
fn corrupted_state_is_preserved() {
    let l = Lab::new();
    l.cmd(&["ask", "%2", "--queue", "hello"]);
    fs::write(l.path(), "invalid").unwrap();
    l.fail("%1", &["tick"]);
    assert_eq!(fs::read_to_string(l.path()).unwrap(), "invalid");
}

#[test]
fn occupied_pane_and_delayed_task() {
    let l = Lab::new();
    let later = l.cmd(&["flow", "--no-start", "--after=900", "%2", "later"]);
    let first = l.cmd(&["flow", "--no-start", "%2", "now"]);
    l.cmd(&["tick"]);
    assert!(l.keys().contains(&first));
    assert!(!l.keys().contains(&later));
    l.put("screen%2", "› ");
    l.fail("%1", &["ask", "%2", "--submit", "second"]);
    assert_eq!(l.keys().lines().count(), 1);
    l.cmd(&["cancel", &first]);
    l.cmd(&["cancel", &later]);
}

#[test]
fn same_id_suffix_and_changed_identity() {
    let l = Lab::new();
    l.cmd(&["ask", "%2", "--queue", "A"]);
    l.cmd(&["ask", "%2", "--queue", "B"]);
    let mut d = l.data();
    for i in 0..2 {
        let id = Value::from(format!("{i:012x}abcd"));
        d["flows"][i]["id"] = id.clone();
        d["flows"][i]["jobs"][0]["id"] = id;
    }
    l.save(&d);
    l.fail("%1", &["read", "abcd"]);
    assert!(l.cmd(&["read", "1abcd"]).ends_with("B"));
    l.put("pid%2", "9999");
    l.fail("%2", &["reply", "1abcd", "other"]);
    l.fail("%1", &["deliver", "1abcd", "--submit"]);
    assert!(l.keys().is_empty());
}

#[test]
fn concurrent_replies_are_single_winner() {
    let l = Lab::new();
    let id = l.cmd(&["ask", "%2", "--queue", "hello"]);
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| l.invoke("%2", &["reply", &id, "A"]).status.success());
        let second = scope.spawn(|| l.invoke("%2", &["reply", &id, "B"]).status.success());
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(results.0, results.1);
    assert!(matches!(l.cmd(&["result", &id, "0"]).as_str(), "A" | "B"));
}

#[test]
fn recovery_preserves_distinct_active_roles() {
    let l = Lab::new();
    l.cmd(&["ask", "%2", "--queue", "first"]);
    l.cli("%4", &["ask", "%3", "--queue", "second"]);
    let before = l.data();
    for mapping in ["%1=%4", "%1=%2", "%2=%3"] {
        l.fail("%1", &["recover", mapping]);
        assert_eq!(l.data(), before);
    }
    l.cmd(&["recover", "%1=%4", "%4=%1"]);
    assert!(l.cmd(&["outbox"]).contains("second"));
}

#[test]
fn standalone_draft_expires_without_dispatching_other_jobs() {
    let l = Lab::new();
    let id = l.cmd(&["ask", "%2", "first"]);
    l.cmd(&["flow", "--no-start", "%3", "unrelated"]);
    let mut d = l.data();
    d["flows"][0]["jobs"][0]["since"] = 0.into();
    l.save(&d);
    let result = l.invoke("%1", &["result", &id, "0"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("TimedOut"));
    assert_eq!(l.data()["flows"][0]["jobs"][0]["state"], "TimedOut");
    assert_eq!(l.keys().lines().count(), 1);
    l.cli("%2", &["reply", &id, "late"]);
    assert_eq!(l.cmd(&["result", &id, "0"]), "late");
}

#[test]
fn result_reads_snapshot_during_another_send() {
    let l = Lab::new();
    let id = l.cmd(&["ask", "%2", "--queue", "first"]);
    l.cli("%2", &["reply", &id, "ready"]);
    let lock = fs::File::open(l.path().with_file_name("state.lock")).unwrap();
    thread::scope(|scope| {
        let guard = lock;
        fs2::FileExt::lock_exclusive(&guard).unwrap();
        let reader = scope.spawn(|| l.cmd(&["result", &id, "0"]));
        l.until(|| reader.is_finished());
        assert_eq!(reader.join().unwrap(), "ready");
    });
}
