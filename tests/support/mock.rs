// A standalone executable built for the tests. It never opens the user's socket.
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};
fn read(file: &str) -> String {
    fs::read_to_string(file).unwrap_or_default()
}
fn append(file: &str, line: &str) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(f, "{line}").unwrap();
}
fn main() {
    let mut args = env::args();
    let executable = args.next().unwrap();
    let name = Path::new(&executable)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let a = args.collect::<Vec<_>>();
    if name != "tmux" {
        println!(
            "{} {} {}",
            name,
            a.join(" "),
            env::current_dir().unwrap().display()
        );
        return;
    }
    let dir = env::var("TEST_PANES").unwrap();
    env::set_current_dir(&dir).unwrap();
    let target = a
        .iter()
        .position(|s| s == "-t")
        .map(|i| a[i + 1].as_str())
        .unwrap_or("");
    let screen = format!("screen{target}");
    match a[0].as_str() {
        "display-message" if target == "$1:" => {
            println!("$1\t{}\t111\t/server\tdemo", read("epoch"))
        }
        "display-message" => println!("{}\t{}", read(&format!("pid{target}")), dir),
        "list-panes" if a.last().unwrap().contains("pane_current_path") => {
            print!("{}", read("rows"))
        }
        "list-panes" => print!("{}", read("panes")),
        "capture-pane" => print!("{}", read(&screen)),
        "send-keys" => {
            let value = a.last().unwrap();
            if a.iter().any(|s| s == "-l") {
                assert!(!value.contains('\n'));
                let suffix = if Path::new("race").exists() {
                    "changed"
                } else {
                    ""
                };
                fs::write(&screen, format!("{}{value}{suffix}", read(&screen))).unwrap();
            } else {
                assert_eq!(value, "Enter")
            }
            append("keys", &format!("{target} {value}"));
        }
        "switch-client" | "bind-key" | "set-environment" => append("bindings", &a.join(" ")),
        "show-options" | "list-keys" => (),
        "source-file" => {
            let input = std::io::read_to_string(std::io::stdin()).unwrap();
            append("bindings", &input);
        }
        _ => panic!("unexpected tmux invocation: {a:?}"),
    }
}
