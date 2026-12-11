pub mod config;
pub mod engine;
pub mod io_safe;
pub mod scheduler;

pub use config::{
    AppConfig, InterlaceMode, OptimizeConfig, OutputMode, Preset, StripMode, ThemePreference,
    WindowConfig, validate_suffix,
};
pub use engine::{
    DEFAULT_MAX_DECOMPRESSED_BYTES, DEFAULT_MAX_INPUT_BYTES, EngineError, OptimizeOutcome,
    PngMetadata, build_oxipng_options, inspect_png_metadata, optimize_file,
    optimize_file_with_output,
};
pub use io_safe::{
    DiscoveredFile, IoSafeError, collect_png_files, format_bytes, is_png_extension,
    resolve_batch_output_paths, resolve_output_path,
};
pub use scheduler::{BatchHandle, JobEvent, JobId, JobRequest, start_batch};

#[cfg(test)]
mod tests {
    use super::*;
    use oxipng::{BitDepth, ColorType, Options, RawImage};
    use std::fs;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn make_temp_dir(prefix: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "oxislim_test_{prefix}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn generate_unoptimized_png(path: &std::path::Path, width: u32, height: u32) {
        generate_unoptimized_png_seeded(path, width, height, 42);
    }

    fn generate_unoptimized_png_seeded(path: &std::path::Path, width: u32, height: u32, seed: u8) {
        // RGBA image with uniform opaque color + redundant transparent pixels so oxipng can shrink it significantly.
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                if (x + y) % 5 == 0 {
                    // Fully transparent pixel with noisy RGB (alpha opt can zero it out)
                    pixels.extend_from_slice(&[(x % 251) as u8, (y % 239) as u8, seed, 0]);
                } else {
                    pixels.extend_from_slice(&[seed, 128, 220, 255]);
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

        cfg.apply_preset(Preset::Balanced);
        cfg.palette_reduction = false;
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
    fn suffix_validation_rejects_traversal_and_invalid_chars() {
        assert_eq!(validate_suffix("").unwrap(), "_opt");
        assert_eq!(validate_suffix("   ").unwrap(), "_opt");
        assert_eq!(validate_suffix("_min").unwrap(), "_min");

        for bad in [
            "../evil",
            "a/b",
            "a\\b",
            "bad:name",
            "bad*name",
            "bad?name",
            "bad<name>",
            "bad|name",
            "trailing.",
            "nul\0char",
        ] {
            assert!(
                validate_suffix(bad).is_err(),
                "expected suffix `{bad}` to be rejected"
            );
            let cfg = OptimizeConfig {
                output_mode: OutputMode::Suffix,
                suffix: bad.to_string(),
                ..Default::default()
            };
            let err =
                resolve_output_path(std::path::Path::new("hero.png"), None, &cfg).unwrap_err();
            assert!(matches!(err, IoSafeError::InvalidSuffix(_)));
        }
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
    fn decompression_bomb_limit_and_strict_ihdr_validation() {
        let cfg = OptimizeConfig::default();
        let opts = build_oxipng_options(&cfg);
        assert_eq!(
            opts.max_decompressed_size,
            Some(DEFAULT_MAX_DECOMPRESSED_BYTES)
        );

        // Corrupted IHDR with wrong length (12 instead of 13) must be rejected.
        let mut bad_ihdr = Vec::new();
        bad_ihdr.extend_from_slice(&io_safe::PNG_SIGNATURE);
        bad_ihdr.extend_from_slice(&12u32.to_be_bytes());
        bad_ihdr.extend_from_slice(b"IHDR");
        bad_ihdr.extend_from_slice(&[0u8; 17]);
        assert!(inspect_png_metadata(&bad_ihdr).is_none());

        // Corrupted IHDR with zero width must be rejected.
        let mut zero_dim = Vec::new();
        zero_dim.extend_from_slice(&io_safe::PNG_SIGNATURE);
        zero_dim.extend_from_slice(&13u32.to_be_bytes());
        zero_dim.extend_from_slice(b"IHDR");
        zero_dim.extend_from_slice(&0u32.to_be_bytes());
        zero_dim.extend_from_slice(&64u32.to_be_bytes());
        zero_dim.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        assert!(inspect_png_metadata(&zero_dim).is_none());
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
        let handle = start_batch(jobs, cfg, Arc::new(|| {})).unwrap();

        let mut finished = 0usize;
        let mut completed = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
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
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(completed);
        assert_eq!(finished, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn flat_directory_batch_deduplicates_colliding_filenames() {
        let dir = make_temp_dir("dedup");
        let dir_a = dir.join("a");
        let dir_b = dir.join("b");
        let out_dir = dir.join("flat_out");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let f_a = dir_a.join("icon.png");
        let f_b = dir_b.join("icon.png");
        generate_unoptimized_png_seeded(&f_a, 48, 48, 10);
        generate_unoptimized_png_seeded(&f_b, 48, 48, 90);

        let jobs = vec![
            JobRequest {
                id: 1,
                path: f_a,
                root_dir: Some(dir_a),
            },
            JobRequest {
                id: 2,
                path: f_b,
                root_dir: Some(dir_b),
            },
        ];

        let cfg = OptimizeConfig {
            output_mode: OutputMode::Directory,
            output_dir: Some(out_dir.clone()),
            preserve_directory_structure: false,
            ..Default::default()
        };

        let handle = start_batch(jobs, cfg, Arc::new(|| {})).unwrap();
        let mut outputs = Vec::new();
        let mut completed = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !completed && std::time::Instant::now() < deadline {
            for ev in handle.try_iter() {
                match ev {
                    JobEvent::Finished { outcome, .. } => outputs.push(outcome.output_path),
                    JobEvent::BatchCompleted { .. } => completed = true,
                    JobEvent::Failed { error, .. } => panic!("unexpected failure: {error}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(completed);
        assert_eq!(outputs.len(), 2);
        assert_ne!(outputs[0], outputs[1]);
        assert!(out_dir.join("icon.png").exists());
        assert!(out_dir.join("icon (2).png").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_same_directory_writes_leave_no_temp_files() {
        let dir = make_temp_dir("concurrent");
        let mut jobs = Vec::new();
        for i in 0..12u8 {
            let path = dir.join(format!("img_{i:02}.png"));
            generate_unoptimized_png_seeded(&path, 48, 48, i.wrapping_mul(17));
            jobs.push(JobRequest {
                id: u64::from(i) + 1,
                path,
                root_dir: None,
            });
        }

        let cfg = OptimizeConfig {
            output_mode: OutputMode::Overwrite,
            threads: 4,
            ..Default::default()
        };
        let mut handle = start_batch(jobs, cfg, Arc::new(|| {})).unwrap();
        let mut finished = 0usize;
        let mut completed = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !completed && std::time::Instant::now() < deadline {
            for ev in handle.try_iter() {
                match ev {
                    JobEvent::Finished { .. } => finished += 1,
                    JobEvent::BatchCompleted { .. } => completed = true,
                    JobEvent::Failed { error, .. } => panic!("concurrent write failed: {error}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.cancel_and_wait(Duration::from_secs(2));

        assert!(completed);
        assert_eq!(finished, 12);

        // Ensure zero stray temporary or backup files remain in the directory.
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(
                !name.starts_with(".oxislim_"),
                "found leftover temp file: {name}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_config_save_and_roundtrip_leave_no_temp_files() {
        let dir = make_temp_dir("cfg");
        let path = dir.join("config.toml");
        let mut app_cfg = AppConfig {
            theme: ThemePreference::Dark,
            ..Default::default()
        };
        app_cfg.window.width = 1240.0;
        app_cfg.window.x = Some(-320.0);
        app_cfg.optimize.apply_preset(Preset::High);

        // Save twice to exercise atomic replacement over an existing file.
        app_cfg.save_to(&path).unwrap();
        app_cfg.window.height = 800.0;
        app_cfg.save_to(&path).unwrap();

        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded, app_cfg);

        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(
                !name.starts_with(".oxislim_cfg_"),
                "found leftover config temp file: {name}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_file_timestamps_on_overwrite() {
        let dir = make_temp_dir("timestamps");
        let file = dir.join("dated.png");
        generate_unoptimized_png(&file, 64, 64);

        // Set a distinct historical modified time (and creation time on Windows) to verify preservation.
        let past = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        {
            #[cfg(windows)]
            use std::os::windows::fs::FileTimesExt;

            let f = fs::OpenOptions::new().write(true).open(&file).unwrap();
            let times = fs::FileTimes::new().set_modified(past).set_accessed(past);
            #[cfg(windows)]
            let times = times.set_created(past);
            f.set_times(times).unwrap();
        }

        let mut cfg = OptimizeConfig {
            preserve_mtime: true,
            output_mode: OutputMode::Overwrite,
            ..Default::default()
        };
        cfg.apply_preset(Preset::High);

        let res = optimize_file(&file, None, &cfg).unwrap();
        assert!(!res.already_optimal);

        let after_meta = fs::metadata(&file).unwrap();
        let after_mtime = after_meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(after_mtime, 1_700_000_000);

        #[cfg(windows)]
        {
            let after_ctime = after_meta
                .created()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            assert_eq!(after_ctime, 1_700_000_000);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
