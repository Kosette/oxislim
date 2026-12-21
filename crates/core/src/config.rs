use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CFG_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Built-in lossless optimization presets mapped to `oxipng` parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    /// Very fast optimization (-o 1, safe strip, fast evaluation)
    Fast,
    /// Balanced speed and compression (-o 2, safe strip, remove interlacing)
    Balanced,
    /// Stronger lossless compression (-o 4, safe strip, alpha optimization, remove interlacing)
    High,
    /// Maximum lossless compression (-o max + Zopfli, strip all, alpha optimization)
    Max,
    /// User-customized combination of options
    Custom,
}

impl Preset {
    pub const ALL_BUILTIN: [Preset; 4] =
        [Preset::Fast, Preset::Balanced, Preset::High, Preset::Max];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Fast => "极速",
            Preset::Balanced => "均衡",
            Preset::High => "高压缩",
            Preset::Max => "极限",
            Preset::Custom => "自定义",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Preset::Fast => "最快速度（-o 1），适合大批量快速瘦身",
            Preset::Balanced => "推荐默认（-o 2，去交错），速度与体积最佳平衡",
            Preset::High => "高压缩率（-o 4 + Alpha 优化），适合常规发布素材",
            Preset::Max => "极致无损（-o max + Zopfli + 清理元数据），耗时较长",
            Preset::Custom => "已根据当前自定义参数运行",
        }
    }
}

/// Which non-critical PNG chunks to strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StripMode {
    /// Keep all metadata chunks
    None,
    /// Strip chunks that cannot affect rendering (tEXt, zTXt, tIME, etc.)
    Safe,
    /// Strip all non-critical chunks (including ICC/sRGB/pHYs)
    All,
}

impl StripMode {
    pub fn label(self) -> &'static str {
        match self {
            StripMode::None => "保留",
            StripMode::Safe => "安全清理",
            StripMode::All => "全部清理",
        }
    }
}

/// How to handle PNG Adam7 interlacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterlaceMode {
    /// Preserve original interlacing state
    Keep,
    /// Remove interlacing (usually saves 20-40% size)
    Strip,
    /// Force Adam7 interlacing
    Enable,
}

impl InterlaceMode {
    pub fn label(self) -> &'static str {
        match self {
            InterlaceMode::Keep => "保持",
            InterlaceMode::Strip => "移除交错",
            InterlaceMode::Enable => "启用交错",
        }
    }
}

/// Where optimized PNG files should be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputMode {
    /// Atomically replace original file only when optimized output is strictly smaller
    Overwrite,
    /// Write alongside original file using a filename suffix (e.g. `image_opt.png`)
    Suffix,
    /// Write into a chosen output directory
    Directory,
}

impl OutputMode {
    pub fn label(self) -> &'static str {
        match self {
            OutputMode::Overwrite => "安全覆盖",
            OutputMode::Suffix => "加后缀",
            OutputMode::Directory => "指定目录",
        }
    }
}

/// UI color theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemePreference {
    #[default]
    Light,
    Dark,
}

/// Validates a user-provided filename suffix for `OutputMode::Suffix`.
///
/// Rejects path separators, directory traversal sequences (`..`), control characters,
/// and Windows-forbidden filename characters to prevent path traversal and invalid OS filenames.
pub fn validate_suffix(raw: &str) -> Result<&str, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("_opt");
    }
    if trimmed.len() > 64 {
        return Err("后缀长度不能超过 64 个字符");
    }
    if trimmed.contains("..") {
        return Err("后缀不能包含 \"..\"");
    }
    if trimmed.ends_with('.') {
        return Err("后缀不能以点号结尾");
    }
    for ch in trimmed.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            return Err("后缀不能包含路径分隔符或非法文件名字符 (\\ / : * ? \" < > |)");
        }
    }
    Ok(trimmed)
}

/// Top-level compression pipeline mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CompressionMode {
    /// Pure lossless optimization via `oxipng`
    #[default]
    Lossless,
    /// Lossy RGBA palette quantization via `imagequant` followed by `oxipng` lossless refinement
    Lossy,
}

impl CompressionMode {
    pub fn label(self) -> &'static str {
        match self {
            CompressionMode::Lossless => "无损模式",
            CompressionMode::Lossy => "有损模式",
        }
    }
}

