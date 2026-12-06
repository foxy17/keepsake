//! Threshold parsing, folder metrics with the fake analyzer, LFW pair parsing and scoring.

use std::path::Path;

use pf_core::fake::FakeAnalyzer;
use pf_core::testing::write_color_png;
use pf_eval::{LfwPair, parse_pairs, parse_thresholds, run_folder, score_pairs};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];

#[test]
fn thresholds_range() {
    let t = parse_thresholds("0.20:0.60:0.02").unwrap();
    assert_eq!(t.len(), 21);
    assert!((t[0] - 0.20).abs() < 1e-6 && (t[20] - 0.60).abs() < 1e-6);
}

#[test]
fn thresholds_list() {
    assert_eq!(parse_thresholds("0.3,0.4").unwrap(), vec![0.3, 0.4]);
}

#[test]
fn thresholds_garbage_is_err() {
    assert!(parse_thresholds("abc").is_err());
    assert!(parse_thresholds("").is_err());
    assert!(parse_thresholds("0.2:0.6").is_err());
    assert!(parse_thresholds("0.2:0.6:0").is_err());
    assert!(parse_thresholds("0.6:0.2:0.02").is_err());
    assert!(parse_thresholds("0.3,,0.4").is_err());
}

/// Photos: r1, r2, r3 (RED|RED), rg (RED|GREEN), g1 (GREEN|GREEN), k (BLACK|BLACK).
/// 150x60 so the right-third face (50 px) survives `AnalyzeOpts::INDEX` (min 40 px).
fn write_photos(dir: &Path) {
    let photos = dir.join("photos");
    std::fs::create_dir_all(photos.join("sub")).unwrap();
    for name in ["r1", "r2"] {
        write_color_png(photos.join(format!("{name}.png")), 150, 60, RED, RED);
    }
    // Nested folders are indexed too; labels name them relative to the photos folder.
    write_color_png(photos.join("sub").join("r3.png"), 150, 60, RED, RED);
    write_color_png(photos.join("rg.png"), 150, 60, RED, GREEN);
    write_color_png(photos.join("g1.png"), 150, 60, GREEN, GREEN);
    write_color_png(photos.join("k.png"), 150, 60, BLACK, BLACK);
    // Unsupported files are ignored.
    std::fs::write(photos.join("notes.txt"), b"not a photo").unwrap();

    let selfies = dir.join("selfies");
    std::fs::create_dir_all(&selfies).unwrap();
    write_color_png(selfies.join("red.png"), 30, 30, RED, RED);
    write_color_png(selfies.join("green.png"), 30, 30, GREEN, GREEN);
    write_color_png(selfies.join("black.png"), 30, 30, BLACK, BLACK);
}

