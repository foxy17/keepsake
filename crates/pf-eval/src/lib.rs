//! Threshold and speed evaluation harness.
//!
//! - `eval folder`: index a labelled photo folder, then report mean recall and false matches
//!   per threshold (plain and expanded search), plus per-provider speed.
//! - `eval lfw`: verification accuracy on LFW pairs (sanity check and default threshold).

mod folder;
mod labels;
mod lfw;
mod report;
mod speed;

use std::path::{Path, PathBuf};

use pf_core::api::DetectorModel;
use pf_core::{Error, Result};
use pf_inference::{EngineConfig, FaceEngine, Provider};

pub use folder::{FolderReport, ThresholdRow, run_folder};
pub use labels::{Labels, Person, load_labels};
pub use lfw::{LFW_THRESHOLDS, LfwPair, LfwReport, LfwRow, parse_pairs, run_lfw, score_pairs};
pub use report::{
    FolderOutput, LfwOutput, LfwRun, folder_table, lfw_table, speed_table, write_json,
};
pub use speed::{SpeedReport, run_speed};

/// Photos timed per provider by `eval folder`.
pub const SPEED_PHOTOS: usize = 100;

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderArg {
    Cpu,
    Directml,
    Both,
}

impl ProviderArg {
    /// `use_directml` for each engine to load, in order (CPU first).
    fn directml_flags(self) -> &'static [bool] {
        match self {
            ProviderArg::Cpu => &[false],
            ProviderArg::Directml => &[true],
            ProviderArg::Both => &[false, true],
        }
    }
}

#[derive(clap::Subcommand, Clone, Debug)]
pub enum EvalCmd {
    /// Recall and false matches on your own labelled photos, plus speed
    Folder {
        #[arg(long)]
        photos: PathBuf,
        #[arg(long)]
        labels: PathBuf,
        #[arg(long, default_value = "0.20:0.60:0.02")]
        thresholds: String,
        #[arg(long, value_enum, default_value = "both")]
        provider: ProviderArg,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Verification accuracy on LFW pairs (sanity check and default threshold)
    Lfw {
        #[arg(long)]
        lfw_dir: PathBuf,
        #[arg(long)]
        pairs: PathBuf,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, value_enum, default_value = "cpu")]
        provider: ProviderArg,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

/// Parses `"a:b:step"` (inclusive of `b`) or a comma-separated list `"x,y,z"`.
pub fn parse_thresholds(spec: &str) -> Result<Vec<f32>> {
    let bad = |why: &str| {
        Error::Invalid(format!(
            "invalid thresholds {spec:?}: {why} (use a:b:step or x,y,z)"
        ))
    };
    let number = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| bad(&format!("{:?} is not a number", s.trim())))
    };
    let spec = spec.trim();
    if spec.contains(':') {
        let parts: Vec<&str> = spec.split(':').collect();
        let [a, b, step] = parts.as_slice() else {
            return Err(bad("a range needs three numbers"));
        };
        let (a, b, step) = (number(a)?, number(b)?, number(step)?);
        if step <= 0.0 {
            return Err(bad("step must be positive"));
        }
        if b < a {
            return Err(bad("range end is below its start"));
        }
        let steps = ((b - a) / step + 1e-6).floor();
        if steps >= 10_000.0 {
            return Err(bad("too many thresholds"));
        }
        // Rounded to 1e-6 so 0.2 + 3 * 0.02 is 0.26, not 0.26000000000000001.
        Ok((0..=steps as usize)
            .map(|i| ((a + i as f64 * step) * 1e6).round() / 1e6)
            .map(|t| t as f32)
            .collect())
    } else {
        spec.split(',')
            .map(|s| {
                s.trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| bad(&format!("{:?} is not a number", s.trim())))
            })
            .collect()
    }
}

/// Loads the SCRFD-10G + glintr100 engine from `models_dir`.
fn load_engine(models_dir: &Path, use_directml: bool) -> Result<FaceEngine> {
    if !pf_inference::models_present(models_dir, DetectorModel::Scrfd10g) {
        return Err(Error::Invalid(format!(
            "face models not found in {}; start photofinder once to download them, or pass --models-dir",
            models_dir.display()
        )));
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let engine = FaceEngine::load(&EngineConfig {
        models_dir: models_dir.to_path_buf(),
        detector: DetectorModel::Scrfd10g,
        use_directml,
        intra_threads: threads,
    })?;
    if use_directml && engine.provider() != Provider::DirectMl {
        eprintln!("DirectML is not available here; this run uses the CPU instead");
    }
    Ok(engine)
}

/// Runs one eval subcommand: prints tables to stdout and, with `--out`, writes JSON.
pub fn main(cmd: EvalCmd, models_dir: &Path) -> Result<()> {
    match cmd {
        EvalCmd::Folder {
            photos,
            labels,
            thresholds,
            provider,
            out,
        } => {
            let thresholds = parse_thresholds(&thresholds)?;
            let mut speed = Vec::new();
            let mut engine = None;
            for &dml in provider.directml_flags() {
                // Drop the previous engine first so two never sit in memory together.
                drop(engine.take());
                let e = load_engine(models_dir, dml)?;
                eprintln!(
                    "timing up to {SPEED_PHOTOS} photos on {}...",
                    e.provider().as_str()
                );
                speed.push(run_speed(&e, &photos, SPEED_PHOTOS)?);
                engine = Some(e);
            }
            let engine = engine.expect("at least one provider");
            let metrics_provider = engine.provider().as_str().to_string();
            eprintln!("indexing {} on {metrics_provider}...", photos.display());
            let report = run_folder(&engine, &photos, &labels, &thresholds)?;
            println!("{}", speed_table(&speed));
            println!("recall and false matches with {metrics_provider} embeddings:");
            println!("{}", folder_table(&report));
            if let Some(out) = out {
                let output = FolderOutput {
                    provider: metrics_provider,
                    report,
                    speed,
                };
                write_json(&out, &output)?;
                println!("wrote {}", out.display());
            }
        }
        EvalCmd::Lfw {
            lfw_dir,
            pairs,
            limit,
            provider,
            out,
        } => {
            let mut runs = Vec::new();
            for &dml in provider.directml_flags() {
                let engine = load_engine(models_dir, dml)?;
                let name = engine.provider().as_str().to_string();
                eprintln!("scoring LFW pairs on {name}...");
                let report = run_lfw(&engine, &lfw_dir, &pairs, limit)?;
                drop(engine);
                println!("{}", lfw_table(&name, &report));
                runs.push(LfwRun {
                    provider: name,
                    report,
                });
            }
            if let Some(out) = out {
                write_json(&out, &LfwOutput { runs })?;
                println!("wrote {}", out.display());
            }
        }
    }
    Ok(())
}
