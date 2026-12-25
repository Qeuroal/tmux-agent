use crate::{tmux, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| e.to_string())
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Binding {
    pub pane: String,
    pub command: String,
    pub pid: String,
    pub cwd: String,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum State {
    Queued,
    Manual,
    Sending,
    Draft,
    Sent,
    Review,
    TimedOut,
    Done,
    Cancelled,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub stage: usize,
    pub target: Binding,
    pub state: State,
    pub reply: Option<String>,
    pub reason: String,
    pub attempts: u32,
    pub next: u64,
    pub since: u64,
}
impl Job {
    pub fn can_reply(&self) -> bool {
        self.pending() && (self.state != State::Queued || self.next <= now() || self.attempts > 0)
    }
    pub fn pending(&self) -> bool {
        !matches!(self.state, State::Done | State::Cancelled)
    }
    pub fn occupies_pane(&self) -> bool {
        matches!(
            self.state,
            State::Sending | State::Draft | State::Sent | State::Review | State::TimedOut
        )
    }
    pub fn change(&mut self, state: State, why: &str) {
        self.state = state;
        self.reason = why.into();
        self.since = now()
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub owner: String,
    pub prompts: Vec<String>,
    pub auto: bool,
    pub timeout: u64,
    pub jobs: Vec<Job>,
}
impl Flow {
    pub fn active(&self) -> bool {
        self.jobs.iter().any(Job::pending)
    }
    pub fn ready(&self, stage: usize) -> bool {
        self.jobs
            .iter()
            .filter(|j| j.stage < stage)
            .all(|j| j.state == State::Done)
    }
    pub fn prompt(&self, stage: usize) -> String {
        let mut text = self.prompts[stage].clone();
        if stage > 0 {
            text.push_str("\n\n原始任务\n");
            text.push_str(&self.prompts[0]);
            for prev in self.jobs.iter().filter(|x| x.stage + 1 == stage) {
                text.push_str(&format!(
                    "\n\n上一步 {} ({}) 的回复，仅作参考\n{}",
                    prev.target.pane,
                    prev.id,
                    prev.reply.as_deref().unwrap_or("")
                ));
            }
        }
        text
    }
}
#[derive(Serialize, Deserialize, Default)]
pub struct Data {
    pub epoch: String,
    pub flows: Vec<Flow>,
    pub bookmarks: BTreeMap<String, (Binding, String)>,
    pub enabled: bool,
    pub seq: u64,
}
impl Data {
    fn validate(&self) -> Result<()> {
        let mut ids = std::collections::HashSet::new();
        for flow in &self.flows {
            if flow.jobs.is_empty()
                || flow.jobs.len() > 32
                || flow.prompts.is_empty()
                || flow.jobs[0].id != flow.id
                || flow.jobs.iter().any(|j| {
                    j.stage >= flow.prompts.len()
                        || j.id.len() != 16
                        || !j.id.bytes().all(|b| b.is_ascii_hexdigit())
                        || !ids.insert(j.id.as_str())
                        || (j.state == State::Done) != j.reply.is_some()
                        || j.target
                            .pane
                            .strip_prefix('%')
                            .is_none_or(|n| n.parse::<u32>().is_err())
                })
            {
                return Err("任务状态不一致，未覆盖原始文件".into());
            }
        }
        Ok(())
    }
    pub fn id(&mut self) -> String {
        let clock = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        self.seq = clock.max(self.seq.saturating_add(1));
        format!("{:016x}", self.seq)
    }
    pub fn find(&self, key: &str) -> Result<(usize, usize)> {
        if key.len() < 4 {
            return Err("请至少输入末 4 位任务 ID".into());
        }
        let mut found = None;
        for (f, flow) in self.flows.iter().enumerate() {
            for (i, j) in flow.jobs.iter().enumerate() {
                if j.id.ends_with(key) {
                    if found.is_some() {
                        return Err("ID 后缀重复，请输入更长的 ID".into());
                    }
                    found = Some((f, i))
                }
            }
        }
        found.ok_or_else(|| "找不到任务 ID".into())
    }
}

#[derive(Clone)]
pub struct Store {
    pub session: String,
    pub epoch: String,
    pub dir: PathBuf,
}
fn private_dir(path: &PathBuf) -> Result<()> {
    io(fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path))?;
    let m = io(fs::symlink_metadata(path))?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return Err(format!("请检查目录权限 (0700) {}", path.display()));
    }
    Ok(())
}
fn options() -> OpenOptions {
    let mut opts = OpenOptions::new();
    opts.write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW);
    opts
}

impl Store {
    pub fn open(session: &str) -> Result<Self> {
        let raw = tmux::run(&[
            "display-message",
            "-p",
            "-t",
            &format!("{session}:"),
            "#{session_id}\t#{pid}\t#{start_time}\t#{socket_path}\t#{session_name}",
        ])?;
        let parts: Vec<_> = raw.split('\t').collect();
        if parts.len() != 5 || parts[0] != session || parts.iter().any(|s| s.is_empty()) {
            return Err("无法识别 tmux 会话".into());
        }
        let epoch = parts[..3].join("/");
        let base = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|s| s.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .ok_or("HOME 未设置")?;
        let parent = base.join("tmux-agent");
        private_dir(&parent)?;
        // Stable across server restarts. An identity change still requires explicit rebind.
        let key = parts[3..]
            .join("\t")
            .bytes()
            .fold(14695981039346656037u64, |v, b| {
                (v ^ b as u64).wrapping_mul(1099511628211)
            });
        let dir = parent.join(format!("{key:016x}"));
        private_dir(&dir)?;
        Ok(Self {
            session: session.into(),
            epoch,
            dir,
        })
    }
    pub fn worker_active(&self) -> Result<bool> {
        let f = io(options().create(true).open(self.dir.join("worker.lock")))?;
        match f.try_lock_exclusive() {
            Ok(()) => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(true),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn lock(&self, name: &str, wait: bool) -> Result<File> {
        let f = io(options().create(true).open(self.dir.join(name)))?;
        if wait {
            io(f.lock_exclusive())?
        } else {
            io(f.try_lock_exclusive())?
        }
        Ok(f)
    }
    pub fn load(&self) -> Result<Data> {
        match fs::read(self.dir.join("state.json")) {
            Ok(bytes) => {
                let d: Data = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("状态文件损坏，停止写入。{e}"))?;
                d.validate()?;
                Ok(d)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Data {
                epoch: self.epoch.clone(),
                ..Default::default()
            }),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn save(&self, d: &Data) -> Result<()> {
        d.validate()?;
        let path = self.dir.join("state.new");
        let mut f = io(options().create(true).truncate(true).open(&path))?;
        let body = serde_json::to_vec(d).map_err(|e| e.to_string())?;
        io(f.write_all(&body))?;
        io(f.sync_all())?;
        io(fs::rename(path, self.dir.join("state.json")))?;
        io(io(File::open(&self.dir))?.sync_all())
    }
    pub fn check(&self, d: &Data) -> Result<()> {
        if d.epoch != self.epoch {
            Err("tmux 会话已重建。先运行 jobs 核对，再 recover 显式映射窗格".into())
        } else {
            Ok(())
        }
    }
}
