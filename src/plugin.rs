use crate::{picker, status, store::io, tmux::run, Result};
use std::{
    env,
    io::Write,
    process::{Command, Stdio},
};

fn option(key: &str, fallback: &str) -> Result<String> {
    let val = run(&["show-options", "-gqv", &format!("@agents-{key}")])?;
    Ok(if val.is_empty() { fallback.into() } else { val })
}

fn scroll_bindings(text: &str, cmd: &str) -> String {
    let mut out = String::new();
    let mut down = false;
    let hook = concat!(
        "if-shell -F '#{&&:#{m/r:^(codex|claude)$,#{b:pane_current_command}},",
        "#{!=:#{@tmux-agents-scroll},#{T:#{l:%s}}}}' ",
        r##"{ set-option -pF @tmux-agents-scroll "#{T:#{l:%s}}" ; "##,
        "run-shell -b 'CMD scroll #{q:#{b:pane_current_command}}' }"
    )
    .replace("CMD", cmd);
    for line in text.lines() {
        let Some((_, args)) = line.split_once("-T ") else {
            continue;
        };
        let mut parts = args.split_whitespace();
        let (Some(table), Some(key)) = (parts.next(), parts.next()) else {
            continue;
        };
        if table == "root" && key == "WheelDownPane" {
            down = true
        }
        let copy = matches!(table, "copy-mode" | "copy-mode-vi");
        let wheel = matches!(key, "WheelUpPane" | "WheelDownPane");
        if !(copy || table == "root" && wheel) {
            continue;
        }
        if line.contains("@tmux-agents-scroll") {
            // tmux retains the Go plugin's hook across a TPM update. Replace
            // only that command, keeping the user's scroll actions intact.
            if let Some(updated) = migrate_scroll_hook(line, &hook) {
                out.push_str(&updated);
                out.push('\n');
            }
            continue;
        }
        let action = parts.collect::<Vec<_>>().join(" ");
        let scroll = action.starts_with("send-keys -X ")
            && [
                "history-top",
                "history-bottom",
                "page-up",
                "page-down",
                "scroll-up",
                "scroll-down",
            ]
            .iter()
            .any(|s| action.ends_with(s));
        if wheel || scroll {
            out.push_str(&format!("{line} \\; {hook}\n"))
        }
    }
    if !down {
        out.push_str(&format!(
            "bind-key -T root WheelDownPane send-keys -M \\; {hook}\n"
        ))
    }
    out
}

fn migrate_scroll_hook(line: &str, hook: &str) -> Option<String> {
    let old = line.split(r" \; ").find(|part| {
        part.starts_with("if-shell -F ")
            && part.contains("@tmux-agents-scroll")
            && part.contains("TMUX_AGENTS_BIN")
            && part.contains("#{q:client_name} #{pane_id} scroll #{q:pane_current_command}")
            && !part.contains("--tmux")
    })?;
    Some(line.replacen(old, hook, 1))
}

