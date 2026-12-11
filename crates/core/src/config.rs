use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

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

/// Complete `oxipng` lossless optimization configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptimizeConfig {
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

impl OptimizeConfig {
    /// Applies a built-in preset to the compression fields while keeping output/runtime preferences intact.
    pub fn apply_preset(&mut self, preset: Preset) {
        match preset {
            Preset::Fast => {
                self.level = 1;
                self.strip = StripMode::Safe;
                self.interlace = InterlaceMode::Keep;
                self.optimize_alpha = false;
                self.use_zopfli = false;
                self.bit_depth_reduction = true;
                self.color_type_reduction = true;
                self.palette_reduction = true;
                self.grayscale_reduction = true;
                self.fast_evaluation = true;
            }
            Preset::Balanced => {
                self.level = 2;
                self.strip = StripMode::Safe;
                self.interlace = InterlaceMode::Strip;
                self.optimize_alpha = false;
                self.use_zopfli = false;
                self.bit_depth_reduction = true;
                self.color_type_reduction = true;
                self.palette_reduction = true;
                self.grayscale_reduction = true;
                self.fast_evaluation = true;
            }
            Preset::High => {
                self.level = 4;
                self.strip = StripMode::Safe;
                self.interlace = InterlaceMode::Strip;
                self.optimize_alpha = true;
                self.use_zopfli = false;
                self.bit_depth_reduction = true;
                self.color_type_reduction = true;
                self.palette_reduction = true;
                self.grayscale_reduction = true;
                self.fast_evaluation = true;
            }
            Preset::Max => {
                self.level = 6;
                self.strip = StripMode::All;
                self.interlace = InterlaceMode::Strip;
                self.optimize_alpha = true;
                self.use_zopfli = true;
                self.zopfli_iterations = 15;
                self.bit_depth_reduction = true;
                self.color_type_reduction = true;
                self.palette_reduction = true;
                self.grayscale_reduction = true;
                self.fast_evaluation = false;
            }
            Preset::Custom => {}
        }
    }

    /// Detects whether current compression parameters match one of the built-in presets.
    pub fn detect_preset(&self) -> Preset {
        for preset in Preset::ALL_BUILTIN {
            let mut probe = self.clone();
            probe.apply_preset(preset);
            let same_zopfli_iters =
                !self.use_zopfli || probe.zopfli_iterations == self.zopfli_iterations;
            if probe.level == self.level
                && probe.strip == self.strip
                && probe.interlace == self.interlace
                && probe.optimize_alpha == self.optimize_alpha
                && probe.use_zopfli == self.use_zopfli
                && same_zopfli_iters
                && probe.bit_depth_reduction == self.bit_depth_reduction
                && probe.color_type_reduction == self.color_type_reduction
                && probe.palette_reduction == self.palette_reduction
                && probe.grayscale_reduction == self.grayscale_reduction
                && probe.fast_evaluation == self.fast_evaluation
            {
                return preset;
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
            width: 1080.0,
            height: 680.0,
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
    /// Resolves config file path. Uses portable mode if `oxislim.toml` or `portable` exists beside the binary.
    pub fn config_path() -> Option<PathBuf> {
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let portable_cfg = dir.join("oxislim.toml");
            let portable_flag = dir.join("portable");
            if portable_cfg.exists() || portable_flag.exists() {
                return Some(portable_cfg);
            }
        }
        directories::ProjectDirs::from("io", "oxislim", "OxiSlim")
            .map(|dirs| dirs.config_dir().join("config.toml"))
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

    pub fn save_to(&self, path: &Path) -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, serialized)
    }
}
