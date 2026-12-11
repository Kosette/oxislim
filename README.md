# OxiSlim

轻量、高速、零外部运行时依赖的 PNG / APNG 无损压缩桌面工具。核心基于 [`oxipng`](https://github.com/shssoichiro/oxipng) v10，界面采用 `egui + eframe (glow)` 构建，主目标平台为 **Windows 10/11**，同时支持 macOS 与 Linux。

## 核心特性

- **开箱即用的无损优化**：内置 `极速` / `均衡` / `高压缩` / `极限` 4 套预设，支持自定义压缩等级（`0–6`）、元数据清理（`保留 / 安全清理 / 全部清理`）、Adam7 交错、透明像素优化、Zopfli 极限压缩及各项无损降级开关。
- **防误伤输出与时间戳完整保留**：原地覆盖采用「独占临时文件 → 仅体积严格变小时原子替换（含 Windows 占用重试）」，可选覆盖前移入回收站；完整保留文件修改、访问及 Windows 原生创建时间；亦支持「加后缀另存」与「指定目录输出（保留子目录层级并自动处理重名冲突）」。
- **安全与健壮性防护**：内置 512 MiB 输入/解压炸弹上限、严格 IHDR 校验、不跟随符号链接、后缀路径穿越拦截以及原子配置写入。
- **极致轻量与高效并发**：排除 `wgpu` 仅用 `glow` 后端，动态加载系统 CJK 字体；外层批处理与 `oxipng` 共享单一 `rayon` 线程池（默认预留 1 核给 UI）；Windows Release 默认静态链接 CRT，单 `.exe` 拷贝即用。
- **现代双主题桌面体验**：浅色 / 深色主题（自动联动 Windows 标题栏）、虚拟滚动队列、KPI 节省空间看板、后台异步目录扫描、拖放/命令行启动及多屏安全的窗口位置记忆。

## 配置与便携模式

- **快捷使用**：支持直接拖放文件或文件夹到窗口，或将文件/文件夹作为命令行参数传给可执行文件。
- **默认配置文件位置**（右侧栏底部提供「打开配置目录」快捷入口）：

| 平台 | 默认路径 |
| --- | --- |
| Windows | `%APPDATA%\OxiSlim\config.toml` |
| macOS | `~/Library/Application Support/OxiSlim/config.toml` |
| Linux | `~/.config/oxislim/config.toml` |

- **便携模式**：在程序同目录放置空文件 `portable` 或 `oxislim.toml`，配置将直接读写于程序所在目录。

## 编译与验证

```bash
# 格式化、静态检查与测试
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 开发运行 / 构建轻量 Release 单文件
cargo run -p oxislim
cargo build --release -p oxislim
```

> **Windows MSVC**：[.cargo/config.toml](.cargo/config.toml) 已为 `x86_64` / `aarch64` MSVC 自动配置 `/std:c11` 与 `+crt-static`，直接编译即可。  
> **Linux 编译依赖**：需安装 `pkg-config`、`libfontconfig1-dev`、`libxkbcommon-dev`、`libwayland-dev`、`libgl1-mesa-dev`。

## 项目结构

- `crates/core`（`oxislim-core`）：零 GUI 依赖的核心引擎（`oxipng` 封装、安全原子 I/O 与时间戳保留、递归扫描、共享线程池调度、配置持久化），为后续扩展有损量化管线预留清晰分层。
- `crates/app`（`oxislim`）：`egui + glow` 桌面界面、双主题视觉系统、自定义控件、系统字体加载与 Windows 资源/DPI 嵌入。
