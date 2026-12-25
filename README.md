# tmux-agent

在已有的 tmux 窗格里查找 Agent、查看输出、发送任务和等待结果。Rust 版将浮窗、命令行和后台调度放在同一个程序中。没有 Go 运行时或 Go 编译步骤。`agents.tmux` 是给 TPM 的启动脚本。

**使用已有窗格**。插件不会新建 tmux 会话、拆分窗格、调整布局或改变 Claude Code 和 Codex 的启动权限。浏览器可以跨会话跳转，任务只在发起方所在会话内流转。

## 安装

适用于 Linux、macOS 和 WSL。建议 tmux 3.5a 或更新版本。源码构建需要 Bash、make、C 链接器、Rust 1.85+ 与 Cargo。首次构建需要获取已锁定的依赖。

### 通过 TPM 加载

在 tmux 配置中，将以下声明放在 TPM 初始化命令之前。已有此行时无需重复添加。

```tmux
set -g @plugin 'Qeuroal/tmux-agent'
```

重新加载配置，按 Prefix I 安装插件。确认插件目录包含 `Cargo.toml`。首次加载 Rust 版或源码更新后，TPM 调用 `agents.tmux`，由插件在本地执行 `make build`，生成 `bin/tmux-agents`。浮窗、快捷键和协作面板可以直接使用。

TPM 显示下载成功后，插件仍需在本机编译。若本机已有最新构建，入口会直接加载，跳过工具链检查。插件不会下载预编译程序或自动安装系统依赖。

### 安装 Rust 和 Cargo

插件优先使用 tmux 进程已有的 `PATH`。找不到 `cargo` 或 `rustc` 时，才把 `~/.cargo/bin` 追加到搜索路径末尾。缺少工具或 Rust 低于 1.85 时，弹窗会显示安装建议。无法打开弹窗时，插件会尝试在状态栏显示摘要。

| 系统 | 安装命令 | Cargo 来源 |
| --- | --- | --- |
| Arch / Manjaro | `sudo pacman -S --needed make gcc rust cargo` | `cargo` 是由 `rust` 等包提供的安装目标 |
| Ubuntu / Debian | `sudo apt install build-essential rustc cargo` | 单独的 `cargo` 包 |
| Fedora | `sudo dnf install make gcc rust cargo` | 单独的 `cargo` 包 |
| macOS | 先用 `xcode-select --install` 安装命令行工具，再用 `brew install rust` | Homebrew 的 `rust` 包内含 `rustc` 和 `cargo` |

**只缺 Cargo 时**，Arch / Manjaro 可直接运行 `sudo pacman -S --needed cargo`。pacman 会解析提供该目标的软件包。Ubuntu / Debian 使用 `sudo apt install cargo`，Fedora 使用 `sudo dnf install cargo`。已通过 rustup 管理工具链时，可运行 `rustup component add cargo`。

