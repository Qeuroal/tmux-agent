# tmux_agents

用 Bubble Tea 在 tmux 居中浮窗中搜索和切换 Agent. 浮窗占用当前客户端的输入焦点,
关闭后返回原布局. 插件不创建常驻 pane, 不安装 Agent hooks, 不启动后台服务.

## 安装

需要 Bash 和支持 display-popup 的 tmux. 已在 Linux x86_64 的 tmux 3.8a 上测试.
从源码构建需要 Go 1.24+ 和 make.

### TPM

```tmux
set -g @plugin 'Qeuroal/tmux-agent'
```

按 `Prefix + I` 安装. 首次加载时如果 `bin/tmux-agents` 不存在或源码比它新,
`agents.tmux` 会自动运行 `make`; 这需要 Go 和 make. 自动构建失败时, 在插件目录手动运行:

```bash
make -C ~/.tmux/plugins/tmux-agent
```

### 手动

在 tmux 配置中加入一行, 将路径换成实际插件目录. `agents.tmux` 同样会在需要时自动构建.

```tmux
run-shell '~/projects/tmux_agents/agents.tmux'
```

启用前请移除其他插件对相同按键的绑定, 或在加载前覆盖下表中的选项. OpenSessions 也可能使用 Prefix e.

## 操作

| 按键 | 功能 |
| --- | --- |
| Prefix e | 打开浮窗 |
| ? | 打开整页快捷键说明, 用 j/k 滚动, 按 ? 或 Esc 返回原列表 |
| Prefix [ 或 ] | 上一个或下一个 Agent, 每次跳转都要先按 Prefix |
| j / k 或上下键 | 在窗格和折叠的分组之间移动 |
| Z / z | 全部折叠 / 全部展开 |
| h / 左键 | 折叠当前窗口, 再按一次折叠会话 |
| l / 右键 | 展开当前分组 |
| / | 按命令名、目录名、会话名或编号搜索 |
| Enter | 跳转到选中的 pane 或展开分组 |
| Esc | 退出搜索, 再按关闭浮窗 |
| q | 关闭浮窗 |
| p | 开关右侧文本预览, 关闭时在项目名和状态之间显示 Agent 的窗格标题 |
| a | 在 Agent 和全部活动 pane 间切换 |
| r | 重新读取列表 |

默认覆盖 tmux 的复制和粘贴快捷键 `[`、`]`. 跳转按 tmux list-panes -a
返回的顺序循环. 识别依据是 pane_current_command, 包装成 node 或版本号的进程可能漏识别.
可按 a 找到此类 pane. 默认左侧按会话、窗口和窗格分层显示, 右侧显示所选 pane 的屏幕文本快照.
移动光标或按 r 更新预览. 预览保留终端颜色和文字样式, 顶部边框显示程序名、窗格编号和标题.
浮窗内部不足 48 列时只显示列表. 预览仅在本机读取,
不写入磁盘. 共享屏幕时请注意终端中的敏感内容.

展开会话时预览活动窗口, 展开窗口时按原分屏比例预览其中的窗格, 包括普通终端.
分组预览按可用宽高裁切内容. 搜索时会临时展开分组, 按 Esc 退出搜索后恢复折叠状态. 窄窗口只显示状态图标.

## 任务状态

浮窗打开时每秒在本机读取 Codex 和 Claude 的可见屏幕, 从底部向上识别最近一轮的状态.
将最下方的输入提示符视为输入框, 遇到上一个输入提示符就停止, 避免沿用之前的完成提示.
没有可见输入框时, 仅检查末尾 18 行. 已滚出可见区域的完成提示无法识别.
关闭预览只隐藏右栏, 状态检测仍继续. 关闭浮窗后停止扫描. 不安装 Hooks, 不保存终端正文.

| 标记 | 状态 | 判断依据 |
| --- | --- | --- |
| ● | Working | 正在运行, 可按 Esc 中断 |
| ◉ | Waiting | 需要用户确认 |
| ✓ | Done | 检测到尚未查看的完成提示 |
| ○ | Idle | 显示输入提示符或已查看完成结果 |
| × | Error | 出现错误提示 |
| ? | Unknown | 尚无匹配、读取失败或未支持 |