/// Built-in lossy quantization presets mapped to `imagequant` parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LossyPreset {
    /// High visual fidelity (quality 80..=95, 256 colors)
    HighQuality,
    /// Recommended TinyPNG-like balance (quality 65..=85, 256 colors)
    Balanced,
    /// Aggressive size reduction (quality 40..=70, 128 colors)
    SmallSize,
    /// User-customized lossy settings
    Custom,
}

impl LossyPreset {
    pub const ALL_BUILTIN: [LossyPreset; 3] = [
        LossyPreset::HighQuality,
        LossyPreset::Balanced,
        LossyPreset::SmallSize,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LossyPreset::HighQuality => "高画质",
            LossyPreset::Balanced => "推荐平衡",
            LossyPreset::SmallSize => "极致瘦身",
            LossyPreset::Custom => "自定义",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LossyPreset::HighQuality => "质量 80–95 · 256色，肉眼几乎不可辨差异",
            LossyPreset::Balanced => "质量 65–85 · 256色，通常节省 50%–75% 体积",
            LossyPreset::SmallSize => "质量 40–70 · 128色，追求极限体积缩减",
            LossyPreset::Custom => "已根据当前自定义有损参数运行",
        }
    }
}

/// Lossy palette-quantization configuration backed by `imagequant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LossyConfig {
    /// Minimum acceptable perceptual quality (0..=100) when `fallback_to_lossless` is enabled.
    pub min_quality: u8,
    /// Target maximum perceptual quality (0..=100).
    pub max_quality: u8,
    /// Maximum palette size (2..=256).
    pub max_colors: u16,
    /// Speed/quality trade-off (1 = slowest/best, 10 = fastest).
    pub speed: u8,
    /// Floyd-Steinberg dithering strength percentage (0..=100).
    pub dithering: u8,
    /// Automatically fall back to lossless `oxipng` when `min_quality` cannot be reached.
    pub fallback_to_lossless: bool,
}

impl Default for LossyConfig {
    fn default() -> Self {
        Self {
            min_quality: 65,
            max_quality: 85,
            max_colors: 256,
            speed: 3,
            dithering: 100,
            fallback_to_lossless: true,
        }
    }
}

struct LossyPresetSpec {
    preset: LossyPreset,
    min_quality: u8,
    max_quality: u8,
    max_colors: u16,
    speed: u8,
    dithering: u8,
}

const LOSSY_SPECS: [LossyPresetSpec; 3] = [
    LossyPresetSpec {
        preset: LossyPreset::HighQuality,
        min_quality: 80,
        max_quality: 95,
        max_colors: 256,
        speed: 3,
        dithering: 100,
    },
    LossyPresetSpec {
        preset: LossyPreset::Balanced,
        min_quality: 65,
        max_quality: 85,
        max_colors: 256,
        speed: 3,
        dithering: 100,
    },
    LossyPresetSpec {
        preset: LossyPreset::SmallSize,
        min_quality: 40,
        max_quality: 70,
        max_colors: 128,
        speed: 3,
        dithering: 85,
    },
];

impl LossyConfig {
    /// Applies a built-in lossy quality preset while keeping `fallback_to_lossless` intact.
    pub fn apply_preset(&mut self, preset: LossyPreset) {
        if let Some(spec) = LOSSY_SPECS.iter().find(|s| s.preset == preset) {
            self.min_quality = spec.min_quality;
            self.max_quality = spec.max_quality;
            self.max_colors = spec.max_colors;
            self.speed = spec.speed;
            self.dithering = spec.dithering;
        }
    }

    /// Zero-allocation detection of whether current lossy settings match a built-in preset.
    pub fn detect_preset(&self) -> LossyPreset {
        for spec in &LOSSY_SPECS {
            if spec.min_quality == self.min_quality
                && spec.max_quality == self.max_quality
                && spec.max_colors == self.max_colors
                && spec.speed == self.speed
                && spec.dithering == self.dithering
            {
                return spec.preset;
            }
        }
        LossyPreset::Custom
    }
}