fn write_labels(dir: &Path, people: &str) -> std::path::PathBuf {
    let path = dir.join("labels.json");
    std::fs::write(&path, format!(r#"{{"people":[{people}]}}"#)).unwrap();
    path
}

const RED_PERSON: &str = r#"{"name":"Red","selfie":"selfies/red.png","photos":["r1.png","r2.png","sub/r3.png","rg.png","g1.png"]}"#;
const GREEN_PERSON: &str = r#"{"name":"Green","selfie":"selfies/green.png","photos":["g1.png"]}"#;

#[test]
fn folder_metrics_with_fake_analyzer() {
    let dir = tempfile::tempdir().unwrap();
    write_photos(dir.path());
    let labels = write_labels(dir.path(), &format!("{RED_PERSON},{GREEN_PERSON}"));
    let report = run_folder(
        &FakeAnalyzer,
        &dir.path().join("photos"),
        &labels,
        &[0.40, 1.5],
    )
    .unwrap();

    // Red   returned {r1,r2,r3,rg}: recall 4/5, false 0
    // Green returned {g1,rg}:       recall 1,   false 1
    let row = &report.rows[0];
    assert!((row.threshold - 0.40).abs() < 1e-6);
    assert!((row.recall - 0.9).abs() < 1e-6, "{}", row.recall);
    assert!(
        (row.false_matches - 0.5).abs() < 1e-6,
        "{}",
        row.false_matches
    );
    // One-hot embeddings: expansion adds nothing new.
    assert!((row.recall_expanded - 0.9).abs() < 1e-6);
    assert!((row.false_matches_expanded - 0.5).abs() < 1e-6);
    assert_eq!((report.photos, report.faces, report.people), (6, 6, 2));
    assert!(report.no_face_selfies.is_empty());

    // Nothing scores above 1: recall 0, no false matches.
    let row = &report.rows[1];
    assert_eq!((row.recall, row.false_matches), (0.0, 0.0));
    assert_eq!(
        (row.recall_expanded, row.false_matches_expanded),
        (0.0, 0.0)
    );
}

#[test]
fn selfie_without_face_is_listed_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    write_photos(dir.path());
    let nobody = r#"{"name":"Nobody","selfie":"selfies/black.png","photos":["k.png"]}"#;
    let labels = write_labels(dir.path(), &format!("{RED_PERSON},{nobody},{GREEN_PERSON}"));
    let report = run_folder(&FakeAnalyzer, &dir.path().join("photos"), &labels, &[0.40]).unwrap();
    assert_eq!(report.no_face_selfies, vec!["Nobody".to_string()]);
    assert_eq!(report.people, 2);
    // The means leave Nobody out.
    assert!((report.rows[0].recall - 0.9).abs() < 1e-6);
    assert!((report.rows[0].false_matches - 0.5).abs() < 1e-6);
}

#[test]
fn missing_labelled_photo_is_error() {
    let dir = tempfile::tempdir().unwrap();
    write_photos(dir.path());
    let ghost = r#"{"name":"Ghost","selfie":"selfies/red.png","photos":["r1.png","ghost.png"]}"#;
    let labels = write_labels(dir.path(), ghost);
    let err = run_folder(&FakeAnalyzer, &dir.path().join("photos"), &labels, &[0.40])
        .expect_err("missing labelled photo must be an error");
    assert!(err.to_string().contains("ghost.png"), "{err}");
}

#[test]
fn pairs_parser() {
    let text = "10\t300\nAbel_Pacheco\t1\t4\r\nAbdel_Madi_Shabneh\t1\tDean_Barker\t1\n\n";
    let pairs = parse_pairs(text).unwrap();
    assert_eq!(
        pairs,
        vec![
            LfwPair {
                a: "Abel_Pacheco/Abel_Pacheco_0001.jpg".into(),
                b: "Abel_Pacheco/Abel_Pacheco_0004.jpg".into(),
                same: true,
            },
            LfwPair {
                a: "Abdel_Madi_Shabneh/Abdel_Madi_Shabneh_0001.jpg".into(),
                b: "Dean_Barker/Dean_Barker_0001.jpg".into(),
                same: false,
            },
        ]
    );
    assert!(parse_pairs("10\t300\nAbel_Pacheco\tone\t4\n").is_err());
    assert!(parse_pairs("Abel_Pacheco\t1\n").is_err());
}

#[test]
fn score_pairs_math_and_tie_break() {
    let r = score_pairs(
        &[0.8, 0.6, 0.3],
        &[0.1, 0.2, 0.5],
        &parse_thresholds("0.20:0.60:0.02").unwrap(),
    );
    assert_eq!((r.pairs, r.skipped), (6, 0));
    assert_eq!(r.rows.len(), 21);
    assert!((r.best_accuracy - 5.0 / 6.0).abs() < 1e-6);
    assert!(
        (r.best_threshold - 0.22).abs() < 1e-6,
        "{}",
        r.best_threshold
    );
    let at_40 = r
        .rows
        .iter()
        .find(|x| (x.threshold - 0.40).abs() < 1e-6)
        .unwrap();
    assert!((at_40.tar - 2.0 / 3.0).abs() < 1e-6 && (at_40.far - 1.0 / 3.0).abs() < 1e-6);
    assert!((at_40.accuracy - 4.0 / 6.0).abs() < 1e-6);
}

#[test]
fn score_pairs_tie_break_ignores_threshold_order() {
    // Same scores, thresholds listed high to low: the lowest best threshold still wins.
    let r = score_pairs(&[0.8, 0.6, 0.3], &[0.1, 0.2, 0.5], &[0.56, 0.40, 0.22]);
    assert!(
        (r.best_threshold - 0.22).abs() < 1e-6,
        "{}",
        r.best_threshold
    );
}

#[derive(clap::Parser)]
struct Cli {
    #[command(subcommand)]
    cmd: pf_eval::EvalCmd,
}

#[test]
fn cli_defaults() {
    use clap::Parser;
    use pf_eval::{EvalCmd, ProviderArg};
    let cli = Cli::parse_from(["x", "folder", "--photos", "p", "--labels", "l.json"]);
    let EvalCmd::Folder {
        thresholds,
        provider,
        out,
        ..
    } = cli.cmd
    else {
        panic!("folder")
    };
    assert_eq!(
        (thresholds.as_str(), provider, out),
        ("0.20:0.60:0.02", ProviderArg::Both, None)
    );
    let cli = Cli::parse_from([
        "x",
        "lfw",
        "--lfw-dir",
        "d",
        "--pairs",
        "p.txt",
        "--limit",
        "600",
    ]);
    let EvalCmd::Lfw {
        limit, provider, ..
    } = cli.cmd
    else {
        panic!("lfw")
    };
    assert_eq!((limit, provider), (Some(600), ProviderArg::Cpu));
    let cli = Cli::parse_from([
        "x",
        "lfw",
        "--lfw-dir",
        "d",
        "--pairs",
        "p",
        "--provider",
        "directml",
    ]);
    let EvalCmd::Lfw { provider, .. } = cli.cmd else {
        panic!("lfw")
    };
    assert_eq!(provider, ProviderArg::Directml);
}

#[test]
fn tables_and_json() {
    let dir = tempfile::tempdir().unwrap();
    write_photos(dir.path());
    let labels = write_labels(dir.path(), &format!("{RED_PERSON},{GREEN_PERSON}"));
    let report = run_folder(&FakeAnalyzer, &dir.path().join("photos"), &labels, &[0.40]).unwrap();
    let table = pf_eval::folder_table(&report);
    assert!(table.contains("6 photos, 6 faces, 2 people"), "{table}");
    assert!(table.contains("0.40") && table.contains("0.900"), "{table}");

    let lfw = score_pairs(&[0.8], &[0.1], &[0.5]);
    assert!(pf_eval::lfw_table("cpu", &lfw).contains("best accuracy 1.0000 at 0.50"));
    assert!(table_mentions_optimistic(&pf_eval::lfw_table("cpu", &lfw)));

    let out = dir.path().join("out").join("folder.json");
    let output = pf_eval::FolderOutput {
        report,
        provider: "cpu".into(),
        speed: vec![],
    };
    pf_eval::write_json(&out, &output).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(json["report"]["people"], 2);
    assert_eq!(json["provider"], "cpu");
    assert_eq!(json["report"]["unreadable"], serde_json::json!([]));
    assert!((json["report"]["rows"][0]["recall"].as_f64().unwrap() - 0.9).abs() < 1e-6);
}

fn table_mentions_optimistic(table: &str) -> bool {
    table.contains("threshold chosen on the same pairs (optimistic)")
}

/// Writes `dir/name`: a 150x60 split-colour JPEG cut in half (no end-of-image marker).
fn write_truncated_jpeg(dir: &Path, name: &str, left: [u8; 3], right: [u8; 3]) {
    let png = dir.join(format!("{name}.tmp.png"));
    write_color_png(&png, 150, 60, left, right);
    let img = pf_imaging::load_oriented(&png).unwrap();
    std::fs::remove_file(&png).unwrap();
    let jpeg = pf_imaging::encode_jpeg(&img, 90).unwrap();
    std::fs::write(dir.join(name), &jpeg[..jpeg.len() / 2]).unwrap();
}

#[test]
fn unreadable_photos_are_skipped_and_counted() {
    let dir = tempfile::tempdir().unwrap();
    write_photos(dir.path());
    let photos = dir.path().join("photos");
    // A truncated JPEG of Green (labelled), and a broken HEIC named .jpg (unlabelled).
    write_truncated_jpeg(&photos, "bad.jpg", GREEN, GREEN);
    std::fs::write(
        photos.join("sub").join("heic.jpg"),
        b"\0\0\0\x18ftypheic not a jpeg",
    )
    .unwrap();
    let green = r#"{"name":"Green","selfie":"selfies/green.png","photos":["g1.png","bad.jpg"]}"#;
    let labels = write_labels(dir.path(), &format!("{RED_PERSON},{green}"));
    let report = run_folder(&FakeAnalyzer, &photos, &labels, &[0.40]).unwrap();

    assert_eq!(report.photos, 8, "files found, readable or not");
    assert_eq!(report.faces, 6);
    assert_eq!(
        report.unreadable,
        vec!["bad.jpg".to_string(), "sub/heic.jpg".to_string()]
    );
    // Red 4/5; Green returned {g1, rg}: the unreadable labelled photo is a miss, 1/2.
    let row = &report.rows[0];
    assert!((row.recall - 0.65).abs() < 1e-6, "{}", row.recall);
    assert!(
        (row.false_matches - 0.5).abs() < 1e-6,
        "{}",
        row.false_matches
    );

    let table = pf_eval::folder_table(&report);
    assert!(table.contains("2 unreadable"), "{table}");
    assert!(table.contains("bad.jpg"), "{table}");
}

#[test]
fn lfw_table_warns_when_best_is_on_sweep_edge() {
    // Best at the lowest swept threshold (0.10): edge warning.
    let low = score_pairs(&[0.8, 0.6], &[0.05], &[0.10, 0.20, 0.30]);
    assert!((low.best_threshold - 0.10).abs() < 1e-6);
    assert!(pf_eval::lfw_table("cpu", &low).contains("edge of the sweep"));
    // Best at the highest swept threshold: edge warning.
    let high = score_pairs(&[0.9], &[0.25], &[0.10, 0.20, 0.30]);
    assert!((high.best_threshold - 0.30).abs() < 1e-6);
    assert!(pf_eval::lfw_table("cpu", &high).contains("edge of the sweep"));
    // Best inside the sweep: no warning.
    let mid = score_pairs(&[0.9], &[0.15], &[0.10, 0.20, 0.30]);
    assert!((mid.best_threshold - 0.20).abs() < 1e-6);
    assert!(!pf_eval::lfw_table("cpu", &mid).contains("edge of the sweep"));
}
