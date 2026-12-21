# OxiSlim

轻量、高速、零外部运行时依赖的 PNG / APNG 无损与有损压缩桌面工具。无损内核基于 [`oxipng`](https://github.com/shssoichiro/oxipng) v10，有损内核基于 [`imagequant`](https://pngquant.org/lib) v4（`pngquant` / TinyPNG 同源算法），界面采用 `egui + eframe (glow)` 构建，主目标平台为 **Windows 10/11**，同时支持 macOS 与 Linux。

## 核心特性

- **无损 / 有损双模式自由切换**：
  - **无损模式（OxiPNG）**：内置 `极速` / `均衡` / `高压缩` / `极限` 4 套预设，完整支持压缩等级（`0–6`）、元数据清理（`保留 / 安全清理 / 全部清理`）、Adam7 交错、透明像素优化、Zopfli 及各项无损降级开关。
  - **有损模式（imagequant + OxiPNG）**：内置 `高画质 (80–95)` / `推荐平衡 (65–85)` / `极致瘦身 (40–70)` 3 套预设，支持全透明通道（`PLTE + tRNS`）感知调色板量化、自定义质量上下限、色数（`2–256`）、抖动强度与速度，并在量化后自动经 `oxipng` 二次无损压缩（常规可省 **50%–80%**）。
- **画质与动图自动保护**：低于画质下限时自动回退纯无损，防糊图；检测到 APNG 动图自动走纯无损保护动画帧；按清理策略透传 `sRGB` / `iCCP` / `gAMA` / `pHYs`。
- **NTFS 友好安全 I/O 与三时间戳保留**：
  - 单次打开顺序预读（Windows 启用 `FILE_FLAG_SEQUENTIAL_SCAN`）、目录扫描零冗余 `stat`、`.oxtmp` 独占临时文件预分配簇防缩略图/杀软抢锁、单事务原子替换（含 Windows 占用退避重试）、可选覆盖前移入回收站。
  - 完整保留修改、访问及 Windows 原生创建时间；支持「加后缀另存」与「指定目录输出（保留子目录层级并自动去重）」。
- **安全防护与高效并发**：512 MiB 输入/解压炸弹上限、严格 IHDR 校验、不跟随符号链接、后缀路径穿越拦截、防抖原子配置落盘；共享 `rayon` 线程池 + 有损并发内存峰值限流；Windows Release 默认静态链接 CRT，单 `.exe` 拷贝即用。
- **现代双主题桌面体验**：浅色 / 深色双主题（联动 Windows 标题栏）、虚拟滚动队列、KPI 看板、队列筛选与排序、快捷键（`Ctrl+O` 添加文件 / `Esc` 停止 / `Delete` 清理已完成）、拖放/命令行启动及多屏安全窗口记忆。

## 配置与便携模式

- **快捷使用**：支持直接拖放文件或文件夹到窗口，或通过命令行参数传入路径启动。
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

# 如需启用屏幕阅读器 / UI Automation 无障碍支持（可选特性）
cargo build --release -p oxislim --features a11y
```

> **Windows MSVC**：[.cargo/config.toml](.cargo/config.toml) 已为 `x86_64` / `aarch64` MSVC 自动配置 `/std:c11` 与 `+crt-static`，直接编译即可。  
> **Linux 编译依赖**：需安装 `pkg-config`、`libxkbcommon-dev`、`libwayland-dev`、`libgl1-mesa-dev`。

## 项目结构与协议

- `crates/core`（`oxislim-core`）：零 GUI 依赖的核心引擎（`oxipng` 无损、`imagequant` 有损量化、NTFS 友好安全原子 I/O、递归扫描、共享线程池调度与有损限流、配置持久化）。
- `crates/app`（`oxislim`）：`egui + glow` 模块化桌面界面（`app/{mod,header,sidebar,workspace,footer}`）、双主题视觉系统、自定义控件、系统字体加载与 Windows 图标/DPI 资源嵌入。
- **许可证**：`GPL-3.0-or-later`（因内置 `imagequant` v4）。