/// Complete optimization configuration covering both lossless `oxipng` and optional lossy `imagequant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptimizeConfig {
    /// Pipeline mode: pure lossless (`oxipng`) or lossy quantization (`imagequant` + `oxipng`).
    pub mode: CompressionMode,
    /// Lossy quantization parameters (used only when `mode == CompressionMode::Lossy`).
    pub lossy: LossyConfig,

    /// Optimization level: 0..=6 maps directly to `oxipng::Options::from_preset(level)` (6 = max).
    pub level: u8,
    pub strip: StripMode,
    pub interlace: InterlaceMode,
    pub optimize_alpha: bool,
    pub use_zopfli: bool,
    pub zopfli_iterations: u8,

    // Advanced lossless transformations
    pub bit_depth_reduction: bool,
    pub color_type_reduction: bool,
    pub palette_reduction: bool,
    pub grayscale_reduction: bool,
    pub fast_evaluation: bool,

    // Runtime & output behavior
    /// 0 = automatic (`logical_cpus - 1`, at least 1)
    pub threads: usize,
    pub preserve_mtime: bool,
    pub output_mode: OutputMode,
    pub move_original_to_trash: bool,
    pub suffix: String,
    pub output_dir: Option<PathBuf>,
    pub preserve_directory_structure: bool,
}

impl Default for OptimizeConfig {
    fn default() -> Self {
        let mut cfg = Self {
            mode: CompressionMode::Lossless,
            lossy: LossyConfig::default(),
            level: 2,
            strip: StripMode::Safe,
            interlace: InterlaceMode::Strip,
            optimize_alpha: false,
            use_zopfli: false,
            zopfli_iterations: 15,
            bit_depth_reduction: true,
            color_type_reduction: true,
            palette_reduction: true,
            grayscale_reduction: true,
            fast_evaluation: true,
            threads: 0,
            preserve_mtime: true,
            output_mode: OutputMode::Overwrite,
            move_original_to_trash: false,
            suffix: "_opt".to_string(),
            output_dir: None,
            preserve_directory_structure: true,
        };
        cfg.apply_preset(Preset::Balanced);
        cfg
    }
}

struct PresetSpec {
    preset: Preset,
    level: u8,
    strip: StripMode,
    interlace: InterlaceMode,
    optimize_alpha: bool,
    use_zopfli: bool,
    zopfli_iterations: u8,
    fast_evaluation: bool,
}

const BUILTIN_SPECS: [PresetSpec; 4] = [
    PresetSpec {
        preset: Preset::Fast,
        level: 1,
        strip: StripMode::Safe,
        interlace: InterlaceMode::Keep,
        optimize_alpha: false,
        use_zopfli: false,
        zopfli_iterations: 15,
        fast_evaluation: true,
    },
    PresetSpec {
        preset: Preset::Balanced,
        level: 2,
        strip: StripMode::Safe,
        interlace: InterlaceMode::Strip,
        optimize_alpha: false,
        use_zopfli: false,
        zopfli_iterations: 15,
        fast_evaluation: true,
    },
    PresetSpec {
        preset: Preset::High,
        level: 4,
        strip: StripMode::Safe,
        interlace: InterlaceMode::Strip,
        optimize_alpha: true,
        use_zopfli: false,
        zopfli_iterations: 15,
        fast_evaluation: true,
    },
    PresetSpec {
        preset: Preset::Max,
        level: 6,
        strip: StripMode::All,
        interlace: InterlaceMode::Strip,
        optimize_alpha: true,
        use_zopfli: true,
        zopfli_iterations: 15,
        fast_evaluation: false,
    },
];

impl OptimizeConfig {
    /// Applies a built-in preset to the compression fields while keeping output/runtime preferences intact.
    pub fn apply_preset(&mut self, preset: Preset) {
        if let Some(spec) = BUILTIN_SPECS.iter().find(|s| s.preset == preset) {
            self.level = spec.level;
            self.strip = spec.strip;
            self.interlace = spec.interlace;
            self.optimize_alpha = spec.optimize_alpha;
            self.use_zopfli = spec.use_zopfli;
            if spec.use_zopfli {
                self.zopfli_iterations = spec.zopfli_iterations;
            }
            self.bit_depth_reduction = true;
            self.color_type_reduction = true;
            self.palette_reduction = true;
            self.grayscale_reduction = true;
            self.fast_evaluation = spec.fast_evaluation;
        }
    }

