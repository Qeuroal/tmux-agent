use crate::tmux::run;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

#[derive(PartialEq, Eq, Debug, Copy, Clone, Default)]
pub enum Status {
    #[default]
    Unknown,
    Working,
    Waiting,
    Done,
    Idle,
    Error,
}
impl Status {
    pub fn badge(self) -> (&'static str, &'static str) {
        match self {
            Self::Unknown => ("?", "Unknown"),
            Self::Working => ("●", "Working"),
            Self::Waiting => ("◉", "Waiting"),
            Self::Done => ("✓", "Done"),
            Self::Idle => ("○", "Idle"),
            Self::Error => ("×", "Error"),
        }
    }
}

static BUSY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)esc to (interrupt|cancel|stop|abort)|^working[.… ]*\(|ctrl\+c to interrupt")
        .unwrap()
});
static WAIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(would you like to (run|make|apply|allow|proceed)|press enter to confirm|do you want to (proceed|allow|make|create|edit|run)|enter to select|allow this action|是否允许|是否继续)").unwrap()
});
static FAILURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(api error:|error:|request failed:|stream disconnected|you.ve hit your usage limit)",
    )
    .unwrap()
});
static CODEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^([▸▹‣⏵▶▷] *)?(worked for|work completed in) +[0-9]").unwrap()
});
static CLAUDE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(cooked|baked|worked|sautéed|churned|brewed|cogitated|crunched|thought|simmered) for +[0-9]").unwrap()
});

pub fn detect(cmd: &str, text: &str) -> (Status, String) {
    let (prompt, done) = match cmd {
        "claude" => ('❯', &*CLAUDE),
        "codex" => ('›', &*CODEX),
        _ => return (Status::Unknown, String::new()),
    };
    let lines: Vec<_> = text.trim().lines().collect();
    let mut state = Status::Unknown;
    for (i, line) in lines.iter().enumerate().rev() {
        let line = line.trim();
        if line.starts_with(prompt) {
            if state == Status::Idle {
                break;
            }
            state = Status::Idle;
            continue;
        }
        if state == Status::Unknown && lines.len() - i > 18 {
            break;
        }
        let line = line.trim_start_matches(|c: char| " ─━•●✶✻✽✳✢✦✧✷✸✹✺✼✾✿❋⏺⚠■".contains(c));
        if WAIT.is_match(line) {
            state = Status::Waiting;
            break;
        }
        if BUSY.is_match(line) {
            state = Status::Working;
            break;
        }
        if FAILURE.is_match(line) {
            state = Status::Error;
            break;
        }
        if done.is_match(line) {
            let context = lines[i.saturating_sub(3)..=i].join("\n");
            return (
                Status::Done,
                format!("{:x}", Sha256::digest(format!("{cmd}\n{context}"))),
            );
        }
    }
    (state, String::new())
}
pub fn inspect(pane: &str, cmd: &str, mark: bool) -> Status {
    if !matches!(cmd, "codex" | "claude") {
        return Status::Unknown;
    }
    let Ok(screen) = run(&["capture-pane", "-p", "-t", pane]) else {
        return Status::Unknown;
    };
    let (state, key) = detect(cmd, &screen);
    if state != Status::Done {
        return state;
    }
    let opt = "@tmux-agents-seen";
    let viewed = if mark {
        run(&["set-option", "-p", "-t", pane, opt, &key]).is_ok()
    } else {
        run(&["show-options", "-pqv", "-t", pane, opt]).is_ok_and(|x| x == key)
    };
    if viewed {
        Status::Idle
    } else {
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signals() {
        for (cmd,s,want) in [
            ("codex","• Working (5s • esc to interrupt)\n› ",Status::Working),
            ("codex","Working (esc to interrupt)\nWould you like to run the following command?\n› 1. Yes",Status::Waiting),
            ("codex","─ Worked for 8s ─────\n› Ask anything",Status::Done),
            ("claude","✻ Cooked for 36s\n❯",Status::Done),
            ("claude","✻ Thinking… (esc to interrupt)",Status::Working),
            ("claude","Do you want to proceed?\n❯ 1. Yes",Status::Waiting),
            ("claude","API Error: 429",Status::Error),
            ("codex","■ Error: timeout\n›",Status::Error),
            ("claude","❯ Do you want to proceed?",Status::Idle),
            ("codex","Error: old\n› next\nok\n›",Status::Idle),
            ("other","Error:",Status::Unknown)]{assert_eq!(detect(cmd,s).0,want,"{s}")}
    }
    #[test]
    fn fingerprint() {
        for c in "▸▹‣⏵▶▷".chars() {
            let s = format!("answer\n{c} Worked for 3s");
            let key = detect("codex", &s).1;
            assert_eq!(key.len(), 64);
            assert_eq!(key, detect("codex", &format!("{s}\n› Ask\nfooter")).1);
            assert_ne!(key, detect("codex", &format!("other {s}")).1)
        }
    }
}