以下操作会将当前窗格的完成结果标为已读 (Done → Idle), 其他状态不变.

- 在浮窗内按 Enter 成功跳转到已完成的 Agent.
- 在窗格中滚动鼠标滚轮, 或在复制模式下翻页、滚屏、跳到历史顶部或底部, 如 vi 模式的 Ctrl+u、Ctrl+d、g 和 G.
- 在 Codex 中直接按 `Ctrl+o` 复制最近的回复, 不需要按 Prefix 或进入 tmux 复制模式.
- 在 tmux 中复制选区, 包括鼠标拖选、双击选词、三击选行, 以及复制模式下绑定到复制选区的按键, 如 y、Y 和 Enter.

插件将 `Ctrl+o` 原样传给应用, 仅在普通模式的 Codex 窗格按此键时检测已读. Claude Code 的 `Ctrl+o` 不触发检测.
如果 tmux 的 root 键表已绑定 `Ctrl+o`, 插件保留该绑定并跳过此键. 插件无法识别 Codex 内部的改键或复制失败.

复制历史消息也会标记当前已完成的结果. 仅进入复制模式、取消选区、没有选区时按复制键或程序自动输出不会触发已读.
插件保留原有复制命令, 不检查系统剪贴板是否写入成功. 绕过 tmux 的终端复制快捷键不会触发检测.
如果自定义绑定在复制后还执行其他命令 (如 `display-message Copied`), 原绑定照常执行, 但这次复制不会标记已读.
鼠标支持由 tmux 的 mouse 选项控制. 插件不自动开启鼠标, 也无法确认应用内部的内容是否实际移动.
如果应用接管了鼠标拖选, 可先进入 tmux 复制模式再选择并复制.
每个窗格每秒最多触发一次滚动检测, 选项 `@tmux-agents-scroll` 记录上次检测的时间戳. 复制检测不受此限制.
用 Prefix e 打开浮窗、浏览预览、用 Prefix [ 或 ] 跳转、用 tmux 原生快捷键切换会话、窗口或窗格都不会标记已读.
tmux 窗格选项 `@tmux-agents-seen` 只保存最近已读结果的 SHA-256 摘要.
直接用其他方式进出窗格时插件无法感知. 如果两次完成提示和相邻输出完全相同, 可能无法区分.

这不是任务历史记录. 旧输出、滚动位置、语言及 CLI 版本都可能影响判断.
按 r 重新获取窗格列表. 在 status.go 的 detectors 中注册命令名和识别函数即可扩展,
无需修改界面. 识别函数接收纯文本, 返回一个 status 值.

## 可选配置

全部选项都有默认值. 例如在加载插件前写入 `set -g @agents-width '40%'` 即可改宽度.
按键设为 off 可跳过注册. 修改配置后重新加载不会清除旧绑定, 可在新 tmux 服务中验证.

| 选项 | 默认值 | 可用值 |
| --- | --- | --- |
| @agents-key | e | tmux 键名或 off |
| @agents-prev-key | [ | tmux 键名或 off |
| @agents-next-key | ] | tmux 键名或 off |
| @agents-width | 85% | 列数或百分比 |
| @agents-position | center | center (高度 70%) / left / right |
| @agents-theme | catppuccin-macchiato | catppuccin-macchiato / default |
| @agents-preview | on | on / off |

## 迁移

运行 `make package` 生成 dist 目录下的压缩包. 在目标机器上解压到独立目录,
保留 agents.tmux 和 bin/tmux-agents 的相对位置及执行权限, 然后加载入口即可.
目标机器不需要 Go. 跨平台时按目标系统和架构构建, 例如
`GOOS=darwin GOARCH=arm64 make package`. 交叉编译会替换本地 bin 下的程序, 完成后用
`make` 恢复本机版本.