    /// Zero-allocation detection of whether current compression parameters match a built-in preset.
    pub fn detect_preset(&self) -> Preset {
        if !(self.bit_depth_reduction
            && self.color_type_reduction
            && self.palette_reduction
            && self.grayscale_reduction)
        {
            return Preset::Custom;
        }

        for spec in &BUILTIN_SPECS {
            let same_zopfli_iters =
                !self.use_zopfli || spec.zopfli_iterations == self.zopfli_iterations;
            if spec.level == self.level
                && spec.strip == self.strip
                && spec.interlace == self.interlace
                && spec.optimize_alpha == self.optimize_alpha
                && spec.use_zopfli == self.use_zopfli
                && same_zopfli_iters
                && spec.fast_evaluation == self.fast_evaluation
            {
                return spec.preset;
            }
        }
        Preset::Custom
    }

    /// Returns the effective worker thread count, leaving 1 core for UI responsiveness by default.
    pub fn effective_threads(&self) -> usize {
        let max_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        if self.threads == 0 {
            max_cpus.saturating_sub(1).max(1)
        } else {
            self.threads.clamp(1, max_cpus)
        }
    }
}

/// Persisted main window geometry (non-maximized size & position).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1200.0,
            height: 760.0,
            maximized: false,
        }
    }
}

/// Top-level persisted application configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub optimize: OptimizeConfig,
    pub theme: ThemePreference,
    pub auto_start_on_drop: bool,
    pub sidebar_open: bool,
    pub window: WindowConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            optimize: OptimizeConfig::default(),
            theme: ThemePreference::Light,
            auto_start_on_drop: true,
            sidebar_open: true,
            window: WindowConfig::default(),
        }
    }
}

impl AppConfig {
    /// Returns the portable config path if `oxislim.toml` or `portable` exists beside the binary.
    fn portable_config_path() -> Option<PathBuf> {
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let portable_cfg = dir.join("oxislim.toml");
            let portable_flag = dir.join("portable");
            if portable_cfg.exists() || portable_flag.exists() {
                return Some(portable_cfg);
            }
        }
        None
    }

    /// Returns `true` when running in portable mode (config stored alongside executable).
    pub fn is_portable() -> bool {
        Self::portable_config_path().is_some()
    }

    /// Resolves config file path:
    /// - Portable mode: `<exe_dir>/oxislim.toml`
    /// - Windows: `%APPDATA%\OxiSlim\config.toml`
    /// - macOS: `~/Library/Application Support/OxiSlim/config.toml`
    /// - Linux: `~/.config/oxislim/config.toml`
    pub fn config_path() -> Option<PathBuf> {
        if let Some(portable) = Self::portable_config_path() {
            return Some(portable);
        }
        let base = directories::BaseDirs::new()?;
        let app_dir = if cfg!(any(target_os = "windows", target_os = "macos")) {
            base.config_dir().join("OxiSlim")
        } else {
            base.config_dir().join("oxislim")
        };
        Some(app_dir.join("config.toml"))
    }

    /// Returns the directory containing the active config file.
    pub fn config_dir() -> Option<PathBuf> {
        Self::config_path().and_then(|p| p.parent().map(PathBuf::from))
    }

    pub fn load() -> Self {
        Self::config_path()
            .and_then(|path| Self::load_from(&path).ok())
            .unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Self, std::io::Error> {
        let raw = fs::read_to_string(path)?;
        toml::from_str(&raw).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn save(&self) -> Result<(), std::io::Error> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        self.save_to(&path)
    }

    /// Atomically writes serialized TOML config via a unique temporary file in the same directory.
    pub fn save_to(&self, path: &Path) -> Result<(), std::io::Error> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let serialized = toml::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let pid = std::process::id();
        let mut created = None;
        for _ in 0..32 {
            let seq = CFG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".oxislim_cfg_{pid}_{seq}.tmp"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    created = Some((candidate, file));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        let (tmp_path, mut file) = created.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "failed to allocate temporary config file",
            )
        })?;

        let write_res = (|| -> Result<(), std::io::Error> {
            file.write_all(serialized.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        drop(file);

        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        #[cfg(windows)]
        if path.exists() && fs::rename(&tmp_path, path).is_err() {
            let seq = CFG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let bak = parent.join(format!(".oxislim_cfg_bak_{pid}_{seq}.tmp"));
            if let Err(err) = fs::rename(path, &bak) {
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
            if let Err(err) = fs::rename(&tmp_path, path) {
                let _ = fs::rename(&bak, path);
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
            let _ = fs::remove_file(&bak);
            return Ok(());
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }
}
