pub mod config;
pub mod engine;
pub mod io_safe;
pub mod scheduler;

pub use config::{
    AppConfig, InterlaceMode, OptimizeConfig, OutputMode, Preset, StripMode, ThemePreference,
    WindowConfig,
};
pub use engine::{
    EngineError, OptimizeOutcome, PngMetadata, build_oxipng_options, inspect_png_metadata,
    optimize_file,
};
pub use io_safe::{DiscoveredFile, collect_png_files, format_bytes, is_png_extension};
pub use scheduler::{BatchHandle, JobEvent, JobId, JobRequest, start_batch};

#[cfg(test)]
mod tests {
    use super::*;
    use oxipng::{BitDepth, ColorType, Options, RawImage};
    use std::fs;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(prefix: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxislim_test_{prefix}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn generate_unoptimized_png(path: &std::path::Path, width: u32, height: u32) {
        // RGBA image with uniform opaque color + redundant transparent pixels so oxipng can shrink it significantly.
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                if (x + y) % 5 == 0 {
                    // Fully transparent pixel with noisy RGB (alpha opt can zero it out)
                    pixels.extend_from_slice(&[(x % 251) as u8, (y % 239) as u8, 123, 0]);
                } else {
                    pixels.extend_from_slice(&[42, 128, 220, 255]);
                }
            }
        }
        let raw = RawImage::new(width, height, ColorType::RGBA, BitDepth::Eight, pixels).unwrap();
        // Encode with minimal compression (level 0, no reductions) to create a bloated valid PNG.
        let mut opts = Options::from_preset(0);
        opts.bit_depth_reduction = false;
        opts.color_type_reduction = false;
        opts.palette_reduction = false;
        opts.grayscale_reduction = false;
        opts.interlace = Some(true);
        let bytes = raw.create_optimized_png(&opts).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn preset_roundtrip_and_custom_detection() {
        let mut cfg = OptimizeConfig::default();
        assert_eq!(cfg.detect_preset(), Preset::Balanced);

        for preset in Preset::ALL_BUILTIN {
            cfg.apply_preset(preset);
            assert_eq!(cfg.detect_preset(), preset);
        }

        cfg.apply_preset(Preset::Balanced);
        cfg.optimize_alpha = true;
        assert_eq!(cfg.detect_preset(), Preset::Custom);
    }

    #[test]
    fn optimizes_bloated_png_and_skips_already_optimal() {
        let dir = make_temp_dir("shrink");
        let file = dir.join("sample.png");
        generate_unoptimized_png(&file, 128, 128);

        let mut cfg = OptimizeConfig::default();
        cfg.apply_preset(Preset::High);
        cfg.output_mode = OutputMode::Overwrite;

        let first = optimize_file(&file, None, &cfg).unwrap();
        assert!(!first.already_optimal);
        assert!(first.optimized_size < first.original_size);
        let meta = first.metadata.expect("IHDR metadata should parse");
        assert_eq!((meta.width, meta.height), (128, 128));

        // Running again with the same settings should report already optimal and keep size stable.
        let second = optimize_file(&file, None, &cfg).unwrap();
        assert!(second.already_optimal);
        assert_eq!(second.optimized_size, second.original_size);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn suffix_and_directory_output_modes_preserve_source() {
        let dir = make_temp_dir("modes");
        let src_dir = dir.join("nested");
        let out_dir = dir.join("out");
        fs::create_dir_all(&src_dir).unwrap();
        let file = src_dir.join("icon.png");
        generate_unoptimized_png(&file, 64, 64);
        let orig_len = fs::metadata(&file).unwrap().len();

        // Suffix mode
        let mut cfg = OptimizeConfig {
            output_mode: OutputMode::Suffix,
            suffix: "_slim".to_string(),
            ..Default::default()
        };
        let res = optimize_file(&file, None, &cfg).unwrap();
        assert_eq!(res.output_path, src_dir.join("icon_slim.png"));
        assert!(res.output_path.exists());
        assert_eq!(fs::metadata(&file).unwrap().len(), orig_len);

        // Directory mode with structure preservation
        cfg.output_mode = OutputMode::Directory;
        cfg.output_dir = Some(out_dir.clone());
        cfg.preserve_directory_structure = true;
        let res2 = optimize_file(&file, Some(&src_dir), &cfg).unwrap();
        assert_eq!(res2.output_path, out_dir.join("nested").join("icon.png"));
        assert!(res2.output_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_png_returns_clean_error_without_panicking() {
        let dir = make_temp_dir("invalid");
        let bad = dir.join("corrupt.png");
        fs::write(&bad, b"not a real png file").unwrap();

        let cfg = OptimizeConfig::default();
        let err = optimize_file(&bad, None, &cfg).unwrap_err();
        assert!(matches!(err, EngineError::InvalidPngHeader));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scheduler_processes_batch_and_emits_completion() {
        let dir = make_temp_dir("batch");
        let f1 = dir.join("a.png");
        let f2 = dir.join("b.png");
        generate_unoptimized_png(&f1, 64, 64);
        generate_unoptimized_png(&f2, 64, 64);

        let discovered = collect_png_files(std::slice::from_ref(&dir));
        assert_eq!(discovered.len(), 2);

        let jobs: Vec<JobRequest> = discovered
            .into_iter()
            .enumerate()
            .map(|(i, d)| JobRequest {
                id: i as u64 + 1,
                path: d.path,
                root_dir: d.root_dir,
            })
            .collect();

        let cfg = OptimizeConfig::default();
        let handle = start_batch(jobs, cfg, Arc::new(|| {}));

        let mut finished = 0usize;
        let mut completed = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !completed && std::time::Instant::now() < deadline {
            for ev in handle.try_iter() {
                match ev {
                    JobEvent::Finished { .. } => finished += 1,
                    JobEvent::BatchCompleted { cancelled } => {
                        assert!(!cancelled);
                        completed = true;
                    }
                    JobEvent::Failed { error, .. } => panic!("unexpected job failure: {error}"),
                    _ => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(completed);
        assert_eq!(finished, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_toml_roundtrip() {
        let dir = make_temp_dir("cfg");
        let path = dir.join("config.toml");
        let mut app_cfg = AppConfig {
            theme: ThemePreference::Dark,
            ..Default::default()
        };
        app_cfg.window.width = 1240.0;
        app_cfg.window.x = Some(120.0);
        app_cfg.optimize.apply_preset(Preset::High);

        app_cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded, app_cfg);

        let _ = fs::remove_dir_all(&dir);
    }
}