**Rust 版本过低时**，先通过系统包管理器更新。若软件源版本仍低于 1.85，可安装 [rustup](https://rustup.rs/)，再运行 `rustup toolchain install stable --component cargo`。插件用 Cargo 构建源码，升级 Rust 本身不需要预先安装 Cargo。

安装后运行 `rustc --version && cargo --version`，确认两个命令都可用。若有多套工具链，请检查 tmux 的 `PATH` 是否优先找到所需版本。

自动构建的输出保存在插件目录的 `target/tmux-agent-build.log`，下次自动构建会覆盖该文件。解决问题后，在 tmux 中重新加载配置，或进入插件目录运行 `./agents.tmux` 重试。

### 可选的命令行安装

要让 Shell 或 Agent 运行 `tmux-agent read`、`tmux-agent reply` 等命令，在插件目录（通常为 `~/.tmux/plugins/tmux-agent`）执行以下命令。

```sh
make install
export PATH="$HOME/.local/bin:$PATH"
tmux-agent --version
```

`make install` 把同一程序安装为 `~/.local/bin/tmux-agent`，可通过 `PREFIX` 指定安装根目录。升级后重新执行一次。把 PATH 设置加到 Shell 配置中。旧窗格中的进程不会自动继承新的环境变量，可以先用浮窗收发。

### 独立使用源码包

直接在 tmux 配置中加载解压目录里的启动脚本，例如

```tmux
run-shell '~/projects/tmux-agent/agents.tmux'
```

同一插件只保留一种加载方式。要立即在现有服务器上启用当前目录的构建，可以在 tmux 内运行 `./agents.tmux`。

## 常用操作

Prefix 指当前 tmux 配置的前缀键。先按前缀，松开后再按下一个键。

| 按键 | 作用 |
| --- | --- |
| Prefix e | 浏览所有会话中的 Agent |
| Prefix E | 打开当前会话的协作面板 |
| Prefix [ / ] | 循环跳到上一个或下一个 Agent |
| j / k 或方向键 | 移动选择 |
| h / l，Z / z | 折叠或展开当前组、全部组 |
| / | 按会话、位置、窗格 ID、项目、标题或程序名查找 |
| b | 打开协作面板，预选同一会话中的目标窗格 |
| Enter | 跳转，或展开选中的组 |
| p / a / r | 切换预览、显示全部活动窗格、刷新列表 |
| ? / Esc / q | 查看快捷键、返回、退出。搜索时先按 Esc |

列表右侧根据原分屏比例展示会话或窗口，选择单个窗格时展示其终端快照。小于 48 列时只显示列表。预览保留颜色，过滤非样式终端指令。请注意共享屏幕时可能展示敏感内容。按 `a` 可找到以 node 或其他包装程序显示的 Agent。

### 第一次协作

假设同一会话里已有 Claude Code 和 Codex 两个窗格。

1. 在 Claude 窗格按 Prefix E。用 `↑ ↓` 或 `j k` 选中 Codex，按 `Enter`。
2. 输入「只读检查当前改动，列出可能的回归」，按 `Enter` 确认。面板会选中刚创建的任务。
3. 如果状态是「待提交」，按 `q` 退出，切到 Codex 窗格，核对草稿后按回车。如果只想放进收件箱，第一步选好目标后按 `i`。
4. 在接收窗格按 Prefix E，用 `Tab` 切到「最近任务」，选中任务后按 `Enter` 查看全文。按 `r` 输入回复，回车确认。发起方在任务详情里查看回复。

面板每秒刷新列表。宽度不足 66 列时只显示当前列表，按 `Tab` 切换。按 `?` 查看帮助，按 `Esc` 放弃输入或返回。除 Claude Code 和 Codex 外，其他窗格只使用收件箱。

在任一列表按 `:` 进入命令模式，可输入 `send 检查当前改动`、`jobs` 等原有命令。输入 `q` 并回车返回面板。

多阶段流程、并行审查、定时任务、自动提交与恢复见 [BRIDGE.md](BRIDGE.md)。

## 状态与隐私

打开列表时，插件约每秒分析一次 Claude Code 和 Codex 的可见文本。`● Working` 表示正在运行，`◉ Waiting` 表示等待确认，`✓ Done` 表示发现尚未查看的完成提示，`○ Idle` 表示空闲，`× Error` 表示发现错误，`? Unknown` 表示未能识别。状态是界面提示，任务完成必须显式回复。

在列表中按 Enter 跳转或进行受支持的滚动时，插件用 `@tmux-agents-seen` 记录完成提示及相邻文本的摘要。滚动检查通过 `@tmux-agents-scroll` 限制为每窗格每秒一次。插件不会自动启用鼠标。Prefix [ / ] 和普通预览不会将结果标为已读。纯浏览不会保存屏幕正文。任务、回复和书签会写入本机用户状态目录，详见协作说明。

## 可选 tmux 配置

在加载插件前设置。按键设为 `off` 可跳过绑定，重载不会撤销已经存在的旧按键。默认的 `[` 和 `]` 会覆盖 tmux 同名的复制和粘贴快捷键。

| 选项 | 默认值 | 可选值 |
| --- | --- | --- |
| @agents-key | e | tmux 键名或 off |
| @agents-bridge-key | E | tmux 键名或 off |
| @agents-prev-key | [ | tmux 键名或 off |
| @agents-next-key | ] | tmux 键名或 off |
| @agents-width | 85% | 正整数或百分比 |
| @agents-position | center | center / left / right |
| @agents-theme | catppuccin-macchiato | catppuccin-macchiato / default |
| @agents-preview | on | on / off |

## 开发与测试

- `make test` 运行启动脚本测试、Rust 单元测试和使用模拟 tmux 的集成测试，不访问个人 tmux 服务。
- `make live` 在私有套接字上启动独立的 tmux。两个 cat 副本模拟 Claude Code 和 Codex，验证同步输入保护、双向交接、后台自动提交、停止调度和布局保持。测试还会用临时终端验证面板收发、中文输入和命令模式切换。需要 UTF-8、PTY 和 Unix 套接字权限，不调用模型。
- `cargo fmt --check` 与 `cargo clippy --locked --all-targets -- -D warnings` 检查格式与静态警告。

主程序在 `src/main.rs`，窗格列表和预览在 `src/picker.rs`，状态识别在 `src/status.rs`，插件注册在 `src/plugin.rs`，tmux 操作在 `src/tmux.rs`，调度和持久化在 `src/schedule.rs` 与 `src/store.rs`。