pub fn configure() -> Result<()> {
    let width = option("width", "85%")?;
    let pos = option("position", "center")?;
    let theme = option("theme", "catppuccin-macchiato")?;
    let preview = option("preview", "on")?;
    let geometry = match pos.as_str() {
        "center" => "-h 70%",
        "left" => "-x 0 -y 0 -h 100%",
        "right" => "-x R -y 0 -h 100%",
        _ => return Err("invalid @agents-position".into()),
    };
    if !width
        .strip_suffix('%')
        .unwrap_or(&width)
        .parse::<u16>()
        .is_ok_and(|v| v > 0)
        || !matches!(theme.as_str(), "default" | "catppuccin-macchiato")
        || !matches!(preview.as_str(), "on" | "off")
    {
        return Err("invalid @agents-width/theme/preview".into());
    }
    let exe = io(env::current_exe())?;
    run(&[
        "set-environment",
        "-g",
        "TMUX_AGENTS_BIN",
        exe.to_str().ok_or("non-UTF8 binary path")?,
    ])?;
    let cmd = r##"exec "$TMUX_AGENTS_BIN" --tmux #{q:client_name} #{pane_id}"##;
    for (name, default, mode) in [
        ("key", "e", "open"),
        ("bridge-key", "E", "bridge"),
        ("prev-key", "[", "prev"),
        ("next-key", "]", "next"),
    ] {
        let key = option(name, default)?;
        if key == "off" {
            continue;
        }
        let script = if matches!(mode, "open" | "bridge") {
            format!("tmux display-popup -c #{{q:client_name}} -E {geometry} -w {width} '{cmd} {mode} {theme} {preview}'")
        } else {
            format!("{cmd} {mode}")
        };
        run(&["bind-key", "--", &key, "run-shell", &script])?;
    }
    let bindings = scroll_bindings(&run(&["list-keys"])?, cmd);
    if !bindings.is_empty() {
        let mut proc = io(Command::new("tmux")
            .args(["source-file", "-"])
            .stdin(Stdio::piped())
            .spawn())?;
        io(proc.stdin.take().unwrap().write_all(bindings.as_bytes()))?;
        if !io(proc.wait())?.success() {
            return Err("scroll binding failed".into());
        }
    }
    Ok(())
}
pub fn action(client: &str, current: &str, args: &[String]) -> Result<()> {
    let Some(mode) = args.first() else {
        return Err("missing action".into());
    };
    env::set_var("TMUX_AGENT_SOURCE_PANE", current);
    let row = match mode.as_str() {
        "scroll" => {
            if let Some(cmd) = args.get(1) {
                status::inspect(current, cmd, true);
            }
            return Ok(());
        }
        "bridge" => return crate::ui(None, args.get(1).is_none_or(|s| s != "default")),
        "open" => {
            let Some(row) = picker::select(
                args.get(1).is_none_or(|s| s != "default"),
                args.get(2).is_none_or(|s| s != "off"),
            )?
            else {
                return Ok(());
            };
            row
        }
        "prev" | "next" => picker::cycle(picker::rows(false)?, current, mode == "next")
            .ok_or("no agent panes found")?,
        _ => return Err("unknown action".into()),
    };
    run(&["switch-client", "-c", client, "-t", &row.target])?;
    if mode == "open" {
        status::inspect(&row.id, &row.cmd, true);
    }
    Ok(())
}
#[test]
fn scroll_keeps_bindings() {
    let src="bind-key -T root WheelUpPane send-keys -M\nbind-key -T copy-mode-vi C-u send-keys -X halfpage-up";
    let out = scroll_bindings(src, "test");
    assert_eq!(out.lines().count(), 3);
    assert!(scroll_bindings(&out, "test").is_empty())
}

#[test]
fn scroll_upgrade_preserves_custom_actions() {
    let legacy = concat!(
        r##"if-shell -F "#{@tmux-agents-scroll}" { "##,
        r##"run-shell -b 'exec "$TMUX_AGENTS_BIN" #{q:client_name} #{pane_id} scroll #{q:pane_current_command}' }"##
    );
    let bindings = [
        "bind-key -T root WheelDownPane send-keys -M",
        r"bind-key -T copy-mode-vi WheelUpPane select-pane \; send-keys -X -N 5 scroll-up",
        "bind-key -T copy-mode C-u send-keys -X halfpage-up",
    ];
    let mut input = String::new();
    for binding in bindings {
        input.push_str(&format!(
            "{binding} \\; {legacy} \\; display-message keep\n"
        ));
    }
    input.push_str("bind-key -T root WheelUpPane display-message @tmux-agents-scroll\n");
    let output = scroll_bindings(&input, "agent --tmux");
    assert_eq!(output.lines().count(), bindings.len());
    for (line, binding) in output.lines().zip(bindings) {
        assert!(line.starts_with(binding));
        assert!(line.ends_with(r"\; display-message keep"));
        assert_eq!(line.matches("agent --tmux scroll").count(), 1);
        assert!(!line.contains(legacy));
    }
    assert!(scroll_bindings(&output, "agent --tmux").is_empty());
}
